//! A lead's window, end to end through the real daemon and pane host (the leads design,
//! step 8): a lead on the stand-in Claude Code and one on the stand-in Devin, which takes its
//! first message from a file its launch names. No person can make a lead yet, so the cases make
//! them in the ledger while the app is closed.

use std::path::PathBuf;

use cf_e2e::rig::{Project, Rig, OPEN};
use cf_ledger::{open_existing_ledger, NewLead, NewNote, Options};
use serde_json::{json, Value};

use crate::{after, devin_config, secs, session_of, Outcome};

/// The stand-in for Devin, built for these tests.
const FAKE_DEVIN: &str = env!("CARGO_BIN_EXE_fake-devin");

fn rig_config() -> cf_e2e::rig::Config {
    devin_config(FAKE_DEVIN)
}

/// A project with a chief, closed: where its home is, to add leads in, and its id.
fn closed_project() -> cf_e2e::Result<(PathBuf, PathBuf, i64)> {
    let rig = Rig::start(rig_config())?;
    let project = Project::open(&rig, "chief", json!({}))?;
    let id = project.id();
    rig.open_frame(&format!("p{id}-chief"), OPEN)?;
    rig.wait_for("the chief to be at rest", secs(60), || {
        Ok(project.lane("chief")?["activity"]["state"] == "idle")
    })?;
    let home = rig.home();
    let root = rig.close_keeping_the_root()?;
    Ok((root, home, id))
}

/// Adds a lead on each of `harnesses` (with `model`) and a note from the human to it, as the
/// ledger alone can until the page's step.
fn add_leads(home: &std::path::Path, project: i64, harnesses: &[(&str, &str)]) -> cf_e2e::Result {
    let mut ledger = open_existing_ledger(&home.join("consensflow.db"), Options::default())
        .map_err(|error| cf_e2e::Error::Daemon(error.to_string()))?;
    for (harness, model) in harnesses {
        let lead = ledger
            .add_lead(
                project,
                &NewLead {
                    harness: (*harness).to_owned(),
                    model: Some((*model).to_owned()),
                    effort: None,
                    model_name: None,
                    scope: format!("the {harness} area"),
                    own_hands: false,
                },
            )
            .map_err(|error| cf_e2e::Error::Daemon(error.to_string()))?;
        ledger
            .note(
                project,
                &NewNote {
                    from: Some("human".to_owned()),
                    to: lead.handle.clone(),
                    task: None,
                    body: format!("Reply with exactly: HELLO_{}", lead.handle),
                },
            )
            .map_err(|error| cf_e2e::Error::Daemon(error.to_string()))?;
    }
    Ok(())
}

fn resumed(root: PathBuf, id: i64) -> cf_e2e::Result<Rig> {
    let rig = Rig::start(rig_config().existing_root(root))?;
    let resumed = rig.page("project.resume", json!({ "project": id }))?;
    assert_eq!(resumed["ok"], true, "{resumed}");
    Ok(rig)
}

/// `handle`'s messages from the human, as its inbox holds them.
fn from_human(project: &Project, handle: &str, words: &str) -> cf_e2e::Result<Option<Value>> {
    Ok(project.inbox(handle)?.into_iter().find(|message| {
        message["body"]
            .as_str()
            .is_some_and(|body| body.contains(words))
    }))
}

fn received(rig: &Rig, project: &Project, handle: &str) -> cf_e2e::Result<Value> {
    let words = format!("HELLO_{handle}");
    let mut found = None;
    rig.wait_for(&format!("@{handle} to receive its note"), secs(90), || {
        found = from_human(project, handle, &words)?
            .filter(|message| message["state"] == "delivered" || message["state"] == "read");
        Ok(found.is_some())
    })?;
    Ok(found.unwrap_or_default())
}

fn state(project: &Project, handle: &str) -> cf_e2e::Result<String> {
    Ok(project.lane(handle)?["activity"]["state"]
        .as_str()
        .unwrap_or_default()
        .to_owned())
}

fn rests(rig: &Rig, project: &Project, handle: &str) -> cf_e2e::Result {
    rig.wait_for(&format!("@{handle} to be at rest"), secs(90), || {
        Ok(state(project, handle)? == "idle")
    })
}

