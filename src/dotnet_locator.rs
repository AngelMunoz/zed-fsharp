use zed_extension_api::{
    self as zed, serde_json, BuildTaskDefinition, BuildTaskDefinitionTemplatePayload, DebugRequest,
    DebugScenario, LaunchRequest, TaskTemplate,
};

pub const LOCATOR_NAME: &str = "dotnet";

/// Arguments destined for the debuggee (everything after `--` in `dotnet run`)
/// cannot appear on the build command line, so they ride along on the build
/// task's environment and are recovered in `run_locator`.
const DEBUG_ARGS_ENV_VAR: &str = "ZED_FSHARP_DEBUG_ARGS";

/// `dotnet run` options that must not be forwarded to `dotnet build`.
/// The bool indicates whether the option consumes a value argument.
const RUN_ONLY_OPTIONS: &[(&str, bool)] = &[
    ("--no-build", false),
    ("--no-launch-profile", false),
    ("--launch-profile", true),
    ("-e", true),
    ("--environment", true),
];

/// `dotnet build` options that consume a value argument, so the value is not
/// mistaken for the project path when parsing the build task back.
const BUILD_OPTIONS_WITH_VALUE: &[&str] = &[
    "-c",
    "--configuration",
    "-f",
    "--framework",
    "-r",
    "--runtime",
    "-a",
    "--arch",
    "--os",
    "-v",
    "--verbosity",
    "-o",
    "--output",
    "--artifacts-path",
    "-p",
    "--property",
];

/// Turns a `dotnet run` task into a debug scenario that builds the project
/// with `dotnet build` and then debugs the produced assembly.
pub fn create_scenario(
    task: TaskTemplate,
    resolved_label: &str,
    debug_adapter_name: &str,
) -> Option<DebugScenario> {
    if debug_adapter_name != crate::netcoredbg::ADAPTER_NAME {
        return None;
    }
    if task.command != "dotnet" || task.args.first().map(String::as_str) != Some("run") {
        return None;
    }

    let mut build_args = vec!["build".to_string()];
    let mut app_args = Vec::new();
    let mut rest = task.args[1..].iter().cloned();
    'args: while let Some(arg) = rest.next() {
        if arg == "--" {
            app_args.extend(rest);
            break;
        }
        // `dotnet build` takes the project as a positional argument instead
        if arg == "--project" {
            build_args.extend(rest.next());
            continue;
        }
        if let Some(project) = arg.strip_prefix("--project=") {
            build_args.push(project.to_string());
            continue;
        }
        for (option, has_value) in RUN_ONLY_OPTIONS {
            if arg == *option {
                if *has_value {
                    rest.next();
                }
                continue 'args;
            }
            if *has_value && arg.starts_with(&format!("{option}=")) {
                continue 'args;
            }
        }
        build_args.push(arg);
    }

    let mut env = task.env;
    if !app_args.is_empty() {
        env.push((
            DEBUG_ARGS_ENV_VAR.to_string(),
            serde_json::to_string(&app_args).ok()?,
        ));
    }

    Some(DebugScenario {
        label: resolved_label.to_string(),
        adapter: debug_adapter_name.to_string(),
        build: Some(BuildTaskDefinition::Template(
            BuildTaskDefinitionTemplatePayload {
                locator_name: Some(LOCATOR_NAME.to_string()),
                template: TaskTemplate {
                    label: format!("{resolved_label} (build)"),
                    command: task.command,
                    args: build_args,
                    env,
                    cwd: task.cwd,
                },
            },
        )),
        config: "{}".to_string(),
        tcp_connection: None,
    })
}

fn is_absolute_path(path: &str) -> bool {
    // Also treat Windows paths (C:\..., \\server\...) as absolute; the wasm
    // sandbox is unix-flavored, so std's Path::is_absolute can't be used.
    path.starts_with('/') || path.starts_with('\\') || path.chars().nth(1) == Some(':')
}

struct ParsedBuildTask {
    /// Absolute path to the project file, or a directory containing one.
    project: String,
    /// `-p:Name=Value` properties for msbuild evaluation.
    properties: Vec<String>,
}

