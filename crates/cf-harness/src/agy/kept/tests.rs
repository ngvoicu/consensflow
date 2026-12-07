use std::fs;
use std::path::{Path, PathBuf};

use cf_base::env::Env;
use serde_json::{json, Value};

use super::*;

/// The kept folder of the ConsensFlow folder `home`.
fn folder_in(home: &Path) -> PathBuf {
    home.join("integrations").join(FOLDER)
}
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
    let digest = super::super::record::kept_key("Line one.");
    assert_eq!(kept[4]["payload"][KEY], digest);
    assert_eq!(digest["chars"], 9);
    assert_eq!(digest["digest"].as_str().unwrap().len(), 64);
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
        "Line one",
        "transcriptPath",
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
    home.launched(B, &[tool(SID)]);
    home.forget(B);
    assert!(!home.kept(B).exists(), "the obsolete file went");
}

/// The kept folder is never written through a link; the launch's folder goes all the same, and
/// the window's close is no failure (T-2628, 2), what could not be kept said.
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
    let mut said = Vec::new();
    crate::shared::launch_files::forget_launch_noting(
        &home_path,
        &LaunchId::new(A).unwrap(),
        &mut |note| said.push(note),
    )
    .unwrap();
    assert!(!home.events(A).exists(), "the launch went");
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains(A), "{said:?}");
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
    keep(home.events(A).parent().unwrap(), A, home.path()).unwrap();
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

/// At a start, what was kept of conversations agy keeps no transcript of goes; what was kept of
/// one it keeps stays.
#[test]
fn a_start_forgets_what_was_kept_of_conversations_agy_no_longer_keeps() {
    let home = Home::new();
    home.launched(A, &[event("Stop", SID, BRIEF, None)]);
    home.launched(B, &[event("Stop", OTHER, BRIEF, None)]);
    let root = home.path().to_str().unwrap().to_owned();
    assert_eq!(sweep_launches(&root).unwrap(), 2);
    forget_gone(&home.env());
    assert!(home.kept(A).exists(), "agy keeps its transcript");
    assert!(!home.kept(B).exists(), "agy keeps none of its conversation");
    fs::remove_file(home.transcript(SID)).unwrap();
    forget_gone(&home.env());
    assert!(!home.kept(A).exists());
}

// ---- T-2628: the review's blockers ----

/// A `PermissionsExt` mode set on `path`, put back by its owner at the end of a test.
#[cfg(unix)]
fn chmod(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

/// A launch kept, with its folder gone: its events are `lines`.
fn kept_launch(home: &Home, launch: &str, lines: &[Value]) {
    home.launched(launch, lines);
    home.forget(launch);
    assert!(home.kept(launch).exists(), "{launch} was kept");
}

/// 1: a kept folder that is a link is read through by nothing, and nothing is taken out of the
/// folder it leads to, by either pruner.
#[cfg(unix)]
#[test]
fn a_kept_folder_that_is_a_link_is_never_read_or_pruned_through() {
    let home = Home::new();
    let elsewhere = home.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    transcript_of(&home, &[user(0, BRIEF), said(1, "Done.")]);
    let lines = format!(
        "{}\n",
        json!({"line": 1, "event": "Stop", "payload": {"conversationId": SID, KEY: {"header": 12}}})
    );
    fs::write(elsewhere.join(format!("{A}.jsonl")), &lines).unwrap();
    fs::write(elsewhere.join(format!("{B}.jsonl.partial")), "x").unwrap();
    fs::create_dir_all(home.path().join("integrations")).unwrap();
    std::os::unix::fs::symlink(&elsewhere, folder_in(home.path())).unwrap();
    assert!(look(&home).in_flight, "a Stop through a link is not read");
    forget_marked(&home.env(), SID);
    fs::remove_file(home.transcript(SID)).unwrap();
    forget_gone(&home.env());
    assert!(elsewhere.join(format!("{A}.jsonl")).exists());
    assert!(elsewhere.join(format!("{B}.jsonl.partial")).exists());
}

/// 1: a save writes no file through a link: not a partial left where an earlier save wrote one,
/// nor the kept file itself.
#[cfg(unix)]
#[test]
fn a_save_writes_through_no_link_at_the_partial_or_the_kept_file() {
    let home = Home::new();
    let outside = home.path().join("outside.txt");
    fs::write(&outside, "untouched").unwrap();
    fs::create_dir_all(folder_in(home.path())).unwrap();
    std::os::unix::fs::symlink(
        &outside,
        folder_in(home.path()).join(format!("{A}.jsonl.partial")),
    )
    .unwrap();
    std::os::unix::fs::symlink(&outside, home.kept(B)).unwrap();
    for launch in [A, B] {
        home.launched(launch, &[event("Stop", SID, BRIEF, None)]);
        home.forget(launch);
    }
    assert_eq!(fs::read_to_string(&outside).unwrap(), "untouched");
    assert!(
        fs::symlink_metadata(home.kept(B))
            .unwrap()
            .file_type()
            .is_symlink(),
        "a kept file that is a link is not replaced"
    );
    assert!(home.kept(A).is_file(), "A was kept beside the stray link");
    let left: Vec<String> = fs::read_dir(folder_in(home.path()))
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| {
            name.ends_with(".partial") && !name.starts_with(&format!("{A}.jsonl.partial"))
        })
        .collect();
    assert!(left.is_empty(), "no partial of a save is left: {left:?}");
}

