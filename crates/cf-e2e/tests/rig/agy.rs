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

/// Every agy transcript the hooks of the launches on disk named, with what it holds now.
fn agy_transcripts(rig: &Rig) -> BTreeMap<PathBuf, String> {
    let mut found = BTreeMap::new();
    let launches = rig.home().join("integrations").join("agy");
    for launch in fs::read_dir(launches).into_iter().flatten().flatten() {
        let events = fs::read_to_string(launch.path().join("events.jsonl")).unwrap_or_default();
        for line in events.lines() {
            let Ok(event) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            if let Some(path) = event["payload"]["transcriptPath"].as_str() {
                let path = PathBuf::from(path);
                let text = fs::read_to_string(&path).unwrap_or_default();
                found.insert(path, text);
            }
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

/// An agy that stops reading for 2.5 s as its first input comes (T-2591): the paste's Enter goes at
/// the host's cap, the window printed nothing, and the message arrives all the same once it reads
/// on. The report says so, and says that is no proof of loss: the answer is one `delivery.handed`
/// event whose paste holds `cap` and no print, and the task is done.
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
    assert_eq!(paste["enter"], json!("cap"), "{paste}");
    assert_eq!(paste["printed"], json!(0), "{paste}");
    assert_eq!(paste["firstPrintMs"], serde_json::Value::Null, "{paste}");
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
