//! What a launch gives agy: a folder of ConsensFlow's own, `integrations/agy/<launch>/role`,
//! that agy is told to treat as one more workspace folder (`--add-dir`). agy discovers rules and
//! hooks in each workspace folder's `.agents/`, so the role text and the hooks reach this window
//! and no other, while the person's project (`<project>/.agents`) and agy's own global folder
//! (`~/.gemini`) are never written (the brain's decision of 2026-11-15, each harness keeps its
//! own skills; T-1861). Checked in a throwaway home: with that folder added, agy's log says
//! `loaded 1 named hooks from 1 hooks.json file(s)` before any login. That the rule is read
//! the same way is agy's documented behaviour (docs/rules, "Customization discovery"), not yet
//! seen on a signed-in run.

use std::path::{Path, PathBuf};

use cf_base::env::Env;
use cf_base::file::{make_folder, write_file, Mkdir};
use cf_base::path;
use serde_json::{json, Map, Value};

use crate::contract::LaunchId;
use crate::shared::launch_files::launch_folder;
use crate::shared::shell::{cf_hook, cf_hook_cmd};

/// The events whose payloads the capture hook writes down (agy's hook events, docs/hooks).
pub(crate) const EVENTS: [&str; 6] = [
    "SessionStart",
    "PreInvocation",
    "PostInvocation",
    "PreToolUse",
    "PostToolUse",
    "Stop",
];

/// The name of the hook group in `hooks.json`.
const GROUP: &str = "consensflow";

/// How long agy lets a hook run, in seconds.
const HOOK_SECONDS: u32 = 10;

/// What a launch's folder holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Installed {
    /// The folder `--add-dir` names.
    pub(crate) add_dir: String,
    /// The rule file with the role's text.
    pub(crate) rule: String,
    /// Where the capture hook writes the events agy sends.
    pub(crate) events: PathBuf,
}

/// The rule file's text: always on, whatever the project holds. Before the role's text, the
/// folder the window works in (the project, or the task's copy): agy starts a command in the
/// first of a conversation's saved folders, which is ConsensFlow's own role folder wherever that
/// sorts first, so a command is to name where it runs (T-2585).
pub(crate) fn rule_text(role: &str, instructions: &str, directory: &str) -> String {
    format!(
        "---\ntrigger: always_on\ndescription: \"ConsensFlow's role text for this {role} window\"\n---\n\nYou work in `{directory}`: run every command there (`cd` into it first, or give whole paths), because agy may start a command in another folder.\n\n{instructions}\n"
    )
}

/// The `hooks.json` of a launch: each event runs `cf hook capture <events file> <event>` of the
/// window's own `cf` (`pane_cf`, in full), which writes the event's payload down and says nothing.
/// On Windows agy runs a hook through `cmd /s /c "<line>"` (read from its binary, 1.5.21), so the
/// words are double-quoted there and single-quoted for the shell of the others (`windows`).
pub(crate) fn hooks_json(pane_cf: &str, events: &str, windows: bool) -> Result<Value, String> {
    let mut group = Map::new();
    for event in EVENTS {
        let command = if windows {
            cf_hook_cmd(pane_cf, "capture", &[events, event])?
        } else {
            cf_hook(pane_cf, "capture", &[events, event])
        };
        group.insert(
            event.to_owned(),
            json!([{
                "type": "command",
                "command": command,
                "timeout": HOOK_SECONDS,
            }]),
        );
    }
    Ok(json!({ GROUP: Value::Object(group) }))
}

/// Where a resumed launch began: its conversation, and one more than the largest step its
/// transcript held as the launch was planned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Resumed<'a> {
    pub(crate) conversation: &'a str,
    pub(crate) steps: u64,
}

/// The first line of a resumed launch's events file: no `payload` and no id key, so that no
/// reader of the hooks' word takes it for agy's (T-2606); and when it was written, in
/// milliseconds, which tells two marks at one step apart (T-2628, 6): `at` ([`mark_at`]).
pub(crate) fn resumed_line(resumed: &Resumed<'_>, at: u64) -> String {
    json!({
        "event": super::record::RESUMED,
        "resumed": { "conversation": resumed.conversation, "steps": resumed.steps, "at": at },
    })
    .to_string()
}

/// When a new mark of a conversation says it was written: now (`now_ms`), but after the latest
/// mark of the conversation on disk (`latest`), so that of two marks at one step the newer launch
/// is told apart though the clock went back or both came in one millisecond.
pub(crate) fn mark_at(now_ms: u64, latest: Option<u64>) -> u64 {
    latest.map_or(now_ms, |latest| now_ms.max(latest.saturating_add(1)))
}

/// Writes the launch's folder: its role as a rule, its hooks, both private to this user; and, for
/// a launch `resumed` on a conversation, where it began, as the first line of its events file,
/// before agy can send any event.
pub(crate) fn write(
    env: &Env,
    launch: &LaunchId,
    role: &str,
    instructions: &str,
    directory: &str,
    pane_cf: &str,
    resumed: Option<&Resumed<'_>>,
) -> Result<Installed, String> {
    if instructions.is_empty() {
        return Err(format!("the {role} window needs its role text"));
    }
    let folder = launch_folder("agy", env, launch)?;
    let add_dir = path::join(&[&folder, "role"]);
    let agents = path::join(&[&add_dir, ".agents"]);
    let rules = path::join(&[&agents, "rules"]);
    let rule = path::join(&[&rules, &format!("consensflow-{role}.md")]);
    let events = path::join(&[&folder, "events.jsonl"]);
    let said = |error: cf_base::file::FileError| error.to_string();
    make_folder(Path::new(&rules), 0o700, Mkdir::Promise).map_err(said)?;
    write_file(
        Path::new(&rule),
        rule_text(role, instructions, directory).as_bytes(),
        0o600,
    )
    .map_err(said)?;
    let hooks = serde_json::to_vec_pretty(&hooks_json(pane_cf, &events, env.on_windows())?)
        .map_err(|error| error.to_string())?;
    write_file(
        Path::new(&path::join(&[&agents, "hooks.json"])),
        &hooks,
        0o600,
    )
    .map_err(said)?;
    if let Some(resumed) = resumed {
        // A new launch's folder holds no events yet; were there any, they stay after the mark.
        let before = std::fs::read_to_string(&events).unwrap_or_default();
        let now = u64::try_from(cf_base::time::Clock::now_ms(
            &mut cf_base::time::SystemClock,
        ))
        .unwrap_or(0);
        let at = mark_at(
            now,
            super::record::latest_mark_at(env, resumed.conversation),
        );
        write_file(
            Path::new(&events),
            format!("{}\n{before}", resumed_line(resumed, at)).as_bytes(),
            0o600,
        )
        .map_err(said)?;
        // The mark makes every turn before it history: what earlier launches kept of them goes.
        super::kept::forget_marked(env, resumed.conversation);
    }
    Ok(Installed {
        add_dir,
        rule,
        events: PathBuf::from(events),
    })
}

#[cfg(test)]
mod tests;
