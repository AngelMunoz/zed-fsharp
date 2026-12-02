//! Pure FSAC configuration builders.
//!
//! All logic here is JSON-in/JSON-out so it can be unit-tested off-editor;
//! host calls (`LspSettings::for_worktree`) stay in `lib.rs`.
//!
//! Locked decisions (docs/implementation-plan.md §2):
//! - One defaults builder feeds both channels: init options return the
//!   object flat, workspace configuration returns `{ "FSharp": <same> }`.
//! - Canonical user shape is `lsp.fsautocomplete.settings.FSharp`; bare
//!   FSAC fields directly under `settings` are also tolerated as the
//!   `FSharp` object.
//! - Bootstrap keys (`fsac_custom_path`, `fsac_custom_args`) are read from
//!   `settings` by `lib.rs` and stripped from the forwarded payload.
//! - User keys are preserved verbatim and never renamed; casing (including
//!   nested camelCase) passes through untouched.

use zed_extension_api::serde_json::{json, Map, Value};

/// Settings keys consumed by this extension to locate/launch FSAC.
/// They are bootstrap configuration, not FSAC configuration, so they must
/// never be forwarded to FSAC.
pub const BOOTSTRAP_KEYS: [&str; 2] = ["fsac_custom_path", "fsac_custom_args"];

/// The 10 extension defaults, exactly as previously hardcoded in
/// `language_server_initialization_options` (PascalCase, same values).
/// No silent behavior change: FSAC's own code defaults differ, but this
/// extension's user-visible defaults are kept.
pub fn default_fsac_options() -> Value {
    json!({
        "AutomaticWorkspaceInit": true,
        // Zed does not support info panel so documentation links are not shown
        "TooltipShowDocumentationLink": false,
        "UnusedOpensAnalyzer": true,
        "UnusedDeclarationsAnalyzer": true,
        "AddPrivateAccessModifier": true,
        "ExternalAutocomplete": false,
        "InterfaceStubGeneration": true,
        "AbstractClassStubGeneration": true,
        "UnionCaseStubGeneration": true,
        "RecordStubGeneration": true,
    })
}

/// Recursively overlay `overlay` onto `base`; objects merge per key,
/// everything else is replaced by the overlay value.
pub fn merge(base: &mut Value, overlay: Value) {
    match (base, overlay) {
        (Value::Object(base_map), Value::Object(overlay_map)) => {
            for (key, value) in overlay_map {
                merge(base_map.entry(key).or_insert(Value::Null), value);
            }
        }
        (base_slot, overlay) => *base_slot = overlay,
    }
}

/// Defaults deep-merged with a user FSAC field object (user wins per key).
/// User keys are preserved verbatim.
fn merged_fsac_config(user_fields: Option<Value>) -> Value {
    let mut config = default_fsac_options();
    if let Some(fields) = user_fields {
        if fields.is_object() {
            merge(&mut config, fields);
        }
    }
    config
}

/// Flat initialization options: defaults deep-merged with the user's
/// `lsp.fsautocomplete.initialization_options`. Shape unchanged from
/// before the refactor (flat `FSharpConfigDto`, no `FSharp` wrapper).
pub fn build_initialization_options(user_options: Option<Value>) -> Value {
    merged_fsac_config(user_options)
}

/// Extract the user FSAC field object from raw `LspSettings.settings`.
///
/// Canonical: `settings.FSharp` object. Tolerated: bare FSAC fields
/// directly under `settings`. When both are present, flat fields are
/// applied first and `settings.FSharp` wins per key. Bootstrap keys are
/// stripped at both levels so they never reach FSAC.
fn user_fsac_fields(settings: Option<&Value>) -> Option<Value> {
    let settings_object = settings?.as_object()?;

    let mut fields = Map::new();

    // Tolerated flat shape: every non-bootstrap key other than `FSharp`
    // itself is treated as an FSAC field.
    for (key, value) in settings_object {
        if key == "FSharp" || BOOTSTRAP_KEYS.contains(&key.as_str()) {
            continue;
        }
        fields.insert(key.clone(), value.clone());
    }

    // Canonical shape: `settings.FSharp` overlays the flat fields.
    if let Some(fsharp) = settings_object.get("FSharp") {
        if let Some(fsharp_object) = fsharp.as_object() {
            for (key, value) in fsharp_object {
                if BOOTSTRAP_KEYS.contains(&key.as_str()) {
                    continue;
                }
                fields.insert(key.clone(), value.clone());
            }
        }
    }

    if fields.is_empty() {
        None
    } else {
        Some(Value::Object(fields))
    }
}

