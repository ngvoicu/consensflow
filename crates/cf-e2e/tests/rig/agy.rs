//! agy's windows against the stand-in (`fake-agy`, T-1861): a worker on agy takes a task and
//! answers it through the product's own adapter (its role folder and hooks, the conversation its
//! SessionStart hook names, its transcript read by the daemon), and an agy chief runs `cf` in its
//! shell. What the stand-in cannot say is agy's own: the real thing is the live kit's.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use cf_e2e::rig::{Project, Rig};
use serde_json::{json, Value};

use crate::{config, secs, Outcome};

/// The stand-in for agy, built for these tests.
const FAKE_AGY: &str = env!("CARGO_BIN_EXE_fake-agy");

/// The prompt earlier builds opened every agy window on (T-2606: none now).
const OPENING: &str = "Reply with exactly the word: ready";

/// Every agy transcript the stand-in kept in its home, with what it holds now. Read from agy's
/// own folder, not through the launches' hook events: a window that closed (a worker done with
/// its task) has had its launch folder removed already.
fn agy_transcripts(rig: &Rig) -> BTreeMap<PathBuf, String> {
    let mut found = BTreeMap::new();
    let home = rig
        .var(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .unwrap_or_default();
    let brain = PathBuf::from(home).join(".gemini/antigravity-cli/brain");
    for conversation in fs::read_dir(brain).into_iter().flatten().flatten() {
        let path = conversation
            .path()
            .join(".system_generated/logs/transcript_full.jsonl");
        if let Ok(text) = fs::read_to_string(&path) {
            found.insert(path, text);
        }
    }
    found
}

/// No agy window was opened on a prompt: no transcript holds the old opening, and each begins
/// with a message pasted into it (the chief's with the line the case typed, a worker's with its
/// brief, the board's header first).
fn no_opening_in(transcripts: &BTreeMap<PathBuf, String>, at_least: usize) {
    assert!(transcripts.len() >= at_least, "{transcripts:?}");
    let mut briefs = 0;
    for (path, text) in transcripts {
        assert!(!text.contains(OPENING), "{}: {text}", path.display());
        let first = serde_json::from_str::<Value>(text.lines().next().unwrap_or("null"))
            .unwrap_or(Value::Null);
        assert_eq!(first["type"], "USER_INPUT", "{}: {text}", path.display());
        let content = first["content"].as_str().unwrap_or_default();
        if content.contains("[ConsensFlow m-") && content.contains("task from @chief") {
            briefs += 1;
        }
    }
    assert!(
        briefs >= 1,
        "a worker's brief is its first step: {transcripts:?}"
    );
}

fn roster(rig: &Rig) -> cf_e2e::Result {
    rig.stand_ins(&json!({
        "schemaVersion": 1,
        "agents": [
            { "id": "chief", "kind": "claude-code", "model": "fake-chief" },
            { "id": "agy-worker", "kind": "agy", "model": "gpt-oss-120b-medium", "workTier": "standard" },
        ],
    }))
}

#[test]
fn an_agy_worker_takes_a_task_in_a_window_whose_conversation_its_hook_names_and_answers_it(
) -> Outcome {
    let rig = Rig::start(config().agy(FAKE_AGY))?;
    roster(&rig)?;
    let project = Project::open(&rig, "chief", json!({}))?;
    project.add_member("agy-worker")?;
    rig.tell(
        project.id(),
        "DISPATCH --tier standard Reply with exactly: AGY_DONE",
    )?;
    rig.wait_for("the agy worker to answer T-1", secs(120), || {
        Ok(matches!(
            project.task(1)?["state"].as_str(),
            Some("done" | "accepted" | "failed" | "paused")
        ))
    })?;
    let task = project.task(1)?;
    assert!(
        matches!(task["state"].as_str(), Some("done" | "accepted")),
        "T-1: {task}\n{}\n{}",
        rig.log(),
        rig.failure_report()
    );
    rig.close()?;
    Ok(())
}

/// Seen live (agy 1.5.20, T-2495): on a first start in a folder agy's input box is drawn some
/// seconds after its opening Stop, and what is pasted before is dropped. The task is pasted once
/// the box is there, and is done.
#[test]
fn an_agy_worker_whose_box_is_drawn_late_is_pasted_its_task_once_it_is_there() -> Outcome {
    let rig = Rig::start(
        config()
            .agy(FAKE_AGY)
            .var("FAKE_AGY_TRUST", "1")
            .var("FAKE_AGY_LATE_BOX_MS", "6000"),
    )?;
    roster(&rig)?;
    let project = Project::open(&rig, "chief", json!({}))?;
    project.add_member("agy-worker")?;
    rig.tell(
        project.id(),
        "DISPATCH --tier standard Reply with exactly: AGY_LATE",
    )?;
    rig.wait_for("the agy worker to answer T-1", secs(60), || {
        Ok(matches!(
            project.task(1)?["state"].as_str(),
            Some("done" | "accepted" | "failed" | "paused")
        ))
    })?;
    let task = project.task(1)?;
    assert!(
        matches!(task["state"].as_str(), Some("done" | "accepted")),
        "T-1: {task}\n{}\n{}",
        rig.log(),
        rig.failure_report()
    );
    rig.close()?;
    Ok(())
}

/// An agy that stops reading for 2.5 s as its first input comes (T-2591): its paste asks for its
/// echo (T-2649), so the host waits past its cap, within its grace, for the window to draw it; it
/// does once it reads on, and the Enter goes on that echo. The answer is one `delivery.handed`
/// event whose paste holds `echo` and its first print after 2 s, and the task is done.
#[test]
fn an_agy_worker_stopped_for_two_seconds_and_a_half_still_gets_its_task_and_the_report_says_cap(
) -> Outcome {
    let rig = Rig::start(
        config()
            .agy(FAKE_AGY)
            .var("FAKE_AGY_STALL_FIRST_INPUT_MS", "2500"),
    )?;
    roster(&rig)?;
    let project = Project::open(&rig, "chief", json!({}))?;
    project.add_member("agy-worker")?;
    rig.tell(
        project.id(),
        "DISPATCH --tier standard Reply with exactly: AGY_STALLED",
    )?;
    rig.wait_for("the stopped agy worker to answer T-1", secs(120), || {
        Ok(matches!(
            project.task(1)?["state"].as_str(),
            Some("done" | "accepted" | "failed" | "paused")
        ))
    })?;
    let task = project.task(1)?;
    assert!(
        matches!(task["state"].as_str(), Some("done" | "accepted")),
        "T-1: {task}\n{}\n{}",
        rig.log(),
        rig.failure_report()
    );
    let events = rig.events();
    let handed: Vec<_> = events
        .iter()
        .filter(|event| event["kind"] == "delivery.handed" && event["data"]["paste"].is_object())
        .collect();
    assert!(!handed.is_empty(), "{events:?}");
    let paste = &handed[0]["data"]["paste"];
    assert_eq!(paste["enter"], json!("echo"), "{paste}");
    assert!(paste["printed"].as_u64().unwrap() > 0, "{paste}");
    assert!(paste["firstPrintMs"].as_u64().unwrap() >= 2_000, "{paste}");
    assert!(paste["waitedMs"].as_u64().unwrap() >= 2_000, "{paste}");
    rig.close()?;
    Ok(())
}

#[test]
fn an_agy_chief_runs_cf_in_its_shell_and_the_task_it_gives_reaches_its_worker() -> Outcome {
    let rig = Rig::start(config().agy(FAKE_AGY))?;
    rig.stand_ins(&json!({
        "schemaVersion": 1,
        "agents": [
            { "id": "chief", "kind": "agy", "model": "gpt-oss-120b-medium" },
            { "id": "agy-worker", "kind": "agy", "model": "gpt-oss-120b-medium", "workTier": "standard" },
        ],
    }))?;
    let project = Project::open(&rig, "chief", json!({}))?;
    project.add_member("agy-worker")?;
    rig.tell(
        project.id(),
        "RUN: cf task add --tier standard \"Reply with exactly: AGY_CHIEF_DONE\"",
    )?;
    rig.wait_for("the worker to answer the chief's task", secs(120), || {
        Ok(matches!(
            project.task(1)?["state"].as_str(),
            Some("done" | "accepted" | "failed" | "paused")
        ))
    })?;
    let task = project.task(1)?;
    assert!(
        matches!(task["state"].as_str(), Some("done" | "accepted")),
        "T-1: {task}\n{}\n{}",
        rig.log(),
        rig.failure_report()
    );
    // T-2606: the chief's and the worker's conversations, each begun by the board's message.
    no_opening_in(&agy_transcripts(&rig), 2);
    rig.close()?;
    Ok(())
}

/// The route of a live run's window, on the stand-in: the kit's copy of the program, started only
/// through its confined launcher (T-2495). The chief runs on it, finds itself confined (a process
/// under a sandbox cannot put another over itself) and gives the task with `cf`, which the worker,
/// confined too, answers.
#[cfg(target_os = "macos")]
#[test]
fn an_agy_run_from_the_kits_confined_launcher_is_confined_and_does_its_work() -> Outcome {
    const SANDBOX: &str = "/usr/bin/sandbox-exec -p '(version 1)(allow default)' /bin/echo";
    // Where the test itself is under no sandbox, the one the window finds is the kit's.
    let unconfined = cf_e2e::process::Run::new("/usr/bin/sandbox-exec")
        .args(["-p", "(version 1)(allow default)", "/bin/echo"])
        .run()?;
    assert_eq!(unconfined.code, Some(0), "{unconfined}");
    let (_copy, confined) = cf_e2e::live::agy_home::own_copy(std::path::Path::new(FAKE_AGY))?;
    let rig = Rig::start(config().agy(confined))?;
    rig.stand_ins(&json!({
        "schemaVersion": 1,
        "agents": [
            { "id": "chief", "kind": "agy", "model": "gpt-oss-120b-medium" },
            { "id": "agy-worker", "kind": "agy", "model": "gpt-oss-120b-medium", "workTier": "standard" },
        ],
    }))?;
    let project = Project::open(&rig, "chief", json!({}))?;
    project.add_member("agy-worker")?;
    rig.tell(
        project.id(),
        &format!(
            "RUN: if {SANDBOX}; then held=OPEN; else held=CONFINED; fi; cf task add --tier standard \"Reply with exactly: AGY_$held\""
        ),
    )?;
    rig.wait_for("the worker to answer the chief's task", secs(120), || {
        Ok(matches!(
            project.task(1)?["state"].as_str(),
            Some("done" | "accepted" | "failed" | "paused")
        ))
    })?;
    let task = project.task(1)?;
    assert!(
        matches!(task["state"].as_str(), Some("done" | "accepted")),
        "T-1: {task}\n{}\n{}",
        rig.log(),
        rig.failure_report()
    );
    assert!(task.to_string().contains("AGY_CONFINED"), "{task}");
    rig.close()?;
    Ok(())
}

/// The route of a live run's window on Windows, on the stand-in: the kit's copy of the program, an
/// `agy.exe` in a folder of the kit's own, started as it is (no sandbox there). The chief gives the task with `cf`, which the worker
/// answers (T-2523).
#[cfg(windows)]
#[test]
fn an_agy_run_from_the_kits_copy_on_windows_does_its_work() -> Outcome {
    let (copy, started) = cf_e2e::live::agy_home::own_copy(std::path::Path::new(FAKE_AGY))?;
    assert_eq!(started, copy.path().join("agy.exe"));
    let rig = Rig::start(config().agy(started))?;
    rig.stand_ins(&json!({
        "schemaVersion": 1,
        "agents": [
            { "id": "chief", "kind": "agy", "model": "gpt-oss-120b-medium" },
            { "id": "agy-worker", "kind": "agy", "model": "gpt-oss-120b-medium", "workTier": "standard" },
        ],
    }))?;
    let project = Project::open(&rig, "chief", json!({}))?;
    project.add_member("agy-worker")?;
    rig.tell(
        project.id(),
        "RUN: cf task add --tier standard \"Reply with exactly: AGY_COPY_DONE\"",
    )?;
    rig.wait_for("the worker to answer the chief's task", secs(120), || {
        Ok(matches!(
            project.task(1)?["state"].as_str(),
            Some("done" | "accepted" | "failed" | "paused")
        ))
    })?;
    let task = project.task(1)?;
    assert!(
        matches!(task["state"].as_str(), Some("done" | "accepted")),
        "T-1: {task}\n{}\n{}",
        rig.log(),
        rig.failure_report()
    );
    assert!(task.to_string().contains("AGY_COPY_DONE"), "{task}");
    rig.close()?;
    Ok(())
}

/// T-2585: an agy conversation works for life in the first of the folders it saved when it was
/// made, the role folder of the launch that made it, which goes with that launch's window. The
/// chief's window closed and resumed opens on no prompt (T-2606), takes the task the chief is
/// told, and the command it runs succeeds in the working folder the capture hook made again at
/// the message's first event, before agy ran anything.
#[test]
fn an_agy_chief_closed_and_resumed_takes_its_note_and_runs_its_command_in_its_working_folder(
) -> Outcome {
    let rig = Rig::start(config().agy(FAKE_AGY))?;
    rig.stand_ins(&json!({
        "schemaVersion": 1,
        "agents": [
            { "id": "chief", "kind": "agy", "model": "gpt-oss-120b-medium" },
            { "id": "agy-worker", "kind": "agy", "model": "gpt-oss-120b-medium", "workTier": "standard" },
        ],
    }))?;
    let project = Project::open(&rig, "chief", json!({}))?;
    let id = project.id();
    project.add_member("agy-worker")?;
    let answered = |number: i64| -> cf_e2e::Result<bool> {
        Ok(matches!(
            project.task(number)?["state"].as_str(),
            Some("done" | "accepted" | "failed" | "paused")
        ))
    };
    rig.tell(
        id,
        "RUN: cf task add --tier standard \"Reply with exactly: AGY_BEFORE\"",
    )?;
    rig.wait_for("the worker to answer T-1", secs(120), || answered(1))?;
    let closed = rig.page("project.close", json!({ "project": id }))?;
    assert_eq!(closed["ok"], true, "{closed}");
    let resumed = rig.page("project.resume", json!({ "project": id }))?;
    assert_eq!(resumed["ok"], true, "{resumed}");
    rig.tell(
        id,
        "RUN: cf task add --tier standard \"Reply with exactly: AGY_AFTER\"",
    )?;
    rig.wait_for("the resumed chief to give T-2", secs(120), || {
        Ok(project.task(2).is_ok_and(|task| task["state"].is_string()))
    })?;
    rig.wait_for("the worker to answer T-2", secs(120), || answered(2))?;
    let task = project.task(2)?;
    assert!(
        matches!(task["state"].as_str(), Some("done" | "accepted")),
        "T-2: {task}\n{}\n{}",
        rig.log(),
        rig.failure_report()
    );
    assert!(task.to_string().contains("AGY_AFTER"), "{task}");
    let transcripts = agy_transcripts(&rig);
    no_opening_in(&transcripts, 2);
    rig.close()?;
    Ok(())
}

/// How many times the USER_INPUT steps of `transcripts` hold every one of `words`: within each
/// step, the fewest times any of them is in it, so a step that holds a message twice counts two.
fn inputs_with(transcripts: &BTreeMap<PathBuf, String>, words: &[&str]) -> usize {
    transcripts
        .values()
        .flat_map(|text| text.lines())
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|step| step["type"] == "USER_INPUT")
        .map(|step| {
            let content = step["content"].as_str().unwrap_or_default();
            words
                .iter()
                .map(|word| content.matches(word).count())
                .min()
                .unwrap_or(0)
        })
        .sum()
}

