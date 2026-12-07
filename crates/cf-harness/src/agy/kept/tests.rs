use std::fs;
use std::path::{Path, PathBuf};

use cf_base::env::Env;
use serde_json::{json, Value};

use super::*;
use crate::records::{Options, Reading};
use crate::shared::launch_files::{forget_launch, sweep_launches};

const SID: &str = "00000000-0000-4000-8000-0000000000a1";
const OTHER: &str = "00000000-0000-4000-8000-0000000000a2";
const A: &str = "11111111-1111-4111-8111-111111111111";
const B: &str = "22222222-2222-4222-8222-222222222222";
const BRIEF: &str = "[ConsensFlow m-12 · T-4 · task from @chief]\nCount the files.";

/// A home whose agy keeps `SID`'s transcript, and ConsensFlow's folder in it.
struct Home {
    root: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        let home = Self {
            root: tempfile::tempdir().unwrap(),
        };
        let transcript = home.transcript(SID);
        fs::create_dir_all(transcript.parent().unwrap()).unwrap();
        fs::write(&transcript, "").unwrap();
        home
    }

    fn path(&self) -> &Path {
        self.root.path()
    }

    fn env(&self) -> Env {
        let path = self.path().to_str().unwrap();
        Env::from_vars([("HOME", path), ("CONSENSFLOW_HOME", path)])
    }

    fn transcript(&self, session: &str) -> PathBuf {
        super::super::record::transcript_in(self.path(), session)
    }

    fn events(&self, launch: &str) -> PathBuf {
        self.path()
            .join("integrations/agy")
            .join(launch)
            .join("events.jsonl")
    }

    fn kept(&self, launch: &str) -> PathBuf {
        folder_in(self.path()).join(format!("{launch}.jsonl"))
    }

    /// Launch `launch`'s events file holds `lines`.
    fn launched(&self, launch: &str, lines: &[Value]) {
        let events = self.events(launch);
        fs::create_dir_all(events.parent().unwrap()).unwrap();
        let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
        fs::write(events, text).unwrap();
    }

    fn forget(&self, launch: &str) {
        forget_launch(
            self.path().to_str().unwrap(),
            &LaunchId::new(launch).unwrap(),
        )
        .unwrap();
    }

    fn kept_lines(&self, launch: &str) -> Vec<Value> {
        fs::read_to_string(self.kept(launch))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

fn event(name: &str, session: &str, input: &str, steps: Option<u64>) -> Value {
    let mut payload = json!({
        "conversationId": session, "hookEventName": name, "lastUserInput": input,
        "transcriptPath": "/nowhere/transcript_full.jsonl", "cwd": "/work/proj",
        "workspacePaths": ["/work/proj"], "modelName": "a-model", "artifactDirectoryPath": "/a",
    });
    if let Some(steps) = steps {
        payload["initialNumSteps"] = json!(steps);
    }
    if name == "Stop" {
        payload["fullyIdle"] = json!(true);
        payload["continuationActive"] = json!(false);
        payload["terminationReason"] = json!("NO_TOOL_CALL");
    }
    json!({"event": name, "payload": payload})
}

fn mark(session: &str, steps: u64) -> Value {
    json!({"event": "Resumed", "resumed": {"conversation": session, "steps": steps}})
}

fn tool(session: &str) -> Value {
    json!({"event": "PreToolUse", "payload": {"conversationId": session,
        "hookEventName": "PreToolUse", "toolInput": {"CommandLine": "cat secrets.txt"}}})
}

/// A launch's folder that goes keeps its mark and its turns' events, each under its line's
/// number, cut to what the reader reads: no tool's input, no message past its key.
#[test]
fn a_launch_that_goes_keeps_its_turns_lines_and_nothing_else() {
    let home = Home::new();
    let typed = format!("Line one.\n{}", "more words ".repeat(400));
    home.launched(
        A,
        &[
            mark(SID, 2),
            json!({"event": "SessionStart", "payload": {"conversationId": SID}}),
            event("PreInvocation", SID, BRIEF, Some(3)),
            tool(SID),
            event("PostInvocation", SID, BRIEF, Some(3)),
            event("Stop", SID, BRIEF, None),
            event("Stop", SID, &typed, None),
            json!("not an event"),
        ],
    );
    home.forget(A);
    assert!(!home.events(A).exists());
    let kept = home.kept_lines(A);
    let numbers: Vec<u64> = kept.iter().map(|l| l["line"].as_u64().unwrap()).collect();
    assert_eq!(numbers, [0, 2, 4, 5, 6]);
    assert_eq!(kept[0]["resumed"], json!({"conversation": SID, "steps": 2}));
    assert_eq!(kept[3]["payload"][KEY], json!({"header": 12}));
    assert_eq!(kept[4]["payload"][KEY], json!({"words": "Line one."}));
    assert_eq!(kept[1]["payload"]["initialNumSteps"], 3);
    let text = fs::read_to_string(home.kept(A)).unwrap();
    for gone in [
        "Count the files",
        "more words",
        "cwd",
        "workspacePaths",
        "modelName",
        "secrets",
        "lastUserInput",
    ] {
        assert!(!text.contains(gone), "{gone} is not kept: {text}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&folder_in(home.path())), 0o700);
        assert_eq!(mode(&home.kept(A)), 0o600);
    }
}

/// A launch whose hooks said nothing of a turn keeps no file, and one kept of it before goes.
#[test]
fn a_launch_with_no_turns_lines_keeps_no_file() {
    let home = Home::new();
    home.launched(A, &[tool(SID)]);
    home.forget(A);
    assert!(!home.kept(A).exists());
    assert!(
        !folder_in(home.path()).exists(),
        "no folder made for nothing"
    );
    fs::create_dir_all(folder_in(home.path())).unwrap();
    fs::write(home.kept(B), "{\"line\":0}\n").unwrap();
    fs::create_dir_all(home.events(B).parent().unwrap()).unwrap();
    home.forget(B);
    assert!(!home.kept(B).exists(), "the obsolete file went");
}

/// The kept folder is never written through a link: a launch whose turns cannot be kept stays.
#[cfg(unix)]
#[test]
fn a_kept_folder_that_is_a_link_is_not_written_through() {
    let home = Home::new();
    let elsewhere = home.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::create_dir_all(home.path().join("integrations")).unwrap();
    std::os::unix::fs::symlink(&elsewhere, folder_in(home.path())).unwrap();
    home.launched(A, &[event("Stop", SID, BRIEF, None)]);
    let home_path = home.path().to_str().unwrap().to_owned();
    assert!(forget_launch(&home_path, &LaunchId::new(A).unwrap()).is_err());
    assert!(home.events(A).exists(), "the launch stays");
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
}

fn look(home: &Home) -> crate::shared::record::reading::Record {
    let mut reader = super::super::record::reader(SID, &home.env());
    match (*reader.look(&Options::default(), 0)).clone() {
        Reading::Known(record) => record,
        other => panic!("not read: {other:?}"),
    }
}

fn transcript_of(home: &Home, rows: &[Value]) {
    let text: String = rows.iter().map(|row| format!("{row}\n")).collect();
    fs::write(home.transcript(SID), text).unwrap();
}

fn user(step: u64, words: &str) -> Value {
    json!({"step_index": step, "type": "USER_INPUT", "source": "USER_EXPLICIT",
        "status": "DONE", "content": format!("<USER_REQUEST>\n{words}\n</USER_REQUEST>")})
}

fn said(step: u64, words: &str) -> Value {
    json!({"step_index": step, "type": "PLANNER_RESPONSE", "source": "MODEL",
        "status": "DONE", "content": words})
}

/// The reader reads a gone launch's kept lines as its own: a turn that ended on its Stop is at
/// rest, one with no Stop at work, a torn line is passed over, and a Stop tied to no message keeps
/// its identity (`<launch>:<line>`), so that it is told no second time.
#[test]
fn the_reader_reads_kept_lines_as_the_launchs_own() {
    let home = Home::new();
    transcript_of(&home, &[user(0, BRIEF), said(1, "Done.")]);
    home.launched(
        A,
        &[
            event("PreInvocation", SID, BRIEF, Some(1)),
            event("Stop", SID, BRIEF, None),
        ],
    );
    assert!(!look(&home).in_flight, "with its folder");
    home.forget(A);
    assert!(!look(&home).in_flight, "with its turns kept");
    fs::remove_file(home.kept(A)).unwrap();
    assert!(look(&home).in_flight, "with neither, the turn reads as cut");

    // An unmatched Stop: the same identity before the folder goes and after.
    let home = Home::new();
    transcript_of(&home, &[user(0, BRIEF), said(1, "Working.")]);
    home.launched(
        B,
        &[
            event("PreInvocation", SID, BRIEF, Some(1)),
            event("Stop", SID, "Somebody else's words", None),
        ],
    );
    let before = look(&home).lines.unmatched_stops;
    assert_eq!(before, [format!("{B}:1")]);
    home.forget(B);
    let mut kept = fs::read_to_string(home.kept(B)).unwrap();
    kept.push_str("{\"line\": torn\n");
    fs::write(home.kept(B), kept).unwrap();
    assert_eq!(look(&home).lines.unmatched_stops, before);
}

/// A launch whose own events file is still there is read from it alone: what was kept of it
/// (a removal that kept its turns and then failed) is not read twice.
#[test]
fn a_launch_still_on_disk_is_not_read_twice() {
    let home = Home::new();
    transcript_of(
        &home,
        &[
            user(0, BRIEF),
            said(1, "Done."),
            user(2, BRIEF),
            said(3, "Again."),
        ],
    );
    home.launched(
        A,
        &[
            event("PreInvocation", SID, BRIEF, Some(1)),
            event("Stop", SID, BRIEF, None),
        ],
    );
    keep(
        &home.events(A).parent().unwrap().to_path_buf(),
        A,
        &folder_in(home.path()),
    )
    .unwrap();
    assert!(home.kept(A).exists());
    assert!(
        look(&home).in_flight,
        "one Stop ends the first turn of the message, not the second"
    );
}

/// A later launch's mark makes what earlier launches kept of its conversation history: their
/// kept files go as it is written; one that names another conversation too stays.
#[test]
fn a_later_launchs_mark_forgets_what_was_kept_of_its_conversation() {
    let home = Home::new();
    home.launched(A, &[event("Stop", SID, BRIEF, None)]);
    home.launched(
        B,
        &[
            event("Stop", SID, BRIEF, None),
            event("Stop", OTHER, BRIEF, None),
        ],
    );
    home.forget(A);
    home.forget(B);
    forget_marked(&home.env(), SID);
    assert!(!home.kept(A).exists(), "its conversation's alone");
    assert!(home.kept(B).exists(), "it names another");
}

/// At a start, what was kept of conversations agy keeps no transcript of goes, by the path its
/// events said or where agy keeps it; what was kept of one it keeps stays.
#[test]
fn a_start_forgets_what_was_kept_of_conversations_agy_no_longer_keeps() {
    let home = Home::new();
    let elsewhere = home.path().join("kit/transcript_full.jsonl");
    fs::create_dir_all(elsewhere.parent().unwrap()).unwrap();
    fs::write(&elsewhere, "").unwrap();
    let mut said_elsewhere = event("Stop", OTHER, BRIEF, None);
    said_elsewhere["payload"]["transcriptPath"] = json!(elsewhere);
    home.launched(A, &[event("Stop", SID, BRIEF, None)]);
    home.launched(B, &[said_elsewhere]);
    let root = home.path().to_str().unwrap().to_owned();
    assert_eq!(sweep_launches(&root).unwrap(), 2);
    forget_gone(&home.env());
    assert!(home.kept(A).exists(), "agy keeps its transcript");
    assert!(home.kept(B).exists(), "where its events said");
    fs::remove_file(home.transcript(SID)).unwrap();
    fs::remove_file(&elsewhere).unwrap();
    forget_gone(&home.env());
    assert!(!home.kept(A).exists());
    assert!(!home.kept(B).exists());
}
