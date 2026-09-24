use std::ops::Range;
use std::path::PathBuf;
use zed::lsp::{Completion, CompletionKind, Symbol, SymbolKind};
use zed::{CodeLabel, CodeLabelSpan};
use zed_extension_api::settings::LspSettings;
use zed_extension_api::{self as zed, serde_json, Result};

const OPERATOR_CHAR: [char; 17] = [
    '~', '!', '?', '%', '<', ':', '.', '$', '&', '*', '+', '-', '/', '=', '>', '@', '^',
];

struct OcamlExtension;

#[derive(Clone, Copy)]
enum Launcher {
    Auto,
    Direct,
    Dune,
    Opam,
}

impl Launcher {
    fn from_settings(settings: Option<&serde_json::Value>) -> Result<Self> {
        let Some(launcher) = settings
            .and_then(|settings| settings.get("launcher"))
            .and_then(serde_json::Value::as_str)
        else {
            return Ok(Self::Auto);
        };

        match launcher {
            "direct" => Ok(Self::Direct),
            "dune" => Ok(Self::Dune),
            "opam" => Ok(Self::Opam),
            launcher => Err(format!(
                "Invalid ocamllsp launcher `{launcher}`. Expected `direct`, `dune`, or `opam`."
            )),
        }
    }
}

fn direct_command(worktree: &zed::Worktree, user_args: Vec<String>) -> Result<zed::Command> {
    let ocamllsp_path = worktree.which("ocamllsp").ok_or_else(|| {
        "`launcher` is set to `direct`, but `ocamllsp` was not found in PATH.".to_string()
    })?;

    Ok(zed::Command {
        command: ocamllsp_path,
        args: user_args,
        env: worktree.shell_env(),
    })
}

fn dune_package_management_enabled(dune_path: &str, worktree: &zed::Worktree) -> bool {
    zed::process::Command::new(dune_path)
        .args(["pkg", "enabled", "--root", &worktree.root_path()])
        .envs(worktree.shell_env())
        .output()
        .is_ok_and(|output| output.status == Some(0))
}

fn dune_command(
    worktree: &zed::Worktree,
    user_args: Vec<String>,
    require_package_management: bool,
) -> Result<zed::Command> {
    let dune_path = worktree.which("dune").ok_or_else(|| {
        "`launcher` is set to `dune`, but `dune` was not found in PATH.".to_string()
    })?;

    if require_package_management && !dune_package_management_enabled(&dune_path, worktree) {
        return Err(
            "`launcher` is set to `dune`, but `dune pkg enabled` did not succeed for this project."
                .to_string(),
        );
    }

    let mut args = vec![
        "tools".to_string(),
        "exec".to_string(),
        "ocamllsp".to_string(),
    ];
    args.extend(user_args);

    Ok(zed::Command {
        command: dune_path,
        args,
        env: worktree.shell_env(),
    })
}

fn opam_command(worktree: &zed::Worktree, user_args: Vec<String>) -> Result<zed::Command> {
    let opam_path = worktree.which("opam").ok_or_else(|| {
        "`launcher` is set to `opam`, but `opam` was not found in PATH.".to_string()
    })?;

    let mut args = vec!["exec".to_string()];
    let opam_switch_path = PathBuf::from(worktree.root_path()).join("_opam");

    if opam_switch_path.is_dir() {
        args.push("--switch".to_string());
        args.push(opam_switch_path.display().to_string());
    }

    args.push("--".to_string());
    args.push("ocamllsp".to_string());
    args.extend(user_args);

    Ok(zed::Command {
        command: opam_path,
        args,
        env: worktree.shell_env(),
    })
}

impl zed::Extension for OcamlExtension {
    fn new() -> Self {
        Self
    }

