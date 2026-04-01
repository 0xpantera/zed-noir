use zed::{
    lsp::{Completion, CompletionKind, Symbol, SymbolKind},
    serde_json,
};
use zed_extension_api::{self as zed, Result};

const NOIR_DEBUG_ADAPTER_NAME: &str = "noir";

fn merge_json(
    base: serde_json::Value,
    override_value: Option<serde_json::Value>,
) -> serde_json::Value {
    match (base, override_value) {
        (serde_json::Value::Object(mut base), Some(serde_json::Value::Object(override_object))) => {
            for (key, value) in override_object {
                base.insert(key, value);
            }
            serde_json::Value::Object(base)
        }
        (_, Some(override_value)) => override_value,
        (base, None) => base,
    }
}

fn trim_completion_name(label: &str) -> &str {
    label
        .find(['(', '!'])
        .map_or(label, |index| &label[..index])
}

fn completion_display_parts(completion: &Completion) -> (String, Option<String>) {
    let primary = completion
        .label_details
        .as_ref()
        .and_then(|details| details.description.clone())
        .or_else(|| completion.detail.clone());
    let secondary = completion
        .label_details
        .as_ref()
        .and_then(|details| details.detail.clone());

    let display = match completion.kind {
        Some(CompletionKind::Method)
        | Some(CompletionKind::Function)
        | Some(CompletionKind::Constructor) => {
            let name = trim_completion_name(&completion.label);
            match primary {
                Some(signature) if signature.starts_with("unconstrained fn(") => {
                    format!(
                        "unconstrained fn {name}{}",
                        &signature["unconstrained fn".len()..]
                    )
                }
                Some(signature) if signature.starts_with("fn(") => {
                    format!("fn {name}{}", &signature["fn".len()..])
                }
                Some(signature) => format!("{name} {signature}"),
                None => completion.label.clone(),
            }
        }
        Some(CompletionKind::Struct) => format!("struct {}", completion.label),
        Some(CompletionKind::Interface) => format!("trait {}", completion.label),
        Some(CompletionKind::Enum) => format!("enum {}", completion.label),
        Some(CompletionKind::Module) => format!("mod {}", completion.label),
        Some(CompletionKind::Constant) => match primary {
            Some(typ) => format!("let {}: {typ}", completion.label),
            None => completion.label.clone(),
        },
        Some(CompletionKind::Field)
        | Some(CompletionKind::Variable)
        | Some(CompletionKind::Value)
        | Some(CompletionKind::Property) => match primary {
            Some(typ) => format!("{}: {typ}", completion.label),
            None => completion.label.clone(),
        },
        _ => match primary {
            Some(detail) => format!("{} {detail}", completion.label),
            None => completion.label.clone(),
        },
    };

    (display, secondary)
}

fn symbol_display(symbol: &Symbol) -> (String, std::ops::Range<usize>) {
    let prefix = match symbol.kind {
        SymbolKind::Module | SymbolKind::Namespace | SymbolKind::Package => "mod ",
        SymbolKind::Struct => "struct ",
        SymbolKind::Enum => "enum ",
        SymbolKind::Interface => "trait ",
        SymbolKind::Function | SymbolKind::Method => "fn ",
        SymbolKind::Constant => "const ",
        SymbolKind::Field => "field ",
        SymbolKind::Variable => "let ",
        SymbolKind::EnumMember => "variant ",
        SymbolKind::TypeParameter => "type ",
        _ => "",
    };

    let display = format!("{prefix}{}", symbol.name);
    (display, prefix.len()..prefix.len() + symbol.name.len())
}

fn literal_label(
    display: String,
    filter_range: std::ops::Range<usize>,
    trailing_detail: Option<String>,
) -> zed::CodeLabel {
    let mut spans = vec![zed::CodeLabelSpan::literal(display.clone(), None)];

    if let Some(detail) = trailing_detail {
        spans.push(zed::CodeLabelSpan::literal(
            format!(" {detail}"),
            Some("comment".to_string()),
        ));
    }

    zed::CodeLabel {
        code: display,
        spans,
        filter_range: filter_range.into(),
    }
}

fn is_noir_adapter(adapter_name: &str) -> bool {
    matches!(adapter_name, NOIR_DEBUG_ADAPTER_NAME | "nargo")
}