fn parse_build_task(build_task: &TaskTemplate) -> zed::Result<ParsedBuildTask> {
    if build_task.command != "dotnet"
        || build_task.args.first().map(String::as_str) != Some("build")
    {
        return Err(format!(
            "The dotnet locator cannot resolve the build task `{} {}`",
            build_task.command,
            build_task.args.join(" ")
        ));
    }

    let mut project = None;
    let mut properties = Vec::new();
    let mut args = build_task.args[1..].iter();
    while let Some(arg) = args.next() {
        let (option, value) = match arg.split_once('=') {
            Some((option, value)) => (option, Some(value.to_string())),
            None => (arg.as_str(), None),
        };
        // MSBuild evaluates TargetPath differently depending on these options,
        // so they must be forwarded as properties.
        let property = match option {
            "-c" | "--configuration" => Some("Configuration"),
            "-f" | "--framework" => Some("TargetFramework"),
            "-r" | "--runtime" => Some("RuntimeIdentifier"),
            _ => None,
        };
        let takes_value = BUILD_OPTIONS_WITH_VALUE.contains(&option);
        let value = match (value, takes_value) {
            (Some(value), _) => Some(value),
            (None, true) => args.next().cloned(),
            (None, false) => None,
        };
        if let Some(property) = property {
            if let Some(value) = value {
                properties.push(format!("-p:{property}={value}"));
            }
        } else if matches!(option, "-p" | "--property") {
            if let Some(value) = value {
                properties.push(format!("-p:{value}"));
            }
        } else if arg.starts_with("-p:") || arg.starts_with("/p:") {
            properties.push(arg.clone());
        } else if !arg.starts_with('-') && !takes_value && project.is_none() {
            project = Some(arg.clone());
        }
    }

    let project = match project {
        Some(project) if is_absolute_path(&project) => project,
        Some(project) => {
            let cwd = build_task.cwd.as_ref().ok_or(
                "The task has no working directory to resolve the project path against",
            )?;
            format!("{cwd}/{project}")
        }
        None => build_task
            .cwd
            .clone()
            .ok_or("The task has no working directory and no explicit project path")?,
    };

    Ok(ParsedBuildTask {
        project,
        properties,
    })
}

#[derive(Debug, Default, PartialEq, Eq)]
struct MsBuildProperties {
    output_type: Option<String>,
    target_path: Option<String>,
}

fn non_empty(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Parses the output of `dotnet msbuild -getProperty:OutputType,TargetPath`.
/// Multiple properties produce JSON `{"Properties":{...}}`; a legacy
/// single-property query produces the plain-text `TargetPath` value.
fn parse_msbuild_properties(raw: &str) -> MsBuildProperties {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed) {
            if let Some(properties) = value.get("Properties") {
                let get = |name: &str| {
                    properties
                        .get(name)
                        .and_then(|v| v.as_str())
                        .and_then(non_empty)
                };
                return MsBuildProperties {
                    output_type: get("OutputType"),
                    target_path: get("TargetPath"),
                };
            }
        }
        // Malformed JSON: fall through to no properties so the caller
        // reports the missing TargetPath with its usual message.
        return MsBuildProperties::default();
    }
    MsBuildProperties {
        output_type: None,
        target_path: non_empty(trimmed),
    }
}

fn is_executable_output_type(output_type: &str) -> bool {
    output_type.eq_ignore_ascii_case("Exe") || output_type.eq_ignore_ascii_case("WinExe")
}

/// A library (or any non-executable) project cannot be launched directly.
/// Missing/empty `OutputType` preserves the previous behaviour.
fn ensure_launchable(project: &str, output_type: Option<&str>) -> zed::Result<()> {
    let Some(output_type) = output_type.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(());
    };
    if is_executable_output_type(output_type) {
        return Ok(());
    }
    Err(format!(
        "Project {project} has OutputType '{output_type}', so it cannot be launched as a debug program. \
        Open the executable project's [<EntryPoint>] file instead, or add a `dotnet run --project <exe>` \
        task / a .zed/debug.json entry for the executable project."
    ))
}

