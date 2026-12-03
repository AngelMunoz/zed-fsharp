use std::path::PathBuf;
use zed_extension_api::{
    self as zed,
    serde_json::{Map, Value},
    settings::LspSettings,
    DebugAdapterBinary, DebugConfig, DebugRequest, DebugScenario, DebugTaskDefinition,
    LanguageServerInstallationStatus, StartDebuggingRequestArgumentsRequest, TaskTemplate,
    Worktree,
};

mod config;
mod dotnet_locator;
mod fsac;
mod labels;
mod netcoredbg;
use fsac::{acquire_fsac, FsacAcquisition};

struct FsharpExtension {
    cached_netcoredbg_path: Option<String>,
}

fn get_custom_args(settings_object: Option<&Map<String, Value>>) -> Vec<String> {
    if let Some(args) = settings_object
        .and_then(|s| s.get("fsac_custom_args"))
        .and_then(|v| v.as_array())
    {
        args.iter()
            .filter_map(|v| v.as_str().map(String::from))
            .collect()
    } else {
        Vec::new()
    }
}

fn get_fsac_acquisition(
    settings_object: Option<&Map<String, Value>>,
    worktree: &zed::Worktree,
    language_server_id: &zed::LanguageServerId,
    custom_args: &Vec<String>,
) -> zed::Result<FsacAcquisition> {
    if let Some(custom_path) = settings_object
        .and_then(|s| s.get("fsac_custom_path"))
        .and_then(|v| v.as_str())
    {
        Ok(FsacAcquisition {
            fsac_path: PathBuf::from(custom_path),
            env: Default::default(),
        })
    } else {
        match acquire_fsac(language_server_id, worktree, custom_args) {
            Ok(acquisition) => Ok(acquisition),
            Err(e) => {
                zed::set_language_server_installation_status(
                    language_server_id,
                    &LanguageServerInstallationStatus::Failed(e.clone()),
                );
                Err(e)
            }
        }
    }
}

fn get_final_args(fsac_path: PathBuf, custom_args: &[String]) -> Vec<String> {
    let mut final_args = vec![fsac_path.to_string_lossy().to_string()];
    for arg in custom_args
        .iter()
        .cloned()
        .chain(std::iter::once("--adaptive-lsp-server-enabled".to_string()))
    {
        if !final_args.contains(&arg) {
            final_args.push(arg);
        }
    }
    final_args
}

impl zed::Extension for FsharpExtension {
    fn new() -> Self
    where
        Self: Sized,
    {
        Self {
            cached_netcoredbg_path: None,
        }
    }

    fn language_server_command(
        &mut self,
        language_server_id: &zed::LanguageServerId,
        worktree: &zed::Worktree,
    ) -> zed::Result<zed::Command> {
        let dotnet_path = match worktree.which("dotnet") {
            Some(p) => p,
            None => {
                let error_msg = "dotnet executable not found in PATH".to_string();
                zed::set_language_server_installation_status(
                    language_server_id,
                    &LanguageServerInstallationStatus::Failed(error_msg.clone()),
                );
                return Err(error_msg);
            }
        };

        let settings = LspSettings::for_worktree(language_server_id.as_ref(), worktree)?.settings;
        let settings_object = settings.as_ref().and_then(|v| v.as_object());

        let custom_args = get_custom_args(settings_object);
        let acquisition = get_fsac_acquisition(
            settings_object,
            worktree,
            language_server_id,
            &custom_args,
        )?;

        let final_args = get_final_args(acquisition.fsac_path, &custom_args);

        Ok(zed::Command {
            command: dotnet_path,
            args: final_args,
            env: acquisition.env,
        })
    }

    fn language_server_initialization_options(
        &mut self,
        language_server_id: &zed::LanguageServerId,
        worktree: &zed::Worktree,
    ) -> zed::Result<Option<zed::serde_json::Value>> {
        // Flat shape: defaults deep-merged with the user's
        // lsp.fsautocomplete.initialization_options — user keys win per
        // key, so setting one option doesn't wipe the defaults.
        let user_options = LspSettings::for_worktree(language_server_id.as_ref(), worktree)
            .ok()
            .and_then(|settings| settings.initialization_options);

        Ok(Some(config::build_initialization_options(user_options)))
    }

    fn language_server_workspace_configuration(
        &mut self,
        language_server_id: &zed::LanguageServerId,
        worktree: &zed::Worktree,
    ) -> zed::Result<Option<zed::serde_json::Value>> {
        // Same builder as init options, wrapped in `FSharp` as FSAC's
        // WorkspaceDidChangeConfiguration expects. Bootstrap keys
        // (fsac_custom_path/fsac_custom_args) are stripped by the builder.
        let settings = LspSettings::for_worktree(language_server_id.as_ref(), worktree)?.settings;

        Ok(Some(config::build_workspace_configuration(settings)))
    }

    fn label_for_completion(
        &self,
        _language_server_id: &zed::LanguageServerId,
        completion: zed::lsp::Completion,
    ) -> Option<zed::CodeLabel> {
        labels::completion_label(&completion)
    }

    fn label_for_symbol(
        &self,
        _language_server_id: &zed::LanguageServerId,
        symbol: zed::lsp::Symbol,
    ) -> Option<zed::CodeLabel> {
        labels::symbol_label(&symbol)
    }

    fn get_dap_binary(
        &mut self,
        adapter_name: String,
        config: DebugTaskDefinition,
        user_provided_debug_adapter_path: Option<String>,
        worktree: &Worktree,
    ) -> zed::Result<DebugAdapterBinary> {
        netcoredbg::get_dap_binary(
            &mut self.cached_netcoredbg_path,
            &adapter_name,
            config,
            user_provided_debug_adapter_path,
            worktree,
        )
    }

    fn dap_request_kind(
        &mut self,
        adapter_name: String,
        config: Value,
    ) -> zed::Result<StartDebuggingRequestArgumentsRequest> {
        netcoredbg::request_kind(&adapter_name, &config)
    }

    fn dap_config_to_scenario(&mut self, config: DebugConfig) -> zed::Result<DebugScenario> {
        netcoredbg::config_to_scenario(config)
    }

    fn dap_locator_create_scenario(
        &mut self,
        locator_name: String,
        build_task: TaskTemplate,
        resolved_label: String,
        debug_adapter_name: String,
    ) -> Option<DebugScenario> {
        if locator_name != dotnet_locator::LOCATOR_NAME {
            return None;
        }
        dotnet_locator::create_scenario(build_task, &resolved_label, &debug_adapter_name)
    }

    fn run_dap_locator(
        &mut self,
        locator_name: String,
        build_task: TaskTemplate,
    ) -> zed::Result<DebugRequest> {
        if locator_name != dotnet_locator::LOCATOR_NAME {
            return Err(format!("Unknown debug locator: {locator_name}"));
        }
        dotnet_locator::run_locator(build_task)
    }
}

zed::register_extension!(FsharpExtension);