/// Workspace configuration handed to FSAC via
/// `workspace/didChangeConfiguration`: `{ "FSharp": merged }`, where
/// `merged` is the same field object the init channel returns flat.
pub fn build_workspace_configuration(settings: Option<Value>) -> Value {
    let user_fields = user_fsac_fields(settings.as_ref());
    json!({ "FSharp": merged_fsac_config(user_fields) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use zed_extension_api::serde_json::json;

    fn expected_defaults() -> Value {
        json!({
            "AutomaticWorkspaceInit": true,
            "TooltipShowDocumentationLink": false,
            "UnusedOpensAnalyzer": true,
            "UnusedDeclarationsAnalyzer": true,
            "AddPrivateAccessModifier": true,
            "ExternalAutocomplete": false,
            "InterfaceStubGeneration": true,
            "AbstractClassStubGeneration": true,
            "UnionCaseStubGeneration": true,
            "RecordStubGeneration": true,
        })
    }

    // Phase 0 baseline snapshot: no user settings -> the current
    // 10-field init object, exact keys and values.
    #[test]
    fn defaults_match_baseline_init_object() {
        assert_eq!(default_fsac_options(), expected_defaults());
        assert_eq!(
            default_fsac_options().as_object().unwrap().len(),
            10,
            "defaults must contain exactly the 10 baseline fields"
        );
    }

    // (a) no settings -> defaults wrapped in `FSharp`
    #[test]
    fn a_no_settings_yields_defaults_wrapped_in_fsharp() {
        assert_eq!(
            build_workspace_configuration(None),
            json!({ "FSharp": expected_defaults() })
        );
        // Empty settings object behaves the same.
        assert_eq!(
            build_workspace_configuration(Some(json!({}))),
            json!({ "FSharp": expected_defaults() })
        );
    }

    // (b) user `settings.FSharp` overrides per key
    #[test]
    fn b_user_fsharp_overrides_per_key() {
        let settings = json!({
            "FSharp": {
                "Linter": true,
                "AutomaticWorkspaceInit": false
            }
        });
        let mut expected = expected_defaults();
        expected["Linter"] = json!(true);
        expected["AutomaticWorkspaceInit"] = json!(false);
        assert_eq!(
            build_workspace_configuration(Some(settings)),
            json!({ "FSharp": expected })
        );
    }

    // (c) flat user fields tolerated
    #[test]
    fn c_flat_user_fields_tolerated() {
        let settings = json!({
            "Linter": true,
            "KeywordsAutocomplete": true
        });
        let mut expected = expected_defaults();
        expected["Linter"] = json!(true);
        expected["KeywordsAutocomplete"] = json!(true);
        assert_eq!(
            build_workspace_configuration(Some(settings)),
            json!({ "FSharp": expected })
        );
    }

    #[test]
    fn canonical_fsharp_wins_over_flat_on_conflict() {
        let settings = json!({
            "Linter": false,
            "FSharp": { "Linter": true }
        });
        let config = build_workspace_configuration(Some(settings));
        assert_eq!(config["FSharp"]["Linter"], json!(true));
    }

    // (d) bootstrap keys stripped
    #[test]
    fn d_bootstrap_keys_stripped() {
        // At the top level of `settings` (where lib.rs reads them).
        let settings = json!({
            "fsac_custom_path": "/abs/fsautocomplete.dll",
            "fsac_custom_args": ["--project-graph-enabled"],
            "FSharp": { "Linter": true }
        });
        let config = build_workspace_configuration(Some(settings));
        let fsharp = config["FSharp"].as_object().unwrap();
        assert!(!fsharp.contains_key("fsac_custom_path"));
        assert!(!fsharp.contains_key("fsac_custom_args"));
        assert_eq!(fsharp["Linter"], json!(true));

        // Inside `settings.FSharp` itself.
        let settings = json!({
            "FSharp": {
                "fsac_custom_path": "/abs/fsautocomplete.dll",
                "fsac_custom_args": ["--x"],
                "Linter": true
            }
        });
        let config = build_workspace_configuration(Some(settings));
        let fsharp = config["FSharp"].as_object().unwrap();
        assert!(!fsharp.contains_key("fsac_custom_path"));
        assert!(!fsharp.contains_key("fsac_custom_args"));

        // Only bootstrap keys present -> pure defaults, nothing forwarded.
        let settings = json!({
            "fsac_custom_path": "/abs/fsautocomplete.dll",
            "fsac_custom_args": ["--x"]
        });
        assert_eq!(
            build_workspace_configuration(Some(settings)),
            json!({ "FSharp": expected_defaults() })
        );
    }

    // (e) nested Fsac/InlayHints/CodeLenses preserved verbatim including casing
    #[test]
    fn e_nested_objects_preserved_verbatim() {
        let settings = json!({
            "FSharp": {
                "Fsac": {
                    "CachedTypeCheckCount": 42,
                    "ParallelReferenceResolution": false
                },
                "InlayHints": {
                    "typeAnnotations": false,
                    "parameterNames": true,
                    "disableLongTooltip": true
                },
                "CodeLenses": {
                    "Signature": { "Enabled": false },
                    "References": { "Enabled": true }
                }
            }
        });
        let config = build_workspace_configuration(Some(settings));
        let fsharp = &config["FSharp"];
        assert_eq!(
            fsharp["Fsac"],
            json!({ "CachedTypeCheckCount": 42, "ParallelReferenceResolution": false })
        );
        assert_eq!(
            fsharp["InlayHints"],
            json!({
                "typeAnnotations": false,
                "parameterNames": true,
                "disableLongTooltip": true
            })
        );
        assert_eq!(
            fsharp["CodeLenses"],
            json!({
                "Signature": { "Enabled": false },
                "References": { "Enabled": true }
            })
        );
    }

    // (f) unknown future field passes through
    #[test]
    fn f_unknown_future_field_passes_through() {
        let settings = json!({
            "FSharp": { "SomeFutureFsacOption": { "Nested": [1, 2, 3] } }
        });
        let config = build_workspace_configuration(Some(settings));
        assert_eq!(
            config["FSharp"]["SomeFutureFsacOption"],
            json!({ "Nested": [1, 2, 3] })
        );
    }

    // (g) init output stays flat and unchanged in shape
    #[test]
    fn g_init_output_stays_flat_and_unchanged() {
        // No user options: exactly the baseline 10-field flat object.
        let init = build_initialization_options(None);
        assert_eq!(init, expected_defaults());
        assert!(init.get("FSharp").is_none(), "init must not be wrapped");

        // User options merge per key, keys verbatim, still flat.
        let init = build_initialization_options(Some(json!({
            "Linter": true,
            "AutomaticWorkspaceInit": false,
            "InlayHints": { "typeAnnotations": false }
        })));
        assert!(init.get("FSharp").is_none());
        assert_eq!(init["Linter"], json!(true));
        assert_eq!(init["AutomaticWorkspaceInit"], json!(false));
        assert_eq!(init["InlayHints"], json!({ "typeAnnotations": false }));
        // Untouched defaults remain.
        assert_eq!(init["RecordStubGeneration"], json!(true));
    }
}
