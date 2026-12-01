//! How each harness's own window opens on a conversation ConsensFlow starts or
//! resumes: the command, its arguments, Devin's first message, which it reads
//! from a file, and the keys it must not inherit. Every adapter builds its pane
//! from here. No first message is an argument: every process on the machine reads
//! a command line (`FirstMessage`), so the other harnesses' windows are given
//! theirs once they are up.
//!
//! Every window, fresh or resumed, for every role, opens in full-permission
//! ("yolo") mode (the owner's decision, 2026-09-19). Each flag is the
//! harness's own documented one; Claude's settings file adds the mode's
//! companions. A resumed window opens on the agent's model and effort with
//! the flags a start uses: one without them ran on the harness's default.

use cf_proto::agents::{DevinModel, Harness};

use crate::contract::Agent;

/// A harness's own window, as the pane opens it: its program and
/// arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Invocation {
    pub(crate) command: &'static str,
    pub(crate) args: Vec<String>,
    /// Devin's first message, which it reads from a file its command line names.
    pub(crate) prompt: Option<String>,
    /// The keys whose presence would silently switch the window's billing.
    pub(crate) drop_env: &'static [&'static str],
}

// What the goldens and the live tools (`tooling`) read; the product reads none of it.
#[cfg(any(test, feature = "test-support"))]
impl Invocation {
    /// The window as Node's window code wrote it, which the goldens hold it to
    /// and the live tools read: its `env` always empty, `prompt` only where
    /// given.
    pub(crate) fn written(&self) -> serde_json::Value {
        use serde_json::{json, Map, Value};

        let mut fields = Map::new();
        fields.insert("command".to_owned(), json!(self.command));
        fields.insert("args".to_owned(), json!(self.args));
        if let Some(prompt) = &self.prompt {
            fields.insert("prompt".to_owned(), json!(prompt));
        }
        fields.insert("env".to_owned(), json!({}));
        fields.insert("dropEnv".to_owned(), json!(self.drop_env));
        Value::Object(fields)
    }
}

/// The window on a conversation that does not exist yet, `seed` its first
/// message where the harness reads it as it opens (Devin's): none where the
/// harness needs an id and has none (Claude and Pi take theirs from ConsensFlow).
pub(crate) fn start(
    harness: Harness,
    agent: Agent,
    session: Option<&str>,
    seed: Option<&str>,
) -> Option<Invocation> {
    window(harness, agent, given(session), given(seed), false)
}

/// The window on a conversation the harness already keeps, by the id it
/// recorded: none without one.
pub(crate) fn resume(
    harness: Harness,
    agent: Agent,
    session: Option<&str>,
    seed: Option<&str>,
) -> Option<Invocation> {
    let session = given(session)?;
    window(harness, agent, Some(session), given(seed), true)
}