/// The pastes the stand-in agy windows of `rig` were given that hold every one of `words`.
fn pastes_with(rig: &Rig, words: &[&str]) -> usize {
    let home = rig
        .var(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .unwrap_or_default();
    let log = PathBuf::from(home).join(".gemini/antigravity-cli/fake-pastes.jsonl");
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| {
            let paste = line["paste"].as_str().unwrap_or_default();
            words.iter().all(|word| paste.contains(word))
        })
        .count()
}

/// The field's loss (T-2630, m-22710): agy deaf for a while after its turn's `Stop`, so the paste
/// of the worker's result lands in nothing and nothing of it is drawn. The host writes no Enter;
/// the result goes back to its queue and is pasted again once the window takes input, and is in the
/// chief's conversation once.
#[test]
fn an_agy_chief_deaf_after_its_stop_gets_the_result_pasted_again_and_once() -> Outcome {
    let rig = Rig::start(
        config()
            .agy(FAKE_AGY)
            .var("FAKE_AGY_DEAF_AFTER_STOP_MS", "6000"),
    )?;
    rig.stand_ins(&json!({
        "schemaVersion": 1,
        "agents": [
            { "id": "chief", "kind": "agy", "model": "gpt-oss-120b-medium" },
            { "id": "claude-worker", "kind": "claude-code", "model": "fake", "workTier": "standard" },
        ],
    }))?;
    let project = Project::open(&rig, "chief", json!({}))?;
    project.add_member("claude-worker")?;
    // The chief's turn outlasts the worker's, so the result waits for the chief's Stop.
    rig.tell(
        project.id(),
        "RUN: cf task add --tier standard \"Reply with exactly: AGY_DEAF_DONE\"\nSLEEP 12",
    )?;
    rig.wait_for("the worker to answer T-1", secs(120), || {
        Ok(matches!(
            project.task(1)?["state"].as_str(),
            Some("done" | "accepted" | "failed" | "paused")
        ))
    })?;
    rig.wait_for("the chief to be given the result", secs(120), || {
        Ok(inputs_with(
            &agy_transcripts(&rig),
            &["[ConsensFlow m-", "AGY_DEAF_DONE"],
        ) >= 1)
    })?;
    // Past any further paste it could have had.
    std::thread::sleep(secs(12));
    let transcripts = agy_transcripts(&rig);
    assert_eq!(
        inputs_with(&transcripts, &["[ConsensFlow m-", "AGY_DEAF_DONE"]),
        1,
        "{transcripts:?}\n{}",
        rig.log()
    );
    // The first paste got no Enter, and its message went back to its queue for it.
    let events = rig.events();
    assert!(
        events
            .iter()
            .any(|event| event["kind"] == "delivery.retried"
                && event.to_string().contains("its paste got no Enter")),
        "the first paste got none: {events:?}"
    );
    rig.close()?;
    Ok(())
}