/// 2: a kept folder that is a link, or one that cannot be written, never stops a start's sweep:
/// the launches go all the same.
#[cfg(unix)]
#[test]
fn a_kept_folder_that_cannot_be_written_never_stops_a_sweep() {
    for linked in [true, false] {
        let home = Home::new();
        let elsewhere = home.path().join("elsewhere");
        fs::create_dir_all(&elsewhere).unwrap();
        fs::create_dir_all(home.path().join("integrations")).unwrap();
        if linked {
            std::os::unix::fs::symlink(&elsewhere, folder_in(home.path())).unwrap();
        } else {
            fs::create_dir_all(folder_in(home.path())).unwrap();
            chmod(&folder_in(home.path()), 0o500);
        }
        home.launched(A, &[event("Stop", SID, BRIEF, None)]);
        let root = home.path().to_str().unwrap().to_owned();
        let swept = sweep_launches(&root);
        if !linked {
            chmod(&folder_in(home.path()), 0o700);
        }
        assert_eq!(swept.unwrap(), 1, "linked: {linked}");
        assert!(!home.events(A).exists(), "linked: {linked}");
        assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
    }
}

/// 3: a line torn inside a character is passed over alone, in a launch's events and in a kept
/// file: every whole line before and after it is kept and read.
#[test]
fn a_line_torn_inside_a_character_is_passed_over_alone() {
    let home = Home::new();
    transcript_of(&home, &[user(0, BRIEF), said(1, "Done.")]);
    home.launched(A, &[event("PreInvocation", SID, BRIEF, Some(1))]);
    let mut events = fs::read(home.events(A)).unwrap();
    events.extend_from_slice(&[0xE2, 0x82, b'\n']);
    events.extend_from_slice(format!("{}\n", event("Stop", SID, BRIEF, None)).as_bytes());
    events.extend_from_slice(&[b'{', 0xE2, 0x82]);
    fs::write(home.events(A), &events).unwrap();
    assert!(
        !look(&home).in_flight,
        "the live file is read past the torn line"
    );
    let root = home.path().to_str().unwrap().to_owned();
    assert_eq!(sweep_launches(&root).unwrap(), 1);
    let numbers: Vec<u64> = home
        .kept_lines(A)
        .iter()
        .map(|line| line["line"].as_u64().unwrap())
        .collect();
    assert_eq!(numbers, [0, 2], "the Stop keeps its line's number");
    assert!(!look(&home).in_flight, "kept");
    let mut kept = fs::read(home.kept(A)).unwrap();
    kept.extend_from_slice(&[0xE2, 0x82, b'\n']);
    fs::write(home.kept(A), &kept).unwrap();
    assert!(
        !look(&home).in_flight,
        "a torn kept line is passed over alone"
    );
}

