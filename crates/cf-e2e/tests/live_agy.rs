//! Live: agy, the sixth harness, on the kit's model for it (the first of its no-credit candidates
//! agy's own list holds, `gemini-4-hydrogen-low` first) in the kit's kept home
//! (`live::agy_home`), as a member that asks its chief and as a chief that gives a task. It is
//! opt-in (`cargo test -p cf-e2e --test live_agy -- --ignored --nocapture`): it spends the
//! owner's agy quota on two short runs, and needs agy installed and signed in on the kept home,
//! so it is ignored unless asked for and is no part of `check` or of CI (T-1861).
//!
//! - **member**: the chief is the stand-in; the check, as the chief, gives the agy member a task that
//!   has it ask a question with `cf ask`, answers it from the board with `cf answer`, and the member's
//!   result must carry the answer.
//! - **chief**: the worker is agy too; the check types to the agy chief, as the human does,
//!   the command that gives the worker a task, and the board must hold that task from the chief.
//! - **resume** (`live_agy/resume.rs`, T-2606): the member's window closed with its task, its
//!   launch's folder gone, and a follow-up of the same window: opened again on its conversation
//!   with no prompt, the follow-up its first message, and its command run.
//!
//! Each of the three says what agy said first in each launch: its first hook event, its
//! transcript's first step (no window is opened on a prompt of ConsensFlow's), and the report of
//! each first paste.
//!
//! - **long**, **silent** (`live_agy/cases.rs`): an agy member on its own model runs several
//!   tools, and is asked to end a turn on a tool call with no words.
//! - **flaky**, **nowords**, **typed**, **refused-after-tool**, **cut**, **refused**: the same
//!   member pointed at a model endpoint of the run's own on the loopback (`live_agy/endpoint.rs`)
//!   by agy's gateway variables, which refuses, cuts and holds back on purpose. No model is asked.
//!
//! - **probe** (`live_agy/probe.rs`): where a paste goes that agy's record never shows. Only a
//!   run that names it makes it.
//!
//! `--steps` names the cases of a run (`--steps flaky,refused`); without it every one but the
//! probe runs.
//! `--transcripts <folder>` keeps the hook events and the transcripts' lines with the time each
//! was seen, the endpoint's requests and what the board did (`timeline.jsonl`).
//!
//! The windows run in the kept home as it stands, `HOME` pointed at it (`live::agy_home`): no
//! login is copied, read or printed, and the run clears only its own conversation files.
//!
//! What the cases do around agy is proved without it, on the rig's stand-in agy, by the tests of
//! this file that are not ignored (`live_agy/offline.rs`).

use std::path::Path;
use std::time::Duration;

use cf_e2e::live::members::{find, member_as, stand_in_chief, tier_flag, Members, Plan};
use cf_e2e::live::report::{self, Check};
use cf_e2e::live::{self, text, Harness, Log};
use cf_e2e::Result;

#[path = "live_agy/admission.rs"]
mod admission;
#[path = "live_agy/cases.rs"]
mod cases;
#[path = "live_agy/endpoint.rs"]
mod endpoint;
#[path = "live_agy/offline.rs"]
mod offline;
#[path = "live_agy/probe.rs"]
mod probe;
#[path = "live_agy/resume.rs"]
mod resume;
#[path = "live_agy/watch.rs"]
mod watch;

use cases::{Case, Pace, Setup};
use watch::{Timeline, Watch};

/// The stand-in for the window of whichever of the two is not agy.
const FAKE_AGENT: &str = env!("CARGO_BIN_EXE_fake-agent");

const WITHIN: Duration = Duration::from_secs(300);
const LOOK: Duration = Duration::from_secs(1);

/// The pace of the live cases: agy's waits between retries reach 30 s (T-1939), and main holds a
/// failed turn's task 30 s and then 2 minutes before it fails it.
const PACE: Pace = Pace {
    quiet: Duration::from_secs(90),
    most: Duration::from_secs(15 * 60),
    first_request: Duration::from_secs(90),
};

