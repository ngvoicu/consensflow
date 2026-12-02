//! Where a paste goes that agy's record never shows: members on agy's own model take small tasks,
//! the window's screen is kept as it changes from before the paste on, and where the record has
//! not shown the message a while after it, keys are pressed into the window as the human's (one
//! character, a one-line bracketed paste, Enter) to see what agy still takes.

use std::path::Path;
use std::time::{Duration, Instant};

use cf_e2e::live::members::{stand_in_chief, Members, Plan};
use cf_e2e::live::report::Check;
use cf_e2e::live::{text, Log};
use cf_e2e::Result;
use serde_json::Value;

use super::cases::masked;
use super::watch::{Timeline, Watch};

const MEMBER: &str = "agy-member";

/// How long after the paste a message the record has not shown is probed.
const LOST_AFTER: Duration = Duration::from_secs(10);

/// What is kept of one look at the window: what changes with what the window does.
fn looked(members: &Members, pane: &Value) -> Option<(String, bool, i64)> {
    let said = members.snapshot(pane, 12)?;
    let shown = format!(
        "{} pasteInFlight={} outputRead={}",
        masked(&said["tail"].to_string()),
        said["pasteInFlight"],
        said["outputRead"]
    );
    Some((
        shown,
        said["pasteInFlight"] == true,
        said["pasteQuietMs"].as_i64().unwrap_or(-1),
    ))
}

fn taken(timeline: &Timeline, mark: usize, words: &str) -> bool {
    timeline.since(mark, "transcript").iter().any(|line| {
        line["said"]["type"] == "USER_INPUT" && line["said"].to_string().contains(words)
    })
}

fn press(
    members: &Members,
    pane: &Value,
    timeline: &Timeline,
    what: &str,
    keys: &[u8],
) -> Result<()> {
    timeline.note("probe", &format!("press {what}"));
    members.press(pane, keys)?;
    std::thread::sleep(Duration::from_millis(1500));
    if let Some((shown, _, _)) = looked(members, pane) {
        timeline.note("screen", &format!("after {what}: {shown}"));
    }
    Ok(())
}

fn one(members: &Members, timeline: &Timeline, name: &str, checks: &mut Vec<Check>) -> Result<()> {
    let mark = timeline.mark();
    timeline.note("case", name);
    let number = members.give(MEMBER, "This is a test. Reply with exactly: PROBE_OK")?;
    let began = Instant::now();
    let mut seen = String::new();
    let mut pasted: Option<Instant> = None;
    let mut lost = false;
    while began.elapsed() < Duration::from_secs(60) {
        std::thread::sleep(Duration::from_millis(60));
        let state = text(&members.task(number)?["state"]);
        if matches!(state.as_str(), "done" | "failed") {
            break;
        }
        let Some(window) = members.window_of(MEMBER)? else {
            continue;
        };
        let Some((shown, in_flight, since_paste)) = looked(members, &window.pane) else {
            continue;
        };
        if shown != seen {
            timeline.note("screen", &shown);
            seen = shown;
        }
        if pasted.is_none() && (in_flight || since_paste >= 0) {
            timeline.note("probe", "the paste is going in");
            pasted = Some(Instant::now());
        }
        let late = pasted.is_some_and(|at| at.elapsed() > LOST_AFTER);
        if late && !taken(timeline, mark, "[ConsensFlow m-") {
            lost = true;
            let pane = &window.pane;
            press(members, pane, timeline, "the letter q", b"q")?;
            press(members, pane, timeline, "Control-U", &[0x15])?;
            press(
                members,
                pane,
                timeline,
                "a one-line bracketed paste",
                b"\x1b[200~Reply with exactly: PROBE_TWO\x1b[201~",
            )?;
            press(members, pane, timeline, "Enter", b"\r")?;
            std::thread::sleep(Duration::from_secs(8));
            timeline.note(
                "probe",
                &format!(
                    "the second paste taken: {}",
                    taken(timeline, mark, "PROBE_TWO")
                ),
            );
            break;
        }
    }
    let state = text(&members.task(number)?["state"]);
    timeline.note("board", &format!("T-{number} {state}"));
    checks.push(Check::new(
        name,
        "agy took the pasted task",
        !lost && taken(timeline, mark, "[ConsensFlow m-"),
        format!("T-{number} {state}"),
    ));
    if !matches!(state.as_str(), "done" | "failed") {
        members.as_chief(["task", "cancel", &format!("T-{number}")])?;
    }
    std::thread::sleep(Duration::from_secs(3));
    Ok(())
}

/// Two rigs of one agy member, each a project folder agy has not seen, two tasks each: the first
/// with main's own settle before a paste, the second with ten seconds of it.
pub fn run(
    log: &Log,
    member: &Value,
    stand_in: &Path,
    timeline: &Timeline,
    checks: &mut Vec<Check>,
) -> Result<()> {
    for (rig, settle) in [("settle-default", None), ("settle-10s", Some("10000"))] {
        let mut plan = Plan::new("agy-probe", stand_in_chief()).with(member.clone());
        if let Some(settle) = settle {
            plan = plan.with_var("CONSENSFLOW_SETTLE_MS", settle);
        }
        let mut members = Members::open(&plan, stand_in, log)?;
        let watch = Watch::start(members.rig().home(), timeline.clone());
        members.add(MEMBER, &[])?;
        for task in ["first", "second"] {
            one(&members, timeline, &format!("{rig} {task}"), checks)?;
        }
        timeline.note("log", &members.rig().log());
        drop(watch);
        members.close()?;
    }
    Ok(())
}