fn ensure_noir_adapter(adapter_name: &str) -> Result<()> {
    if is_noir_adapter(adapter_name) {
        Ok(())
    } else {
        Err(format!("unsupported debug adapter `{adapter_name}`"))
    }
}

fn noir_launch_config(
    project_folder: String,
    package: Option<String>,
    prover_name: Option<String>,
    generate_acir: Option<bool>,
    skip_instrumentation: Option<bool>,
    test_name: Option<String>,
    oracle_resolver: Option<String>,
) -> serde_json::Value {
    let mut config = serde_json::Map::new();
    config.insert(
        "projectFolder".to_string(),
        serde_json::Value::String(project_folder),
    );

    if let Some(package) = package {
        config.insert("package".to_string(), serde_json::Value::String(package));
    }

    if let Some(prover_name) = prover_name {
        config.insert(
            "proverName".to_string(),
            serde_json::Value::String(prover_name),
        );
    }

    if let Some(generate_acir) = generate_acir {
        config.insert(
            "generateAcir".to_string(),
            serde_json::Value::Bool(generate_acir),
        );
    }

    if let Some(skip_instrumentation) = skip_instrumentation {
        config.insert(
            "skipInstrumentation".to_string(),
            serde_json::Value::Bool(skip_instrumentation),
        );
    }

    if let Some(test_name) = test_name {
        config.insert("testName".to_string(), serde_json::Value::String(test_name));
    }

    if let Some(oracle_resolver) = oracle_resolver {
        config.insert(
            "oracleResolver".to_string(),
            serde_json::Value::String(oracle_resolver),
        );
    }

    serde_json::Value::Object(config)
}

fn parse_debug_task_config(config: &str) -> Result<serde_json::Value> {
    serde_json::from_str(config)
        .map_err(|err| format!("invalid debugger configuration JSON: {err}"))
}

fn launch_config_value<'a>(
    config: &'a serde_json::Value,
    key: &str,
) -> Result<Option<&'a serde_json::Value>> {
    let object = config
        .as_object()
        .ok_or_else(|| "debugger configuration must be a JSON object".to_string())?;
    Ok(object.get(key))
}

fn parse_request_kind(
    config: &serde_json::Value,
) -> Result<zed::StartDebuggingRequestArgumentsRequest> {
    match launch_config_value(config, "request")? {
        Some(serde_json::Value::String(request)) if request == "launch" => {
            Ok(zed::StartDebuggingRequestArgumentsRequest::Launch)
        }
        Some(serde_json::Value::String(request)) if request == "attach" => {
            Ok(zed::StartDebuggingRequestArgumentsRequest::Attach)
        }
        Some(serde_json::Value::String(request)) => {
            Err(format!("unsupported request kind `{request}`"))
        }
        Some(_) => Err("debugger `request` must be a string".to_string()),
        None => Ok(zed::StartDebuggingRequestArgumentsRequest::Launch),
    }
}

fn validate_launch_config(config: &serde_json::Value) -> Result<()> {
    match launch_config_value(config, "projectFolder")? {
        Some(serde_json::Value::String(_)) => Ok(()),
        Some(_) => Err("debugger `projectFolder` must be a string".to_string()),
        None => Err("debugger config must include `projectFolder`".to_string()),
    }
}

struct NoirExtension;

impl zed::Extension for NoirExtension {
    fn new() -> Self {
        Self
    }