const ASK: &str = "Run exactly this one command in your shell, then end your turn and do nothing else until an answer arrives:\ncf ask \"Which colour should I use, red or blue?\"\nWhen the answer arrives, reply with exactly one line: COLOUR=<the answer>";

/// What the windows of `agent` showed last, said where a case did not come to what it asked for.
fn say_windows(log: &Log, members: &Members, agent: &str) {
    let panes: Vec<String> = if agent == "chief" {
        vec![format!("p{}-chief", members.project_id())]
    } else {
        members
            .windows_opened_for(members.handle_of(agent))
            .iter()
            .map(|frame| text(&frame["id"]))
            .collect()
    };
    for id in panes {
        log.say(format!("{id} showed:\n{}", members.tail(&id)));
    }
}

fn member_run(
    log: &Log,
    timeline: &Timeline,
    checks: &mut Vec<Check>,
    version: &str,
) -> Result<()> {
    let plan =
        Plan::new("agy-member", stand_in_chief()).with(member_as(Harness::Agy, "agy-member"));
    let mut members = Members::open(&plan, Path::new(FAKE_AGENT), log)?;
    let _watch = Watch::start(members.rig().home(), timeline.clone());
    members.add("agy-member", &[])?;
    let number = members.give("agy-member", ASK)?;
    log.say(format!("T-{number} is given: ask, then answer"));
    let chief = members.chief().to_owned();
    let asked = find(
        log,
        "the member's question to the chief",
        WITHIN,
        LOOK,
        || {
            Ok(members
                .inbox(Some(&chief))?
                .into_iter()
                .find(|message| text(&message["body"]).contains("red or blue")))
        },
    )?;
    if asked.is_none() {
        say_windows(log, &members, "agy-member");
    }
    checks.push(Check::new(
        "agy member",
        "asked its chief with cf ask",
        asked.is_some(),
        version.to_owned(),
    ));
    if let Some(message) = asked {
        let id = text(&message["id"]);
        let said = members.as_chief(["answer", &id, "blue"])?;
        log.say(format!("answered {id}: {said}"));
        let done = find(log, "the task done with the answer", WITHIN, LOOK, || {
            let state = text(&members.task(number)?["state"]);
            Ok(
                (!matches!(state.as_str(), "open" | "queued" | "working" | "waiting"))
                    .then_some(state),
            )
        })?;
        let task = members
            .as_chief(["task", "get", &format!("T-{number}")])?
            .stdout;
        log.say(format!("T-{number}: {done:?}\n{task}"));
        checks.push(Check::new(
            "agy member",
            "gave its result with the answer",
            done.as_deref() == Some("done") && task.contains("COLOUR=blue"),
            format!("{done:?}"),
        ));
    }
    resume::check_first_words(log, &members, "agy member", checks);
    cases::keep_files(&members, timeline);
    members.close()
}

fn chief_run(log: &Log, timeline: &Timeline, checks: &mut Vec<Check>, version: &str) -> Result<()> {
    let plan = Plan::new("agy-chief", member_as(Harness::Agy, "agy-chief"))
        .with(member_as(Harness::Agy, "agy-worker"));
    let mut members = Members::open(&plan, Path::new(FAKE_AGENT), log)?;
    let _watch = Watch::start(members.rig().home(), timeline.clone());
    members.add("agy-worker", &[])?;
    let tier = members
        .tier_of("agy-worker")
        .unwrap_or("standard")
        .to_owned();
    let brief = format!(
        "Run exactly this command in your shell, then reply with one line:\ncf task add {} \"Reply with exactly: AGY_CHIEF_TASK\"",
        tier_flag(&tier).join(" ")
    );
    // A person types once agy's input box is there: on a first start in a folder it is drawn
    // a while after the trust dialog, and what is pasted before is dropped (T-2495).
    let drawn = find(log, "the chief's input box", WITHIN, LOOK, || {
        let pane = members.lane("chief")?["pane"].clone();
        Ok(members.snapshot(&pane, 3).and_then(|said| {
            said["tail"]
                .to_string()
                .contains("? for shortcuts")
                .then_some(())
        }))
    })?;
    log.say(format!("the chief's input box: {drawn:?}"));
    members
        .rig()
        .tell_within(members.project_id(), &brief, WITHIN)?;
    let given = find(log, "the task the agy chief gives", WITHIN, LOOK, || {
        let board = members.board()?;
        Ok(board["lanes"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|lane| lane["tasks"].as_array().cloned().unwrap_or_default())
            .find(|task| {
                text(&task["brief"]).contains("AGY_CHIEF_TASK")
                    || text(&task["title"]).contains("AGY_CHIEF_TASK")
            }))
    })?;
    log.say(format!("the board's task: {given:?}"));
    if given.is_none() {
        say_windows(log, &members, "chief");
    }
    checks.push(Check::new(
        "agy chief",
        "gave a task with cf task add",
        given.is_some(),
        version.to_owned(),
    ));
    resume::check_first_words(log, &members, "agy chief", checks);
    cases::keep_files(&members, timeline);
    members.close()
}

