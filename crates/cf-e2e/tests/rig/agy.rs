//! agy's windows against the stand-in (`fake-agy`, T-1861): a worker on agy takes a task and
//! answers it through the product's own adapter (its role folder and hooks, the conversation its
//! SessionStart hook names, its transcript read by the daemon), and an agy chief runs `cf` in its
//! shell. What the stand-in cannot say is agy's own: the real thing is `cargo xtask live agy`.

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
