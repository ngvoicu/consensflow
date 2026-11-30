//! agy's windows against the stand-in (`fake-agy`, T-1861): a worker on agy takes a task and
//! answers it through the product's own adapter (its role folder and hooks, the conversation its
//! SessionStart hook names, its transcript read by the daemon), and an agy chief runs `cf` in its
//! shell. What the stand-in cannot say is agy's own: the real thing is the live kit's, which has no agy seat yet (K3, T-1887).

// agy is offered on neither platform yet (`Harness::unavailable`); the stand-in's variable lifts
// the gate for these cases on the Mac. Nothing of agy has run on Windows, so the cases stay off
// there; the gate's own case is in cf-harness (`agy_is_offered_on_neither_platform_until_its_live_check_passes`),
// which Windows CI runs.
#![cfg(not(windows))]

use cf_e2e::rig::{Project, Rig};
use serde_json::json;

use crate::{config, secs, Outcome};

/// The stand-in for agy, built for these tests.
const FAKE_AGY: &str = env!("CARGO_BIN_EXE_fake-agy");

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
    rig.close()?;
    Ok(())
}