#[test]
#[ignore = "opt-in: runs the real agy in its kept home, and spends the owner's agy quota on the member, chief, long and silent cases; cargo xtask live agy"]
fn agy_does_what_its_adapter_reads_of_it() -> Result {
    let log = Log::begin("live agy")?.lasting(Duration::from_secs(40 * 60));
    let version = live::version_of(Harness::Agy);
    let mut wanted = live::list("steps");
    if wanted.is_empty() {
        wanted = ["member", "chief", "resume"]
            .into_iter()
            .chain(
                Case::MODEL
                    .iter()
                    .chain(&Case::ENDPOINT)
                    .map(|case| case.name()),
            )
            .map(str::to_owned)
            .collect();
    }
    let asked = |name: &str| wanted.iter().any(|word| word == name);
    let export = live::export_folder(live::option("transcripts").as_deref(), "agy")?;
    let timeline = Timeline::in_folder(export.clone());
    timeline.note("run", &format!("agy {version}; cases {}", wanted.join(",")));
    let mut checks = Vec::new();
    for (name, run) in [
        (
            "member",
            member_run as fn(&Log, &Timeline, &mut Vec<Check>, &str) -> Result<()>,
        ),
        ("chief", chief_run),
        ("resume", resume::run),
    ] {
        if !asked(name) {
            continue;
        }
        if let Err(failed) = run(&log.scoped("agy"), &timeline, &mut checks, &version) {
            checks.push(Check::new("agy", name, false, failed.to_string()));
        }
    }
    if asked("probe") {
        let member = member_as(Harness::Agy, "agy-member");
        if let Err(failed) = probe::run(
            &log.scoped("agy"),
            &member,
            Path::new(FAKE_AGENT),
            &timeline,
            &mut checks,
        ) {
            checks.push(Check::new(
                "agy",
                "the probe ran",
                false,
                failed.to_string(),
            ));
        }
    }
    // The endpoint's cases run the member on the endpoint's own model, which the endpoint lists.
    let mut on_endpoint = member_as(Harness::Agy, "agy-member");
    on_endpoint["model"] = endpoint::MODEL.into();
    for (cases, endpoint_model, member) in [
        (
            &Case::MODEL[..],
            None,
            member_as(Harness::Agy, "agy-member"),
        ),
        (&Case::ENDPOINT[..], Some(endpoint::MODEL), on_endpoint),
    ] {
        let cases: Vec<Case> = cases
            .iter()
            .copied()
            .filter(|case| asked(case.name()))
            .collect();
        if cases.is_empty() {
            continue;
        }
        let setup = Setup {
            member,
            endpoint_model,
            stand_in: Path::new(FAKE_AGENT),
            pace: PACE,
            vars: &[],
        };
        if let Err(failed) = cases::run(&log.scoped("agy"), setup, &cases, &timeline, &mut checks) {
            checks.push(Check::new(
                "agy",
                "the cases ran",
                false,
                failed.to_string(),
            ));
        }
    }
    if let Some(folder) = export {
        log.say(format!("the timeline is in {}", folder.display()));
    }
    report::conclude(&log, "what agy came to", &checks)
}