/// An agy stopped for 6 s as its first paste begins, past the host's wait for the paste's echo:
/// no Enter is written, and once it draws the paste the window is held for the person. Their Enter
/// sends it: it is in the worker's conversation once, and the task is done.
///
/// The host withholds the Enter only on a look at the screen as the paste went in and at its
/// Enter; where the pane's screen could not be looked at then (a loaded machine), the Enter goes as
/// before, and its report says so (`boxChanged` none). Any other way it went fails the case.
/// Whether a paste's report says its Enter went, as the wire writes it (`cf_proto::panes`'s
/// `PasteReport::entered`): left out, which is true, or the JSON true. Anything else (false, a
/// word, a number, null) is no Enter that went (T-2657 finding 9).
fn said_entered(paste: &serde_json::Map<String, Value>) -> bool {
    matches!(paste.get("entered"), None | Some(Value::Bool(true)))
}

/// The oracle of the Enter that went takes only the wire's own words for it.
#[test]
fn the_entered_oracle_takes_only_the_field_left_out_or_true() {
    let report = |entered: Option<Value>| {
        let mut paste = serde_json::Map::new();
        paste.insert("enter".to_owned(), json!("cap"));
        if let Some(entered) = entered {
            paste.insert("entered".to_owned(), entered);
        }
        said_entered(&paste)
    };
    assert!(report(None));
    assert!(report(Some(json!(true))));
    for wrong in [
        json!(false),
        json!("false"),
        json!("true"),
        json!(0),
        json!(1),
        Value::Null,
    ] {
        assert!(!report(Some(wrong.clone())), "{wrong}");
    }
}