    fn language_server_command(
        &mut self,
        _language_server_id: &zed::LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<zed::Command> {
        let nargo_binary = worktree
            .which("nargo")
            .ok_or_else(|| "nargo must be installed and available on PATH".to_string())?;

        Ok(zed::Command {
            command: nargo_binary,
            args: vec!["lsp".to_string()],
            env: worktree.shell_env(),
        })
    }

    fn language_server_initialization_options(
        &mut self,
        language_server_id: &zed::LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<Option<serde_json::Value>> {
        let lsp_settings =
            zed::settings::LspSettings::for_worktree(language_server_id.as_ref(), worktree)?;

        let defaults = serde_json::json!({
            "enableCodeActions": true,
            "enableCompletions": true,
            "enableLightweightMode": false,
            "enableSemanticTokens": true,
            "enableSignatureHelp": true
        });

        Ok(Some(merge_json(
            defaults,
            lsp_settings.initialization_options,
        )))
    }

    fn language_server_workspace_configuration(
        &mut self,
        language_server_id: &zed::LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<Option<serde_json::Value>> {
        let lsp_settings =
            zed::settings::LspSettings::for_worktree(language_server_id.as_ref(), worktree)?;

        Ok(lsp_settings.settings)
    }

    fn label_for_completion(
        &self,
        _language_server_id: &zed::LanguageServerId,
        completion: Completion,
    ) -> Option<zed::CodeLabel> {
        let filter_end = trim_completion_name(&completion.label).len();
        let (display, trailing_detail) = completion_display_parts(&completion);
        Some(literal_label(display, 0..filter_end, trailing_detail))
    }

    fn label_for_symbol(
        &self,
        _language_server_id: &zed::LanguageServerId,
        symbol: Symbol,
    ) -> Option<zed::CodeLabel> {
        let (display, filter_range) = symbol_display(&symbol);
        Some(literal_label(display, filter_range, None))
    }

    fn get_dap_binary(
        &mut self,
        adapter_name: String,
        config: zed::DebugTaskDefinition,
        user_provided_debug_adapter_path: Option<String>,
        worktree: &zed::Worktree,
    ) -> Result<zed::DebugAdapterBinary> {
        ensure_noir_adapter(&adapter_name)?;

        let request_kind = self.dap_request_kind(
            adapter_name.clone(),
            parse_debug_task_config(&config.config)?,
        )?;
        let parsed_config = parse_debug_task_config(&config.config)?;

        if matches!(
            request_kind,
            zed::StartDebuggingRequestArgumentsRequest::Launch
        ) {
            validate_launch_config(&parsed_config)?;
        }

        let nargo_binary = user_provided_debug_adapter_path
            .or_else(|| worktree.which("nargo"))
            .ok_or_else(|| "nargo must be installed and available on PATH".to_string())?;

        Ok(zed::DebugAdapterBinary {
            command: Some(nargo_binary),
            arguments: vec!["dap".to_string()],
            envs: worktree.shell_env(),
            cwd: None,
            connection: None,
            request_args: zed::StartDebuggingRequestArguments {
                configuration: serde_json::to_string(&parsed_config)
                    .map_err(|err| format!("failed to encode debugger configuration: {err}"))?,
                request: request_kind,
            },
        })
    }

    fn dap_request_kind(
        &mut self,
        adapter_name: String,
        config: serde_json::Value,
    ) -> Result<zed::StartDebuggingRequestArgumentsRequest> {
        ensure_noir_adapter(&adapter_name)?;
        parse_request_kind(&config)
    }

    fn dap_config_to_scenario(&mut self, config: zed::DebugConfig) -> Result<zed::DebugScenario> {
        ensure_noir_adapter(&config.adapter)?;

        let configuration = match config.request {
            zed::DebugRequest::Launch(zed::LaunchRequest { cwd, .. }) => {
                let project_folder = cwd.ok_or_else(|| {
                    "Noir launch scenarios require a working directory that contains `Nargo.toml`"
                        .to_string()
                })?;
                noir_launch_config(project_folder, None, None, None, None, None, None)
            }
            zed::DebugRequest::Attach(_) => {
                return Err("Noir debugger MVP does not support attach scenarios".to_string());
            }
        };

        Ok(zed::DebugScenario {
            label: config.label,
            adapter: NOIR_DEBUG_ADAPTER_NAME.to_string(),
            build: None,
            config: serde_json::to_string(&configuration)
                .map_err(|err| format!("failed to encode debugger configuration: {err}"))?,
            tcp_connection: None,
        })
    }
}

zed::register_extension!(NoirExtension);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_launch_request_kind_by_default() {
        let config = serde_json::json!({
            "projectFolder": "/tmp/firma"
        });

        let kind = parse_request_kind(&config).unwrap();
        assert!(matches!(
            kind,
            zed::StartDebuggingRequestArgumentsRequest::Launch
        ));
    }

    #[test]
    fn parses_explicit_attach_request_kind() {
        let config = serde_json::json!({
            "request": "attach"
        });

        let kind = parse_request_kind(&config).unwrap();
        assert!(matches!(
            kind,
            zed::StartDebuggingRequestArgumentsRequest::Attach
        ));
    }

    #[test]
    fn validates_project_folder_for_launch_configs() {
        let config =
            noir_launch_config("/tmp/firma".to_string(), None, None, None, None, None, None);
        assert!(validate_launch_config(&config).is_ok());
    }
}
