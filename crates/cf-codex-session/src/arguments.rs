//! What Codex is started with: its arguments divided between the app-server
//! and the TUI, and ConsensFlow's own variables set in Codex's shell policy.

use std::ffi::OsString;
use std::path::Path;

use cf_base::env::{Env, GUARD_ROOT, PANE_OWNER, PATH_HELPER_ROOT};
use cf_proto::codex::agent_types::AgentType;

/// The flag that opens Codex in full-permission mode.
pub(crate) const BYPASS: &str = "--dangerously-bypass-approvals-and-sandbox";

/// Codex's arguments as the two programs it runs as are given them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Split {
    /// What the app-server is started with, before `app-server`.
    pub(crate) backend: Vec<OsString>,
    /// What the TUI is started with, after the `--remote` ones.
    pub(crate) tui: Vec<OsString>,
    /// The saved conversation the supervisor was launched to resume.
    pub(crate) resume: Option<String>,
}

/// A flag that wants a value and has none.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum MissingValue {
    #[error("Missing Codex {0} value")]
    Flag(String),
    #[error("Missing Codex model")]
    Model,
}

/// `args` divided between the app-server and the TUI. A remote TUI may not
/// override its permissions, so the native backend owns that configuration:
/// full-permission mode goes to the backend as configuration and not to the
/// TUI at all; configuration and features go to both; a model goes to the
/// TUI as the flag and to the backend as configuration; the rest is the TUI's.
pub(crate) fn split(args: &[OsString]) -> Result<Split, MissingValue> {
    let mut split = Split::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some(BYPASS) => split.backend.extend(
                [
                    "-c",
                    "approval_policy=\"never\"",
                    "-c",
                    "sandbox_mode=\"danger-full-access\"",
                ]
                .map(OsString::from),
            ),
            Some(flag @ ("-c" | "--config" | "--enable" | "--disable")) => {
                let value = args
                    .next()
                    .ok_or_else(|| MissingValue::Flag(flag.to_string()))?;
                split.backend.extend([arg.clone(), value.clone()]);
                split.tui.extend([arg.clone(), value.clone()]);
            }
            Some("--model" | "-m") => {
                let value = args.next().ok_or(MissingValue::Model)?;
                split
                    .backend
                    .extend(["-c".into(), model(&value.to_string_lossy()).into()]);
                split.tui.extend([arg.clone(), value.clone()]);
            }
            Some("resume") => {
                split.resume = args
                    .as_slice()
                    .first()
                    .and_then(|id| id.to_str())
                    .map(str::to_owned);
                split.tui.push(arg.clone());
            }
            _ => split.tui.push(arg.clone()),
        }
    }
    Ok(split)
}

/// `model="<name>"`, the name written as a JSON string, as Codex reads it.
fn model(name: &str) -> String {
    format!("model={}", json_string(name))
}