/// 4: a launch whose folder holds no events file (forgotten twice, or swept with only the role
/// folder its hook made again) leaves what was kept of it as it is.
#[test]
fn a_launch_with_no_events_file_leaves_what_was_kept_of_it() {
    let home = Home::new();
    transcript_of(&home, &[user(0, BRIEF), said(1, "Done.")]);
    kept_launch(&home, A, &[event("Stop", SID, BRIEF, None)]);
    home.forget(A);
    assert!(home.kept(A).exists(), "forgotten twice");
    fs::create_dir_all(home.path().join("integrations/agy").join(A).join("role")).unwrap();
    let root = home.path().to_str().unwrap().to_owned();
    assert_eq!(sweep_launches(&root).unwrap(), 1);
    assert!(home.kept(A).exists(), "swept with only its role folder");
    assert!(!look(&home).in_flight);
}

/// 5: two people's lines that begin with the same 1,024 characters and more, the first ended by
/// its Stop and the second at work: the second is at work while the window is open, after its
/// close and after a start's sweep. A kept Stop holds no words of the line.
#[test]
fn two_lines_alike_past_a_thousand_characters_are_two_turns_after_a_close() {
    let shared = "é".repeat(1024);
    let first = format!("{shared}A and more");
    let second = format!("{shared}B and more");
    for at_a_start in [false, true] {
        let home = Home::new();
        transcript_of(
            &home,
            &[
                user(0, &first),
                said(1, "One."),
                user(2, &second),
                said(3, "Working."),
            ],
        );
        home.launched(
            A,
            &[
                event("PreInvocation", SID, &first, Some(1)),
                event("Stop", SID, &first, None),
                event("PreInvocation", SID, &second, Some(3)),
            ],
        );
        assert!(look(&home).in_flight, "live");
        if at_a_start {
            sweep_launches(home.path().to_str().unwrap()).unwrap();
        } else {
            home.forget(A);
        }
        assert!(look(&home).in_flight, "kept, at a start: {at_a_start}");
        let text = fs::read_to_string(home.kept(A)).unwrap();
        assert!(!text.contains("éé"), "{text}");
    }
    // The second ended by its Stop and the first at work: the Stop is the second's after the
    // close too, never taken by the first, which its first 1,024 characters begin.
    let home = Home::new();
    transcript_of(
        &home,
        &[
            user(0, &first),
            said(1, "Working."),
            user(2, &second),
            said(3, "Two."),
        ],
    );
    home.launched(
        A,
        &[
            event("PreInvocation", SID, &first, Some(1)),
            event("PreInvocation", SID, &second, Some(3)),
            event("Stop", SID, &second, None),
        ],
    );
    let live = said_of(&home);
    assert!(!live.0, "live: {live:?}");
    home.forget(A);
    assert_eq!(said_of(&home), live, "kept");
}

/// 6: two launches marked at the same step: the live one alone speaks, and an earlier one's
/// Stop ends no turn of it.
#[test]
fn of_two_launches_marked_at_one_step_the_live_one_alone_speaks() {
    let home = Home::new();
    let typed = "Go on.";
    transcript_of(
        &home,
        &[
            user(0, BRIEF),
            said(1, "Done."),
            user(2, typed),
            said(3, "Going."),
        ],
    );
    kept_launch(&home, B, &[mark(SID, 2), event("Stop", SID, typed, None)]);
    home.launched(
        A,
        &[mark(SID, 2), event("PreInvocation", SID, typed, Some(3))],
    );
    assert!(look(&home).in_flight);
}