#[test]
fn an_agy_worker_stopped_for_six_seconds_is_held_for_the_person_whose_enter_sends_it_once(
) -> Outcome {
    let rig = Rig::start(
        config()
            .agy(FAKE_AGY)
            .var("FAKE_AGY_STALL_PASTE_MS", "6000"),
    )?;
    roster(&rig)?;
    let project = Project::open(&rig, "chief", json!({}))?;
    project.add_member("agy-worker")?;
    rig.tell(
        project.id(),
        "DISPATCH --tier standard Reply with exactly: AGY_SIX",
    )?;
    let answered = || -> cf_e2e::Result<bool> {
        Ok(matches!(
            project.task(1)?["state"].as_str(),
            Some("done" | "accepted" | "failed" | "paused")
        ))
    };
    // The worker's lane, held for the person in the board's words (cut short, as a lane's are).
    let mut pane = Value::Null;
    rig.wait_for("the worker to be held for the person", secs(120), || {
        let board = project.board()?;
        let held = board["lanes"].as_array().and_then(|lanes| {
            lanes.iter().find(|lane| {
                lane["activity"]["reason"].as_str().is_some_and(|said| {
                    said.starts_with(
                        "ConsensFlow pasted a message into this window and pressed no Enter",
                    )
                })
            })
        });
        if let Some(lane) = held {
            pane = lane["pane"].clone();
        }
        Ok(held.is_some() || answered()?)
    })?;
    // The worker's brief, by its message: the only task's, queued to its window as it was given it.
    let events = rig.events();
    let brief = events
        .iter()
        .find(|event| event["kind"] == "task.assigned" && event["data"]["message"].is_i64())
        .map(|event| event["data"]["message"].clone())
        .ok_or_else(|| {
            let kinds: Vec<&Value> = events.iter().map(|event| &event["kind"]).collect();
            format!("no brief was sent to the agy worker: {kinds:?}")
        })?;
    if pane.is_null() {
        // The Enter went: only where the screen could not be looked at. The brief's own hand-over
        // says so, with no look at its Enter (`boxChanged` there and null) and an Enter that went
        // as a paste with no look gets it: at the cap, or overdue.
        let handed: Vec<&Value> = events
            .iter()
            .filter(|event| event["kind"] == "delivery.handed" && event["data"]["message"] == brief)
            .collect();
        assert_eq!(handed.len(), 1, "{events:?}");
        let paste = handed[0]["data"]["paste"]
            .as_object()
            .ok_or("the brief's hand-over has no report")?;
        assert_eq!(
            paste.get("boxChanged"),
            Some(&Value::Null),
            "an Enter with a look: {paste:?}"
        );
        assert!(
            matches!(
                paste.get("enter").and_then(Value::as_str),
                Some("cap" | "overdue")
            ),
            "{paste:?}"
        );
        assert!(said_entered(paste), "{paste:?}");
    } else {
        // Held for the person after the one paste that got no Enter: nothing more was pasted.
        assert_eq!(
            pastes_with(&rig, &["task from @chief", "AGY_SIX"]),
            1,
            "one paste of the brief before the person's Enter"
        );
        rig.types(&pane, b"\r")?;
    }
    rig.wait_for("the agy worker to answer T-1", secs(120), answered)?;
    let task = project.task(1)?;
    assert!(
        matches!(task["state"].as_str(), Some("done" | "accepted")),
        "T-1: {task}\n{}\n{}",
        rig.log(),
        rig.failure_report()
    );
    let transcripts = agy_transcripts(&rig);
    assert_eq!(
        inputs_with(&transcripts, &["task from @chief", "AGY_SIX"]),
        1,
        "{transcripts:?}"
    );
    assert_eq!(
        pastes_with(&rig, &["task from @chief", "AGY_SIX"]),
        1,
        "the brief was pasted once"
    );
    rig.close()?;
    Ok(())
}