/// `text` as a JSON string, quotes included.
fn json_string(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

/// What the app-server is started with so that a sub-agent of each of `kinds`, Codex's
/// own agent types, starts from the configuration in `file` (`agents.<type>.config_file`),
/// which holds its developer instructions alone, in place of the thread that started it.
/// A type defined in the configuration is the configuration's whole, and one with no
/// words is dropped, so each is given Codex's own words for it, verbatim
/// (`agents.<type>.description`, [`AgentType::description`]): the spawn tool lists it as
/// Codex lists its own.
pub(crate) fn children(file: &Path, kinds: &[&AgentType]) -> Vec<OsString> {
    let file = json_string(&file.to_string_lossy());
    kinds
        .iter()
        .flat_map(|kind| {
            [
                "-c".to_owned(),
                format!("agents.{}.config_file={file}", kind.name),
                "-c".to_owned(),
                format!(
                    "agents.{}.description={}",
                    kind.name,
                    json_string(kind.description)
                ),
            ]
        })
        .map(OsString::from)
        .collect()
}

/// ConsensFlow's own variables, and the member guard's `PATH_HELPER_ROOT` where the window was
/// given the guard's (a root the person has of their own is left to their policy), to be set
/// explicitly in Codex's shell policy: a
/// user policy of `inherit = "core"` keeps only a handful of names, and a
/// window whose commands lose `CONSENSFLOW_URL`, `_TOKEN` and `_PARTICIPANT` has a
/// `cf` that reaches nothing, and one whose commands lose the window's mark
/// ([`PANE_OWNER`], macOS) starts programs a close and an installer cannot tell
/// for the window's. Everything else stays as the user's policy says. Each
/// `CONSENSFLOW_` variable and the mark that has a value, with it, in name order.
/// The broker gives them to each thread in its `config`, never a command line: the
/// token is a secret, and every user of the machine reads a command line.
pub(crate) fn consensflow_variables(env: &Env) -> Vec<(String, String)> {
    let mut named: Vec<(String, String)> = env
        .iter()
        .filter_map(|(name, value)| {
            Some((
                name.to_str()?.to_owned(),
                value.to_string_lossy().into_owned(),
            ))
        })
        .filter(|(name, _)| is_consensflow_variable(name) || name == PANE_OWNER)
        .collect();
    if let (Some(root), Some(ours)) = (env.os(PATH_HELPER_ROOT), env.os(GUARD_ROOT)) {
        if root == ours {
            named.push((
                PATH_HELPER_ROOT.to_owned(),
                root.to_string_lossy().into_owned(),
            ));
        }
    }
    named.sort_by(|(a, _), (b, _)| a.encode_utf16().cmp(b.encode_utf16()));
    named
}

/// `^CONSENSFLOW_[A-Z0-9_]+$`.
fn is_consensflow_variable(name: &str) -> bool {
    name.strip_prefix("CONSENSFLOW_").is_some_and(|rest| {
        !rest.is_empty()
            && rest
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
    })
}

#[cfg(test)]
mod tests {
    use cf_proto::codex::agent_types::AGENT_TYPES;

    use super::*;

    const THREAD: &str = "01a09094-938f-7fd1-a2d3-315cf92b4559";

    fn args(words: &[&str]) -> Vec<OsString> {
        words.iter().map(OsString::from).collect()
    }

    fn pairs(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn a_sub_agent_of_each_type_named_starts_from_the_file_named_with_codexs_own_words() {
        let kinds: Vec<&AgentType> = AGENT_TYPES.iter().collect();
        let given = children(
            Path::new("/home/me/.consensflow/integrations/codex/l-1/sub-agents.toml"),
            &kinds,
        );
        let file = "\"/home/me/.consensflow/integrations/codex/l-1/sub-agents.toml\"";
        let mut expected = Vec::new();
        for kind in AGENT_TYPES {
            expected.extend([
                "-c".to_owned(),
                format!("agents.{}.config_file={file}", kind.name),
                "-c".to_owned(),
                format!(
                    "agents.{}.description={}",
                    kind.name,
                    json_string(kind.description)
                ),
            ]);
        }
        assert_eq!(
            given,
            expected.iter().map(OsString::from).collect::<Vec<_>>()
        );
        assert_eq!(
            given[3],
            OsString::from("agents.default.description=\"Default agent.\""),
        );
        // Codex's words reach it whole: a description read back from its setting is Codex's.
        for (at, kind) in AGENT_TYPES.iter().enumerate() {
            let setting = given[at * 4 + 3].to_string_lossy().into_owned();
            let value = setting.split_once('=').unwrap().1;
            let read: String = serde_json::from_str(value).unwrap();
            assert_eq!(read, kind.description, "{}", kind.name);
        }
        // Only the types named: one the owner defines is theirs.
        let worker = children(Path::new("/f.toml"), &[&AGENT_TYPES[2]]);
        assert_eq!(worker.len(), 4);
        assert_eq!(
            worker[1],
            OsString::from("agents.worker.config_file=\"/f.toml\"")
        );
        assert!(children(Path::new("/f.toml"), &[]).is_empty());
        // A path Windows spells is one TOML string, its backslashes escaped.
        let windows = children(Path::new("C:\\Users\\me\\sub-agents.toml"), &kinds);
        assert_eq!(
            windows[1],
            OsString::from("agents.default.config_file=\"C:\\\\Users\\\\me\\\\sub-agents.toml\"")
        );
    }

    #[test]
    fn names_consensflows_own_variables_with_their_values_in_name_order_and_nothing_else() {
        let env = Env::from_vars([
            ("CONSENSFLOW_URL", "http://127.0.0.1:4100"),
            ("CONSENSFLOW_TOKEN", "tok\"en"),
            ("CF_CODEX_TUI_TOKEN", "internal"),
            ("HOME", "/home/user"),
        ]);
        assert_eq!(
            consensflow_variables(&env),
            pairs(&[
                ("CONSENSFLOW_TOKEN", "tok\"en"),
                ("CONSENSFLOW_URL", "http://127.0.0.1:4100"),
            ])
        );
        assert!(consensflow_variables(&Env::from_vars([("HOME", "/home/user")])).is_empty());
    }

    #[test]
    fn names_only_the_variables_that_are_consensflows_with_something_after_the_prefix() {
        let env = Env::from_vars([
            ("CONSENSFLOW_", "bare"),
            ("XCONSENSFLOW_A", "elsewhere"),
            ("CONSENSFLOW_A1_B", "kept"),
            ("CONSENSFLOW_EMPTY", ""),
        ]);
        assert_eq!(
            consensflow_variables(&env),
            pairs(&[("CONSENSFLOW_A1_B", "kept"), ("CONSENSFLOW_EMPTY", "")])
        );
    }

    /// Windows names variables in any case, so its environment holds them in upper case.
    #[test]
    fn a_name_with_lower_case_letters_is_none_of_consensflows_except_where_names_ignore_case() {
        let env = Env::from_vars([("CONSENSFLOW_lower", "mixed case")]);
        assert_eq!(
            consensflow_variables(&env).len(),
            usize::from(cfg!(windows))
        );
    }

    #[test]
    fn a_value_is_carried_as_it_is() {
        let value = "C:\\Users\\me\n\u{1}\u{e9}\u{1f600}\u{2028}";
        let env = Env::from_vars([("CONSENSFLOW_HOME", value)]);
        assert_eq!(
            consensflow_variables(&env),
            pairs(&[("CONSENSFLOW_HOME", value)])
        );
    }

    #[test]
    fn keeps_native_tui_arguments_while_explicitly_forwarding_backend_model_effort_and_configuration(
    ) {
        let setting = "check_for_update_on_startup=false";
        let given = args(&[
            "-c",
            setting,
            "--model",
            "native-model",
            "-c",
            "model_reasoning_effort=\"high\"",
            BYPASS,
            "real worker task",
        ]);
        let split = split(&given).unwrap();
        assert_eq!(
            split.backend,
            args(&[
                "-c",
                setting,
                "-c",
                "model=\"native-model\"",
                "-c",
                "model_reasoning_effort=\"high\"",
                "-c",
                "approval_policy=\"never\"",
                "-c",
                "sandbox_mode=\"danger-full-access\"",
            ])
        );
        assert_eq!(
            split.tui,
            given
                .iter()
                .filter(|arg| *arg != BYPASS)
                .cloned()
                .collect::<Vec<_>>()
        );
        assert_eq!(
            super::split(&args(&["-c", setting, "resume", THREAD])).unwrap(),
            Split {
                backend: args(&["-c", setting]),
                tui: args(&["-c", setting, "resume", THREAD]),
                resume: Some(THREAD.to_owned()),
            }
        );
    }

    #[test]
    fn final_308_only_the_resume_subcommand_names_a_saved_conversation() {
        let named = split(&args(&[
            "-m", "resume", "--enable", "resume", "-c", "resume",
        ]))
        .unwrap();
        assert_eq!(named.resume, None);
        let named = split(&args(&[
            "--enable", "feature", "resume", THREAD, "--model", "test",
        ]))
        .unwrap();
        assert_eq!(named.resume.as_deref(), Some(THREAD));
    }

    #[test]
    fn sends_features_to_both_and_the_short_model_flag_as_the_long_one_goes() {
        let split = split(&args(&[
            "--enable",
            "default_mode_request_user_input",
            "--disable",
            "x",
            "--config",
            "a=1",
            "-m",
            "gpt\"5",
            "--model=inline",
        ]))
        .unwrap();
        assert_eq!(
            split.backend,
            args(&[
                "--enable",
                "default_mode_request_user_input",
                "--disable",
                "x",
                "--config",
                "a=1",
                "-c",
                "model=\"gpt\\\"5\"",
            ])
        );
        assert_eq!(
            split.tui,
            args(&[
                "--enable",
                "default_mode_request_user_input",
                "--disable",
                "x",
                "--config",
                "a=1",
                "-m",
                "gpt\"5",
                "--model=inline",
            ])
        );
    }

    #[test]
    fn a_flag_that_wants_a_value_and_has_none_is_said() {
        for (given, said) in [
            ("-c", "Missing Codex -c value"),
            ("--config", "Missing Codex --config value"),
            ("--enable", "Missing Codex --enable value"),
            ("--disable", "Missing Codex --disable value"),
            ("--model", "Missing Codex model"),
            ("-m", "Missing Codex model"),
        ] {
            let said_by = split(&args(&["resume", given])).unwrap_err().to_string();
            assert_eq!(said_by, said, "{given}");
        }
    }

    /// A member's commands keep the guard in a Mac's login shells under a Codex policy that
    /// keeps only a handful of names (`inherit = "core"`): the root goes with ConsensFlow's own
    /// variables. A root of the person's own does not: their policy says what of theirs goes.
    #[test]
    fn the_guards_path_helper_root_goes_with_consensflows_variables_and_a_persons_own_does_not() {
        let ours = Env::from_vars([
            ("CONSENSFLOW_PATH_HELPER_ROOT", "/h/member-guard-root"),
            ("PATH_HELPER_ROOT", "/h/member-guard-root"),
            ("PATH", "/h/member-guard:/usr/bin"),
        ]);
        assert_eq!(
            consensflow_variables(&ours),
            pairs(&[
                ("CONSENSFLOW_PATH_HELPER_ROOT", "/h/member-guard-root"),
                ("PATH_HELPER_ROOT", "/h/member-guard-root"),
            ]),
            "and never the PATH: Codex adds folders of its own to it"
        );
        let theirs = Env::from_vars([("PATH_HELPER_ROOT", "/their/root")]);
        assert!(consensflow_variables(&theirs).is_empty());
        // A window given a root of the person's own beside a stale mark of ours.
        let stale = Env::from_vars([
            ("CONSENSFLOW_PATH_HELPER_ROOT", "/h/member-guard-root"),
            ("PATH_HELPER_ROOT", "/their/root"),
        ]);
        assert_eq!(consensflow_variables(&stale).len(), 1);
    }
}