/// 8: what is kept of each line is what the reader reads of it and nothing else: a mark its
/// conversation and step, an invocation its conversation and step count, a Stop that ends a
/// turn its conversation and its message's key. A Stop that ends none is not kept.
#[test]
fn a_kept_line_holds_only_what_the_reader_reads() {
    let home = Home::new();
    let mut goes_on = event("Stop", SID, BRIEF, None);
    goes_on["payload"]["fullyIdle"] = json!(false);
    let mut resumed = mark(SID, 2);
    resumed["resumed"]["extra"] = json!("x");
    home.launched(
        A,
        &[
            resumed,
            event("PreInvocation", SID, BRIEF, Some(3)),
            goes_on,
            event("Stop", SID, BRIEF, None),
        ],
    );
    home.forget(A);
    let kept = home.kept_lines(A);
    let keys = |value: &Value| -> Vec<String> {
        let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        keys
    };
    assert_eq!(kept.len(), 3, "{kept:?}");
    assert_eq!(keys(&kept[0]["resumed"]), ["conversation", "steps"]);
    assert_eq!(
        keys(&kept[1]["payload"]),
        ["conversationId", "initialNumSteps"]
    );
    assert_eq!(keys(&kept[2]["payload"]), ["conversationId", KEY]);
    assert_eq!(kept[2]["line"], 3);
}

/// 8: a transcript a hook named outside agy's own folder of the home is never read nor counted
/// as kept; a transcript that cannot be looked at is kept, only one known gone goes.
#[cfg(unix)]
#[test]
fn only_a_transcript_known_gone_forgets_what_was_kept() {
    let home = Home::new();
    let outside = home.path().join("kit/transcript_full.jsonl");
    fs::create_dir_all(outside.parent().unwrap()).unwrap();
    fs::write(&outside, "").unwrap();
    let mut said_outside = event("Stop", OTHER, BRIEF, None);
    said_outside["payload"]["transcriptPath"] = json!(outside);
    kept_launch(&home, B, &[said_outside]);
    kept_launch(&home, A, &[event("Stop", SID, BRIEF, None)]);
    let brain = home.transcript(SID);
    let folder = brain.parent().unwrap().parent().unwrap().parent().unwrap();
    chmod(folder, 0o000);
    forget_gone(&home.env());
    chmod(folder, 0o700);
    assert!(
        home.kept(A).exists(),
        "a transcript that cannot be looked at is not gone"
    );
    assert!(
        !home.kept(B).exists(),
        "a transcript outside agy's folder is none"
    );
}

/// 10: a partial a save left when it was cut goes at a start.
#[test]
fn a_partial_a_cut_save_left_goes_at_a_start() {
    let home = Home::new();
    fs::create_dir_all(folder_in(home.path())).unwrap();
    let stale = folder_in(home.path()).join(format!("{A}.jsonl.77.0.partial"));
    fs::write(&stale, "half").unwrap();
    forget_gone(&home.env());
    assert!(!stale.exists());
}

/// 7: what a later launch's mark forgets is no way to the transcript: the conversation is still
/// kept after the mark, and after a start.
#[test]
fn the_transcript_is_kept_after_the_mark_forgot_the_earlier_launch() {
    let home = Home::new();
    transcript_of(&home, &[user(0, BRIEF), said(1, "Done.")]);
    kept_launch(&home, A, &[event("Stop", SID, BRIEF, None)]);
    forget_marked(&home.env(), SID);
    assert!(!home.kept(A).exists());
    let env = home.env();
    assert_eq!(super::super::record::transcript_kept(&env, SID), Ok(true));
    forget_gone(&env);
    assert_eq!(super::super::record::transcript_kept(&env, SID), Ok(true));
}

// ---- T-2637: the wrap-up of T-2628 and T-2634 ----

/// What a look says of a conversation's turns: whether it is at work, and which answers are
/// complete.
fn said_of(home: &Home) -> (bool, Vec<bool>) {
    let record = look(home);
    let complete = record.items.iter().map(|item| item.complete).collect();
    (record.in_flight, complete)
}