#[test]
fn leads_on_two_harnesses_open_at_the_resume_one_launch_each_and_one_leads_exit_closes_nothing_else(
) -> Outcome {
    let (root, home, id) = closed_project()?;
    add_leads(
        &home,
        id,
        &[("claude-code", "fake-chief"), ("devin", "fake")],
    )?;
    let rig = resumed(root, id)?;
    let project = Project::new(&rig, id);
    // The chief, then each lead, are asked for; each is given its note once, Devin's in the
    // file its launch names.
    for handle in ["chief", "lead-1", "lead-2"] {
        rig.open_frame(&format!("p{id}-{handle}"), OPEN)?;
    }
    for handle in ["lead-1", "lead-2"] {
        let note = received(&rig, &project, handle)?;
        assert_eq!(note["attempts"], 1, "@{handle}: {note}");
        rests(&rig, &project, handle)?;
        let launches = rig
            .open_frames()
            .iter()
            .filter(|frame| frame["id"] == format!("p{id}-{handle}"))
            .count();
        assert_eq!(launches, 1, "one launch for @{handle}");
    }
    rests(&rig, &project, "chief")?;
    let chief_pane = project.lane("chief")?["pane"].clone();
    let devin_pane = project.lane("lead-2")?["pane"].clone();

    // The person quits lead-1's window (Control-C twice), with a job it leaves running, whose
    // output can drain late on Windows.
    let pane = project.lane("lead-1")?["pane"].clone();
    rig.types(
        &pane,
        b"\x1b[200~JOB 20 Reply with exactly: LEFT\x1b[201~\r",
    )?;
    rests(&rig, &project, "lead-1")?;
    rig.types(&pane, b"\x03")?;
    rig.types(&pane, b"\x03")?;
    rig.wait_for("lead-1's lane to show closed", secs(90), || {
        Ok(project.lane("lead-1")?["pane"].is_null())
    })?;
    assert_eq!(project.board()?["project"]["state"], "open");
    assert_eq!(project.lane("chief")?["pane"], chief_pane);
    assert_eq!(project.lane("lead-2")?["pane"], devin_pane);
    let told: Vec<String> = project
        .inbox("human")?
        .iter()
        .filter_map(|message| message["body"].as_str().map(str::to_owned))
        .filter(|body| body.starts_with("@lead-1's window closed."))
        .collect();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].ends_with("It opens again when a message is due to it."),
        "{}",
        told[0]
    );
    rig.close()?;
    Ok(())
}

#[test]
fn a_lead_comes_back_on_its_conversation_and_one_whose_record_is_empty_still_opens() -> Outcome {
    let (root, home, id) = closed_project()?;
    add_leads(
        &home,
        id,
        &[("claude-code", "fake-chief"), ("devin", "fake")],
    )?;
    let rig = resumed(root, id)?;
    let project = Project::new(&rig, id);
    for handle in ["lead-1", "lead-2"] {
        received(&rig, &project, handle)?;
        rests(&rig, &project, handle)?;
    }
    let first = rig.open_frame(&format!("p{id}-lead-1"), OPEN)?;
    let session = session_of(&first);

    // Quit and resume: lead-1 comes back on its conversation.
    let root = rig.close_keeping_the_root()?;
    let rig = resumed(root, id)?;
    let again = rig.open_frame(&format!("p{id}-lead-1"), OPEN)?;
    assert_eq!(after(&again, "--resume"), session, "{again}");
    rests(&rig, &Project::new(&rig, id), "lead-1")?;

    // Its record empty (a harness that rewrote it): the Resume opens it all the same.
    let record = PathBuf::from(rig.var("CLAUDE_CONFIG_DIR").unwrap_or_default())
        .join("projects")
        .join("integration")
        .join(format!("{session}.jsonl"));
    let root = rig.close_keeping_the_root()?;
    cf_e2e::door::write(&record, "")?;
    let rig = resumed(root, id)?;
    let project = Project::new(&rig, id);
    rig.open_frame(&format!("p{id}-lead-1"), OPEN)?;
    rig.open_frame(&format!("p{id}-lead-2"), OPEN)?;
    rests(&rig, &project, "lead-1")?;
    rests(&rig, &project, "chief")?;
    assert_eq!(project.board()?["project"]["state"], "open");
    rig.close()?;
    Ok(())
}