/// Runs after the build task succeeded: asks MSBuild where the built assembly
/// ended up and turns that into a launch request for the debugger.
pub fn run_locator(build_task: TaskTemplate) -> zed::Result<DebugRequest> {
    let parsed = parse_build_task(&build_task)?;

    let mut msbuild_args = vec!["msbuild".to_string(), parsed.project.clone()];
    msbuild_args.extend(parsed.properties);
    msbuild_args.push("-getProperty:OutputType,TargetPath".to_string());

    let output = zed::Command {
        command: "dotnet".to_string(),
        args: msbuild_args,
        env: build_task.env.clone(),
    }
    .output()
    .map_err(|e| format!("Failed to run dotnet msbuild: {}", e))?;

    if output.status != Some(0) {
        return Err(format!(
            "Failed to determine the built assembly path for {}: {}",
            parsed.project,
            String::from_utf8_lossy(&output.stderr)
        ));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let properties = parse_msbuild_properties(&stdout);
    ensure_launchable(&parsed.project, properties.output_type.as_deref())?;

    let target_path = properties.target_path.unwrap_or_default();
    if target_path.is_empty() {
        return Err(format!(
            "MSBuild reported no TargetPath for {}. If the project targets multiple frameworks, \
            add e.g. `--framework net9.0` to the task.",
            parsed.project
        ));
    }

    let args = build_task
        .env
        .iter()
        .find(|(key, _)| key == DEBUG_ARGS_ENV_VAR)
        .map(|(_, value)| serde_json::from_str(value))
        .transpose()
        .map_err(|e| format!("Failed to parse saved program arguments: {}", e))?
        .unwrap_or_default();

    Ok(DebugRequest::Launch(LaunchRequest {
        program: target_path,
        cwd: build_task.cwd,
        args,
        envs: build_task
            .env
            .into_iter()
            .filter(|(key, _)| key != DEBUG_ARGS_ENV_VAR)
            .collect(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Deserialize)]
    struct ShippedTask {
        label: String,
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        tags: Vec<String>,
    }

    fn task(command: &str, args: &[&str]) -> TaskTemplate {
        TaskTemplate {
            label: "Run Project".to_string(),
            command: command.to_string(),
            args: args.iter().map(|arg| arg.to_string()).collect(),
            env: Vec::new(),
            cwd: Some("$ZED_DIRNAME".to_string()),
        }
    }

    // (a) The split form shipped by the language tasks converts into a
    // debug scenario whose build step goes through the dotnet locator.
    #[test]
    fn split_dotnet_run_task_converts_to_build_scenario() {
        let scenario = create_scenario(
            task("dotnet", &["run"]),
            "Run Project",
            crate::netcoredbg::ADAPTER_NAME,
        )
        .expect("split `dotnet` + `run` task should convert to a debug scenario");

        assert_eq!(scenario.label, "Run Project");
        assert_eq!(scenario.adapter, crate::netcoredbg::ADAPTER_NAME);
        match scenario.build {
            Some(BuildTaskDefinition::Template(payload)) => {
                assert_eq!(payload.locator_name.as_deref(), Some(LOCATOR_NAME));
                assert_eq!(payload.locator_name.as_deref(), Some("dotnet"));
                assert_eq!(payload.template.command, "dotnet");
                assert_eq!(
                    payload.template.args.first().map(String::as_str),
                    Some("build")
                );
                assert_eq!(payload.template.args, vec!["build".to_string()]);
                assert_eq!(payload.template.cwd.as_deref(), Some("$ZED_DIRNAME"));
            }
            _ => panic!("expected a template build task"),
        }
    }

    // (b) The old single-string form is not recognized: the locator only
    // fires for `command == "dotnet"` with the verb in `args`.
    #[test]
    fn old_string_form_dotnet_run_does_not_convert() {
        let scenario = create_scenario(
            task("dotnet run", &[]),
            "Run Project",
            crate::netcoredbg::ADAPTER_NAME,
        );
        assert!(scenario.is_none());
    }

    // (c) Every shipped dotnet language task uses the split form, so the
    // locator fires out of the box; in particular `Run Project` is a
    // `dotnet run` task carrying the entrypoint tag.
    #[test]
    fn shipped_tasks_use_split_dotnet_command() {
        let shipped: [(&str, &str); 3] = [
            (
                "languages/fsharp/tasks.json",
                include_str!("../languages/fsharp/tasks.json"),
            ),
            (
                "languages/fsharp-script/tasks.json",
                include_str!("../languages/fsharp-script/tasks.json"),
            ),
            (
                "languages/fsproj/tasks.json",
                include_str!("../languages/fsproj/tasks.json"),
            ),
        ];

        let mut run_project = None;
        for (path, contents) in shipped {
            let tasks: Vec<ShippedTask> =
                serde_json::from_str(contents).unwrap_or_else(|e| panic!("{path}: {e}"));
            assert!(!tasks.is_empty(), "{path} should ship at least one task");
            for task in &tasks {
                assert_eq!(
                    task.command, "dotnet",
                    "{path}: task `{}` must use the split `\"command\": \"dotnet\"` form",
                    task.label
                );
            }
            if path == "languages/fsharp/tasks.json" {
                run_project = tasks
                    .into_iter()
                    .find(|task| task.label == "Run Project");
            }
        }

        let run_project = run_project.expect("fsharp tasks should ship `Run Project`");
        assert_eq!(
            run_project.args.first().map(String::as_str),
            Some("run"),
            "`Run Project` must pass `run` as its first arg"
        );
        assert!(
            run_project.tags.iter().any(|tag| tag == "fsharp-entrypoint"),
            "`Run Project` must carry the `fsharp-entrypoint` tag"
        );
    }

    #[test]
    fn parses_two_property_json_response() {
        let raw = r#"{"Properties":{"OutputType":"Exe","TargetPath":"C:\\app\\bin\\Debug\\net8.0\\App.dll"}}"#;
        let parsed = parse_msbuild_properties(raw);
        assert_eq!(parsed.output_type.as_deref(), Some("Exe"));
        assert_eq!(
            parsed.target_path.as_deref(),
            Some("C:\\app\\bin\\Debug\\net8.0\\App.dll")
        );
    }

    #[test]
    fn parses_legacy_single_property_plain_text() {
        let parsed = parse_msbuild_properties("/app/bin/Debug/net8.0/App.dll\n");
        assert_eq!(parsed.output_type, None);
        assert_eq!(
            parsed.target_path.as_deref(),
            Some("/app/bin/Debug/net8.0/App.dll")
        );
    }

    #[test]
    fn exe_and_winexe_accepted_case_insensitively() {
        for output_type in ["Exe", "exe", "EXE", "WinExe", "winexe", "WINEXE", "WinEXE"] {
            assert!(
                is_executable_output_type(output_type),
                "{output_type} should be launchable"
            );
            ensure_launchable("App.fsproj", Some(output_type))
                .unwrap_or_else(|e| panic!("{output_type} should be accepted: {e}"));
        }
    }

    #[test]
    fn library_rejected_with_actionable_error() {
        let err = ensure_launchable("MyLib.fsproj", Some("Library"))
            .expect_err("Library must not be returned as a launch program");
        assert!(err.contains("MyLib.fsproj"), "error names project: {err}");
        assert!(err.contains("Library"), "error names OutputType: {err}");
        assert!(err.contains("cannot be launched"), "error states it cannot be launched: {err}");
        assert!(err.contains("[<EntryPoint>]"), "error points at entrypoint file: {err}");
        assert!(
            err.contains("dotnet run --project <exe>"),
            "error suggests a dotnet run task: {err}"
        );
        assert!(err.contains(".zed/debug.json"), "error suggests debug.json: {err}");
    }

    #[test]
    fn missing_or_empty_output_type_preserves_current_behaviour() {
        ensure_launchable("App.fsproj", None).expect("missing OutputType must pass");
        ensure_launchable("App.fsproj", Some("")).expect("empty OutputType must pass");
        ensure_launchable("App.fsproj", Some("  ")).expect("blank OutputType must pass");
    }

    #[test]
    fn dotnet_run_with_runtime_identifier_forwards_rid_as_msbuild_property() {
        let scenario = create_scenario(
            task("dotnet", &["run", "-r", "win-arm64"]),
            "Run Project",
            crate::netcoredbg::ADAPTER_NAME,
        )
        .expect("`dotnet run -r win-arm64` should convert to a debug scenario");

        let build_task = match scenario.build {
            Some(BuildTaskDefinition::Template(payload)) => payload.template,
            _ => panic!("expected a template build task"),
        };
        assert_eq!(
            build_task.args,
            vec![
                "build".to_string(),
                "-r".to_string(),
                "win-arm64".to_string()
            ],
            "RID flag must survive run -> build conversion"
        );

        let parsed = parse_build_task(&build_task).expect("build task should parse");
        assert!(
            parsed
                .properties
                .contains(&"-p:RuntimeIdentifier=win-arm64".to_string()),
            "RID must be forwarded to MSBuild, got {:?}",
            parsed.properties
        );
    }
}