/// A child agent's invocation (its root another conversation) sets no history once kept: what
/// the reader reads after the save is what it read before.
#[test]
fn a_child_agents_invocation_sets_no_history_once_kept() {
    let home = Home::new();
    transcript_of(&home, &[user(0, BRIEF), said(1, "Done.")]);
    let mut child = event("PreInvocation", SID, BRIEF, Some(5));
    child["payload"]["rootConversationId"] = json!(OTHER);
    home.launched(A, &[child, event("Stop", SID, BRIEF, None)]);
    let live = said_of(&home);
    assert_eq!(live, (false, vec![true, true]), "its Stop ends the turn");
    home.forget(A);
    assert_eq!(said_of(&home), live, "kept: no boundary");
}

/// A kept file that names no conversation is known of none: a start keeps it.
#[test]
fn a_kept_file_that_names_no_conversation_stays_at_a_start() {
    let home = Home::new();
    kept_launch(&home, A, &[event("Stop", "", BRIEF, None)]);
    forget_gone(&home.env());
    assert!(home.kept(A).exists());
}

/// Only a transcript not found forgets what was kept: one reached through a link, one that is no
/// file, or a conversation whose id is no plain name is not known gone.
#[cfg(unix)]
#[test]
fn a_transcript_not_found_alone_forgets_what_was_kept() {
    // The conversation's brain folder a link.
    let home = Home::new();
    kept_launch(&home, A, &[event("Stop", SID, BRIEF, None)]);
    let transcript = home.transcript(SID);
    let brain = transcript
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let elsewhere = home.path().join("elsewhere");
    fs::rename(brain, &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, brain).unwrap();
    forget_gone(&home.env());
    assert!(home.kept(A).exists(), "a link is not gone");

    // The transcript a folder, not a file.
    let home = Home::new();
    kept_launch(&home, A, &[event("Stop", SID, BRIEF, None)]);
    fs::remove_file(home.transcript(SID)).unwrap();
    fs::create_dir(home.transcript(SID)).unwrap();
    forget_gone(&home.env());
    assert!(home.kept(A).exists(), "no file is not gone");

    // An id that is no plain name.
    let home = Home::new();
    kept_launch(&home, A, &[event("Stop", "../x", BRIEF, None)]);
    forget_gone(&home.env());
    assert!(home.kept(A).exists(), "no plain name is not gone");

    // Not found: it goes.
    fs::remove_file(home.transcript(SID)).unwrap();
    kept_launch(&home, B, &[event("Stop", SID, BRIEF, None)]);
    forget_gone(&home.env());
    assert!(!home.kept(B).exists(), "not found is gone");
}

/// Each Stop ends one turn at most: the Stop of `fix foo` ends its turn, and a later turn of
/// `fix foo bar`, which its copy is the beginning of, is at work with none of its own, while the
/// window is open and after its close.
#[test]
fn a_stop_ends_one_turn_never_also_a_later_one_its_copy_begins() {
    let home = Home::new();
    transcript_of(
        &home,
        &[
            user(0, "fix foo"),
            said(1, "Fixed."),
            user(2, "fix foo bar"),
            said(3, "Working."),
        ],
    );
    home.launched(
        A,
        &[
            event("PreInvocation", SID, "fix foo", Some(1)),
            event("Stop", SID, "fix foo", None),
            event("PreInvocation", SID, "fix foo bar", Some(3)),
        ],
    );
    assert!(look(&home).in_flight, "live: the second turn is cut");
    home.forget(A);
    assert!(look(&home).in_flight, "kept: the second turn is cut");
}

/// A save whose partial's name was taken already writes nothing there and takes nothing away.
#[test]
fn a_save_never_removes_a_partial_it_did_not_make() {
    let home = Home::new();
    fs::create_dir_all(folder_in(home.path())).unwrap();
    let file = folder_in(home.path()).join(format!("{A}.jsonl"));
    let partial = folder_in(home.path()).join(format!("{A}.jsonl.1.0.partial"));
    fs::write(&partial, "someone's").unwrap();
    assert!(put_in_place_through(&file, &partial, b"mine\n").is_err());
    assert_eq!(fs::read_to_string(&partial).unwrap(), "someone's");
    assert!(!file.exists());
}