    fn language_server_command(
        &mut self,
        language_server_id: &zed::LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<zed::Command> {
        let lsp_settings = LspSettings::for_worktree(language_server_id.as_ref(), worktree)?;
        let launcher = Launcher::from_settings(lsp_settings.settings.as_ref())?;
        let binary = lsp_settings.binary;
        let user_args = binary
            .as_ref()
            .and_then(|binary| binary.arguments.clone())
            .unwrap_or_default();

        // An explicitly configured binary always wins and is executed directly.
        if let Some(path) = binary.and_then(|binary| binary.path) {
            return Ok(zed::Command {
                command: path,
                args: user_args,
                env: worktree.shell_env(),
            });
        }

        match launcher {
            Launcher::Direct => direct_command(worktree, user_args),
            Launcher::Dune => dune_command(worktree, user_args, true),
            Launcher::Opam => opam_command(worktree, user_args),
            Launcher::Auto => {
                if let Some(dune_path) = worktree.which("dune") {
                    if dune_package_management_enabled(&dune_path, worktree) {
                        return dune_command(worktree, user_args, false);
                    }
                }

                if worktree.which("opam").is_some() {
                    return opam_command(worktree, user_args);
                }

                direct_command(worktree, user_args).map_err(|_| {
                    "Neither dune package management, opam, nor ocamllsp is available. \
                     Please install one of these or configure `lsp.ocamllsp.binary.path`."
                        .to_string()
                })
            }
        }
    }

    fn language_server_initialization_options(
        &mut self,
        language_server_id: &zed::LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<Option<serde_json::Value>> {
        LspSettings::for_worktree(language_server_id.as_ref(), worktree)
            .map(|lsp_settings| lsp_settings.initialization_options)
    }

    fn language_server_workspace_configuration(
        &mut self,
        language_server_id: &zed::LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<Option<serde_json::Value>> {
        LspSettings::for_worktree(language_server_id.as_ref(), worktree).map(|lsp_settings| {
            lsp_settings.settings.map(|mut settings| {
                // `launcher` configures this extension and should not be sent to ocamllsp.
                if let Some(settings) = settings.as_object_mut() {
                    settings.remove("launcher");
                }
                settings
            })
        })
    }

    fn label_for_completion(
        &self,
        _language_server_id: &zed::LanguageServerId,
        completion: Completion,
    ) -> Option<CodeLabel> {
        let name = &completion.label;
        let detail = completion.detail.as_ref().map(|s| s.replace('\n', " "));

        match completion.kind.zip(detail) {
            Some((CompletionKind::Constructor | CompletionKind::EnumMember, detail)) => {
                let (argument, return_t) = detail
                    .split_once("->")
                    .map_or((None, detail.as_str()), |(arg, typ)| {
                        (Some(arg.trim()), typ.trim())
                    });

                let type_decl = "type t = ";
                let type_of = argument.map(|_| " of ").unwrap_or_default();
                let argument = argument.unwrap_or_default();
                let terminator = "\n";
                let let_decl = "let _ ";
                let let_colon = ": ";
                let let_suffix = " = ()";
                let code = format!(
                    "{type_decl}{name}{type_of}{argument}{terminator}{let_decl}{let_colon}{return_t}{let_suffix}"
                );

                let name_start = type_decl.len();
                let argument_end = name_start + name.len() + type_of.len() + argument.len();
                let colon_start = argument_end + terminator.len() + let_decl.len();
                let return_type_end = code.len() - let_suffix.len();
                Some(CodeLabel {
                    code,
                    spans: vec![
                        CodeLabelSpan::code_range(name_start..argument_end),
                        CodeLabelSpan::code_range(colon_start..return_type_end),
                    ],
                    filter_range: (0..name.len()).into(),
                })
            }

            Some((CompletionKind::Field, detail)) => {
                let filter_range_start = if name.starts_with(['~', '?']) { 1 } else { 0 };

                let record_prefix = "type t = { ";
                let record_suffix = "; }";
                let code = format!("{record_prefix}{name} : {detail}{record_suffix}");

                Some(CodeLabel {
                    spans: vec![CodeLabelSpan::code_range(
                        record_prefix.len()..code.len() - record_suffix.len(),
                    )],
                    code,
                    filter_range: (filter_range_start..name.len()).into(),
                })
            }

            Some((CompletionKind::Value, detail)) => {
                let let_prefix = "let ";
                let suffix = " = ()";
                let (l_paren, r_paren) = if name.contains(OPERATOR_CHAR) {
                    ("( ", " )")
                } else {
                    ("", "")
                };
                let code = format!("{let_prefix}{l_paren}{name}{r_paren} : {detail}{suffix}");

                let name_start = let_prefix.len() + l_paren.len();
                let name_end = name_start + name.len();
                let type_annotation_start = name_end + r_paren.len();
                let type_annotation_end = code.len() - suffix.len();

                Some(CodeLabel {
                    spans: vec![
                        CodeLabelSpan::code_range(name_start..name_end),
                        CodeLabelSpan::code_range(type_annotation_start..type_annotation_end),
                    ],
                    filter_range: (0..name.len()).into(),
                    code,
                })
            }

            Some((CompletionKind::Method, detail)) => {
                let method_decl = "class c : object method ";
                let end = " end";
                let code = format!("{method_decl}{name} : {detail}{end}");

                Some(CodeLabel {
                    spans: vec![CodeLabelSpan::code_range(
                        method_decl.len()..code.len() - end.len(),
                    )],
                    code,
                    filter_range: (0..name.len()).into(),
                })
            }

            Some((kind, _)) => {
                let highlight_name = match kind {
                    CompletionKind::Module | CompletionKind::Interface => "title",
                    CompletionKind::Keyword => "keyword",
                    CompletionKind::TypeParameter => "type",
                    _ => return None,
                };

                Some(CodeLabel {
                    spans: vec![(CodeLabelSpan::literal(name, Some(highlight_name.to_string())))],
                    filter_range: (0..name.len()).into(),
                    code: String::new(),
                })
            }
            _ => None,
        }
    }

    fn label_for_symbol(
        &self,
        _language_server_id: &zed::LanguageServerId,
        symbol: Symbol,
    ) -> Option<CodeLabel> {
        let name = &symbol.name;

        let (code, filter_range, display_range) = match symbol.kind {
            SymbolKind::Property => {
                let code = format!("type t = {{ {}: (); }}", name);
                let filter_range: Range<usize> = 0..name.len();
                let display_range = 11..11 + name.len();
                (code, filter_range, display_range)
            }
            SymbolKind::Function
                if name.contains(OPERATOR_CHAR)
                    || (name.starts_with("let") && name.contains(OPERATOR_CHAR)) =>
            {
                let code = format!("let ( {name} ) () = ()");

                let filter_range = 6..6 + name.len();
                let display_range = 0..filter_range.end + 1;
                (code, filter_range, display_range)
            }
            SymbolKind::Function => {
                let code = format!("let {name} () = ()");

                let filter_range = 4..4 + name.len();
                let display_range = 0..filter_range.end;
                (code, filter_range, display_range)
            }
            SymbolKind::Constructor => {
                let code = format!("type t = {name}");
                let filter_range = 0..name.len();
                let display_range = 9..9 + name.len();
                (code, filter_range, display_range)
            }
            SymbolKind::Module => {
                let code = format!("module {name} = struct end");
                let filter_range = 7..7 + name.len();
                let display_range = 0..filter_range.end;
                (code, filter_range, display_range)
            }
            SymbolKind::Class => {
                let code = format!("class {name} = object end");
                let filter_range = 6..6 + name.len();
                let display_range = 0..filter_range.end;
                (code, filter_range, display_range)
            }
            SymbolKind::Method => {
                let code = format!("class c = object method {name} = () end");
                let filter_range = 0..name.len();
                let display_range = 17..24 + name.len();
                (code, filter_range, display_range)
            }
            SymbolKind::String => {
                let code = format!("type {name} = T");
                let filter_range = 5..5 + name.len();
                let display_range = 0..filter_range.end;
                (code, filter_range, display_range)
            }
            _ => return None,
        };

        Some(CodeLabel {
            code,
            spans: vec![CodeLabelSpan::code_range(display_range)],
            filter_range: filter_range.into(),
        })
    }
}

zed::register_extension!(OcamlExtension);
