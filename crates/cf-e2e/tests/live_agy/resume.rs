//! **resume** (T-2606): an agy member opens on no prompt of ConsensFlow's, takes its brief as the
//! first thing it is ever told, ends its task, and its window closes with it. Its first launch's
//! folder goes (the close forgets it; the step takes away what is left), and a follow-up of the
//! same window (`cf task add --after`) opens it again on its conversation, with no prompt either:
//! the follow-up is pasted once the box is drawn, the resumed launch's first hook event is the
//! follow-up's `PreInvocation`, and the command it runs finds its working folder, which the
//! capture hook made again before agy ran anything.
//!
//! Also what every step reports of agy's start ([`first_words`]): each launch's first hook event,
//! its transcript's first step, and the report of each first paste (`delivery.pasted`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use cf_e2e::live::members::{find, is_over, last_result, member_as, stand_in_chief, Members, Plan};
use cf_e2e::live::report::Check;
use cf_e2e::live::trace::Trace;
use cf_e2e::live::{text, Harness, Log};
use cf_e2e::Result;
use serde_json::Value;

use super::cases;
use super::watch::{Timeline, Watch};

/// The prompt earlier builds opened every agy window on.
const OPENING: &str = "Reply with exactly the word: ready";

const WITHIN: Duration = Duration::from_secs(300);
const CLOSED: Duration = Duration::from_secs(60);
const LOOK: Duration = Duration::from_secs(1);

/// What one launch of agy said first: its first hook event, its working folder there, and its
/// transcript's first step.
#[derive(Debug, Clone)]
pub struct FirstWords {
    pub event: String,
    pub cwd: String,
    pub first_step: String,
    pub holds_opening: bool,
}

/// What each launch's folder under the rig's home says now, by launch: read while the windows are
/// open, as a close forgets their folders.
pub fn first_words(members: &Members) -> BTreeMap<String, FirstWords> {
    let mut found = BTreeMap::new();
    let launches = members.rig().home().join("integrations").join("agy");
    for launch in std::fs::read_dir(launches).into_iter().flatten().flatten() {
        let events =
            std::fs::read_to_string(launch.path().join("events.jsonl")).unwrap_or_default();
        let Some(first) = events
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .find(|event| event.get("payload").is_some())
        else {
            continue;
        };
        let text_of = first["payload"]["transcriptPath"]
            .as_str()
            .and_then(|file| std::fs::read_to_string(file).ok())
            .unwrap_or_default();
        let first_step = text_of
            .lines()
            .next()
            .and_then(|line| serde_json::from_str::<Value>(line).ok())
            .map(|step| {
                let content = text(&step["content"]);
                format!(
                    "{} {}",
                    text(&step["type"]),
                    content.chars().take(160).collect::<String>()
                )
            })
            .unwrap_or_default();
        found.insert(
            launch.file_name().to_string_lossy().into_owned(),
            FirstWords {
                event: text(&first["event"]),
                cwd: text(&first["payload"]["cwd"]),
                first_step,
                holds_opening: text_of.contains(OPENING),
            },
        );
    }
    found
}

/// The paste reports of the run so far (`delivery.pasted`), by message.
pub fn paste_reports(members: &Members) -> Vec<Value> {
    Trace::read(members.rig())
        .events()
        .iter()
        .filter(|event| event["kind"] == "delivery.pasted")
        .cloned()
        .collect()
}

/// Says and checks what agy's launches said first: no transcript holds the old opening, each
/// first step is a message pasted, and each first hook event is `SessionStart` on a fresh launch.
pub fn check_first_words(
    log: &Log,
    members: &Members,
    label: &str,
    checks: &mut Vec<Check>,
) -> BTreeMap<String, FirstWords> {
    let words = first_words(members);
    for (launch, said) in &words {
        log.say(format!("{label} launch {launch}: {said:?}"));
    }
    for report in paste_reports(members) {
        log.say(format!("{label} paste report: {report}"));
    }
    checks.push(Check::new(
        label,
        "no transcript holds the opening prompt, and each begins with a message",
        !words.is_empty()
            && words
                .values()
                .all(|said| !said.holds_opening && said.first_step.starts_with("USER_INPUT")),
        format!("{words:?}"),
    ));
    words
}

/// The pane's window has ended, as the pane host told.
fn exited(members: &Members, pane: &Value) -> bool {
    members
        .rig()
        .exits()
        .iter()
        .any(|exit| exit["id"] == pane["id"] && exit["generation"] == pane["generation"])
}

/// The role folder a launch's frame names (`--add-dir …/role`).
fn role_of(frame: &Value) -> Option<PathBuf> {
    let argv: Vec<String> = frame["argv"]
        .as_array()
        .into_iter()
        .flatten()
        .map(text)
        .collect();
    argv.windows(2)
        .find(|pair| pair[0] == "--add-dir" && Path::new(&pair[1]).ends_with("role"))
        .map(|pair| PathBuf::from(&pair[1]))
}