/// A text JavaScript's `if (text)` takes: none for none and for empty.
fn given(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

fn window(
    harness: Harness,
    agent: Agent,
    session: Option<&str>,
    seed: Option<&str>,
    resumed: bool,
) -> Option<Invocation> {
    let words = |words: &[&str]| {
        words
            .iter()
            .map(|&word| word.to_owned())
            .collect::<Vec<_>>()
    };
    Some(match harness {
        Harness::Claude => {
            let session = session?;
            let mut args = words(&[if resumed { "--resume" } else { "--session-id" }, session]);
            args.extend(model_and_effort(harness, agent));
            args.extend(words(&["--permission-mode", "bypassPermissions"]));
            Invocation {
                command: "claude",
                args,
                prompt: None,
                // Taken off whatever else of the human's shell the window keeps: a
                // leftover export would move the window off the human's subscription
                // login onto per-token API billing, with no word on the board.
                drop_env: &["ANTHROPIC_API_KEY"],
            }
        }
        // `muse` opens the TUI at rest and `muse resume <id>` on the conversation; the
        // first message is pasted once the window is up, as Claude's is. `--yolo` is
        // the full-permission mode: no approval, no sandbox, the workspace trusted for
        // the run (not saved). Contributor mode, in which Meta trains on what the
        // window sees, is off for the run unless the agent's model is a contributor
        // model, which only the human picks.
        Harness::Muse => {
            let mut args = match (resumed, session) {
                (true, Some(session)) => words(&["resume", session]),
                _ => Vec::new(),
            };
            args.extend(model_and_effort(harness, agent));
            args.push("--yolo".to_owned());
            if !given(agent.model).is_some_and(|model| model.ends_with(CONTRIBUTOR)) {
                args.extend(words(&["--contributor-mode", "off"]));
            }
            Invocation {
                command: "muse",
                args,
                prompt: None,
                // As Claude's key: Muse uses a `META_API_KEY` in its environment before
                // the human's login (Muse's docs), which would move the window onto that
                // key's billing.
                drop_env: &["META_API_KEY"],
            }
        }
        // `--session-id` creates the session the first time and resumes it after.
        Harness::Pi => {
            let session = session?;
            let mut args = words(&["--session-id", session]);
            args.extend(model_and_effort(harness, agent));
            args.push("--approve".to_owned());
            Invocation {
                command: "pi",
                args,
                prompt: None,
                // A person's Pi keeps its provider's variables: the cliproxyapi
                // package reads `CLIPROXYAPI_*` before its own files, as the same
                // Pi in their shell does. The live kit's windows run without them,
                // as without every variable of the owner's its rig does not name.
                drop_env: &[],
            }
        }
        // Codex announces no id: the broker names the thread once Codex starts it.
        Harness::Codex => {
            let mut args = match (resumed, session) {
                (true, Some(session)) => words(&["resume", session]),
                _ => Vec::new(),
            };
            args.extend(model_and_effort(harness, agent));
            args.push("--dangerously-bypass-approvals-and-sandbox".to_owned());
            Invocation {
                command: "codex",
                args,
                prompt: None,
                // As Claude's key: a leftover export would move the window off the
                // human's ChatGPT login onto per-token API billing.
                drop_env: &["OPENAI_API_KEY"],
            }
        }
        // `--conversation <id>` resumes; a fresh agy names its conversation itself (its
        // SessionStart hook says which). `--dangerously-skip-permissions` is the full-permission
        // mode. The role text and hooks come from a folder the adapter adds (`--add-dir`).
        Harness::Agy => {
            let mut args = match (resumed, session) {
                (true, Some(session)) => words(&["--conversation", session]),
                _ => Vec::new(),
            };
            args.extend(model_and_effort(harness, agent));
            args.push("--dangerously-skip-permissions".to_owned());
            // agy makes a conversation at its first message and names it to no one before, and
            // ignores a resume id it does not know (it opens another conversation): its window
            // is opened, fresh or resumed, on a constant first prompt of its own (`-i`), which
            // is all a command line holds of it, so that its SessionStart hook names the
            // conversation it shows before the engine pastes any board message (T-1861, seen
            // live: the window held for ever on "agy never said which conversation it opened";
            // T-1885, 8: a resumed window was pasted into before its hook had spoken).
            args.extend(words(&["-i", AGY_OPENING]));
            Invocation {
                command: "agy",
                args,
                prompt: None,
                // agy reads `GEMINI_API_KEY` only with `modelProvider` set (its docs), a choice
                // of the login a test home is given: no variable is dropped.
                drop_env: &[],
            }
        }
        Harness::Devin => {
            let mut args = match (resumed, session) {
                (true, Some(session)) => words(&["--resume", session]),
                _ => Vec::new(),
            };
            args.extend(model_and_effort(harness, agent));
            args.extend(words(&[
                "--permission-mode",
                "dangerous",
                "--respect-workspace-trust",
                "false",
            ]));
            Invocation {
                command: "devin",
                args,
                prompt: seed.map(str::to_owned),
                drop_env: &[],
            }
        }
    })
}

/// What a fresh agy window is first told on its command line, so that agy opens its conversation:
/// no message of anyone's, and nothing secret.
pub(crate) const AGY_OPENING: &str =
    "This window was opened by ConsensFlow. Reply with exactly the word: ready";

/// How Muse names a model in its contributor mode, where Meta trains on what the
/// model sees: `muse-spark-1.3-contributor`.
const CONTRIBUTOR: &str = "-contributor";

/// The id Devin names `model` by at `effort`: the family, then the level, then the
/// variant's words, as every id Devin lists is written (`claude-opus-5-5-fast` at
/// `medium` is `claude-opus-5-5-medium-fast`, where joining the two made an id Devin
/// has not: T-609). A level the model already names gives way to the effort, which is
/// said once, as the agent's; a model with no effort is run as it is named (the roster
/// gives none to a model the catalog runs bare and never at the agent's level).
fn devin_model(model: &str, effort: Option<&str>) -> String {
    let Some(effort) = effort else {
        return model.to_owned();
    };
    let parts = DevinModel::of(model);
    [parts.family, effort, parts.variant]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

/// The flags that put a window on its agent's model and effort.
fn model_and_effort(harness: Harness, agent: Agent) -> Vec<String> {
    let model = given(agent.model);
    let effort = given(agent.effort);
    let mut flags = Vec::new();
    let mut flag = |name: &str, value: String| {
        flags.push(name.to_owned());
        flags.push(value);
    };
    match harness {
        Harness::Claude => {
            if let Some(model) = model {
                flag("--model", model.to_owned());
            }
            if let Some(effort) = effort {
                flag("--effort", effort.to_owned());
            }
        }
        Harness::Codex => {
            if let Some(model) = model {
                flag("--model", model.to_owned());
            }
            if let Some(effort) = effort {
                flag("-c", format!("model_reasoning_effort=\"{effort}\""));
            }
        }
        Harness::Pi => {
            if let Some(model) = model {
                flag("--model", model.to_owned());
            }
            if let Some(thinking) = given(agent.thinking) {
                flag("--thinking", thinking.to_owned());
            }
        }
        // Devin writes the level into the id (claude-opus-5-5-max): an agent
        // names the family and its effort, put together here. No model is
        // Devin's own setting.
        Harness::Devin => {
            if let Some(model) = model {
                flag("--model", devin_model(model, effort));
            }
        }
        Harness::Muse => {
            if let Some(model) = model {
                flag("--model", model.to_owned());
            }
            if let Some(effort) = effort {
                flag("--reasoning-effort", effort.to_owned());
            }
        }
        Harness::Agy => {
            if let Some(model) = model {
                flag("--model", model.to_owned());
            }
            if let Some(effort) = effort {
                flag("--effort", effort.to_owned());
            }
        }
    }
    flags
}

#[cfg(test)]
mod tests;