pub fn run(log: &Log, timeline: &Timeline, checks: &mut Vec<Check>, version: &str) -> Result<()> {
    let plan =
        Plan::new("agy-resume", stand_in_chief()).with(member_as(Harness::Agy, "agy-member"));
    let mut members = Members::open(&plan, Path::new(super::FAKE_AGENT), log)?;
    let _watch = Watch::start(members.rig().home(), timeline.clone());
    members.add("agy-member", &[])?;
    let handle = members.handle_of("agy-member").to_owned();
    let first = members.give("agy-member", "Reply with exactly one line: AGY_FIRST")?;
    let window = find(log, "the member's window to open", WITHIN, LOOK, || {
        members.window_of("agy-member")
    })?;
    let ended = find(log, "the first task to end", WITHIN, LOOK, || {
        let task = members.task(first)?;
        Ok(is_over(&task).then_some(()))
    })?;
    let fresh = check_first_words(log, &members, "agy resume (fresh)", checks);
    checks.push(Check::new(
        "agy resume",
        "the fresh launch's first hook event is SessionStart",
        fresh.values().any(|said| said.event == "SessionStart"),
        format!("{fresh:?}"),
    ));
    let (Some(window), Some(())) = (window, ended) else {
        checks.push(Check::new(
            "agy resume",
            "the first task ended",
            false,
            version.to_owned(),
        ));
        cases::keep_files(&members, timeline);
        return members.close();
    };
    let first_frame = members
        .windows_opened_for(&handle)
        .into_iter()
        .next()
        .unwrap_or_default();
    let old_role = role_of(&first_frame);
    // The daemon closes a window with its task; one it left open is closed here.
    let closed = find(log, "the first window to close", CLOSED, LOOK, || {
        Ok(exited(&members, &window.pane).then_some(()))
    })?;
    if closed.is_none() {
        let _ = members.rig().close_pane(window.pane.clone());
        find(
            log,
            "the first window to close once killed",
            CLOSED,
            LOOK,
            || Ok(exited(&members, &window.pane).then_some(())),
        )?;
    }
    // The first launch's folder goes with its window: what the close left is taken away.
    if let Some(launch) = old_role.as_ref().and_then(|role| role.parent()) {
        if launch.exists() {
            cf_e2e::door::remove(launch)?;
        }
        log.say(format!(
            "the first launch's folder {} is gone: {}",
            launch.display(),
            !launch.exists()
        ));
    }
    let after = format!("T-{first}");
    members.as_chief(["task", "accept", after.as_str()])?;
    let before = members.rig().open_frames().len();
    let follow = members.as_chief([
        "task",
        "add",
        "--after",
        after.as_str(),
        "--json",
        "Run exactly this one command in your shell, with no other folder given: pwd\nThen reply with exactly one line: PWD=<what it printed>",
    ])?;
    let number = serde_json::from_str::<Value>(&follow.stdout)
        .ok()
        .and_then(|said| said["task"]["number"].as_i64());
    let Some(number) = number else {
        checks.push(Check::new(
            "agy resume",
            "the follow-up was added",
            false,
            format!("{follow}"),
        ));
        cases::keep_files(&members, timeline);
        return members.close();
    };
    let done = find(log, "the follow-up to end", WITHIN, LOOK, || {
        let task = members.task(number)?;
        Ok(is_over(&task).then_some(text(&task["state"])))
    })?;
    let again = members
        .rig()
        .open_frames()
        .into_iter()
        .skip(before)
        .find(|frame| frame["id"] == window.pane["id"]);
    let argv: Vec<String> = again
        .as_ref()
        .and_then(|frame| frame["argv"].as_array())
        .map(|argv| argv.iter().map(text).collect())
        .unwrap_or_default();
    log.say(format!("the resumed launch: {argv:?}"));
    checks.push(Check::new(
        "agy resume",
        "the window is opened again on its conversation, with no prompt",
        argv.iter().any(|arg| arg == "--conversation") && !argv.iter().any(|arg| arg == "-i"),
        format!("{argv:?}"),
    ));
    let resumed_role = again.as_ref().and_then(role_of);
    let words = check_first_words(log, &members, "agy resume (resumed)", checks);
    let resumed = resumed_role
        .as_ref()
        .and_then(|role| role.parent())
        .and_then(|launch| launch.file_name())
        .and_then(|launch| words.get(&*launch.to_string_lossy()));
    checks.push(Check::new(
        "agy resume",
        "the resumed launch's first hook event is the follow-up's PreInvocation",
        resumed.is_some_and(|said| said.event == "PreInvocation"),
        format!("{resumed:?}"),
    ));
    let thread = members.task(number)?;
    let result = last_result(&thread)
        .and_then(|message| message["body"].as_str().map(str::to_owned))
        .unwrap_or_default();
    log.say(format!("T-{number}: {done:?}: {result}"));
    let made_again = old_role.as_ref().is_some_and(|role| role.is_dir());
    log.say(format!(
        "the first launch's role folder {:?} is there again: {made_again}; the resumed window works in {:?}",
        old_role,
        resumed.map(|said| said.cwd.clone())
    ));
    checks.push(Check::new(
        "agy resume",
        "the follow-up's command ran in the resumed window",
        done.as_deref() == Some("done")
            && result.contains("PWD=/")
            && !result.contains("no such")
            && !result.contains("failed"),
        result.clone(),
    ));
    cases::keep_files(&members, timeline);
    members.close()
}
