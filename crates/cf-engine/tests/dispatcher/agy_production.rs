//! agy's production adapter under the real dispatcher and ledger (T-1903's reproductions, rebuilt,
//! T-1906): agy's own record decides, and the screen decides nothing about a turn. A turn of a
//! task begins only where the record holds the board's message, ends only on agy's own end (its
//! Stop hook, or the record's interruption), and its result is that turn's last assistant message;
//! a delivery is one paste and one Enter, never again; the opening exchange the window starts on
//! is never a task's turn.

use std::cell::RefCell;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use cf_engine::testing::{Context, START_MS};
use cf_harness::seams::Time;
use serde_json::{json, Value};

const RULE: &str = "────────────────────────────────────────────────────────";
const FOOT: &str = "? for shortcutsauto · GPT-OSS 120B (Medium)";
const SID: &str = "00000000-0000-4000-8000-000000000009";
const OPENING: &str = "This window was opened by ConsensFlow. Reply with exactly the word: ready";

/// The rows of agy's screen with `body` in its box.
fn rows(body: &str) -> Vec<String> {
    let mut out = vec![RULE.to_owned()];
    for (i, line) in body.split('\n').enumerate() {
        out.push(format!("{}{}", if i == 0 { "> " } else { "  " }, line));
    }
    out.extend([RULE.to_owned(), FOOT.to_owned()]);
    let first = out.len().saturating_sub(cf_proto::panes::BOTTOM_LINES);
    out[first..].to_vec()
}

fn snap(c: &Context, drawn: Vec<String>) {
    let tail = cf_proto::panes::word_tail(drawn.clone(), cf_proto::panes::TAIL_LINES);
    c.host.set_snapshot(json!({
        "bottom": drawn, "tail": tail, "typed": 0, "unsent": false, "pasteInFlight": false,
        "quietMs": 60000, "screenQuietMs": 60000
    }));
}

fn append(file: &Path, row: &Value) {
    writeln!(
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(file)
            .unwrap(),
        "{row}"
    )
    .unwrap();
}

/// Where agy keeps conversation `session`'s transcript in the home `root`: the one place the
/// reader looks (T-2628, 7 and 8).
fn brain(root: &Path, session: &str) -> PathBuf {
    root.join(".gemini/antigravity-cli/brain")
        .join(session)
        .join(".system_generated/logs/transcript_full.jsonl")
}

/// An agy home: the conversation's transcript, and the file its hooks write.
struct Home {
    transcript: PathBuf,
    events: PathBuf,
    // Last: a temporary folder is removed after the fields that hold files in it.
    root: tempfile::TempDir,
}

impl Home {
    /// The launch numbered `launch` has its hook say the window shows `SID`, whose record holds
    /// the opening exchange the window starts on and agy's Stop for it.
    fn opened(launch: usize) -> Self {
        let root = tempfile::tempdir().unwrap();
        let transcript = brain(root.path(), SID);
        fs::create_dir_all(transcript.parent().unwrap()).unwrap();
        let events = Context::agy_events(root.path(), launch);
        fs::create_dir_all(events.parent().unwrap()).unwrap();
        fs::write(&transcript, "").unwrap();
        fs::write(&events, "").unwrap();
        let home = Self {
            transcript,
            events,
            root,
        };
        home.hook("SessionStart", OPENING);
        home.user(0, OPENING);
        home.say(1, "ready");
        home.hook("Stop", OPENING);
        home
    }

    /// The launch numbered `launch` opens on no conversation: agy has written nothing yet, and
    /// makes the conversation `SID` at its first message (T-2606).
    fn empty(launch: usize) -> Self {
        let root = tempfile::tempdir().unwrap();
        // Where agy keeps it under its home (the stand-in's `HOME` is the root): a resume
        // finds it there once the launch that named it is gone.
        let transcript = brain(root.path(), SID);
        fs::create_dir_all(transcript.parent().unwrap()).unwrap();
        let events = Context::agy_events(root.path(), launch);
        Self {
            transcript,
            events,
            root,
        }
    }

    /// agy's first message of a fresh window: it makes `SID`, its SessionStart carrying the
    /// message, and the message is its first step.
    fn first_message(&self, text: &str) {
        self.hook("SessionStart", text);
        self.user(0, text);
        self.invoked("PreInvocation", 1, text);
    }

    /// An invocation event of `SID`, begun when its transcript held `steps` steps.
    fn invoked(&self, event: &str, steps: u64, input: &str) {
        let payload = json!({
            "conversationId": SID, "transcriptPath": self.transcript, "lastUserInput": input,
            "hookEventName": event, "initialNumSteps": steps,
        });
        append(&self.events, &json!({"event": event, "payload": payload}));
    }

    fn path(&self) -> &Path {
        self.root.path()
    }

    fn hook(&self, event: &str, input: &str) {
        let mut payload = json!({
            "conversationId": SID, "transcriptPath": self.transcript, "lastUserInput": input,
            "hookEventName": event,
        });
        if event == "Stop" {
            payload["fullyIdle"] = json!(true);
            payload["continuationActive"] = json!(false);
            payload["terminationReason"] = json!("NO_TOOL_CALL");
        }
        append(&self.events, &json!({"event": event, "payload": payload}));
    }

    fn user(&self, step: usize, text: &str) {
        append(
            &self.transcript,
            &json!({"step_index": step, "source": "USER_EXPLICIT", "type": "USER_INPUT",
                "status": "DONE", "content": format!("<USER_REQUEST>\n{text}\n</USER_REQUEST>")}),
        );
    }

    fn say(&self, step: usize, content: &str) {
        append(
            &self.transcript,
            &json!({"step_index": step, "type": "PLANNER_RESPONSE", "source": "MODEL",
                "status": "DONE", "content": content}),
        );
    }
}

fn engine(home: &Home) -> Context {
    let mut c = Context::new();
    c.with_production_agy(home.path());
    c
}

fn pastes_of(c: &Context) -> Rc<RefCell<Vec<String>>> {
    let pastes = Rc::new(RefCell::new(Vec::<String>::new()));
    let wrote = Rc::clone(&pastes);
    *c.host.on_request.borrow_mut() = Some(Rc::new(move |op, body| {
        if op == "pane.write_paste" {
            wrote
                .borrow_mut()
                .push(body["body"].as_str().unwrap().to_owned());
        }
    }));
    pastes
}

fn enters(c: &Context) -> usize {
    c.host
        .inputs()
        .iter()
        .filter(|body| body["bytes"] == json!([13]))
        .count()
}

fn passes(c: &Context, times: usize) {
    for _ in 0..times {
        c.pass().unwrap();
    }
}

fn agy_chief(c: &Context, directory: &Path) -> i64 {
    c.open_project(json!({"directory": directory, "name": "agy-chief",
        "chief": {"harness": "agy", "model": "gpt-oss-120b-medium"}, "staff": []}))
        .unwrap()
        .unwrap()
        .id
}

#[test]
fn field_a_held_task_note_to_the_chief_does_not_recommend_cancelling_the_workers_task() {
    let home = Home::opened(1);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = agy_chief(&c, home.path());
    passes(&c, 3);
    let task = c.pool_task(project, "worker", "work");
    let note = c
        .ledger
        .borrow_mut()
        .note(
            project,
            &cf_ledger::NewNote {
                from: None,
                to: "chief".to_owned(),
                task: Some(task.task.number),
                body: "A worker's note".to_owned(),
            },
        )
        .unwrap();
    passes(&c, 3);
    assert_eq!(c.message(note.id).state, "delivering");
    c.advance(200_000);
    passes(&c, 4);
    let told: Vec<_> = c
        .inbox(c.id(project, "human"))
        .into_iter()
        .filter(|m| m.body.contains(&format!("m-{}", note.id)))
        .collect();
    assert_eq!(told.len(), 1);
    assert!(!told[0].body.contains("cf task cancel"), "{}", told[0].body);
    assert!(told[0].body.contains("cf inbox read"), "{}", told[0].body);
}

#[test]
fn field_reading_a_held_note_unblocks_the_chiefs_queue_without_proving_the_paste() {
    let home = Home::opened(1);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = agy_chief(&c, home.path());
    passes(&c, 3);
    let pastes = pastes_of(&c);
    let first = c.note_from_consensflow(project, "chief", "first note");
    passes(&c, 3);
    let chief = c.id(project, "chief");
    let cf = cf_proto::cf_word::CfWord::bare();
    c.ledger
        .borrow_mut()
        .receive_read(chief, &[first.id], cf_ledger::Read::Inbox, &cf)
        .unwrap();
    assert_eq!(
        c.message(first.id).state,
        "delivering",
        "an early read cannot settle a normal handoff"
    );
    c.advance(200_000);
    passes(&c, 4);
    let second = c.note_from_consensflow(project, "chief", "second note");
    assert_eq!(c.message(second.id).state, "queued");
    c.ledger
        .borrow_mut()
        .receive_read(chief, &[first.id], cf_ledger::Read::Inbox, &cf)
        .unwrap();
    assert_eq!(c.message(first.id).state, "read");
    assert_eq!(c.message(first.id).receipt["read"], "inbox");
    passes(&c, 4);
    assert_eq!(pastes.borrow().len(), 2, "the next note goes once");
    assert_eq!(c.message(second.id).state, "delivering");
    let first_paste = pastes.borrow()[0].clone();
    home.user(2, &first_paste);
    passes(&c, 3);
    assert_eq!(c.message(first.id).receipt, json!({"read": "inbox"}));
    assert_eq!(c.message(second.id).state, "delivering");
}

#[test]
fn field_a_completed_handoff_read_does_not_depend_on_a_later_pane_snapshot() {
    let home = Home::opened(1);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = agy_chief(&c, home.path());
    passes(&c, 3);
    let first = c.note_from_consensflow(project, "chief", "first note");
    passes(&c, 3);
    c.host.set_snapshot(json!({"ok": false}));
    c.advance(200_000);
    passes(&c, 4);
    let chief = c.id(project, "chief");
    c.ledger
        .borrow_mut()
        .receive_read(
            chief,
            &[first.id],
            cf_ledger::Read::Inbox,
            &cf_proto::cf_word::CfWord::bare(),
        )
        .unwrap();
    assert_eq!(c.message(first.id).state, "read");
}

/// The pane host says how a paste went (T-2591): the Enter at the cap and nothing printed after
/// it. A hand-over the record never shows says so in the trace, the ledger and the warning, and
/// one look at the window after the arrival limit writes nothing to it: one paste, one Enter.
#[test]
fn a_hand_over_nothing_echoed_is_traced_and_told_with_its_cause() {
    use cf_proto::panes::EnterReason;
    use cf_proto::trace::{Traced, WindowEvent};

    let home = Home::opened(1);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = agy_chief(&c, home.path());
    passes(&c, 3);
    let pastes = pastes_of(&c);
    let report = json!({
        "bytes": 603, "enter": "cap", "waitedMs": 2003, "pendingMs": 0,
        "printedWhileWritten": 0, "printed": 0, "firstPrintMs": null, "quietMs": 2003,
        "boxChanged": false, "read": 1000
    });
    *c.host.paste_report.borrow_mut() = Some(report.clone());
    let first = c.note_from_consensflow(project, "chief", "first note");
    passes(&c, 3);
    let pasted: Vec<_> = c
        .trace
        .lines
        .borrow()
        .iter()
        .filter_map(|line| match &line.what {
            Traced::Window {
                event: WindowEvent::Pasted { message, paste },
                ..
            } => Some((*message, *paste)),
            _ => None,
        })
        .collect();
    assert_eq!(pasted.len(), 1, "{pasted:?}");
    assert_eq!(pasted[0].0, first.id);
    assert_eq!(pasted[0].1.enter, EnterReason::Cap);
    assert_eq!(pasted[0].1.printed, 0);
    // The ledger keeps it in the hand-over's event, which still says the message.
    let handed: Value = serde_json::from_str(
        &c.ledger
            .borrow()
            .sqlite()
            .query_row(
                "SELECT data FROM event WHERE kind = 'delivery.handed'",
                [],
                |row| row.get::<_, String>(0),
            )
            .unwrap(),
    )
    .unwrap();
    assert_eq!(handed["message"], json!(first.id));
    assert_eq!(handed["paste"], report);
    assert!(c.ledger.borrow().handed_once(first.id).unwrap());
    // Past the arrival limit the one look is taken: the window printed nothing since.
    c.host
        .set_snapshot(json!({"bottom": rows(""), "typed": 0, "unsent": false,
        "pasteInFlight": false, "quietMs": 90000, "screenQuietMs": 90000,
        "outputQuietMs": 90000, "outputRead": 1000, "pasteQuietMs": 80000}));
    let asked = c.host.requests().len();
    c.advance(70_000);
    passes(&c, 4);
    let unseen: Vec<_> = c
        .trace
        .lines
        .borrow()
        .iter()
        .filter_map(|line| match &line.what {
            Traced::Window {
                event: event @ WindowEvent::Unseen { .. },
                ..
            } => Some(event.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(unseen.len(), 1, "{unseen:?}");
    let WindowEvent::Unseen {
        message,
        printed_since,
        output_quiet_ms,
        paste_quiet_ms,
        box_shown,
        ..
    } = &unseen[0]
    else {
        unreachable!()
    };
    assert_eq!(*message, first.id);
    assert_eq!(*printed_since, Some(0));
    assert_eq!(*output_quiet_ms, Some(90_000));
    assert_eq!(*paste_quiet_ms, Some(80_000));
    assert_eq!(*box_shown, Some(true));
    let warned = c.log.warnings.borrow().clone();
    assert!(
        warned.iter().any(|line| {
            line.contains(&format!("m-{} was handed over once", first.id))
                && line.ends_with(
                    "(Enter at the cap; the window printed nothing during or after the paste)",
                )
        }),
        "{warned:?}"
    );
    assert!(
        warned.iter().any(|line| line
            == &format!(
                "m-{}'s window, looked at once: nothing since the paste",
                first.id
            )),
        "{warned:?}"
    );
    // One snapshot after the hand-over's, and no other.
    let snapshots = c.host.requests()[asked..]
        .iter()
        .filter(|(op, _)| op == "pane.snapshot")
        .count();
    assert_eq!(snapshots, 1, "exactly the one look at the window");
    // The look writes nothing to the window: only snapshots after the hand-over.
    let later: Vec<String> = c.host.requests()[asked..]
        .iter()
        .map(|(op, _)| op.clone())
        .filter(|op| op == "pane.write_paste" || op == "pane.input" || op == "pane.enter")
        .collect();
    assert!(later.is_empty(), "{later:?}");
    assert_eq!(pastes.borrow().len(), 1);
    assert_eq!(enters(&c), 0);
}

/// T-2630: the one look made past the arrival limit says whether the box shows on the screen it
/// reads then, not on the screen that licensed the paste: a box at rest at the paste and gone 60 s
/// later is `boxShown: false`, and a look the host answers behind its output says nothing of it.
#[test]
fn the_one_look_after_an_unseen_hand_over_reads_the_box_on_its_own_screen() {
    use cf_proto::trace::{Traced, WindowEvent};

    let shown_at_the_look = |later: Value| {
        let home = Home::opened(1);
        let c = engine(&home);
        snap(&c, rows(""));
        let project = agy_chief(&c, home.path());
        passes(&c, 3);
        *c.host.paste_report.borrow_mut() = Some(json!({
            "bytes": 603, "enter": "cap", "waitedMs": 2003, "pendingMs": 0,
            "printedWhileWritten": 0, "printed": 0, "firstPrintMs": null, "quietMs": 2003,
            "boxChanged": false, "read": 1000
        }));
        let first = c.note_from_consensflow(project, "chief", "first note");
        passes(&c, 3);
        let begun: Value = serde_json::from_str(
            &c.ledger
                .borrow()
                .sqlite()
                .query_row(
                    "SELECT data FROM event WHERE kind = 'delivery.begun'",
                    [],
                    |row| row.get::<_, String>(0),
                )
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            begun["look"]["boxShown"],
            json!(true),
            "the box licensed it"
        );
        c.host.set_snapshot(later);
        c.advance(70_000);
        passes(&c, 4);
        let unseen: Vec<Option<bool>> = c
            .trace
            .lines
            .borrow()
            .iter()
            .filter_map(|line| match &line.what {
                Traced::Window {
                    event:
                        WindowEvent::Unseen {
                            message, box_shown, ..
                        },
                    ..
                } if *message == first.id => Some(*box_shown),
                _ => None,
            })
            .collect();
        assert_eq!(unseen.len(), 1, "{unseen:?}");
        unseen[0]
    };
    let quiet = json!({"typed": 0, "unsent": false, "pasteInFlight": false, "quietMs": 90000,
        "screenQuietMs": 90000, "outputQuietMs": 90000, "pasteQuietMs": 80000});
    let with = |extra: Value| {
        let mut snapshot = quiet.clone();
        snapshot
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        snapshot
    };
    assert_eq!(
        shown_at_the_look(with(json!({"bottom": rows(""), "outputRead": 1000}))),
        Some(true),
        "the box at rest still"
    );
    assert_eq!(
        shown_at_the_look(with(
            json!({"bottom": ["Reading the files.", "", "Thinking…"], "outputRead": 1000})
        )),
        Some(false),
        "the box is gone from the screen"
    );
    assert_eq!(
        shown_at_the_look(with(json!({"bottom": rows(""), "outputRead": 1200,
            "outputDrawn": 1100}))),
        None,
        "a screen behind its output says nothing of the box"
    );
}

/// The one look is traced for a host older than the report too, with what the look alone says;
/// and it is made off the participant's step: a snapshot that never answers holds no delivery.
#[test]
fn an_older_hosts_hand_over_is_looked_at_once_and_a_stalled_look_holds_nothing() {
    use cf_proto::trace::{Traced, WindowEvent};

    let home = Home::opened(1);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = agy_chief(&c, home.path());
    passes(&c, 3);
    let pastes = pastes_of(&c);
    // No `paste` in the host's answer: an older host.
    *c.host.paste_report.borrow_mut() = None;
    let first = c.note_from_consensflow(project, "chief", "first note");
    passes(&c, 3);
    assert!(c.ledger.borrow().handed_once(first.id).unwrap());
    // The first snapshot after the arrival limit never answers.
    let taken = std::cell::Cell::new(false);
    let stalled = c.host.request_holds.hold(move |args| {
        let hold = args[0] == "pane.snapshot" && args[1].get("bottom").is_some() && !taken.get();
        if hold {
            taken.set(true);
        }
        hold
    });
    c.advance(70_000);
    passes(&c, 4);
    let unseen: Vec<_> = c
        .trace
        .lines
        .borrow()
        .iter()
        .filter_map(|line| match &line.what {
            Traced::Window {
                event: event @ WindowEvent::Unseen { .. },
                ..
            } => Some(event.clone()),
            _ => None,
        })
        .collect();
    // The look is asked and not yet answered: the delivery goes on all the same.
    assert!(unseen.is_empty(), "{unseen:?}");
    let warned = c.log.warnings.borrow().clone();
    assert!(
        warned
            .iter()
            .any(|line| line.contains(&format!("m-{} was handed over once", first.id))),
        "{warned:?}"
    );
    let chief = c.id(project, "chief");
    c.ledger
        .borrow_mut()
        .receive_read(
            chief,
            &[first.id],
            cf_ledger::Read::Inbox,
            &cf_proto::cf_word::CfWord::bare(),
        )
        .unwrap();
    let second = c.note_from_consensflow(project, "chief", "second note");
    passes(&c, 6);
    assert_eq!(c.message(first.id).state, "read");
    assert_eq!(
        c.message(second.id).state,
        "delivering",
        "the stalled look held up the next delivery"
    );
    assert_eq!(pastes.borrow().len(), 2);
    // Answered at last, the look is traced with what it alone says: the host sent no report.
    stalled.open();
    passes(&c, 2);
    let unseen: Vec<_> = c
        .trace
        .lines
        .borrow()
        .iter()
        .filter_map(|line| match &line.what {
            Traced::Window {
                event:
                    WindowEvent::Unseen {
                        message,
                        printed_since,
                        box_shown,
                        ..
                    },
                ..
            } => Some((*message, *printed_since, *box_shown)),
            _ => None,
        })
        .collect();
    assert_eq!(unseen, [(first.id, None, Some(true))]);
}

/// A project deleted while the one look at its window is pending leaves nothing behind: the
/// look, answered after the purge, traces no `delivery.unseen`.
#[test]
fn a_look_answered_after_its_project_was_deleted_traces_nothing() {
    use cf_proto::trace::{Traced, WindowEvent};

    let home = Home::opened(1);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = agy_chief(&c, home.path());
    passes(&c, 3);
    *c.host.paste_report.borrow_mut() = None;
    let first = c.note_from_consensflow(project, "chief", "first note");
    passes(&c, 3);
    assert!(c.ledger.borrow().handed_once(first.id).unwrap());
    let taken = std::cell::Cell::new(false);
    let stalled = c.host.request_holds.hold(move |args| {
        let hold = args[0] == "pane.snapshot" && args[1].get("bottom").is_some() && !taken.get();
        if hold {
            taken.set(true);
        }
        hold
    });
    c.advance(70_000);
    passes(&c, 4);
    c.close_project(project).unwrap();
    c.delete_project(project).unwrap();
    stalled.open();
    passes(&c, 3);
    let unseen = c
        .trace
        .lines
        .borrow()
        .iter()
        .filter(|line| {
            matches!(
                &line.what,
                Traced::Window {
                    event: WindowEvent::Unseen { .. },
                    ..
                }
            )
        })
        .count();
    assert_eq!(unseen, 0);
    let warned = c.log.warnings.borrow().clone();
    assert!(
        !warned.iter().any(|line| line.contains("looked at once")),
        "{warned:?}"
    );
}

#[test]
fn field_an_uncertain_handoff_stays_held_after_an_inbox_read() {
    let home = Home::opened(1);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = agy_chief(&c, home.path());
    passes(&c, 3);
    let pastes = pastes_of(&c);
    c.host.uncertain_pastes.set(true);
    let first = c.note_from_consensflow(project, "chief", "first note");
    passes(&c, 3);
    c.host.uncertain_pastes.set(false);
    c.host
        .set_snapshot(json!({"bottom": rows(""), "typed": 0, "unsent": false,
        "pasteInFlight": true, "quietMs": 60000, "screenQuietMs": 60000}));
    c.advance(200_000);
    passes(&c, 4);
    let chief = c.id(project, "chief");
    c.ledger
        .borrow_mut()
        .receive_read(
            chief,
            &[first.id],
            cf_ledger::Read::Inbox,
            &cf_proto::cf_word::CfWord::bare(),
        )
        .unwrap();
    let second = c.note_from_consensflow(project, "chief", "second note");
    passes(&c, 4);
    assert_eq!(c.message(first.id).state, "delivering");
    assert_eq!(c.message(second.id).state, "queued");
    assert_eq!(pastes.borrow().len(), 1);
    snap(&c, rows(""));
    passes(&c, 6);
    assert_eq!(c.message(first.id).state, "delivering");
    assert_eq!(c.message(second.id).state, "queued");
    assert_eq!(pastes.borrow().len(), 1);
}

/// A note pasted into the chief's window with the header visible and no receipt in the record:
/// one paste and one Enter at the hand-over, then no other, whatever the box shows (T-1885, 7).
fn one_paste(label: &str, body: &str) {
    let home = Home::opened(1);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = agy_chief(&c, home.path());
    passes(&c, 3);
    let pastes = pastes_of(&c);
    let note = c.note_from_consensflow(project, "chief", body);
    passes(&c, 3);
    assert_eq!(
        pastes.borrow().len(),
        1,
        "{label}: the first paste, state {} warnings {:?}",
        c.message(note.id).state,
        c.log.warnings.borrow()
    );
    let sent = pastes.borrow()[0].clone();
    // (A window on Windows is pasted the console's text of it: its first line is the same.)
    let first_line = body.lines().next().unwrap();
    assert!(sent.contains(&format!("[ConsensFlow m-{}", note.id)) && sent.contains(first_line));
    let entered = enters(&c);
    snap(&c, rows(&sent));
    // Past the time the engine gave a paste's Enter again, then past its whole arrival window.
    for wait in [31_000, 200_000] {
        c.advance(wait);
        passes(&c, 4);
        assert_eq!(pastes.borrow().len(), 1, "{label}: pasted again");
        assert_eq!(enters(&c), entered, "{label}: Enter pressed again");
    }
    assert_eq!(
        c.message(note.id).state,
        "delivering",
        "{label}: held for its receipt, never given up"
    );
    // The chief's own window is the held one: its note goes to the human, never to the chief,
    // where it would queue behind the held message (T-1989, 26).
    let told: Vec<_> = c
        .inbox(c.id(project, "human"))
        .into_iter()
        .filter(|m| m.body.contains(&format!("m-{}", note.id)) && m.kind == "note")
        .collect();
    assert_eq!(told.len(), 1, "{label}: the human is told once: {told:?}");
    assert!(c
        .inbox(c.id(project, "chief"))
        .into_iter()
        .all(|m| !m.body.contains(&format!("m-{}", note.id)) || m.kind != "note"));
    // The record shows it at last: the delivery is confirmed, nothing pasted.
    home.user(2, &sent);
    passes(&c, 3);
    assert_ne!(c.message(note.id).state, "delivering", "{label}");
    assert_eq!(pastes.borrow().len(), 1, "{label}");
}

#[test]
fn a_note_with_a_quotation_line_is_pasted_and_entered_once() {
    one_paste("blockquote", "Review the next line.\n> quoted text");
}

#[test]
fn a_plain_note_is_pasted_and_entered_once() {
    one_paste("plain", "Review the next line.\nmore text");
}

#[test]
fn a_note_with_a_rule_in_it_is_pasted_and_entered_once() {
    one_paste(
        "rule inside the note",
        &format!("Review the following.\n{RULE}\nLast line."),
    );
}

#[test]
fn a_long_note_clipped_to_the_hosts_view_is_pasted_and_entered_once() {
    let text = (0..50)
        .map(|n| format!("ordinary line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    one_paste("long note", &text);
}

/// A worker whose window has come up, been given a task and shown the brief in its record.
struct Worker {
    c: Context,
    project: i64,
    brief: String,
    pastes: Rc<RefCell<Vec<String>>>,
    // Last, as `Home`'s temporary folder goes after what holds files in it.
    home: Home,
}

fn worker() -> Worker {
    worker_given(|c, project| {
        c.give(project, "zeus", "Report the answer.");
    })
}

/// A worker whose first task is added by `give`.
fn worker_given(give: impl FnOnce(&Context, i64)) -> Worker {
    let home = Home::opened(2);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = c
        .open_project(json!({"directory": home.path(), "name": "worker-probe",
            "chief": {"harness": "claude-code", "model": "claude-opus-5"},
            "staff": [{"agent": "zeus", "harness": "agy", "role": "worker", "tier": "standard",
                "model": "gpt-oss-120b-medium"}]}))
        .unwrap()
        .unwrap()
        .id;
    let pastes = pastes_of(&c);
    give(&c, project);
    passes(&c, 3);
    assert_eq!(pastes.borrow().len(), 1, "the worker's first paste");
    let brief = pastes.borrow()[0].clone();
    home.user(2, &brief);
    passes(&c, 3);
    assert_eq!(c.task(project, 1).task.state, "working");
    Worker {
        c,
        project,
        brief,
        pastes,
        home,
    }
}

impl Worker {
    fn stop(&self) {
        self.home.hook("Stop", &self.brief);
    }

    fn outcome(&self) -> (String, Vec<String>) {
        passes(&self.c, 3);
        let thread = self.c.task(self.project, 1);
        (
            thread.task.state,
            thread
                .messages
                .into_iter()
                .filter(|m| m.kind == "result")
                .map(|m| m.body)
                .collect(),
        )
    }
}

impl Worker {
    /// The failed turn holds its task for main's own retry (N35): which try it is, 1 or 2.
    fn held_for_try(&self, which: i64) {
        let (state, results) = self.outcome();
        assert_eq!(
            (state.as_str(), results.len()),
            ("paused", 0),
            "try {which}"
        );
        let task = self.c.task(self.project, 1).task;
        let retry = task.retry.expect("the task waits to be tried again");
        assert_eq!((retry.which, retry.of), (which, 2));
    }
}

fn working() -> (String, Vec<String>) {
    ("working".to_owned(), Vec::new())
}

/// T-1903, 4: a model step with visible words and no call is no end of the turn; agy's Stop is.
#[test]
fn words_with_no_stop_do_not_end_the_turn() {
    let w = worker();
    w.home.say(3, "I am checking the figures.");
    assert_eq!(w.outcome(), working());
    w.stop();
    assert_eq!(
        w.outcome(),
        (
            "done".to_owned(),
            vec!["I am checking the figures.".to_owned()]
        )
    );
}

#[test]
fn thinking_with_blank_content_does_not_end_the_turn() {
    let w = worker();
    append(
        &w.home.transcript,
        &json!({"step_index": 3, "type": "PLANNER_RESPONSE", "source": "MODEL", "status": "DONE",
            "thinking": "Still thinking", "content": " \n "}),
    );
    assert_eq!(w.outcome(), working());
}

/// T-1903, 5: the result is the turn's last assistant message, never an earlier one.
#[test]
fn the_result_is_the_last_of_two_assistant_messages() {
    let w = worker();
    w.home.say(3, "I am checking the figures.");
    w.home.say(4, "The total is seven.");
    w.stop();
    assert_eq!(
        w.outcome(),
        ("done".to_owned(), vec!["The total is seven.".to_owned()])
    );
}

fn tool_rows() -> Vec<Value> {
    let recorded = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../cf-harness/tests/fixtures/agy/live/tool/transcript_full.jsonl"
    ));
    recorded
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn progress_beside_a_call_is_never_the_result() {
    let w = worker();
    let mut tool = tool_rows();
    tool[1]["step_index"] = json!(3);
    tool[1]["content"] = json!("Checking the file now.");
    append(&w.home.transcript, &tool[1]);
    passes(&w.c, 2);
    assert!(
        w.c.finish_task(w.project, 1, "chief").is_err(),
        "Finish accepted tool progress"
    );
    assert_eq!(w.outcome(), working());
    tool[2]["step_index"] = json!(4);
    tool[3]["step_index"] = json!(5);
    append(&w.home.transcript, &tool[2]);
    append(&w.home.transcript, &tool[3]);
    w.stop();
    assert_eq!(
        w.outcome(),
        ("done".to_owned(), vec!["hello_agy".to_owned()])
    );
}

#[test]
fn progress_a_call_step_gains_after_its_result_stays_out_of_the_result() {
    let w = worker();
    let mut tool = tool_rows();
    tool[1]["step_index"] = json!(3);
    tool[2]["step_index"] = json!(4);
    tool[3]["step_index"] = json!(5);
    let mut under_way = tool[1].clone();
    under_way["status"] = json!("ACTIVE");
    append(&w.home.transcript, &under_way);
    append(&w.home.transcript, &tool[2]);
    tool[1]["content"] = json!("Checking the file now.");
    append(&w.home.transcript, &tool[1]);
    append(&w.home.transcript, &tool[3]);
    w.stop();
    assert_eq!(
        w.outcome(),
        ("done".to_owned(), vec!["hello_agy".to_owned()])
    );
}

#[test]
fn a_withdrawn_partial_answer_is_absent_from_the_result() {
    let w = worker();
    append(
        &w.home.transcript,
        &json!({"step_index": 3, "type": "PLANNER_RESPONSE", "source": "MODEL",
            "status": "ACTIVE", "content": "Discarded interim text."}),
    );
    append(
        &w.home.transcript,
        &json!({"step_index": 3, "type": "PLANNER_RESPONSE", "source": "MODEL",
            "status": "DONE", "content": "", "thinking": "Still working."}),
    );
    w.home.say(4, "The total is seven.");
    w.stop();
    assert_eq!(
        w.outcome(),
        ("done".to_owned(), vec!["The total is seven.".to_owned()])
    );
}

/// T-1903, 17: the opening exchange of a conversation an earlier build made (the constant `-i`
/// prompt it opened windows on, and agy's reply to it) is never a task's turn, whatever the pane shows and however long the polls: a worker that was
/// handed no board paste posts no result.
fn opening_without_a_receipt(label: &str, screen: &str, gap: bool, historic: bool) {
    let home = Home::opened(2);
    // No exchange yet: the opening is written below, at the time the case says.
    fs::write(&home.transcript, "").unwrap();
    fs::write(&home.events, "").unwrap();
    home.hook("SessionStart", OPENING);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = c
        .open_project(json!({"directory": home.path(), "name": "bootstrap",
            "chief": {"harness": "claude-code", "model": "claude-opus-5"},
            "staff": [{"agent": "zeus", "harness": "agy", "role": "worker", "tier": "standard",
                "model": "gpt-oss-120b-medium"}]}))
        .unwrap()
        .unwrap()
        .id;
    let pastes = pastes_of(&c);
    match screen {
        "draft" => snap(&c, rows("Words already in this box.")),
        "drawing" => snap(&c, vec!["Loading workspace".to_owned()]),
        "paste" => snap(&c, rows("")),
        other => panic!("{other}"),
    }
    c.give(project, "zeus", "Handle these figures.");
    passes(&c, 3);
    let argv = c.host.last("zeus").expect("the worker's pane").argv;
    assert!(!argv.iter().any(|arg| arg == "-i"), "{argv:?}");
    // The exchange a conversation made by an earlier build holds for life (T-2606).
    let opening = OPENING.to_owned();
    if screen == "paste" {
        let held = pastes.borrow();
        assert_eq!(held.len(), 1, "{label}");
        snap(&c, rows(&held[0]));
    }
    c.advance(1_000);
    let at = if historic {
        START_MS - 10_000
    } else {
        c.time.wall_ms()
    };
    append(
        &home.transcript,
        &json!({"step_index": 0, "source": "USER_EXPLICIT", "type": "USER_INPUT",
            "status": "DONE", "created_at": cf_base::time::iso(at),
            "content": format!("<USER_REQUEST>\n{opening}\n</USER_REQUEST>")}),
    );
    append(
        &home.transcript,
        &json!({"step_index": 1, "source": "MODEL", "type": "PLANNER_RESPONSE", "status": "DONE",
            "created_at": cf_base::time::iso(at + 100), "content": "ready"}),
    );
    home.hook("Stop", &opening);
    passes(&c, 2);
    if gap {
        c.advance(181_000);
        c.pass().unwrap();
    } else {
        for _ in 0..20 {
            c.advance(10_000);
            c.pass().unwrap();
        }
    }
    passes(&c, 4);
    let thread = c.task(project, 1);
    let results: Vec<_> = thread
        .messages
        .iter()
        .filter(|m| m.kind == "result")
        .map(|m| m.body.as_str())
        .collect();
    assert!(
        results.is_empty(),
        "{label}: the opening reply is no task's result: {results:?}"
    );
    assert_ne!(thread.task.state, "done", "{label}");
}

#[test]
fn the_opening_reply_is_no_result_beside_a_drafted_box() {
    opening_without_a_receipt("a draft in the box", "draft", false, false);
}

#[test]
fn the_opening_reply_is_no_result_after_a_polling_pause() {
    opening_without_a_receipt("a draft, a pause", "draft", true, false);
}

#[test]
fn the_opening_reply_is_no_result_while_the_pane_still_draws() {
    opening_without_a_receipt("the pane draws", "drawing", false, false);
}

#[test]
fn the_opening_reply_is_no_result_beside_a_paste_with_no_receipt() {
    opening_without_a_receipt("a paste, no receipt", "paste", false, false);
}

#[test]
fn an_opening_reply_from_before_the_launch_is_no_result() {
    opening_without_a_receipt("before the launch", "drawing", false, true);
}

/// T-1903, 6: a conversation line that quotes a footer's words after a divider holds nothing
/// back: the screen is read for the trust prompt alone, so the note goes in.
#[test]
fn a_quoted_footer_after_a_divider_holds_no_delivery() {
    let home = Home::opened(1);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = agy_chief(&c, home.path());
    passes(&c, 3);
    let mut screen = vec![
        "The keyboard help follows.".to_owned(),
        RULE.to_owned(),
        "esc to cancel a turn, then correct the instruction.".to_owned(),
    ];
    screen.extend(rows(""));
    snap(&c, screen);
    let pastes = pastes_of(&c);
    let note = c.note_from_consensflow(project, "chief", "The figures are ready.");
    passes(&c, 3);
    assert_eq!(
        pastes.borrow().len(),
        1,
        "held by a quoted footer: {}",
        c.message(note.id).state
    );
}

// ---- round 2 (T-1906): the Stop is tied by the message's header, and never silently ----

/// A long multi-line brief whose Stop copy differs from the pasted bytes (CRLF, a cut tail) still
/// ends its turn, and the result posts.
#[test]
fn a_stop_that_copies_the_brief_with_crlf_and_a_cut_tail_still_ends_the_turn() {
    let w = worker();
    w.home.say(3, "The total is seven.");
    let cut: String = w.brief.lines().take(2).collect::<Vec<_>>().join("\r\n");
    w.home.hook("Stop", &cut);
    assert_eq!(
        w.outcome(),
        ("done".to_owned(), vec!["The total is seven.".to_owned()])
    );
}

fn chief_notes(c: &Context, project: i64, about: &str) -> Vec<String> {
    c.inbox(c.id(project, "chief"))
        .into_iter()
        .filter(|m| m.kind == "note" && m.body.contains(about))
        .map(|m| m.body)
        .collect()
}

/// A Stop that cannot be tied to the brief: the task stays working, nothing is pasted again, and
/// the chief is told once, however many looks pass.
#[test]
fn a_stop_tied_to_no_message_is_told_once_and_the_task_stays_working() {
    let w = worker();
    let pastes = pastes_of(&w.c);
    w.home.say(3, "The total is seven.");
    w.home.hook("Stop", "[Pasted text #1 +40 lines]");
    assert_eq!(w.outcome(), working());
    for _ in 0..3 {
        w.c.advance(60_000);
        passes(&w.c, 3);
    }
    assert_eq!(w.outcome(), working());
    let told = chief_notes(&w.c, w.project, "cannot tell whether");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].contains("T-1") && told[0].contains("cf task cancel"),
        "{}",
        told[0]
    );
    assert!(pastes.borrow().is_empty(), "nothing is pasted again");
    // A second unmatched Stop is told too, once.
    w.home.hook("Stop", "another thing");
    passes(&w.c, 3);
    assert_eq!(chief_notes(&w.c, w.project, "cannot tell whether").len(), 2);
}

/// A brief whose paste never shows in the record: held, pasted once, the chief's one note names
/// the way on, and that way works: the task cancelled and added again starts a new paste.
#[test]
fn the_note_for_a_delivery_with_no_receipt_names_a_way_on_that_cf_allows() {
    let home = Home::opened(2);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = c
        .open_project(json!({"directory": home.path(), "name": "no-receipt",
            "chief": {"harness": "claude-code", "model": "claude-opus-5"},
            "staff": [{"agent": "zeus", "harness": "agy", "role": "worker", "tier": "standard",
                "model": "gpt-oss-120b-medium"}]}))
        .unwrap()
        .unwrap()
        .id;
    let pastes = pastes_of(&c);
    c.give(project, "zeus", "Report the answer.");
    passes(&c, 3);
    assert_eq!(pastes.borrow().len(), 1);
    for wait in [31_000, 200_000] {
        c.advance(wait);
        passes(&c, 4);
    }
    assert_eq!(pastes.borrow().len(), 1, "never pasted twice");
    let told = chief_notes(&c, project, "pasted into @zeus");
    assert_eq!(told.len(), 1, "{told:?}");
    for words in [
        "Look at the window",
        "cf task cancel T-1",
        "cf task add",
        "fresh window",
    ] {
        assert!(told[0].contains(words), "{words}: {}", told[0]);
    }
    // The way on, as `cf` runs it: cancel the task, add it again.
    c.ledger
        .borrow_mut()
        .cancel_task(project, 1, "chief")
        .unwrap();
    c.give(project, "zeus", "Report the answer.");
    for _ in 0..4 {
        c.advance(10_000);
        c.pass().unwrap();
    }
    assert_eq!(c.task(project, 1).task.state, "cancelled");
    assert!(
        !pastes.borrow().is_empty() && pastes.borrow().len() <= 2,
        "the new task is pasted: {}",
        pastes.borrow().len()
    );
}

// ---- round 3 (T-1930, closing T-1929's findings) ----

/// A task given to the agy worker whose brief was pasted once and never shows in the record.
fn unreceived(visible: bool) -> (Context, Home, i64, i64, Rc<RefCell<Vec<String>>>) {
    let home = Home::opened(2);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = c
        .open_project(json!({"directory": home.path(), "name": "agy-review",
            "chief": {"harness": "claude-code", "model": "claude-opus-5"},
            "staff": [{"agent": "zeus", "harness": "agy", "role": "worker", "tier": "standard",
                "model": "gpt-oss-120b-medium"}]}))
        .unwrap()
        .unwrap()
        .id;
    if !visible {
        c.host.set_snapshot(json!({"bottom": rows(""), "tail": [],
            "pasteInFlight": true, "quietMs": 60000, "screenQuietMs": 60000}));
    }
    let pastes = pastes_of(&c);
    let id = c
        .give(project, "zeus", "Report the total.")
        .message
        .unwrap()
        .id;
    passes(&c, 4);
    assert_eq!(pastes.borrow().len(), usize::from(visible));
    (c, home, project, id, pastes)
}

/// Another launch's events and transcript, as a window the dispatcher opens next has them: the
/// hooks of launches `from` to `to` say the conversation `SID` is shown.
fn later_launches(home: &Home, from: usize, to: usize) {
    for n in from..=to {
        let events = Context::agy_events(home.path(), n);
        fs::create_dir_all(events.parent().unwrap()).unwrap();
        fs::copy(&home.events, &events).unwrap();
    }
}

/// The events of a launch whose hooks say it shows conversation `session`, its transcript `file`:
/// the home's own events with the conversation and the transcript named, by their JSON (a path is
/// escaped in it on Windows).
fn hook_said_in(home: &Home, session: &str, file: &Path) -> String {
    fs::read_to_string(&home.events)
        .unwrap()
        .lines()
        .map(|line| {
            let mut event: Value = serde_json::from_str(line).unwrap();
            event["payload"]["conversationId"] = json!(session);
            event["payload"]["transcriptPath"] = json!(file);
            format!("{event}\n")
        })
        .collect()
}

fn copies_of(pastes: &Rc<RefCell<Vec<String>>>, id: i64) -> usize {
    pastes
        .borrow()
        .iter()
        .filter(|body| body.contains(&format!("[ConsensFlow m-{id} ")))
        .count()
}

/// T-1929, 4: a Stop for a typed line that only begins with the board's message number is no end
/// of the task's turn.
#[test]
fn a_stop_for_a_typed_line_with_the_message_number_does_not_end_the_task_turn() {
    let w = worker();
    w.home.say(3, "I am checking.");
    let id = w
        .brief
        .split_once("m-")
        .unwrap()
        .1
        .split_whitespace()
        .next()
        .unwrap();
    w.home.hook(
        "Stop",
        &format!("[ConsensFlow m-{id} is the number I was asking about."),
    );
    assert_eq!(w.outcome(), working());
}

/// T-1929, 4: another message's Stop that quotes the header after its own header is no end.
#[test]
fn another_boards_stop_quoting_the_header_does_not_end_the_task_turn() {
    let w = worker();
    w.home.say(3, "I am checking.");
    w.home.hook(
        "Stop",
        &format!("[ConsensFlow m-777 · quoted example]\n{}", w.brief),
    );
    assert_eq!(w.outcome(), working());
    w.stop();
    assert_eq!(w.outcome().0, "done");
}

/// T-1929, 4: a person's question typed in the window, answered and Stopped, is not the task's
/// turn: the task is still working on the brief, and its result is its own, once it stops.
#[test]
fn a_person_typing_in_the_window_never_ends_the_task_turn() {
    let w = worker();
    w.home.say(3, "I am checking.");
    w.home.user(4, "Which window am I in?");
    w.home.say(5, "This is the worker window.");
    w.home.hook("Stop", "Which window am I in?");
    assert_eq!(w.outcome(), working());
    w.stop();
    assert_eq!(
        w.outcome(),
        ("done".to_owned(), vec!["I am checking.".to_owned()])
    );
}

/// T-1929, 4: a non-header message told by its first line is not ended by a Stop whose first line
/// merely continues it.
#[test]
fn a_stop_whose_first_line_only_continues_another_messages_is_no_end_of_it() {
    use cf_harness::contract::Records;
    use cf_harness::records::{Options, Reading};
    use cf_harness::testing::{finished, Fakes};
    use cf_proto::agents::Harness;
    let home = Home::opened(2);
    home.user(2, "Plan\nUse Monday.");
    home.say(3, "Starting.");
    home.hook("Stop", "Planning a lunch for Tuesday");
    let env = cf_engine::testing::stand_in_env(home.path());
    let fakes = Fakes::new(&env);
    let read = finished(fakes.records.look(Harness::Agy, SID, &Options::default()));
    let Reading::Known(record) = &*read else {
        panic!("unread");
    };
    assert!(record.in_flight);
}

/// T-1929, 5: progress followed by the recorded Escape is no result: a turn stopped by Escape
/// (a pause) gives none.
#[test]
fn a_turn_stopped_by_escape_never_gives_its_progress_as_the_result() {
    let w = worker();
    w.home.say(3, "I am reviewing the totals.");
    let recorded = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../cf-harness/tests/fixtures/agy/live/interrupted/transcript_full.jsonl"
    ));
    let mut error: Value = recorded
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|step| step["type"] == "ERROR_MESSAGE")
        .unwrap();
    error["step_index"] = json!(4);
    append(&w.home.transcript, &error);
    assert!(w.outcome().1.is_empty());
}

/// T-1929, 5: a Stop that comes before the record's answer to the last tool result ends nothing
/// yet; the result, once written, is that answer, never the progress before the tool.
#[test]
fn a_stop_before_the_answer_to_the_last_tool_result_gives_no_result_until_the_answer() {
    let w = worker();
    w.home.say(3, "I am reading the file.");
    let mut tool = tool_rows();
    tool[1]["step_index"] = json!(4);
    tool[1]["content"] = json!("I am running the command.");
    tool[2]["step_index"] = json!(5);
    append(&w.home.transcript, &tool[1]);
    append(&w.home.transcript, &tool[2]);
    w.stop();
    assert_eq!(w.outcome(), working());
    tool[3]["step_index"] = json!(6);
    append(&w.home.transcript, &tool[3]);
    assert_eq!(
        w.outcome(),
        ("done".to_owned(), vec!["hello_agy".to_owned()])
    );
}

/// T-1929, 5: a person's new message never makes the earlier progress eligible for Finish.
#[test]
fn a_persons_new_message_does_not_make_earlier_progress_finishable() {
    let w = worker();
    w.home.say(3, "I am checking the figures.");
    w.home.user(4, "What time is it?");
    assert_eq!(w.outcome(), working());
    assert!(w.c.finish_task(w.project, 1, "chief").is_err());
    assert_eq!(w.outcome(), working());
}

/// T-1929, 6: a trust dialog the restored conversation ends in is no prompt of the new launch:
/// the dispatcher's Resume sends no key before its own hook speaks.
fn resumed_chief(show_dialog: bool, different: bool) {
    let home = Home::opened(1);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = agy_chief(&c, home.path());
    passes(&c, 4);
    let chief = c.id(project, "chief");
    let first = c.host.last("chief").unwrap();
    let folder = first.cwd.clone();
    let original = first.pane;
    c.close_project(project).unwrap();
    let drawn = if show_dialog {
        format!(
            "Accessing workspace:\n\n{folder}\n\nDo you trust the contents of this project?\n\nAntigravity CLI requires permission to read, edit, and execute files here.\n\n> Yes, I trust this folder\n  No, exit\n\n  ↑/↓ Navigate · enter Confirm"
        )
        .lines()
        .map(str::to_owned)
        .collect()
    } else {
        rows("")
    };
    snap(&c, drawn);
    let writes = pastes_of(&c);
    c.resume_project(project).unwrap();
    for _ in 0..4 {
        c.advance(500);
        c.timers.fire_next();
        c.settle();
        passes(&c, 1);
    }
    let launched = c.host.last("chief").unwrap();
    assert_ne!(launched.pane, original);
    let root = launched
        .argv
        .windows(2)
        .find(|pair| pair[0] == "--add-dir" && pair[1].ends_with("role"))
        .unwrap()[1]
        .clone();
    let events = Path::new(&root).parent().unwrap().join("events.jsonl");
    // The launch wrote where it began, and nothing else: no hook has spoken (T-2606).
    let marked = fs::read_to_string(&events).unwrap();
    assert_eq!(marked.lines().count(), 1, "{marked}");
    assert!(marked.starts_with("{\"event\":\"Resumed\""), "{marked}");
    let note = c.note_from_consensflow(project, "chief", "Deliver after the identity.");
    for _ in 0..12 {
        c.advance(500);
        c.timers.fire_next();
        c.settle();
        passes(&c, 1);
    }
    let keys = || {
        c.host
            .inputs()
            .into_iter()
            .filter(|input| {
                input["generation"] == launched.pane.generation && input["bytes"] == json!([13])
            })
            .count()
    };
    if show_dialog {
        assert!(
            writes.borrow().is_empty(),
            "no paste before the box is drawn"
        );
        assert_eq!(keys(), 0, "a restored dialog is answered with no key");
        snap(&c, rows(""));
        for _ in 0..12 {
            c.advance(500);
            c.timers.fire_next();
            c.settle();
            passes(&c, 1);
        }
    }
    // Pasted once its box is drawn, with no hook's word: the resumed window is on its own.
    assert_eq!(copies_of(&writes, note.id), 1);
    let pasted = writes.borrow().last().unwrap().clone();
    let named = if different {
        "00000000-0000-4000-8000-000000000063"
    } else {
        SID
    };
    let file = if different {
        let other = brain(home.path(), named);
        fs::create_dir_all(other.parent().unwrap()).unwrap();
        fs::copy(&home.transcript, &other).unwrap();
        other
    } else {
        home.transcript.clone()
    };
    append(
        &file,
        &json!({"step_index": 2, "source": "USER_EXPLICIT", "type": "USER_INPUT",
            "status": "DONE", "content": format!("<USER_REQUEST>\n{pasted}\n</USER_REQUEST>")}),
    );
    // The message's first event names the conversation it went into: agy's own on a resume
    // it knew (`PreInvocation`), another it opened on an id it lost (`SessionStart`).
    let event = if different {
        "SessionStart"
    } else {
        "PreInvocation"
    };
    append(
        &events,
        &json!({"event": event, "payload": {"conversationId": named, "transcriptPath": file,
            "lastUserInput": pasted, "hookEventName": event, "initialNumSteps": 3}}),
    );
    for _ in 0..12 {
        c.advance(500);
        c.timers.fire_next();
        c.settle();
        passes(&c, 1);
    }
    let seen = c
        .ledger
        .borrow()
        .current_conversation(chief)
        .unwrap()
        .unwrap()
        .native_session;
    assert_eq!(seen.as_deref(), Some(named));
    assert_eq!(copies_of(&writes, note.id), 1);
}

#[test]
fn a_resumed_window_with_a_restored_trust_dialog_is_sent_no_key() {
    resumed_chief(true, true);
}

#[test]
fn a_resumed_window_whose_hook_names_another_conversation_is_followed() {
    resumed_chief(false, true);
}

#[test]
fn a_resumed_window_whose_hook_names_the_same_conversation_is_freed() {
    resumed_chief(false, false);
}

/// T-1929, 6, at the window: the prepared window knows it was resumed, so it reads no trust
/// prompt from what the restored conversation drew; a fresh one does.
#[test]
fn a_resumed_window_reads_no_trust_prompt_but_a_fresh_one_does() {
    use cf_harness::contract::{Launch, LaunchId};
    use cf_harness::testing::{finished, Fakes};
    use cf_proto::agents::Harness;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let env = cf_engine::testing::stand_in_env(root);
    let fakes = Fakes::new(&env);
    let adapter = cf_harness::launch::adapter(Harness::Agy, &fakes.services(&env, root));
    let id = LaunchId::new("00000000-0000-4000-8000-000000000001").unwrap();
    let make = |resume| {
        finished(adapter.prepare(&Launch {
            id: &id,
            project: 1,
            handle: "zeus",
            role: "worker",
            directory: root.to_str().unwrap(),
            also: &[],
            resume,
            previous_gone: true,
            message: None,
            agent: None,
            instructions: "Review",
            specs: None,
            compaction: None,
            advisor_off: false,
            suggestion_off: false,
            first_message_ms: 30000,
            starts_given_up: 0,
        }))
        .unwrap()
        .window
    };
    let dialog: Vec<String> = format!(
        "Accessing workspace:\n\n{}\n\nDo you trust the contents of this project?\n\nAntigravity CLI requires permission to read, edit, and execute files here.\n\n> Yes, I trust this folder\n  No, exit\n\n  ↑/↓ Navigate · enter Confirm",
        root.display()
    )
    .lines()
    .map(str::to_owned)
    .collect();
    let fresh = make(None);
    let resumed = make(Some(SID));
    assert!(fresh.toward_trust(&dialog).is_some());
    assert!(resumed.toward_trust(&dialog).is_none());
    assert!(!resumed.names_trust_choices(&dialog));
}

/// T-1929, 7: Close Project, then Resume, never pastes a held message again.
#[test]
fn a_held_brief_is_not_pasted_again_after_close_project_and_resume() {
    let (c, home, project, id, pastes) = unreceived(true);
    c.advance(240_000);
    passes(&c, 4);
    c.close_project(project).unwrap();
    later_launches(&home, 3, 6);
    c.resume_project(project).unwrap();
    for _ in 0..30 {
        c.advance(5_000);
        passes(&c, 2);
    }
    assert_eq!(copies_of(&pastes, id), 1);
}

/// T-1929, 7: nor after the daemon restarts, however the ledger was settled for it.
#[test]
fn a_held_brief_is_not_pasted_again_after_a_daemon_restart() {
    let (c, home, project, id, pastes) = unreceived(true);
    c.advance(240_000);
    passes(&c, 4);
    c.ledger.borrow_mut().suspend_for_restart().unwrap();
    let restarted = c.make();
    restarted.settle_after_restart().unwrap();
    restarted.resume_project(project).unwrap();
    later_launches(&home, 3, 6);
    for _ in 0..28 {
        c.advance(10_000);
        restarted.pass().unwrap();
    }
    assert_eq!(copies_of(&pastes, id), 1);
}

/// T-1929, 7: where agy's record shows the message, a re-delivery after the close is delivered
/// by the record alone, never by another paste.
#[test]
fn a_brief_the_record_shows_is_delivered_at_resume_with_no_paste() {
    let (c, home, project, id, pastes) = unreceived(true);
    let brief = pastes.borrow()[0].clone();
    c.close_project(project).unwrap();
    home.user(2, &brief);
    later_launches(&home, 3, 6);
    c.resume_project(project).unwrap();
    for _ in 0..12 {
        c.advance(5_000);
        passes(&c, 2);
    }
    assert_eq!(copies_of(&pastes, id), 1);
    assert_ne!(c.message(id).state, "queued");
    assert_ne!(c.message(id).state, "delivering");
}

/// T-1929, 7: a record that cannot be read after the paste still reaches the one no-receipt note
/// by its deadline.
#[test]
fn an_unreadable_record_still_reaches_the_no_receipt_note_by_its_deadline() {
    let (c, home, project, id, pastes) = unreceived(true);
    fs::write(&home.transcript, "null\n").unwrap();
    for _ in 0..42 {
        c.advance(10_000);
        passes(&c, 1);
    }
    assert_eq!(pastes.borrow().len(), 1);
    assert_eq!(c.message(id).state, "delivering");
    assert_eq!(chief_notes(&c, project, "pasted into @zeus").len(), 1);
}

/// T-1929, 7 (control): the pane's exit while a delivery is held pastes it no more.
#[test]
fn a_held_brief_is_not_pasted_again_when_its_pane_exits() {
    let (c, home, _project, id, pastes) = unreceived(true);
    c.advance(240_000);
    passes(&c, 4);
    c.exit("zeus");
    later_launches(&home, 3, 6);
    for _ in 0..24 {
        c.advance(10_000);
        passes(&c, 2);
    }
    assert_eq!(copies_of(&pastes, id), 1);
}

/// T-1929, 16, T-2513 and T-2530: an installed agy is offered on the Mac and on Windows, whatever
/// an inherited `CF_TEST_AGY` names: the shape of the platform this runs on.
#[test]
fn an_installed_agy_is_offered_on_both_platforms_whatever_the_variable_names() {
    use cf_base::env::Env;
    use cf_harness::detect::{harness_path, missing_harnesses};
    use cf_proto::agents::Harness;
    for os in [if cfg!(windows) {
        "Windows_NT"
    } else {
        "Darwin"
    }] {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let bin = dir.join("bin");
        fs::create_dir(&bin).unwrap();
        let vendor = dir.join("vendor-cli");
        fs::write(&vendor, b"an ordinary installed program").unwrap();
        let (name, body) = if os == "Darwin" {
            (
                "agy",
                format!("#!/bin/sh\nexec \"{}\" \"$@\"\n", vendor.display()),
            )
        } else {
            (
                "agy.cmd",
                format!("@echo off\r\n\"{}\" %*\r\n", vendor.display()),
            )
        };
        let launcher = bin.join(name);
        fs::write(&launcher, body).unwrap();
        #[cfg(unix)]
        fs::set_permissions(
            &launcher,
            std::os::unix::fs::PermissionsExt::from_mode(0o755),
        )
        .unwrap();
        let base = Env::from_vars([
            ("HOME", dir.to_str().unwrap()),
            ("PATH", bin.to_str().unwrap()),
            ("OS", os),
        ]);
        let named = base
            .clone()
            .with_var("CF_TEST_AGY", vendor.to_str().unwrap());
        for env in [&base, &named] {
            assert_eq!(
                harness_path(Harness::Agy, env),
                Some(launcher.clone()),
                "{os}"
            );
            assert!(!missing_harnesses(env).contains(&Harness::Agy), "{os}");
        }
    }
}

fn human_notes(c: &Context, project: i64, about: &str) -> usize {
    c.inbox(c.id(project, "human"))
        .into_iter()
        .filter(|m| m.kind == "note" && m.body.contains(about))
        .count()
}

/// T-1929, 18: an unmatched Stop is told once, ever: not again across later turns, nor in the new
/// window a Close and Resume opens (the ledger holds what was told).
#[test]
fn one_unmatched_stop_is_told_once_across_later_turns_and_a_close_and_resume() {
    let home = Home::opened(1);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = agy_chief(&c, home.path());
    passes(&c, 4);
    home.user(2, "Earlier typed question");
    home.say(3, "An earlier answer.");
    home.hook("Stop", "[Pasted text from the earlier question]");
    passes(&c, 4);
    assert_eq!(human_notes(&c, project, "cannot tell whether"), 1);
    let warning = c
        .inbox(c.id(project, "human"))
        .into_iter()
        .find(|m| m.body.contains("cannot tell whether"))
        .unwrap()
        .body;
    assert!(!warning.contains("cf task cancel"), "{warning}");
    assert!(warning.contains("\"go on\" is enough"), "{warning}");
    let writes = pastes_of(&c);
    home.user(4, "Thank you");
    home.say(5, "You are welcome");
    home.hook("Stop", "Thank you");
    passes(&c, 4);
    for (n, body) in ["One real board note", "Another board note"]
        .iter()
        .enumerate()
    {
        c.note_from_consensflow(project, "chief", body);
        passes(&c, 4);
        let brief = writes.borrow().last().unwrap().clone();
        home.user(6 + 2 * n, &brief);
        home.say(7 + 2 * n, "I am checking.");
        passes(&c, 4);
        home.hook("Stop", &brief);
        passes(&c, 4);
    }
    assert_eq!(human_notes(&c, project, "cannot tell whether"), 1);
    // The project is closed and resumed: its window's record is a new one, which remembers none of
    // what was told, and the same stored Stop is not told again (the ledger holds the note).
    c.close_project(project).unwrap();
    let opened = fs::read_to_string(&home.events)
        .unwrap()
        .lines()
        .next()
        .unwrap()
        .to_owned();
    for n in 2..=4 {
        let events = Context::agy_events(home.path(), n);
        fs::create_dir_all(events.parent().unwrap()).unwrap();
        fs::write(&events, format!("{opened}\n")).unwrap();
    }
    c.resume_project(project).unwrap();
    for _ in 0..8 {
        c.advance(10_000);
        passes(&c, 2);
    }
    assert_eq!(human_notes(&c, project, "cannot tell whether"), 1);
    // That window is read: a Stop it has not seen is told.
    append(
        &Context::agy_events(home.path(), 2),
        &json!({"event": "Stop", "payload": {"conversationId": SID, "fullyIdle": true,
            "continuationActive": false, "hookEventName": "Stop",
            "lastUserInput": "[Pasted text #2 +12 lines]"}}),
    );
    home.user(10, "A last question");
    for _ in 0..8 {
        c.advance(10_000);
        passes(&c, 2);
    }
    assert_eq!(human_notes(&c, project, "cannot tell whether"), 2);
}

/// T-1929, 18: a Stop that names no input counts as unmatched, and is told once.
#[test]
fn a_stop_with_no_input_is_unmatched_and_told_once() {
    let w = worker();
    w.home.say(3, "I have a result.");
    append(
        &w.home.events,
        &json!({"event": "Stop", "payload": {"conversationId": SID, "fullyIdle": true,
            "continuationActive": false, "hookEventName": "Stop"}}),
    );
    for _ in 0..6 {
        w.c.advance(10_000);
        passes(&w.c, 1);
    }
    assert_eq!(w.outcome(), working());
    assert_eq!(chief_notes(&w.c, w.project, "cannot tell whether").len(), 1);
}

/// T-1929, 18: the note offers nothing ConsensFlow refuses: the way on is the cancel and add.
#[test]
fn the_unmatched_stop_note_offers_only_the_way_that_works() {
    let w = worker();
    w.home.say(3, "The total is seven.");
    w.home.hook("Stop", "[Pasted text #1 +40 lines]");
    assert_eq!(w.outcome(), working());
    let notes = chief_notes(&w.c, w.project, "cannot tell whether");
    assert_eq!(notes.len(), 1);
    assert!(notes[0].contains("cf task cancel") && notes[0].contains("cf task add"));
    assert!(!notes[0].contains("cf task finish"), "{}", notes[0]);
}

/// T-1929, 20: the way on the no-receipt note names reaches a fresh window: the second message's
/// id is pasted once into a new pane generation and the new task's receipt makes it work.
#[test]
fn cancel_and_add_pastes_the_new_message_into_a_fresh_window_and_it_is_received() {
    let (c, home, project, id, pastes) = unreceived(true);
    for _ in 0..25 {
        c.advance(10_000);
        passes(&c, 1);
    }
    let first_pane = c.host.last("zeus").unwrap().pane;
    let told = chief_notes(&c, project, "pasted into @zeus");
    assert_eq!(told.len(), 1);
    assert!(told[0].contains("cf task cancel T-1") && told[0].contains("cf task add"));
    c.ledger
        .borrow_mut()
        .cancel_task(project, 1, "chief")
        .unwrap();
    let next = c
        .give(project, "zeus", "Report the replacement total.")
        .message
        .unwrap()
        .id;
    // The new launch has its own hooks and record.
    let events = Context::agy_events(home.path(), 3);
    fs::create_dir_all(events.parent().unwrap()).unwrap();
    let sid = "00000000-0000-4000-8000-000000000011";
    let fresh = brain(home.path(), sid);
    fs::create_dir_all(fresh.parent().unwrap()).unwrap();
    fs::copy(&home.transcript, &fresh).unwrap();
    fs::write(&events, hook_said_in(&home, sid, &fresh)).unwrap();
    for _ in 0..14 {
        c.advance(5_000);
        passes(&c, 3);
    }
    let second_pane = c.host.last("zeus").unwrap().pane;
    assert_ne!(first_pane, second_pane, "a fresh window");
    assert_ne!(first_pane.generation, second_pane.generation);
    assert_eq!(copies_of(&pastes, id), 1, "the first message once");
    assert_eq!(copies_of(&pastes, next), 1, "the second message once");
    let second = pastes
        .borrow()
        .iter()
        .find(|body| body.contains(&format!("[ConsensFlow m-{next} ")))
        .unwrap()
        .clone();
    append(
        &fresh,
        &json!({"step_index": 2, "source": "USER_EXPLICIT", "type": "USER_INPUT", "status": "DONE",
            "content": format!("<USER_REQUEST>{second}</USER_REQUEST>")}),
    );
    passes(&c, 4);
    assert_eq!(c.task(project, 2).task.state, "working");
    assert_eq!(c.task(project, 1).task.state, "cancelled");
}

/// T-1929, 7: a brief the record holds already (the ledger knows of no hand-over of it) is never
/// pasted: it is delivered by the record alone.
#[test]
fn a_brief_the_record_holds_already_is_never_pasted() {
    let (c, home, _project, id, pastes) = unreceived(false);
    home.user(
        2,
        &format!("[ConsensFlow m-{id} · T-1 · task from @chief]\nReport the total."),
    );
    snap(&c, rows(""));
    for _ in 0..6 {
        c.advance(5_000);
        passes(&c, 2);
    }
    assert!(pastes.borrow().is_empty(), "{:?}", pastes.borrow());
    assert_eq!(c.message(id).state, "delivered");
}

/// T-1939: with its model endpoint refused agy writes an error step for each of its own retries
/// while it runs: the task is not failed by the first of them, nor by the last it wrote.
#[test]
fn agys_own_retry_errors_do_not_fail_the_task() {
    let w = worker();
    for attempt in 1..=5 {
        append(
            &w.home.transcript,
            &json!({"step_index": 2 + attempt, "source": "SYSTEM", "type": "ERROR_MESSAGE",
                "status": "DONE", "error": format!("API error (attempt {attempt}): request failed: dial tcp 127.0.0.1:63941: connect: connection refused")}),
        );
        assert_eq!(w.outcome(), working(), "after attempt {attempt}");
    }
    // Its Stop after the last of them, an error its last step: the turn failed, and main holds
    // the task to try it again (N35).
    w.stop();
    w.held_for_try(1);
}

// ---- round 2 of T-1930 (T-1989's findings 21, 22 and 26) ----

/// 21: an error after a tool step fails the task at the Stop.
#[test]
fn an_error_after_a_tool_step_fails_the_task_at_the_stop() {
    let w = worker();
    let mut tool = tool_rows();
    tool[1]["step_index"] = json!(3);
    tool[2]["step_index"] = json!(4);
    append(&w.home.transcript, &tool[1]);
    append(&w.home.transcript, &tool[2]);
    for attempt in 1..=3 {
        append(
            &w.home.transcript,
            &json!({"step_index": 4 + attempt, "source": "SYSTEM", "type": "ERROR_MESSAGE",
                "status": "DONE", "error": format!("API error (attempt {attempt}): connection refused")}),
        );
    }
    assert_eq!(w.outcome(), working());
    w.stop();
    w.held_for_try(1);
}

/// Main's retry of a failed turn (N35), on agy's own record: its words are pasted into the
/// window once each, their turn ends only on its own Stop, and the third failed end fails the task.
#[test]
fn a_failed_turn_is_tried_twice_in_the_window_and_then_fails_the_task() {
    let w = worker();
    let mut step = 2;
    let mut brief = w.brief.clone();
    for (which, wait) in [(1, 31_000), (2, 121_000)] {
        step += 1;
        append(
            &w.home.transcript,
            &json!({"step_index": step, "source": "SYSTEM", "type": "ERROR_MESSAGE",
                "status": "DONE", "error": "API error: connection refused"}),
        );
        w.home.hook("Stop", &brief);
        w.held_for_try(which);
        let sent = w.pastes.borrow().len();
        w.c.advance(wait);
        passes(&w.c, 3);
        assert_eq!(w.pastes.borrow().len(), sent + 1, "try {which}: one paste");
        brief = w.pastes.borrow()[sent].clone();
        assert!(brief.contains("Go on where you stopped."), "{brief}");
        step += 1;
        w.home.user(step, &brief);
        assert_eq!(w.outcome(), working(), "try {which}: at work again");
    }
    step += 1;
    append(
        &w.home.transcript,
        &json!({"step_index": step, "source": "SYSTEM", "type": "ERROR_MESSAGE",
            "status": "DONE", "error": "API error: connection refused"}),
    );
    w.home.hook("Stop", &brief);
    assert_eq!(w.outcome().0, "failed");
    assert_eq!(w.pastes.borrow().len(), 3, "the brief and two tries");
}

/// 22: a person's line typed while the board's turn is at work, answered and stopped: the task's
/// turn is over with no result, and the chief is told once.
#[test]
fn a_persons_line_answered_while_the_task_was_at_work_ends_its_turn_with_no_result_and_one_note() {
    let w = worker();
    w.home.say(3, "I am checking.");
    w.home.user(4, "Which window am I in?");
    w.home.say(5, "This is the worker window.");
    assert_eq!(w.outcome(), working());
    w.home.hook("Stop", "Which window am I in?");
    for _ in 0..3 {
        w.c.advance(10_000);
        passes(&w.c, 2);
    }
    assert_eq!(w.outcome(), working(), "no result, the task not finished");
    assert!(w.c.finish_task(w.project, 1, "chief").is_err());
    let told = chief_notes(&w.c, w.project, "got no result in @zeus's window on T-1");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("cf task cancel T-1"), "{}", told[0]);
}

/// 22: an agy chief's window typed in while a board turn is at work is at rest after the person's
/// own Stop: the next note goes in.
#[test]
fn an_agy_chief_typed_in_during_a_board_turn_takes_the_next_note() {
    let home = Home::opened(1);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = agy_chief(&c, home.path());
    passes(&c, 4);
    let writes = pastes_of(&c);
    c.note_from_consensflow(project, "chief", "First note.");
    passes(&c, 4);
    let brief = writes.borrow().last().unwrap().clone();
    home.user(2, &brief);
    home.say(3, "Working.");
    home.user(4, "A person's question");
    home.say(5, "An answer.");
    home.hook("Stop", "A person's question");
    for _ in 0..6 {
        c.advance(10_000);
        passes(&c, 2);
    }
    c.note_from_consensflow(project, "chief", "Second note.");
    for _ in 0..6 {
        c.advance(10_000);
        passes(&c, 2);
    }
    assert_eq!(writes.borrow().len(), 2, "the second note was pasted");
}

/// 26: a held delivery to an agy chief tells the human once; the chief gets no note that would
/// queue behind the held message.
#[test]
fn a_held_delivery_to_an_agy_chief_tells_the_human_and_not_the_chief() {
    let home = Home::opened(1);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = agy_chief(&c, home.path());
    passes(&c, 3);
    let note = c.note_from_consensflow(project, "chief", "Review the figures.");
    for wait in [31_000, 200_000] {
        c.advance(wait);
        passes(&c, 4);
    }
    let human = c
        .inbox(c.id(project, "human"))
        .into_iter()
        .filter(|m| m.kind == "note" && m.body.contains(&format!("m-{}", note.id)))
        .count();
    assert_eq!(human, 1);
}

// ---- T-2585: who is told of a turn ended with no result, or of a Stop tied to no message ----

/// Every note in the project that names `about`, to anyone.
fn notes_naming(c: &Context, project: i64, about: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for handle in ["human", "chief", "zeus"] {
        let Some(id) = c
            .project(project)
            .participants
            .iter()
            .find(|each| each.handle == handle)
            .map(|each| each.id)
        else {
            continue;
        };
        found.extend(
            c.inbox(id)
                .into_iter()
                .filter(|m| m.kind == "note" && m.body.contains(about))
                .map(|m| (handle.to_owned(), m.body)),
        );
    }
    found
}

/// m-22450: an agy chief at work on its own step (`cf task add --self`), a line typed in its
/// window answered: no result rests on the chief's turn, and nobody is told; a Stop tied to no
/// message is the person's to see, never the chief's.
#[test]
fn field_a_chief_at_work_on_its_own_step_is_sent_no_note_of_its_own_window() {
    let home = Home::opened(1);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = agy_chief(&c, home.path());
    passes(&c, 4);
    let writes = pastes_of(&c);
    c.create_task(
        project,
        cf_ledger::NewTask {
            from: "chief".to_owned(),
            to: Some("chief".to_owned()),
            body: "Check the parser".to_owned(),
            ..cf_ledger::NewTask::default()
        },
    );
    passes(&c, 4);
    let brief = writes.borrow().last().unwrap().clone();
    home.user(2, &brief);
    home.say(3, "Checking.");
    passes(&c, 3);
    assert_eq!(c.task(project, 1).task.state, "working");
    home.user(4, "A person's question");
    home.say(5, "An answer.");
    home.hook("Stop", "A person's question");
    for _ in 0..4 {
        c.advance(10_000);
        passes(&c, 2);
    }
    assert_eq!(notes_naming(&c, project, "got no result"), []);
    home.user(6, "Another question");
    home.say(7, "Another answer.");
    home.hook("Stop", "[Pasted text #3 +9 lines]");
    for _ in 0..4 {
        c.advance(10_000);
        passes(&c, 2);
    }
    let told = notes_naming(&c, project, "cannot tell whether @chief's window");
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].0, "human");
    assert!(told[0].1.contains("\"go on\" is enough"), "{}", told[0].1);
    assert!(!told[0].1.contains(" on T-1"), "{}", told[0].1);
}

/// A member's own task whose turn a typed line ended: its requester is told once for the
/// message, naming it, across looks and a daemon's restart.
#[test]
fn a_members_turn_ended_with_no_result_is_told_once_for_its_message_across_a_restart() {
    let w = worker();
    let brief = w.c.task(w.project, 1).messages[0].id;
    w.home.say(3, "I am checking.");
    w.home.user(4, "Which window am I in?");
    w.home.say(5, "This is the worker window.");
    w.home.hook("Stop", "Which window am I in?");
    for _ in 0..3 {
        w.c.advance(10_000);
        passes(&w.c, 2);
    }
    let key = format!("m-{brief} got no result in @zeus's window on T-1");
    let told = notes_naming(&w.c, w.project, &key);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].0, "chief");
    assert!(told[0].1.starts_with(&key), "{}", told[0].1);
    w.c.ledger.borrow_mut().suspend_for_restart().unwrap();
    let restarted = w.c.make();
    restarted.settle_after_restart().unwrap();
    restarted.resume_project(w.project).unwrap();
    later_launches(&w.home, 3, 6);
    for _ in 0..12 {
        w.c.advance(10_000);
        restarted.pass().unwrap();
    }
    assert_eq!(notes_naming(&w.c, w.project, &key).len(), 1);
}

/// T-2590 (m-22287): a member's follow-up brief (`--after`) in a window resumed after a close.
/// The resumed conversation's record holds the earlier launch's turns, whose Stops went with its
/// folder; this launch's hooks saw only its own opening (`initialNumSteps`). The brief is handed
/// once, its turn shows in the record, and the task is working with nobody typing into the pane.
#[test]
fn field_a_members_after_brief_in_a_resumed_window_is_handed_once_and_the_task_works() {
    let w = worker_given(|c, project| {
        c.create_task(
            project,
            cf_ledger::NewTask {
                from: "chief".to_owned(),
                pool: Some("worker".to_owned()),
                tier: Some("standard".to_owned()),
                body: "Report the answer.".to_owned(),
                ..cf_ledger::NewTask::default()
            },
        );
    });
    w.home.say(3, "Seven.");
    w.stop();
    w.c.ledger
        .borrow_mut()
        .record_result(w.project, 1, "The answer is seven.")
        .unwrap();
    passes(&w.c, 4);
    w.c.ledger
        .borrow_mut()
        .accept_task(w.project, 1, "chief")
        .unwrap();
    passes(&w.c, 2);
    // The close ends the window's program, which its exit shows.
    w.c.host.exits_showing(Some(0), None, None);
    let session = w.c.task(w.project, 1).task.assignee.unwrap();
    w.c.close_project(w.project).unwrap();
    w.c.exit(&session);
    // The first launch's folder went with its window: none of its Stops is seen again.
    fs::remove_dir_all(w.home.events.parent().unwrap()).unwrap();
    // The resumed launch: its own opening is the second of its words in the record, and the only
    // one its hooks saw.
    let launches: Vec<PathBuf> = vec![Context::agy_events(w.home.path(), 4)];
    for events in &launches {
        fs::create_dir_all(events.parent().unwrap()).unwrap();
        fs::write(events, "").unwrap();
    }
    let hook = |name: &str, steps: Option<u64>, input: &str| {
        let mut payload = json!({
            "conversationId": SID, "transcriptPath": w.home.transcript,
            "lastUserInput": input, "hookEventName": name,
        });
        if let Some(steps) = steps {
            payload["initialNumSteps"] = json!(steps);
        }
        if name == "Stop" {
            payload["fullyIdle"] = json!(true);
            payload["continuationActive"] = json!(false);
            payload["terminationReason"] = json!("NO_TOOL_CALL");
        }
        for events in &launches {
            append(events, &json!({"event": name, "payload": payload}));
        }
    };
    hook("SessionStart", None, OPENING);
    w.home.user(4, OPENING);
    hook("PreInvocation", Some(5), OPENING);
    w.home.say(5, "ready");
    hook("Stop", None, OPENING);
    w.c.resume_project(w.project).unwrap();
    for _ in 0..6 {
        w.c.advance(10_000);
        passes(&w.c, 2);
    }
    let pasted = w.pastes.borrow().len();
    w.c.create_task(
        w.project,
        cf_ledger::NewTask {
            from: "chief".to_owned(),
            after: Some(1),
            body: "Now the second figure".to_owned(),
            ..cf_ledger::NewTask::default()
        },
    );
    for _ in 0..4 {
        w.c.advance(10_000);
        passes(&w.c, 2);
    }
    let brief = w
        .pastes
        .borrow()
        .iter()
        .skip(pasted)
        .find(|text| text.contains("T-2") && text.contains("Now the second figure"))
        .cloned()
        .expect("the follow-up brief was pasted into the resumed window");
    w.home.user(6, &brief);
    hook("PreInvocation", Some(7), &brief);
    w.home.say(7, "Working on it.");
    for _ in 0..4 {
        w.c.advance(10_000);
        passes(&w.c, 2);
    }
    assert_eq!(w.c.task(w.project, 2).task.state, "working");
    let again = w
        .pastes
        .borrow()
        .iter()
        .filter(|text| text.contains("T-2") && text.contains("Now the second figure"))
        .count();
    assert_eq!(again, 1, "handed once");
}

// ---- T-2587: a one-shot hand-over ends with its window ----

/// An agy chief handed `first` once, its host's answer uncertain: its window's record never
/// shows it. Returns the context, the home, the project, the note and the pastes.
fn handed_uncertain() -> (Context, Home, i64, i64, Rc<RefCell<Vec<String>>>) {
    let home = Home::opened(1);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = agy_chief(&c, home.path());
    passes(&c, 3);
    let pastes = pastes_of(&c);
    c.host.uncertain_pastes.set(true);
    let first = c.note_from_consensflow(project, "chief", "first note");
    passes(&c, 3);
    c.host.uncertain_pastes.set(false);
    assert_eq!(c.message(first.id).state, "delivering");
    assert!(c.message(first.id).receipt.get("handoffFinished").is_none());
    (c, home, project, first.id, pastes)
}

fn chief_reads(c: &Context, project: i64, id: i64) {
    let chief = c.id(project, "chief");
    c.ledger
        .borrow_mut()
        .receive_read(
            chief,
            &[id],
            cf_ledger::Read::Inbox,
            &cf_proto::cf_word::CfWord::bare(),
        )
        .unwrap();
}

/// m-22651: a launch's first message the pane host turned back at its gate (`look-again`, nothing
/// written) was taken for handed over: it waited in a record that could never show it, was said
/// "handed over once", and held its window's queue for good (the field's was a resumed chief's
/// first note; every agy window's first message goes the same way, `hand_first`). Turned back, it
/// is handed over to nobody and owed still, said held for the host's reason, and pasted once at
/// the next look the host takes, where the record shows it.
#[test]
fn field_a_first_message_the_host_turned_back_is_pasted_once_at_the_next_look() {
    let home = Home::opened(2);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = c
        .open_project(json!({"directory": home.path(), "name": "turned-back",
            "chief": {"harness": "claude-code", "model": "claude-opus-5"},
            "staff": [{"agent": "zeus", "harness": "agy", "role": "worker", "tier": "standard",
                "model": "gpt-oss-120b-medium"}]}))
        .unwrap()
        .unwrap()
        .id;
    let pastes = pastes_of(&c);
    *c.host.paste_refused_as.borrow_mut() =
        Some(("look-again".to_owned(), "box-changed".to_owned()));
    let first = c
        .give(project, "zeus", "Report the answer.")
        .message
        .unwrap()
        .id;
    passes(&c, 3);
    assert!(copies_of(&pastes, first) >= 1, "its paste was asked");
    let handed = |c: &Context| {
        c.ledger
            .borrow()
            .sqlite()
            .query_row(
                "SELECT COUNT(*) FROM event WHERE kind = 'delivery.handed'
                   AND json_extract(data, '$.message') = ?",
                [first],
                |row| row.get::<_, i64>(0),
            )
            .unwrap()
    };
    assert_eq!(c.message(first).state, "delivering", "owed still");
    assert_eq!(handed(&c), 0, "nothing was handed over");
    assert!(
        c.ledger
            .borrow()
            .handed_unshown(project)
            .unwrap()
            .iter()
            .all(|(id, _)| *id != first),
        "handed over to nobody"
    );
    // Past the arrival limit, still turned back: no word of a hand-over.
    c.advance(70_000);
    passes(&c, 4);
    let warned = c.log.warnings.borrow().clone();
    assert!(
        warned
            .iter()
            .all(|line| !line.contains(&format!("m-{first} was handed over once"))),
        "{warned:?}"
    );
    let held: Vec<String> = c
        .trace
        .lines
        .borrow()
        .iter()
        .filter_map(|line| match &line.what {
            cf_proto::trace::Traced::Window {
                event:
                    cf_proto::trace::WindowEvent::DeliveryHeld {
                        message, reason, ..
                    },
                ..
            } if *message == first => Some(reason.clone()),
            _ => None,
        })
        .collect();
    assert!(
        held.iter()
            .any(|reason| reason.contains("first message") && reason.ends_with("box-changed")),
        "the host's reason is traced: {held:?}"
    );
    // The host takes it at the next look: one paste, and the record shows it.
    *c.host.paste_refused_as.borrow_mut() = None;
    let asked = copies_of(&pastes, first);
    passes(&c, 3);
    assert_eq!(copies_of(&pastes, first), asked + 1, "pasted once");
    assert_eq!(handed(&c), 1);
    let sent = pastes.borrow().last().unwrap().clone();
    home.user(2, &sent);
    passes(&c, 3);
    assert_eq!(c.message(first).state, "delivered");
    assert_eq!(c.task(project, 1).task.state, "working");
    assert_eq!(copies_of(&pastes, first), asked + 1, "never pasted again");
}

/// A resumed agy chief whose turn was cut, its window's host turning back the cut note (its
/// first message) twice: `unsent-text`, then `look-again`. The note's id.
fn resumed_chief_turned_back() -> (Context, Home, i64, i64, Rc<RefCell<Vec<String>>>, i64) {
    let (c, home, project, chief, pastes) = fresh_chief();
    let first = c.note_from_consensflow(project, "chief", "Begin the turn.");
    run(&c, 8);
    let initial = pastes.borrow()[0].clone();
    home.first_message(&initial);
    run(&c, 6);
    assert_eq!(c.message(first.id).state, "delivered");
    c.close_project(project).unwrap();
    c.exit("chief");
    *c.host.paste_refused_as.borrow_mut() = Some((
        "unsent-text".to_owned(),
        "the human has unsent text in the window".to_owned(),
    ));
    c.resume_project(project).unwrap();
    run(&c, 8);
    let launched = c.host.last("chief").unwrap();
    assert!(launched
        .argv
        .windows(2)
        .any(|pair| pair[0] == "--conversation" && pair[1] == SID));
    let cut = c
        .inbox(chief)
        .into_iter()
        .find(|m| m.body.contains("stopped in the middle of your turn"))
        .expect("the cut note")
        .id;
    let held = |end: &str| {
        c.trace.lines.borrow().iter().any(|line| {
            matches!(&line.what, cf_proto::trace::Traced::Window {
                event: cf_proto::trace::WindowEvent::DeliveryHeld { message, reason, .. }, ..
            } if *message == cut && reason.contains("first message") && reason.ends_with(end))
        })
    };
    assert!(held("the human has unsent text in the window"));
    *c.host.paste_refused_as.borrow_mut() =
        Some(("look-again".to_owned(), "box-changed".to_owned()));
    run(&c, 4);
    assert!(held("box-changed"));
    (c, home, project, chief, pastes, cut)
}

fn stamps(c: &Context, id: i64) -> (Option<String>, Option<i64>) {
    c.ledger
        .borrow()
        .sqlite()
        .query_row(
            "SELECT handed_at, pasted_into FROM message WHERE id = ?",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap()
}

/// m-22651's own path (T-2639): a resumed chief's cut note, turned back by its window's host with
/// nothing written, read whole in the chief's inbox while its paste was at the host, after the
/// ledger admitted it and before the host's answer. The turn-back finds the read and the note is
/// read at once: when the host takes pastes again, it is pasted nowhere.
#[test]
fn field_a_resumed_chiefs_first_note_read_whole_while_turned_back_is_read_at_the_turn_back() {
    let (c, _home, project, _chief, pastes, cut) = resumed_chief_turned_back();
    let stalled = c
        .host
        .request_holds
        .hold(|args| args[0] == "pane.write_paste");
    run(&c, 2);
    assert!(
        stamps(&c, cut).0.is_some(),
        "admitted, its paste at the host"
    );
    chief_reads(&c, project, cut);
    assert_eq!(c.message(cut).receipt["readEarly"], "inbox");
    assert_eq!(c.message(cut).state, "delivering", "the read is kept");
    stalled.open();
    c.settle();
    assert_eq!(c.message(cut).state, "read", "the turn-back found the read");
    assert_eq!(c.message(cut).receipt["read"], "inbox");
    assert_eq!(stamps(&c, cut), (None, None));
    let before = copies_of(&pastes, cut);
    *c.host.paste_refused_as.borrow_mut() = None;
    run(&c, 6);
    assert_eq!(
        copies_of(&pastes, cut),
        before,
        "never pasted after the read"
    );
    assert_eq!(c.message(cut).state, "read");
}

/// The same read, and the host takes the next paste at once: the read is found before it, and
/// nothing is pasted.
#[test]
fn field_a_resumed_chiefs_first_note_read_whole_between_turn_backs_is_not_pasted_when_the_host_takes_pastes(
) {
    let (c, _home, project, _chief, pastes, cut) = resumed_chief_turned_back();
    chief_reads(&c, project, cut);
    let before = copies_of(&pastes, cut);
    *c.host.paste_refused_as.borrow_mut() = None;
    run(&c, 6);
    assert_eq!(
        copies_of(&pastes, cut),
        before,
        "never pasted after the read"
    );
    assert_eq!(c.message(cut).state, "read");
    assert!(c.message(cut).receipt.get("handoffFinished").is_none());
}

/// T-2639: a first note cancelled while its last turned-back paste was on its way to the host
/// is no note that waits: the window's turn-back tells nobody it waits, and it stays cancelled.
#[test]
fn a_first_note_cancelled_while_its_window_turns_it_back_is_said_to_wait_nowhere() {
    let (c, _home, project, _chief, _pastes, cut) = resumed_chief_turned_back();
    let stalled = c
        .host
        .request_holds
        .hold(|args| args[0] == "pane.write_paste");
    c.advance(605_000);
    run(&c, 2);
    assert!(
        stamps(&c, cut).0.is_some(),
        "admitted before the host's answer"
    );
    c.ledger
        .borrow_mut()
        .cancel_message(cut, "withdrawn by the test")
        .unwrap();
    c.advance(1);
    stalled.open();
    c.settle();
    run(&c, 3);
    assert_eq!(c.message(cut).state, "cancelled");
    let human = c.id(project, "human");
    let told: Vec<String> = c
        .inbox(human)
        .into_iter()
        .filter(|m| m.body.contains(&format!("m-{cut}")))
        .map(|m| m.body)
        .collect();
    assert!(told.is_empty(), "{told:?}");
}

/// T-2639: the host took a one-shot window's first paste, and the ledger then failed to write
/// that it was handed over: what the host did stands. The paste is not taken for turned back,
/// its marks stay, and it is never pasted again once the ledger writes again.
#[test]
fn a_first_paste_the_host_took_is_never_pasted_again_when_the_ledger_fails_to_note_it() {
    let home = Home::opened(2);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = c
        .open_project(json!({"directory": home.path(), "name": "unnoted",
            "chief": {"harness": "claude-code", "model": "claude-opus-5"},
            "staff": [{"agent": "zeus", "harness": "agy", "role": "worker", "tier": "standard",
                "model": "gpt-oss-120b-medium"}]}))
        .unwrap()
        .unwrap()
        .id;
    let pastes = pastes_of(&c);
    c.ledger
        .borrow()
        .sqlite()
        .execute_batch(
            "CREATE TEMP TRIGGER unnoted BEFORE INSERT ON event
               WHEN NEW.kind = 'delivery.handed'
             BEGIN SELECT RAISE(FAIL, 'the test fails the note'); END;",
        )
        .unwrap();
    let first = c
        .give(project, "zeus", "Report the answer.")
        .message
        .unwrap()
        .id;
    passes(&c, 3);
    assert_eq!(copies_of(&pastes, first), 1, "the host took it");
    let (handed, pasted) = stamps(&c, first);
    assert!(handed.is_some() && pasted.is_some(), "its marks stay");
    c.ledger
        .borrow()
        .sqlite()
        .execute_batch("DROP TRIGGER unnoted")
        .unwrap();
    passes(&c, 3);
    c.advance(70_000);
    passes(&c, 3);
    assert_eq!(copies_of(&pastes, first), 1, "never pasted again");
}

/// T-2639: the one look past the arrival limit says whether the box shows only where its answer
/// is fresh, and from the window it was asked of: a snapshot answered after a stall over the
/// slow-read limit, or after the window was replaced, says nothing of the box.
#[test]
fn the_one_look_says_nothing_of_the_box_when_answered_late_or_from_a_replaced_window() {
    use cf_proto::trace::{Traced, WindowEvent};

    let unseen_of = |c: &Context, id: i64| -> Vec<Option<bool>> {
        c.trace
            .lines
            .borrow()
            .iter()
            .filter_map(|line| match &line.what {
                Traced::Window {
                    event:
                        WindowEvent::Unseen {
                            message, box_shown, ..
                        },
                    ..
                } if *message == id => Some(*box_shown),
                _ => None,
            })
            .collect()
    };
    let stalled_look = |c: &Context| {
        let taken = std::cell::Cell::new(false);
        c.host.request_holds.hold(move |args| {
            let hold =
                args[0] == "pane.snapshot" && args[1].get("bottom").is_some() && !taken.get();
            if hold {
                taken.set(true);
            }
            hold
        })
    };
    for replaced in [false, true] {
        let home = Home::opened(1);
        let c = engine(&home);
        snap(&c, rows(""));
        let project = agy_chief(&c, home.path());
        passes(&c, 3);
        let first = c.note_from_consensflow(project, "chief", "first note");
        passes(&c, 3);
        let stalled = stalled_look(&c);
        c.advance(70_000);
        passes(&c, 4);
        if replaced {
            let original = c.host.last("chief").unwrap().pane;
            chief_reads(&c, project, first.id);
            c.close_project(project).unwrap();
            c.exit("chief");
            c.resume_project(project).unwrap();
            passes(&c, 3);
            assert_ne!(c.host.last("chief").unwrap().pane, original);
        } else {
            c.advance(12_000);
        }
        stalled.open();
        passes(&c, 2);
        assert_eq!(unseen_of(&c, first.id), [None], "replaced: {replaced}");
    }
}

/// m-22294: a message handed once before its window ended, with no read kept, is begun again
/// in the next window and never pasted; past the arrival window the chief's inbox read receives
/// it, and the note behind it is pasted once.
#[test]
fn field_a_message_handed_once_before_its_window_ended_is_received_by_a_read_in_the_next_window() {
    let (c, home, project, first, pastes) = handed_uncertain();
    c.exit("chief");
    later_launches(&home, 2, 4);
    c.resume_project(project).unwrap();
    for _ in 0..40 {
        c.advance(5_000);
        passes(&c, 2);
        if c.message(first).state == "delivering" {
            break;
        }
    }
    assert_eq!(c.message(first).state, "delivering", "begun again");
    assert_eq!(copies_of(&pastes, first), 1, "never pasted again");
    c.advance(200_000);
    passes(&c, 4);
    chief_reads(&c, project, first);
    assert_eq!(c.message(first).state, "read");
    let second = c.note_from_consensflow(project, "chief", "second note");
    passes(&c, 4);
    assert_eq!(copies_of(&pastes, second.id), 1);
    assert_eq!(copies_of(&pastes, first), 1);
}

/// The same over a daemon's restart, its receipt saying nothing of the hand-over's end (a row
/// of a daemon before 3.0.7-alpha.22).
#[test]
fn field_a_message_handed_once_before_a_restart_is_received_by_a_read_in_the_next_window() {
    let (c, home, project, first, pastes) = handed_uncertain();
    c.ledger.borrow_mut().suspend_for_restart().unwrap();
    let restarted = c.make();
    restarted.settle_after_restart().unwrap();
    later_launches(&home, 2, 4);
    restarted.resume_project(project).unwrap();
    for _ in 0..6 {
        c.advance(5_000);
        restarted.pass().unwrap();
    }
    assert_eq!(c.message(first).state, "delivering", "begun again");
    c.advance(200_000);
    for _ in 0..4 {
        restarted.pass().unwrap();
    }
    chief_reads(&c, project, first);
    assert_eq!(c.message(first).state, "read");
    let second = c.note_from_consensflow(project, "chief", "second note");
    for _ in 0..4 {
        restarted.pass().unwrap();
    }
    assert_eq!(copies_of(&pastes, second.id), 1);
    assert_eq!(copies_of(&pastes, first), 1);
}

/// In the next window the chief reads the message inside the arrival window: past it, the read
/// kept receives it with no second read, no held-message note is written for it, and the next
/// note goes.
#[test]
fn field_a_message_read_before_its_hold_in_the_next_window_is_received_by_the_hold() {
    let (c, home, project, first, pastes) = handed_uncertain();
    c.exit("chief");
    later_launches(&home, 2, 4);
    c.resume_project(project).unwrap();
    for _ in 0..6 {
        c.advance(5_000);
        passes(&c, 2);
    }
    assert_eq!(c.message(first).state, "delivering");
    chief_reads(&c, project, first);
    assert_eq!(c.message(first).state, "delivering", "the read is kept");
    let second = c.note_from_consensflow(project, "chief", "second note");
    c.advance(200_000);
    passes(&c, 4);
    assert_eq!(c.message(first).state, "read");
    assert_eq!(c.message(first).receipt["read"], "inbox");
    passes(&c, 4);
    assert_eq!(copies_of(&pastes, second.id), 1, "the next note goes");
    assert_eq!(
        notes_naming(&c, project, &format!("m-{first} was pasted into")),
        [],
        "no held-message note for it"
    );
}

/// The control of the pane's comparison: an uncertain hand-over given back with its window
/// still open, begun again in the same pane, stays held after a read.
#[test]
fn field_an_uncertain_handoff_given_back_in_its_own_window_stays_held() {
    let (c, _home, project, first, pastes) = handed_uncertain();
    c.ledger
        .borrow_mut()
        .retry_delivery(first, "the conversation switched", false)
        .unwrap();
    for _ in 0..4 {
        c.advance(5_000);
        passes(&c, 2);
    }
    assert_eq!(c.message(first).state, "delivering", "begun again");
    c.advance(200_000);
    passes(&c, 4);
    chief_reads(&c, project, first);
    assert_eq!(c.message(first).state, "delivering");
    assert_eq!(copies_of(&pastes, first), 1);
}

/// The person is told, of a hand-over to the chief's window not known finished, to close and
/// open the window after asking for the read; of one known finished, only to ask for the read.
#[test]
fn the_held_note_to_the_person_says_the_way_on_for_the_chiefs_window() {
    let (c, _home, project, first, _pastes) = handed_uncertain();
    c.advance(200_000);
    passes(&c, 4);
    let told = notes_naming(
        &c,
        project,
        &format!("m-{first} was pasted into @chief's window"),
    );
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].0, "human");
    assert!(
        told[0].1.ends_with("then close the chief's window and open it again: ConsensFlow could not confirm that its paste into this window ended, and the window's close ends it. The chief's later messages follow."),
        "{}",
        told[0].1
    );
}

// ---- T-2606: a window opens with no prompt of ConsensFlow's ----

/// Looks and timers enough for a window to come up and a paste to go.
fn run(c: &Context, times: usize) {
    for _ in 0..times {
        c.advance(500);
        c.timers.fire_next();
        c.settle();
        passes(c, 1);
    }
}

fn native_of(c: &Context, participant: i64) -> Option<String> {
    c.ledger
        .borrow()
        .current_conversation(participant)
        .unwrap()
        .and_then(|conversation| conversation.native_session)
}

/// A fresh agy chief with nothing queued: one pane launched with no prompt, at rest.
fn fresh_chief() -> (Context, Home, i64, i64, Rc<RefCell<Vec<String>>>) {
    let home = Home::empty(1);
    let c = engine(&home);
    snap(&c, rows(""));
    let pastes = pastes_of(&c);
    let project = agy_chief(&c, home.path());
    run(&c, 8);
    let chief = c.id(project, "chief");
    (c, home, project, chief, pastes)
}

/// The proof that the engine reads a window with no record yet as at rest: a fresh agy chief
/// with nothing queued comes up with no opening turn, at rest, nothing pasted and no
/// conversation named.
#[test]
fn a_fresh_chief_with_nothing_queued_comes_up_at_rest_with_no_turn() {
    let (c, home, _project, chief, pastes) = fresh_chief();
    let launched = c.host.last("chief").unwrap();
    assert!(
        !launched
            .argv
            .iter()
            .any(|arg| arg == "-i" || arg.contains("ready")),
        "{:?}",
        launched.argv
    );
    assert!(pastes.borrow().is_empty(), "{:?}", pastes.borrow());
    assert_eq!(
        c.dispatcher.activity(chief).state,
        cf_engine::ActivityState::Idle,
        "{:?}",
        c.dispatcher.activity(chief)
    );
    assert_eq!(native_of(&c, chief), None);
    assert!(!home.events.exists(), "agy was told nothing");
    assert_eq!(c.host.opened().len(), 1, "one launch, never given up");
}

/// The board's first message to a fresh chief is pasted once; agy makes the conversation for
/// it, and the engine binds the chief's conversation to it in place.
#[test]
fn a_board_message_to_a_fresh_chief_with_no_conversation_is_pasted_once_and_makes_it() {
    let (c, home, project, chief, pastes) = fresh_chief();
    let conversation = c
        .ledger
        .borrow()
        .current_conversation(chief)
        .unwrap()
        .unwrap()
        .id;
    let note = c.note_from_consensflow(project, "chief", "Look at the board.");
    run(&c, 8);
    assert_eq!(copies_of(&pastes, note.id), 1);
    let pasted = pastes.borrow()[0].clone();
    // At work on its first message until agy names the conversation: nothing else is pasted.
    let other = c.note_from_consensflow(project, "chief", "And this.");
    run(&c, 4);
    assert_eq!(pastes.borrow().len(), 1, "{:?}", pastes.borrow());
    home.first_message(&pasted);
    run(&c, 4);
    let now = c
        .ledger
        .borrow()
        .current_conversation(chief)
        .unwrap()
        .unwrap();
    assert_eq!(now.id, conversation, "bound in place, not switched");
    assert_eq!(now.native_session.as_deref(), Some(SID));
    home.say(1, "Done.");
    home.hook("Stop", &pasted);
    run(&c, 8);
    assert_eq!(copies_of(&pastes, note.id), 1);
    assert_eq!(copies_of(&pastes, other.id), 1, "the next goes at rest");
}

/// A fresh member's brief is pasted once, the first step of the conversation agy makes for
/// it: no opening, the conversation bound in place with the role text kept on it, and the
/// task works.
#[test]
fn a_fresh_members_brief_is_its_conversations_first_step() {
    let home = Home::empty(2);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = c
        .open_project(json!({"directory": home.path(), "name": "worker-probe",
            "chief": {"harness": "claude-code", "model": "claude-opus-5"},
            "staff": [{"agent": "zeus", "harness": "agy", "role": "worker", "tier": "standard",
                "model": "gpt-oss-120b-medium"}]}))
        .unwrap()
        .unwrap()
        .id;
    let pastes = pastes_of(&c);
    c.give(project, "zeus", "Report the answer.");
    run(&c, 8);
    assert_eq!(pastes.borrow().len(), 1, "{:?}", pastes.borrow());
    let brief = pastes.borrow()[0].clone();
    let launched = c.host.last("zeus").unwrap();
    assert!(
        !launched.argv.iter().any(|arg| arg == "-i"),
        "{:?}",
        launched.argv
    );
    let zeus = c.id(project, "zeus");
    let conversation = c
        .ledger
        .borrow()
        .current_conversation(zeus)
        .unwrap()
        .unwrap()
        .id;
    let role = c
        .ledger
        .borrow()
        .conversation_role_text(conversation)
        .unwrap();
    home.first_message(&brief);
    run(&c, 4);
    let now = c
        .ledger
        .borrow()
        .current_conversation(zeus)
        .unwrap()
        .unwrap();
    assert_eq!(now.id, conversation);
    assert_eq!(now.native_session.as_deref(), Some(SID));
    assert_eq!(
        c.ledger
            .borrow()
            .conversation_role_text(conversation)
            .unwrap(),
        role,
        "the role text stays on it"
    );
    assert_eq!(c.task(project, 1).task.state, "working");
    home.say(1, "Seven.");
    home.hook("Stop", &brief);
    run(&c, 6);
    let results: Vec<String> = c
        .task(project, 1)
        .messages
        .into_iter()
        .filter(|m| m.kind == "result")
        .map(|m| m.body)
        .collect();
    assert_eq!(results, ["Seven."]);
    assert_eq!(pastes.borrow().len(), 1);
}

/// A chief that had one message, closed and resumed: the launch resumes the conversation,
/// writes where it began, and is at rest at once.
fn resumed_fresh_chief() -> (Context, Home, i64, i64, Rc<RefCell<Vec<String>>>) {
    let (c, home, project, chief, pastes) = fresh_chief();
    let note = c.note_from_consensflow(project, "chief", "Look at the board.");
    run(&c, 8);
    let pasted = pastes.borrow()[0].clone();
    home.first_message(&pasted);
    home.say(1, "Done.");
    home.hook("Stop", &pasted);
    run(&c, 6);
    assert_eq!(copies_of(&pastes, note.id), 1);
    let first = latest_events(&c);
    c.close_project(project).unwrap();
    c.exit("chief");
    // The first launch's folder goes with its window, as the daemon's launch files remove it.
    gone_with_its_window(&home, &first, false);
    c.resume_project(project).unwrap();
    run(&c, 8);
    (c, home, project, chief, pastes)
}

/// A closed launch's folder goes as the daemon removes it: at its window's close
/// (`forget_launch`), or every one at a start (`sweep_launches`).
fn gone_with_its_window(home: &Home, events: &Path, at_a_start: bool) {
    let root = home.path().to_str().unwrap();
    if at_a_start {
        cf_harness::sweep_launches(root).unwrap();
    } else {
        let name = events
            .parent()
            .unwrap()
            .file_name()
            .unwrap()
            .to_str()
            .unwrap();
        cf_harness::forget_launch(root, &cf_harness::contract::LaunchId::new(name).unwrap())
            .unwrap();
    }
    assert!(!events.exists(), "the launch's folder went");
}

/// The notes in `participant`'s inbox that tell it its turn was cut.
fn cut_notes(c: &Context, participant: i64) -> usize {
    c.inbox(participant)
        .into_iter()
        .filter(|message| message.body.contains("stopped in the middle of your turn"))
        .count()
}

/// A chief whose turn ended on agy's Stop, its window closed and its launch's folder gone (at
/// the close or at the next start), is told of no cut turn when it opens again: what its hooks
/// said is kept past the folder (m-22656). A resumed launch's turn the same, at the third
/// opening.
#[test]
fn a_finished_turn_whose_launch_folder_went_is_told_as_no_cut() {
    for at_a_start in [false, true] {
        let (c, home, project, chief, _pastes) = fresh_chief();
        c.note_from_consensflow(project, "chief", "Look at the board.");
        run(&c, 8);
        let first = latest_events(&c);
        let pasted = pastes_of_last(&c);
        home.first_message(&pasted);
        home.say(1, "Done.");
        home.hook("Stop", &pasted);
        run(&c, 6);
        c.close_project(project).unwrap();
        c.exit("chief");
        gone_with_its_window(&home, &first, at_a_start);
        c.resume_project(project).unwrap();
        run(&c, 8);
        assert_eq!(
            cut_notes(&c, chief),
            0,
            "second opening, at a start: {at_a_start}"
        );
        // The second launch's mark made the first's turns history: what was kept of them went.
        let kept = |events: &Path| {
            let launch = events.parent().unwrap().file_name().unwrap().to_owned();
            home.path()
                .join("integrations/agy-kept")
                .join(format!("{}.jsonl", launch.to_str().unwrap()))
        };
        assert!(!kept(&first).exists(), "at a start: {at_a_start}");
        // The resumed launch's own turn, ended on its Stop, then closed and gone.
        let second = latest_events(&c);
        c.note_from_consensflow(project, "chief", "The next step.");
        run(&c, 8);
        let pasted = pastes_of_last(&c);
        home.user(2, &pasted);
        append(
            &second,
            &json!({"event": "PreInvocation", "payload": {"conversationId": SID,
                "transcriptPath": home.transcript, "lastUserInput": pasted,
                "hookEventName": "PreInvocation", "initialNumSteps": 3}}),
        );
        home.say(3, "Done again.");
        append(
            &second,
            &json!({"event": "Stop", "payload": {"conversationId": SID,
                "transcriptPath": home.transcript, "lastUserInput": pasted,
                "hookEventName": "Stop", "fullyIdle": true, "continuationActive": false}}),
        );
        run(&c, 6);
        c.close_project(project).unwrap();
        c.exit("chief");
        gone_with_its_window(&home, &second, at_a_start);
        c.resume_project(project).unwrap();
        run(&c, 8);
        assert_eq!(
            cut_notes(&c, chief),
            0,
            "third opening, at a start: {at_a_start}"
        );
        assert!(
            !kept(&second).exists(),
            "the third launch's mark forgot the second's"
        );
        assert_eq!(
            c.dispatcher.activity(chief).state,
            cf_engine::ActivityState::Idle
        );
    }
}

/// A chief whose turn had begun and had no Stop when its window went (a quit or a crash), its
/// launch's folder swept at the next start, is told its turn was cut, once.
#[test]
fn a_turn_cut_with_its_window_is_still_told_after_its_launch_folder_went() {
    for at_a_start in [false, true] {
        let (c, home, project, chief, _pastes) = fresh_chief();
        c.note_from_consensflow(project, "chief", "Look at the board.");
        run(&c, 8);
        let first = latest_events(&c);
        let pasted = pastes_of_last(&c);
        home.first_message(&pasted);
        home.say(1, "Looking.");
        run(&c, 6);
        c.close_project(project).unwrap();
        c.exit("chief");
        gone_with_its_window(&home, &first, at_a_start);
        c.resume_project(project).unwrap();
        run(&c, 8);
        assert_eq!(cut_notes(&c, chief), 1, "at a start: {at_a_start}");
    }
}

/// The last text pasted into a window.
fn pastes_of_last(c: &Context) -> String {
    c.host
        .requests()
        .into_iter()
        .rev()
        .find(|(op, _)| op == "pane.write_paste")
        .map(|(_, body)| body["body"].as_str().unwrap().to_owned())
        .expect("a paste")
}

/// The events file of the chief's latest launch.
fn latest_events(c: &Context) -> PathBuf {
    let launched = c.host.last("chief").unwrap();
    let root = launched
        .argv
        .windows(2)
        .find(|pair| pair[0] == "--add-dir" && pair[1].ends_with("role"))
        .unwrap()[1]
        .clone();
    Path::new(&root).parent().unwrap().join("events.jsonl")
}

/// A resumed chief is on its conversation at once, its old turns history: at rest with no
/// turn made, and the message queued for it is pasted once, once its box is drawn.
#[test]
fn a_resumed_chief_is_at_rest_at_once_and_its_queued_message_is_pasted_once() {
    let (c, home, project, chief, pastes) = resumed_fresh_chief();
    let launched = c.host.last("chief").unwrap();
    let at = launched
        .argv
        .iter()
        .position(|arg| arg == "--conversation")
        .expect("resumed");
    assert_eq!(launched.argv[at + 1], SID);
    assert!(!launched.argv.iter().any(|arg| arg == "-i"));
    let events = latest_events(&c);
    let mark: Value =
        serde_json::from_str(fs::read_to_string(&events).unwrap().lines().next().unwrap()).unwrap();
    let at = mark["resumed"]["at"].as_u64().expect("when it was written");
    assert_eq!(
        mark,
        json!({"event": "Resumed", "resumed": {"conversation": SID, "steps": 2, "at": at}})
    );
    assert_eq!(
        c.dispatcher.activity(chief).state,
        cf_engine::ActivityState::Idle
    );
    let before = pastes.borrow().len();
    let note = c.note_from_consensflow(project, "chief", "The next step.");
    run(&c, 8);
    assert_eq!(copies_of(&pastes, note.id), 1);
    assert_eq!(pastes.borrow().len(), before + 1);
    let pasted = pastes.borrow().last().unwrap().clone();
    home.user(2, &pasted);
    append(
        &events,
        &json!({"event": "PreInvocation", "payload": {"conversationId": SID,
            "transcriptPath": home.transcript, "lastUserInput": pasted,
            "hookEventName": "PreInvocation", "initialNumSteps": 3}}),
    );
    run(&c, 6);
    assert_eq!(native_of(&c, chief).as_deref(), Some(SID));
    assert_eq!(copies_of(&pastes, note.id), 1);
}

/// A resumed window agy opened on another conversation (an id it lost) takes its message; the
/// message's first event names the other conversation, and the engine follows it there, where
/// the message is proven. Nothing is pasted twice.
#[test]
fn a_message_pasted_into_a_resumed_window_that_opened_another_conversation_is_followed_and_proven_there(
) {
    let (c, home, project, chief, pastes) = resumed_fresh_chief();
    let note = c.note_from_consensflow(project, "chief", "The next step.");
    run(&c, 8);
    assert_eq!(copies_of(&pastes, note.id), 1);
    let pasted = pastes.borrow().last().unwrap().clone();
    const OTHER: &str = "00000000-0000-4000-8000-000000000063";
    let other = brain(home.path(), OTHER);
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    append(
        &other,
        &json!({"step_index": 0, "source": "USER_EXPLICIT", "type": "USER_INPUT",
            "status": "DONE", "content": format!("<USER_REQUEST>\n{pasted}\n</USER_REQUEST>")}),
    );
    let events = latest_events(&c);
    append(
        &events,
        &json!({"event": "SessionStart", "payload": {"conversationId": OTHER,
            "transcriptPath": other, "lastUserInput": pasted, "hookEventName": "SessionStart"}}),
    );
    run(&c, 8);
    assert_eq!(native_of(&c, chief).as_deref(), Some(OTHER));
    append(
        &other,
        &json!({"step_index": 1, "type": "PLANNER_RESPONSE", "source": "MODEL",
            "status": "DONE", "content": "Done."}),
    );
    append(
        &events,
        &json!({"event": "Stop", "payload": {"conversationId": OTHER, "transcriptPath": other,
            "lastUserInput": pasted, "hookEventName": "Stop", "fullyIdle": true,
            "continuationActive": false, "terminationReason": "NO_TOOL_CALL"}}),
    );
    run(&c, 8);
    assert_eq!(copies_of(&pastes, note.id), 1, "never pasted again");
    assert_eq!(
        c.message(note.id).state,
        "delivered",
        "proven in the conversation it was followed to"
    );
    assert_eq!(
        c.dispatcher.activity(chief).state,
        cf_engine::ActivityState::Idle
    );
}

/// A window closed before agy named a conversation leaves nothing to resume: the next launch
/// opens afresh.
#[test]
fn a_window_closed_before_agy_named_a_conversation_opens_afresh() {
    let (c, _home, project, chief, _pastes) = fresh_chief();
    c.close_project(project).unwrap();
    c.exit("chief");
    c.resume_project(project).unwrap();
    run(&c, 8);
    let launched = c.host.last("chief").unwrap();
    assert!(
        !launched.argv.iter().any(|arg| arg == "--conversation"),
        "{:?}",
        launched.argv
    );
    assert_eq!(c.host.opened().len(), 2);
    assert_eq!(
        c.dispatcher.activity(chief).state,
        cf_engine::ActivityState::Idle
    );
}

// ---- leads step 23a: the person's way on, with and without a chief ----

/// The way on a note to the person names for a task they gave, by whether the project has a
/// chief to ask (leads step 23a).
fn way_on(chief: bool, with_a_chief: &str) -> String {
    if chief {
        with_a_chief.to_owned()
    } else {
        "cancel it on the board and add it again, or ask a lead in its terminal".to_owned()
    }
}

/// The agy worker, at work on T-1 the person gave it, in a project with a chief or with one
/// lead and none.
fn the_persons_worker(chief: bool) -> Worker {
    let home = Home::opened(2);
    let c = engine(&home);
    snap(&c, rows(""));
    let coordinator = if chief {
        json!({"chief": {"harness": "claude-code", "model": "claude-opus-5"}})
    } else {
        json!({"leads": [{"harness": "claude-code", "model": "claude-opus-5",
            "scope": "the site", "ownHands": false}]})
    };
    let mut request = json!({"directory": home.path(), "name": "persons-worker",
        "staff": [{"agent": "zeus", "harness": "agy", "role": "worker", "tier": "standard",
            "model": "gpt-oss-120b-medium"}]});
    request
        .as_object_mut()
        .unwrap()
        .extend(coordinator.as_object().unwrap().clone());
    let project = c.open_project(request).unwrap().unwrap().id;
    let pastes = pastes_of(&c);
    c.create_task(
        project,
        cf_ledger::NewTask {
            from: "human".to_owned(),
            to: Some("zeus".to_owned()),
            body: "Report the answer.".to_owned(),
            ..cf_ledger::NewTask::default()
        },
    );
    passes(&c, 3);
    assert_eq!(pastes.borrow().len(), 1, "the worker's first paste");
    let brief = pastes.borrow()[0].clone();
    home.user(2, &brief);
    passes(&c, 3);
    assert_eq!(c.task(project, 1).task.state, "working");
    Worker {
        c,
        project,
        brief,
        pastes,
        home,
    }
}

#[test]
fn a_persons_task_whose_turn_a_typed_line_ended_names_the_way_on_the_project_has() {
    for chief in [true, false] {
        let w = the_persons_worker(chief);
        let brief = w.c.task(w.project, 1).messages[0].id;
        w.home.say(3, "I am checking.");
        w.home.user(4, "Which window am I in?");
        w.home.say(5, "This is the worker window.");
        w.home.hook("Stop", "Which window am I in?");
        for _ in 0..3 {
            w.c.advance(10_000);
            passes(&w.c, 2);
        }
        let told = notes_naming(&w.c, w.project, "got no result in @zeus's window on T-1");
        assert_eq!(
            told,
            [(
                "human".to_owned(),
                format!(
                    "m-{brief} got no result in @zeus's window on T-1: a line typed there was answered while the task was at work, and agy runs one turn at a time, so the task's turn is over. What agy answered is in that window. The task cannot finish as it is: {}.",
                    way_on(chief, "ask your chief to give it again")
                )
            )],
            "chief={chief}"
        );
    }
}

#[test]
fn a_persons_task_whose_stop_matches_nothing_names_the_way_on_the_project_has() {
    for chief in [true, false] {
        let w = the_persons_worker(chief);
        w.home.say(3, "The total is seven.");
        w.home.hook("Stop", "[Pasted text #1 +40 lines]");
        assert_eq!(w.outcome(), working());
        let told = notes_naming(&w.c, w.project, "cannot tell whether");
        assert_eq!(told.len(), 1, "chief={chief}: {told:?}");
        assert_eq!(told[0].0, "human");
        let way = if chief {
            "ask your chief to give the task again".to_owned()
        } else {
            "cancel the task on the board and add it again, or ask a lead in its terminal"
                .to_owned()
        };
        assert!(
            told[0].1.ends_with(&format!(
                ": agy said a turn ended there, in words that match no message of the window. Nothing is pasted again. Open the window: if its work is not done, {way}."
            )),
            "chief={chief}: {}",
            told[0].1
        );
    }
}

#[test]
fn a_persons_brief_held_with_no_receipt_names_the_way_on_the_project_has() {
    for chief in [true, false] {
        let home = Home::opened(2);
        let c = engine(&home);
        snap(&c, rows(""));
        let coordinator = if chief {
            json!({"harness": "claude-code", "model": "claude-opus-5"})
        } else {
            Value::Null
        };
        let leads = if chief {
            json!([])
        } else {
            json!([{"harness": "claude-code", "model": "claude-opus-5", "scope": "the site",
                "ownHands": false}])
        };
        let project = c
            .open_project(json!({"directory": home.path(), "name": "persons-receipt",
                "chief": coordinator, "leads": leads,
                "staff": [{"agent": "zeus", "harness": "agy", "role": "worker",
                    "tier": "standard", "model": "gpt-oss-120b-medium"}]}))
            .unwrap()
            .unwrap()
            .id;
        let pastes = pastes_of(&c);
        let id = c
            .create_task(
                project,
                cf_ledger::NewTask {
                    from: "human".to_owned(),
                    to: Some("zeus".to_owned()),
                    body: "Report the total.".to_owned(),
                    ..cf_ledger::NewTask::default()
                },
            )
            .message
            .unwrap()
            .id;
        passes(&c, 3);
        assert_eq!(pastes.borrow().len(), 1);
        for wait in [31_000, 200_000] {
            c.advance(wait);
            passes(&c, 4);
        }
        let told = notes_naming(&c, project, "pasted into @zeus");
        let way = if chief {
            "ask your chief to give T-1 again".to_owned()
        } else {
            "cancel T-1 on the board and add it again, or ask a lead in its terminal".to_owned()
        };
        assert_eq!(
            told,
            [(
                "human".to_owned(),
                format!("m-{id} was pasted into @zeus's window once and its record has not shown it. ConsensFlow does not paste it again. Open @zeus's window. If the message waits unsent in its input box, press Enter. If it did not go in, {way}.")
            )],
            "chief={chief}"
        );
    }
}

// ---- T-2644: the first message's last admission, its hold's board words, and one-shot replays ----

/// A chief switched to claude-code whose first message ("You are the chief now") is held for the
/// human (`Held::ForHuman`), with the stand-in adapter: the context, project, chief and message.
fn chief_held_for_human() -> (Context, i64, i64, i64) {
    use cf_harness::contract::{FirstMessage, Held, Readiness};
    let c = Context::new();
    c.adapter.first.set(FirstMessage::Delivered);
    let project = c.with_staff(&[]).id;
    passes(&c, 1);
    c.adapter.answer("chief", "Hello");
    passes(&c, 1);
    c.adapter.ready.replace(Some(Rc::new(|| {
        Ok(Readiness::Held(Held::ForHuman(
            "a human must clear the window".to_owned(),
        )))
    })));
    let model = cf_engine::testing::MODELS
        .iter()
        .find(|(saved, _)| *saved == "apollo")
        .unwrap()
        .1;
    c.switch_chief(
        project,
        cf_engine::SwitchTo {
            harness: "claude-code".into(),
            model: model.into(),
            effort: None,
            model_name: None,
        },
        cf_engine::SwitchWhen::Now,
        false,
    )
    .unwrap();
    c.settle();
    let chief = c.id(project, "chief");
    let id = c
        .inbox(chief)
        .iter()
        .find(|m| m.body.starts_with("You are the chief now"))
        .unwrap()
        .id;
    passes(&c, 4);
    assert_eq!(c.message(id).state, "delivering");
    let hold = c.dispatcher.held_back(chief).unwrap();
    assert_eq!(hold.message, id);
    assert!(hold.reason.contains("first message"));
    assert_eq!(c.dispatcher.activity(chief).state.as_str(), "waiting");
    (c, project, chief, id)
}

/// T-2644 (T-2643's last-admission race): a first message read whole in its recipient's inbox
/// while its adapter waits (agy reads its transcript there), after the pre-paste look and before
/// the host's gate asks the ledger, is read at that last admission: nothing is pasted.
#[test]
fn a_first_message_read_whole_while_its_adapter_waits_is_read_at_its_last_admission() {
    use cf_harness::contract::{Admission, Readiness};
    use std::cell::Cell;
    let (c, project, chief, id) = chief_held_for_human();
    c.adapter
        .ready
        .replace(Some(Rc::new(|| Ok(Readiness::Ready))));
    c.adapter.deliver.replace(Some(Rc::new(|_| {
        Box::pin(async {
            Ok(Admission::LookAgain {
                reason: "box-changed".into(),
            })
        })
    })));
    passes(&c, 2);
    assert_eq!(stamps(&c, id), (None, None));
    assert!(c
        .dispatcher
        .held_back(chief)
        .unwrap()
        .reason
        .ends_with("box-changed"));
    let marker = format!("[ConsensFlow m-{id} ");
    let gate = c.adapter.deliver_holds.hold(move |args| {
        args[0]["text"]
            .as_str()
            .is_some_and(|text| text.contains(&marker))
    });
    let took = Rc::new(Cell::new(0));
    let count = Rc::clone(&took);
    c.adapter.deliver.replace(Some(Rc::new(move |taking| {
        let admission = taking();
        if matches!(admission, Admission::Admitted { .. }) {
            count.set(count.get() + 1);
        }
        Box::pin(async move { Ok(admission) })
    })));
    passes(&c, 1);
    let (handed, pasted) = stamps(&c, id);
    assert!(
        handed.is_none() && pasted.is_some(),
        "past the pre-paste look, before the last admission"
    );
    chief_reads(&c, project, id);
    assert_eq!(c.message(id).receipt["readEarly"], "inbox");
    gate.open();
    c.settle();
    assert!(
        c.dispatcher.held_back(chief).is_none(),
        "turned away at its last admission, it holds nothing"
    );
    passes(&c, 2);
    assert_eq!(took.get(), 0, "a message read whole was admitted");
    assert_eq!(c.message(id).state, "read");
    assert!(c.dispatcher.held_back(chief).is_none());
    assert_ne!(c.dispatcher.activity(chief).state.as_str(), "waiting");
}

/// T-2644: a first message cancelled while its window was looked at before its paste is handed
/// to no adapter, and its hold and the human's action go at once.
#[test]
fn a_first_message_cancelled_before_its_paste_reaches_no_adapter_and_holds_nothing() {
    use cf_harness::contract::Readiness;
    use std::cell::Cell;
    let (c, _project, chief, id) = chief_held_for_human();
    let once = Cell::new(false);
    let ledger = c.ledger.clone();
    c.adapter.ready.replace(Some(Rc::new(move || {
        if !once.replace(true) {
            ledger
                .borrow_mut()
                .cancel_message(id, "withdrawn while its window was looked at")
                .unwrap();
        }
        Ok(Readiness::Ready)
    })));
    let asked = || {
        c.recorder
            .calls("adapter:claude-code", &["deliver"])
            .into_iter()
            .filter(|(_, body)| {
                body[0]["text"]
                    .as_str()
                    .is_some_and(|text| text.contains(&format!("[ConsensFlow m-{id} ")))
            })
            .count()
    };
    let before = asked();
    passes(&c, 1);
    assert_eq!(c.message(id).state, "cancelled");
    assert_eq!(
        asked() - before,
        0,
        "a cancelled message reached the adapter"
    );
    assert!(c.dispatcher.held_back(chief).is_none());
    passes(&c, 2);
    assert_ne!(c.dispatcher.activity(chief).state.as_str(), "waiting");
}

/// T-2644: a first message held for the human, then read whole in its recipient's inbox, is
/// read at its next look, and the board no longer asks the human for anything.
#[test]
fn a_first_message_held_for_the_human_and_read_whole_leaves_no_wait_on_the_board() {
    use cf_harness::contract::Readiness;
    let (c, project, chief, id) = chief_held_for_human();
    chief_reads(&c, project, id);
    assert_eq!(c.message(id).receipt["readEarly"], "inbox");
    let asked = || {
        c.recorder
            .calls("adapter:claude-code", &["deliver"])
            .into_iter()
            .filter(|(_, body)| {
                body[0]["text"]
                    .as_str()
                    .is_some_and(|text| text.contains(&format!("[ConsensFlow m-{id} ")))
            })
            .count()
    };
    let before = asked();
    c.adapter
        .ready
        .replace(Some(Rc::new(|| Ok(Readiness::Ready))));
    passes(&c, 12);
    assert_eq!(c.message(id).state, "read");
    assert_eq!(
        asked(),
        before,
        "read before its paste, it reaches no adapter"
    );
    assert!(c.dispatcher.held_back(chief).is_none());
    assert_ne!(
        c.dispatcher.activity(chief).state.as_str(),
        "waiting",
        "a resolved human action is still on the board"
    );
}

/// T-2644: a first message held for the human, cancelled while its window turned its paste back
/// with nothing written, leaves no wait on the board, and the next message goes.
#[test]
fn a_first_message_cancelled_as_its_window_turns_it_back_leaves_no_wait_on_the_board() {
    use cf_harness::contract::{Admission, Readiness};
    use std::cell::Cell;
    let (c, project, chief, id) = chief_held_for_human();
    let ledger = c.ledger.clone();
    c.adapter
        .ready
        .replace(Some(Rc::new(|| Ok(Readiness::Ready))));
    let once = Cell::new(false);
    c.adapter.deliver.replace(Some(Rc::new(move |taking| {
        let result = if once.replace(true) {
            taking()
        } else {
            ledger
                .borrow_mut()
                .cancel_message(id, "withdrawn before the window answered")
                .unwrap();
            Admission::LookAgain {
                reason: "box-changed".into(),
            }
        };
        Box::pin(async move { Ok(result) })
    })));
    passes(&c, 12);
    assert_eq!(c.message(id).state, "cancelled");
    assert!(c.dispatcher.held_back(chief).is_none());
    assert_ne!(
        c.dispatcher.activity(chief).state.as_str(),
        "waiting",
        "the wait survived the cancel"
    );
    let next = c.note_from_consensflow(project, "chief", "Now continue.");
    passes(&c, 6);
    assert_eq!(c.message(next.id).state, "delivered");
}

/// T-2644: a first message whose hold was settling, read whole, leaves its settling clock with
/// it: the next message held settling starts its own.
#[test]
fn the_next_message_held_settling_starts_its_own_clock_after_a_first_message_was_read() {
    use cf_harness::contract::{Held, Readiness, SETTLING_WORDS_MS};
    let (c, project, chief, id) = chief_held_for_human();
    c.adapter
        .ready
        .replace(Some(Rc::new(|| Ok(Readiness::Held(Held::Settling)))));
    passes(&c, 2);
    c.advance(SETTLING_WORDS_MS + 100);
    passes(&c, 2);
    chief_reads(&c, project, id);
    c.adapter
        .ready
        .replace(Some(Rc::new(|| Ok(Readiness::Ready))));
    passes(&c, 3);
    assert_eq!(c.message(id).state, "read");
    let next = c.note_from_consensflow(project, "chief", "The next note.");
    c.adapter
        .ready
        .replace(Some(Rc::new(|| Ok(Readiness::Held(Held::Settling)))));
    passes(&c, 5);
    assert_eq!(c.dispatcher.held_back(chief).unwrap().message, next.id);
    assert!(
        !c.dispatcher.holding_unproven(chief).unwrap(),
        "the next message took its predecessor's settling clock"
    );
}

/// T-2644: an adapter that failed while the first message it was handing over was cancelled
/// keeps the hand-over's marks, and tells the human of no wait: nothing waits.
#[test]
fn a_first_message_cancelled_while_its_adapter_failed_tells_the_human_nothing() {
    use cf_harness::contract::{Admission, FirstMessage};
    use std::cell::Cell;
    let c = Context::new();
    c.adapter.first.set(FirstMessage::Delivered);
    let project = c.with_staff(&["zeus"]).id;
    let brief = c.give(project, "zeus", "review task").message.unwrap().id;
    let turning = Rc::new(Cell::new(false));
    let turned = Rc::clone(&turning);
    *c.adapter.deliver.borrow_mut() = Some(Rc::new(move |taking| {
        let answer = if turned.get() {
            Ok(Admission::LookAgain {
                reason: "box-changed".into(),
            })
        } else {
            Ok(taking())
        };
        Box::pin(async move { answer })
    }));
    c.pass().unwrap();
    c.settle();
    turning.set(true);
    for _ in 0..3 {
        c.pass().unwrap();
        c.settle();
    }
    let member = c.id(project, "zeus");
    assert_eq!(c.dispatcher.held_back(member).unwrap().message, brief);
    let time = c.time.clone();
    let ledger = c.ledger.clone();
    *c.adapter.deliver.borrow_mut() = Some(Rc::new(move |taking| {
        assert!(matches!(taking(), Admission::Admitted { .. }));
        time.settle_at(time.wall_ms() + 605_000);
        ledger
            .borrow_mut()
            .cancel_message(brief, "cancelled while the adapter worked")
            .unwrap();
        Box::pin(async { Err("the adapter failed after admission".into()) })
    }));
    c.pass().unwrap();
    c.settle();
    let human = c.id(project, "human");
    let told: Vec<_> = c
        .inbox(human)
        .into_iter()
        .filter(|m| m.body.contains(&format!("m-{brief}")))
        .map(|m| m.body)
        .collect();
    assert_eq!(c.message(brief).state, "cancelled");
    assert!(
        stamps(&c, brief).0.is_some(),
        "its hand-over's mark is kept"
    );
    assert!(told.is_empty(), "{told:?}");
    assert!(c
        .dispatcher
        .held_back(member)
        .is_none_or(|held| held.message != brief));
}

/// T-2644: the one look past the arrival limit, answered after the wall clock stepped back,
/// says nothing of the box.
#[test]
fn the_one_look_says_nothing_of_the_box_when_the_wall_clock_stepped_back() {
    use cf_proto::trace::{Traced, WindowEvent};
    let home = Home::opened(1);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = agy_chief(&c, home.path());
    passes(&c, 3);
    let first = c.note_from_consensflow(project, "chief", "first note");
    passes(&c, 3);
    let taken = std::cell::Cell::new(false);
    let stalled = c.host.request_holds.hold(move |args| {
        let hold = args[0] == "pane.snapshot" && args[1].get("bottom").is_some() && !taken.get();
        if hold {
            taken.set(true);
        }
        hold
    });
    c.advance(70_000);
    passes(&c, 4);
    let asked = c.timers.wall_ms();
    c.advance(12_000);
    c.step_wall(-20_000);
    assert!(c.timers.wall_ms() < asked);
    stalled.open();
    passes(&c, 2);
    let unseen: Vec<_> = c
        .trace
        .lines
        .borrow()
        .iter()
        .filter_map(|line| match &line.what {
            Traced::Window {
                event:
                    WindowEvent::Unseen {
                        message, box_shown, ..
                    },
                ..
            } if *message == first.id => Some(*box_shown),
            _ => None,
        })
        .collect();
    assert_eq!(unseen, [None]);
}

fn fail_handed_notes(c: &Context, on: bool) {
    c.ledger
        .borrow()
        .sqlite()
        .execute_batch(if on {
            "CREATE TEMP TRIGGER unnoted BEFORE INSERT ON event
               WHEN NEW.kind = 'delivery.handed'
             BEGIN SELECT RAISE(FAIL, 'the test fails the note'); END;"
        } else {
            "DROP TRIGGER unnoted"
        })
        .unwrap();
}

/// T-2644: a worker's one-shot first brief the host took while the ledger failed to note it,
/// then a Close and Resume in the same process once the ledger writes again: it is never pasted
/// again, and its note is written.
#[test]
fn a_first_brief_the_host_took_unnoted_is_never_pasted_again_after_a_close_and_resume() {
    let (c, home, project, id, pastes) = unreceived(false);
    fail_handed_notes(&c, true);
    snap(&c, rows(""));
    passes(&c, 4);
    assert_eq!(copies_of(&pastes, id), 1, "the host took it");
    assert!(!c.ledger.borrow().handed_once(id).unwrap());
    fail_handed_notes(&c, false);
    c.advance(240_000);
    passes(&c, 4);
    c.close_project(project).unwrap();
    later_launches(&home, 3, 6);
    c.resume_project(project).unwrap();
    for _ in 0..30 {
        c.advance(5_000);
        passes(&c, 2);
    }
    assert_eq!(
        copies_of(&pastes, id),
        1,
        "a first brief went to the host twice"
    );
    assert!(
        c.ledger.borrow().handed_once(id).unwrap(),
        "its note is written"
    );
}

/// T-2644: a chief's one-shot note the host took while the ledger failed to note it, then a Close
/// and Resume in the same process once the ledger writes again: it is never pasted again, its
/// hand-over is over, and a whole read in the chief's inbox receives it.
#[test]
fn a_note_the_host_took_unnoted_is_never_pasted_again_after_a_close_and_resume() {
    let home = Home::opened(1);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = agy_chief(&c, home.path());
    passes(&c, 3);
    let pastes = pastes_of(&c);
    fail_handed_notes(&c, true);
    let message = c.note_from_consensflow(project, "chief", "one shot").id;
    passes(&c, 3);
    assert_eq!(copies_of(&pastes, message), 1, "the host took it");
    let (handed, pasted) = stamps(&c, message);
    assert!(handed.is_some() && pasted.is_some());
    assert!(!c.ledger.borrow().handed_once(message).unwrap());
    fail_handed_notes(&c, false);
    c.close_project(project).unwrap();
    c.exit("chief");
    later_launches(&home, 2, 4);
    c.resume_project(project).unwrap();
    run(&c, 15);
    assert_eq!(
        copies_of(&pastes, message),
        1,
        "a one-shot note went to the host twice"
    );
    assert!(
        c.ledger.borrow().handed_once(message).unwrap(),
        "its note is written"
    );
    assert_eq!(c.message(message).receipt["handoffFinished"], true);
    c.advance(200_000);
    run(&c, 4);
    chief_reads(&c, project, message);
    c.advance(200_000);
    run(&c, 4);
    assert_eq!(c.message(message).state, "read");
}

// ---- T-2649: a paste agy drew nothing of gets no Enter, and goes again on its screen ----

/// agy's screen with `body` in its box, from a host that withholds the Enter of a paste that asks
/// for its echo and gets none (`enterNeedsEcho`).
fn snap_asking(c: &Context, drawn: Vec<String>) {
    let tail = cf_proto::panes::word_tail(drawn.clone(), cf_proto::panes::TAIL_LINES);
    c.host.set_snapshot(json!({
        "bottom": drawn, "tail": tail, "typed": 0, "unsent": false, "pasteInFlight": false,
        "quietMs": 60000, "screenQuietMs": 60000, "enterNeedsEcho": true
    }));
}

/// The bodies of every `pane.write_paste` the engine asked, in order.
fn paste_requests(c: &Context) -> Vec<Value> {
    c.host
        .requests()
        .into_iter()
        .filter(|(op, _)| op == "pane.write_paste")
        .map(|(_, body)| body)
        .collect()
}

/// Every key or Enter the engine wrote into a pane outside a paste: none goes into an agy window.
fn keys_outside_pastes(c: &Context) -> Vec<(String, Value)> {
    c.host
        .requests()
        .into_iter()
        .filter(|(op, _)| op == "pane.input" || op == "pane.enter")
        .collect()
}

/// The `delivery.handed` events of `message`.
fn handed_events(c: &Context, message: i64) -> i64 {
    c.ledger
        .borrow()
        .sqlite()
        .query_row(
            "SELECT COUNT(*) FROM event WHERE kind = 'delivery.handed'
               AND json_extract(data, '$.message') = ?",
            [message],
            |row| row.get::<_, i64>(0),
        )
        .unwrap()
}

/// Passes until `pastes` holds `count` pastes, at most ten: the settle is none in these tests, so
/// the next paste may come at the next pass.
fn until_pasted(c: &Context, pastes: &Rc<RefCell<Vec<String>>>, count: usize) {
    for _ in 0..10 {
        if pastes.borrow().len() >= count {
            return;
        }
        c.pass().unwrap();
    }
}

/// The reports the trace's `delivery.pasted` holds for `message`, in order.
fn pasted_reports(c: &Context, message: i64) -> Vec<cf_proto::panes::PasteReport> {
    c.trace
        .lines
        .borrow()
        .iter()
        .filter_map(|line| match &line.what {
            cf_proto::trace::Traced::Window {
                event: cf_proto::trace::WindowEvent::Pasted { message: of, paste },
                ..
            } if *of == message => Some(*paste),
            _ => None,
        })
        .collect()
}

/// An agy chief at rest, its host asking: the paste of a note to it is answered `unechoed`
/// `unechoed` times.
fn chief_unechoed(unechoed: usize) -> (Home, Context, i64, Rc<RefCell<Vec<String>>>) {
    let home = Home::opened(1);
    let c = engine(&home);
    snap_asking(&c, rows(""));
    let project = agy_chief(&c, home.path());
    passes(&c, 3);
    let pastes = pastes_of(&c);
    c.host.unechoed_pastes.set(unechoed);
    (home, c, project, pastes)
}

/// The field's loss, fixed (T-2630, m-22710): agy drew nothing of the paste and the host wrote no
/// Enter. Not handed over: no `delivery.handed`, back in its queue with its attempt given back and
/// no `handed_at`, the trace holding the host's report. At the window's next rest, its screen as
/// it was, it is pasted once more with no key before it and asking again; one Enter in all, the
/// host's; and confirmed where the record shows it.
#[test]
fn an_unentered_paste_is_given_back_and_pasted_once_more_with_no_key() {
    let (home, c, project, pastes) = chief_unechoed(1);
    let note = c.note_from_consensflow(project, "chief", "first note");
    until_pasted(&c, &pastes, 1);
    assert_eq!(pastes.borrow().len(), 1, "the first paste");
    assert_eq!(handed_events(&c, note.id), 0, "not handed over");
    assert!(!c.ledger.borrow().handed_once(note.id).unwrap());
    let given_back = c.message(note.id);
    assert_eq!(given_back.state, "queued", "back in its queue");
    assert_eq!(given_back.attempts, 0, "no attempt spent");
    let handed_at: Option<String> = c
        .ledger
        .borrow()
        .sqlite()
        .query_row(
            "SELECT handed_at FROM message WHERE id = ?",
            [note.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(handed_at, None);
    let reports = pasted_reports(&c, note.id);
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert_eq!(reports[0].enter, cf_proto::panes::EnterReason::Unechoed);
    assert!(!reports[0].entered);
    // The window's next rest, its screen as it was: pasted once more, and no more.
    passes(&c, 6);
    assert_eq!(pastes.borrow().len(), 2, "pasted once more");
    let asked = paste_requests(&c);
    assert_eq!(asked.len(), 2);
    for request in &asked {
        assert_eq!(request["enterNeedsEcho"], json!(true), "{request}");
        assert!(request.get("clearFirst").is_none(), "no key: {request}");
    }
    assert_eq!(asked[0]["at"], asked[1]["at"], "on the screen as it was");
    assert!(
        keys_outside_pastes(&c).is_empty(),
        "{:?}",
        keys_outside_pastes(&c)
    );
    assert_eq!(handed_events(&c, note.id), 1, "handed over by the second");
    let sent = pastes.borrow()[1].clone();
    home.user(2, &sent);
    passes(&c, 3);
    assert_ne!(c.message(note.id).state, "delivering");
    assert_ne!(c.message(note.id).state, "queued");
    assert_eq!(pastes.borrow().len(), 2);
}

/// The reasons the trace held `message` for, in order.
fn held_reasons(c: &Context, message: i64) -> Vec<String> {
    c.trace
        .lines
        .borrow()
        .iter()
        .filter_map(|line| match &line.what {
            cf_proto::trace::Traced::Window {
                event:
                    cf_proto::trace::WindowEvent::DeliveryHeld {
                        message: of,
                        reason,
                        ..
                    },
                ..
            } if *of == message => Some(reason.clone()),
            _ => None,
        })
        .collect()
}

/// Why the chief's window holds its next message, as the board says it.
fn for_human(c: &Context, project: i64) -> Option<String> {
    let chief = c.id(project, "chief");
    c.dispatcher.held_back(chief).map(|held| held.reason)
}

/// The screen changed since the paste that got no Enter (agy woke and drew it): its box may hold
/// it, so nothing more is written, and the window is held for the person at once, in the words that
/// tell them what to do. The message is not failed.
#[test]
fn a_screen_that_changed_since_an_unentered_paste_holds_the_window_and_nothing_is_written() {
    let (_home, c, project, pastes) = chief_unechoed(1);
    let note = c.note_from_consensflow(project, "chief", "first note");
    until_pasted(&c, &pastes, 1);
    let sent = pastes.borrow()[0].clone();
    snap_asking(&c, rows(&sent));
    c.advance(10_000);
    passes(&c, 6);
    assert_eq!(pastes.borrow().len(), 1, "nothing written again");
    assert!(keys_outside_pastes(&c).is_empty());
    assert_eq!(c.message(note.id).state, "queued");
    let held = for_human(&c, project).expect("held for the person");
    assert!(held.contains("will not paste it again"), "{held}");
    assert!(held.contains("press Enter to send it"), "{held}");
}

/// The person pressed Enter on the paste their window drew late: the record shows it given since,
/// so it is confirmed as sent by hand and never pasted again.
#[test]
fn an_unentered_paste_the_person_sent_is_confirmed_and_not_pasted_again() {
    let (home, c, project, pastes) = chief_unechoed(1);
    let note = c.note_from_consensflow(project, "chief", "first note");
    until_pasted(&c, &pastes, 1);
    let sent = pastes.borrow()[0].clone();
    snap_asking(&c, rows(&sent));
    passes(&c, 3);
    home.hook("PreInvocation", &sent);
    home.user(2, &sent);
    home.say(3, "done");
    home.hook("Stop", &sent);
    snap_asking(&c, rows(""));
    c.advance(5_000);
    passes(&c, 6);
    assert_eq!(pastes.borrow().len(), 1, "never pasted again");
    let state = c.message(note.id).state;
    assert!(
        state != "queued" && state != "delivering",
        "confirmed: {state}"
    );
    assert_eq!(for_human(&c, project), None);
}

/// A message of the person's own given to the window since lifts the mark (a send empties the box):
/// the note goes again as any other, once.
#[test]
fn a_message_of_the_persons_since_lifts_the_mark() {
    let (home, c, project, pastes) = chief_unechoed(1);
    let note = c.note_from_consensflow(project, "chief", "first note");
    until_pasted(&c, &pastes, 1);
    // Their own words, and the screen they leave.
    snap_asking(&c, rows("my own words"));
    passes(&c, 3);
    assert_eq!(pastes.borrow().len(), 1);
    home.hook("PreInvocation", "my own words");
    home.user(2, "my own words");
    home.say(3, "ok");
    home.hook("Stop", "my own words");
    snap_asking(&c, rows(""));
    c.advance(5_000);
    passes(&c, 6);
    assert_eq!(copies_of(&pastes, note.id), 2, "pasted once more");
    let last = paste_requests(&c).last().cloned().unwrap();
    assert!(last.get("clearFirst").is_none(), "{last}");
    assert!(keys_outside_pastes(&c).is_empty());
}

/// A key of the person's counted since the paste that got no Enter, on the same screen: their
/// words may be in the box with it, so nothing is written and the window is held for them.
#[test]
fn a_key_of_the_persons_since_holds_it_for_them_and_nothing_is_written() {
    let (_home, c, project, pastes) = chief_unechoed(1);
    let note = c.note_from_consensflow(project, "chief", "first note");
    until_pasted(&c, &pastes, 1);
    let tail = cf_proto::panes::word_tail(rows(""), cf_proto::panes::TAIL_LINES);
    c.host.set_snapshot(json!({
        "bottom": rows(""), "tail": tail, "typed": 1, "unsent": false, "pasteInFlight": false,
        "quietMs": 60000, "screenQuietMs": 60000, "typedQuietMs": 60000, "enterNeedsEcho": true
    }));
    c.advance(10_000);
    passes(&c, 6);
    assert_eq!(pastes.borrow().len(), 1, "nothing written again");
    assert_eq!(c.message(note.id).state, "queued");
    let held = for_human(&c, project).expect("held for the person");
    assert!(held.contains("you have typed in it"), "{held}");
}

/// Three pastes in a row into one window that drew nothing of any: the window is held for the
/// person, no fourth goes, for this message or the next, and no message fails.
#[test]
fn three_unentered_pastes_hold_the_window_and_no_fourth_goes() {
    let (_home, c, project, pastes) = chief_unechoed(10);
    let note = c.note_from_consensflow(project, "chief", "first note");
    passes(&c, 12);
    assert_eq!(pastes.borrow().len(), 3, "three pastes and no fourth");
    let reasons = held_reasons(&c, note.id);
    for tries in 1..=3 {
        let words =
            format!("its paste got no Enter: the window drew nothing of it (paste {tries} of 3)");
        assert!(
            reasons.iter().any(|reason| reason.contains(&words)),
            "{reasons:?}"
        );
    }
    let next = c.note_from_consensflow(project, "chief", "second note");
    c.advance(60_000);
    passes(&c, 8);
    assert_eq!(
        pastes.borrow().len(),
        3,
        "nothing for the next message either"
    );
    assert_eq!(c.message(note.id).state, "queued");
    assert_eq!(c.message(next.id).state, "queued");
    let held = for_human(&c, project).expect("held for the person");
    assert!(
        held.contains("This window drew nothing of three pastes in a row"),
        "{held}"
    );
    assert!(keys_outside_pastes(&c).is_empty());
}

/// A launch's first message the window drew nothing of is owed still and handed to nobody, and is
/// pasted again within the launch's time, with no key, on the screen as it was.
#[test]
fn a_first_message_unentered_is_asked_again_within_the_launch() {
    let home = Home::opened(2);
    let c = engine(&home);
    snap_asking(&c, rows(""));
    let project = c
        .open_project(json!({"directory": home.path(), "name": "unentered-first",
            "chief": {"harness": "claude-code", "model": "claude-opus-5"},
            "staff": [{"agent": "zeus", "harness": "agy", "role": "worker", "tier": "standard",
                "model": "gpt-oss-120b-medium"}]}))
        .unwrap()
        .unwrap()
        .id;
    let pastes = pastes_of(&c);
    c.host.unechoed_pastes.set(1);
    let first = c
        .give(project, "zeus", "Report the answer.")
        .message
        .unwrap()
        .id;
    until_pasted(&c, &pastes, 1);
    assert_eq!(copies_of(&pastes, first), 1);
    assert_eq!(c.message(first).state, "delivering", "owed still");
    assert_eq!(handed_events(&c, first), 0, "nothing was handed over");
    assert!(
        c.ledger
            .borrow()
            .handed_unshown(project)
            .unwrap()
            .iter()
            .all(|(id, _)| *id != first),
        "handed over to nobody"
    );
    passes(&c, 4);
    assert_eq!(copies_of(&pastes, first), 2, "pasted once more");
    let asked = paste_requests(&c);
    let ours: Vec<&Value> = asked
        .iter()
        .filter(|body| {
            body["body"]
                .as_str()
                .unwrap_or("")
                .contains(&format!("m-{first} "))
        })
        .collect();
    assert_eq!(ours.len(), 2);
    assert!(ours.iter().all(|body| body.get("clearFirst").is_none()));
    assert_eq!(ours[0]["at"], ours[1]["at"]);
    assert_eq!(handed_events(&c, first), 1);
    assert!(keys_outside_pastes(&c)
        .iter()
        .all(|(_, body)| !body["id"].as_str().unwrap_or("").contains("zeus")));
}

/// The window closed and opened again after a paste it drew nothing of, its screen changed: the new
/// window has a box of its own, and the message, back in its queue, is pasted into it at its first
/// rest.
#[test]
fn a_window_closed_and_opened_again_is_pasted_the_unentered_message_at_its_first_rest() {
    let (home, c, project, pastes) = chief_unechoed(1);
    let note = c.note_from_consensflow(project, "chief", "first note");
    until_pasted(&c, &pastes, 1);
    let sent = pastes.borrow()[0].clone();
    snap_asking(&c, rows(&sent));
    passes(&c, 3);
    assert_eq!(pastes.borrow().len(), 1);
    let original = c.host.last("chief").unwrap().pane;
    c.close_project(project).unwrap();
    c.exit("chief");
    later_launches(&home, 2, 4);
    snap_asking(&c, rows(""));
    c.resume_project(project).unwrap();
    for _ in 0..20 {
        c.advance(5_000);
        passes(&c, 2);
        if copies_of(&pastes, note.id) >= 2 {
            break;
        }
    }
    assert_ne!(c.host.last("chief").unwrap().pane, original);
    assert_eq!(copies_of(&pastes, note.id), 2, "pasted into the new window");
    let last = paste_requests(&c).last().cloned().unwrap();
    assert_ne!(last["generation"], json!(original.generation), "{last}");
    assert!(last.get("clearFirst").is_none());
}

/// A window that drew nothing of a paste may only be slow to read it (stopped, or busy after its
/// turn): the next paste into it waits the settle from the host's answer, a launch's first message
/// too (it is spared the settle otherwise), lest the window draw the two together and send them as
/// one.
#[test]
fn the_paste_after_one_unentered_waits_the_settle_from_the_hosts_answer() {
    let home = Home::opened(2);
    let mut c = Context::made(cf_engine::testing::Made {
        settle_ms: 3_000,
        ..Default::default()
    });
    c.with_production_agy(home.path());
    snap_asking(&c, rows(""));
    let project = c
        .open_project(json!({"directory": home.path(), "name": "unentered-settle",
            "chief": {"harness": "claude-code", "model": "claude-opus-5"},
            "staff": [{"agent": "zeus", "harness": "agy", "role": "worker", "tier": "standard",
                "model": "gpt-oss-120b-medium"}]}))
        .unwrap()
        .unwrap()
        .id;
    let pastes = pastes_of(&c);
    c.host.unechoed_pastes.set(1);
    let first = c
        .give(project, "zeus", "Report the answer.")
        .message
        .unwrap()
        .id;
    for _ in 0..20 {
        if copies_of(&pastes, first) >= 1 {
            break;
        }
        c.advance(500);
        passes(&c, 1);
    }
    assert_eq!(copies_of(&pastes, first), 1);
    // Within the settle: nothing.
    for _ in 0..5 {
        c.advance(500);
        passes(&c, 2);
    }
    assert_eq!(
        copies_of(&pastes, first),
        1,
        "pasted again within the settle"
    );
    // Past it: once more.
    for _ in 0..4 {
        c.advance(500);
        passes(&c, 2);
    }
    assert_eq!(
        copies_of(&pastes, first),
        2,
        "pasted once more past the settle"
    );
}

// ---- T-2654: the review of the unentered paste's first build ----

/// A note to `to` about task `number`, from the chief.
fn task_note(
    c: &Context,
    project: i64,
    to: &str,
    number: i64,
    body: &str,
) -> cf_ledger::MessageView {
    c.ledger
        .borrow_mut()
        .note(
            project,
            &cf_ledger::NewNote {
                from: Some("chief".to_owned()),
                to: to.to_owned(),
                body: body.to_owned(),
                task: Some(number),
            },
        )
        .expect("a note")
}

/// A project whose worker zeus is an agy window, its host asking: zeus is given T-1, and its brief
/// is pasted once, `unechoed` of the first pastes answered with no Enter. The context's settle is
/// `settle_ms`.
fn agy_worker_given(
    unechoed: usize,
    settle_ms: i64,
) -> (Home, Context, i64, i64, Rc<RefCell<Vec<String>>>) {
    let home = Home::opened(2);
    let mut c = Context::made(cf_engine::testing::Made {
        settle_ms,
        ..Default::default()
    });
    c.with_production_agy(home.path());
    snap_asking(&c, rows(""));
    let project = c
        .open_project(json!({"directory": home.path(), "name": "unentered-review",
            "chief": {"harness": "claude-code", "model": "claude-opus-5"},
            "staff": [{"agent": "zeus", "harness": "agy", "role": "worker", "tier": "standard",
                "model": "gpt-oss-120b-medium"}]}))
        .unwrap()
        .unwrap()
        .id;
    let pastes = pastes_of(&c);
    c.host.unechoed_pastes.set(unechoed);
    let brief = c
        .give(project, "zeus", "Report the answer.")
        .message
        .unwrap()
        .id;
    for _ in 0..20 {
        if copies_of(&pastes, brief) >= 1 {
            break;
        }
        c.advance(500);
        passes(&c, 1);
    }
    assert_eq!(copies_of(&pastes, brief), 1, "the brief's first paste");
    (home, c, project, brief, pastes)
}

/// Passes, one at a time, until `message` was pasted `count` times, at most twenty: the test acts
/// between that paste and the next pass, which may paste it again.
fn until_copies(c: &Context, pastes: &Rc<RefCell<Vec<String>>>, message: i64, count: usize) {
    for _ in 0..20 {
        if copies_of(pastes, message) >= count {
            return;
        }
        c.advance(500);
        c.timers.fire_next();
        c.settle();
        passes(c, 1);
    }
}

/// The Enters the engine wrote into zeus's window outside a paste.
fn enters_into_zeus(c: &Context) -> usize {
    keys_outside_pastes(c)
        .iter()
        .filter(|(op, body)| {
            op == "pane.enter" && body["id"].as_str().unwrap_or("").contains("zeus")
        })
        .count()
}

/// T-2654 finding 1: the watch of a brief its window's record shows with no turn begun on it
/// presses no Enter into the window while a later paste into it that got no Enter is marked: the
/// Enter would send that paste, and its own paste again would be a second copy.
#[test]
fn the_watch_of_a_brief_presses_no_enter_into_a_window_whose_later_paste_got_none() {
    let (home, c, project, _brief, pastes) = agy_worker_given(0, 0);
    let sent = pastes.borrow()[0].clone();
    home.user(2, &sent);
    home.hook("Stop", &sent);
    passes(&c, 3);
    assert_eq!(c.task(project, 1).task.state, "working");
    c.host.unechoed_pastes.set(1);
    let note = task_note(&c, project, "zeus", 1, "a later task note");
    until_pasted(&c, &pastes, 2);
    assert_eq!(c.message(note.id).state, "queued");
    let late = pastes.borrow()[1].clone();
    snap_asking(&c, rows(&late));
    for _ in 0..6 {
        c.advance(31_000);
        passes(&c, 2);
    }
    assert_eq!(enters_into_zeus(&c), 0, "{:?}", keys_outside_pastes(&c));
    assert_eq!(pastes.borrow().len(), 2, "nothing pasted again");
}

/// T-2657 finding 1: the watch of a brief spends nothing and pauses nothing while a later paste into
/// its window that got no Enter is marked, though the person's words wait unsent in the box: the
/// box may hold the paste, and the watch's turn is the person's to take.
#[test]
fn the_watch_of_a_brief_spends_and_pauses_nothing_on_unsent_words_over_a_marked_paste() {
    let (home, c, project, _brief, pastes) = agy_worker_given(0, 0);
    let sent = pastes.borrow()[0].clone();
    home.user(2, &sent);
    home.hook("Stop", &sent);
    passes(&c, 3);
    assert_eq!(c.task(project, 1).task.state, "working");
    c.host.unechoed_pastes.set(1);
    let note = task_note(&c, project, "zeus", 1, "a later task note");
    until_pasted(&c, &pastes, 2);
    assert_eq!(c.message(note.id).state, "queued");
    let late = pastes.borrow()[1].clone();
    let drawn = rows(&late);
    let tail = cf_proto::panes::word_tail(drawn.clone(), cf_proto::panes::TAIL_LINES);
    c.host.set_snapshot(json!({
        "bottom": drawn, "tail": tail, "typed": 0, "unsent": true, "pasteInFlight": false,
        "quietMs": 60000, "screenQuietMs": 60000, "enterNeedsEcho": true
    }));
    for _ in 0..8 {
        c.advance(31_000);
        passes(&c, 2);
    }
    assert_eq!(enters_into_zeus(&c), 0, "{:?}", keys_outside_pastes(&c));
    assert_eq!(pastes.borrow().len(), 2, "nothing pasted again");
    assert_eq!(
        c.task(project, 1).task.state,
        "working",
        "the watch paused nothing"
    );
}

/// T-2654 finding 1: a launch's first message pasted again and handed over leaves no mark of the
/// paste before it: the watch of the brief, which its record shows with no turn begun on it, presses
/// its Enter once more, as for any brief.
#[test]
fn a_first_message_pasted_again_and_handed_over_leaves_no_mark_on_its_window() {
    let (home, c, project, brief, pastes) = agy_worker_given(1, 0);
    until_copies(&c, &pastes, brief, 2);
    assert_eq!(copies_of(&pastes, brief), 2, "pasted again");
    assert_eq!(handed_events(&c, brief), 1);
    let sent = pastes.borrow()[1].clone();
    home.user(2, &sent);
    home.hook("Stop", &sent);
    passes(&c, 3);
    assert_eq!(c.task(project, 1).task.state, "working");
    for _ in 0..4 {
        c.advance(31_000);
        passes(&c, 2);
    }
    assert_eq!(
        enters_into_zeus(&c),
        1,
        "its Enter, pressed once more: {:?}",
        keys_outside_pastes(&c)
    );
}

/// An agy chief that took one note and answered it, its conversation's copy holding the note, and
/// then a second note pasted with no Enter: its pastes, and the second note.
fn chief_unentered_after_a_turn() -> (Home, Context, i64, Rc<RefCell<Vec<String>>>, i64) {
    let (home, c, project, pastes) = chief_unechoed(0);
    let first = c.note_from_consensflow(project, "chief", "first note");
    until_pasted(&c, &pastes, 1);
    let sent = pastes.borrow()[0].clone();
    home.hook("PreInvocation", &sent);
    home.user(2, &sent);
    home.say(3, "noted");
    home.hook("Stop", &sent);
    passes(&c, 4);
    assert_ne!(c.message(first.id).state, "queued");
    c.host.unechoed_pastes.set(1);
    let note = c.note_from_consensflow(project, "chief", "second note");
    until_copies(&c, &pastes, note.id, 1);
    assert_eq!(c.message(note.id).state, "queued");
    (home, c, project, pastes, note.id)
}

/// T-2654 finding 3: an item the conversation's copy held before the paste lifts no mark however it
/// is written again since (its completion changed, its copy time moved): the screen that changed
/// since holds the window for the person, and nothing is pasted again.
#[test]
fn an_item_the_copy_had_before_the_paste_written_again_lifts_no_mark() {
    let (_home, c, project, pastes, note) = chief_unentered_after_a_turn();
    let sent = pastes.borrow().last().cloned().unwrap();
    let rewritten = c
        .ledger
        .borrow()
        .sqlite()
        .execute(
            "UPDATE transcript SET complete = 1 - complete, copied_at = '9999-12-31T00:00:00.000Z'
              WHERE role = 'user'",
            [],
        )
        .unwrap();
    assert!(rewritten > 0, "the copy holds the earlier note");
    snap_asking(&c, rows(&sent));
    passes(&c, 6);
    assert_eq!(copies_of(&pastes, note), 1, "nothing pasted again");
    assert_eq!(c.message(note).state, "queued");
    let held = for_human(&c, project).expect("held for the person");
    assert!(held.contains("will not paste it again"), "{held}");
}

/// T-2654 finding 3: an item copied before the paste in the same millisecond is no message given
/// since: the mark stands.
#[test]
fn an_item_copied_before_the_paste_in_the_same_millisecond_lifts_no_mark() {
    let (_home, c, project, pastes, note) = chief_unentered_after_a_turn();
    let sent = pastes.borrow().last().cloned().unwrap();
    let since = c.ledger.borrow_mut().now();
    let tied = c
        .ledger
        .borrow()
        .sqlite()
        .execute(
            "UPDATE transcript SET copied_at = ? WHERE role = 'user'",
            [&since],
        )
        .unwrap();
    assert!(tied > 0, "the copy holds the earlier note");
    snap_asking(&c, rows(&sent));
    passes(&c, 6);
    assert_eq!(copies_of(&pastes, note), 1, "nothing pasted again");
    assert_eq!(c.message(note).state, "queued");
    let held = for_human(&c, project).expect("held for the person");
    assert!(held.contains("will not paste it again"), "{held}");
}

/// T-2654 finding 4: after a board message the window answered, the person's own message (which
/// agy's reader leaves out of the task's items) lifts the mark of a later paste that got no Enter,
/// as the hold's words promise: the note goes again.
#[test]
fn the_persons_own_message_after_an_earlier_board_turn_lifts_the_mark() {
    let (home, c, project, pastes) = chief_unechoed(0);
    let first = c.note_from_consensflow(project, "chief", "first note");
    until_pasted(&c, &pastes, 1);
    let sent = pastes.borrow()[0].clone();
    home.hook("PreInvocation", &sent);
    home.user(2, &sent);
    home.say(3, "noted");
    home.hook("Stop", &sent);
    passes(&c, 4);
    assert_ne!(c.message(first.id).state, "queued");
    c.host.unechoed_pastes.set(1);
    let note = c.note_from_consensflow(project, "chief", "second note");
    until_copies(&c, &pastes, note.id, 1);
    assert_eq!(copies_of(&pastes, note.id), 1);
    assert_eq!(c.message(note.id).state, "queued");
    // Their own words, sent: the box is empty, their keys counted.
    let tail = cf_proto::panes::word_tail(rows(""), cf_proto::panes::TAIL_LINES);
    c.host.set_snapshot(json!({
        "bottom": rows(""), "tail": tail, "typed": 12, "unsent": false, "pasteInFlight": false,
        "quietMs": 60000, "screenQuietMs": 60000, "typedQuietMs": 60000, "enterNeedsEcho": true
    }));
    home.hook("PreInvocation", "my own words");
    home.user(4, "my own words");
    home.say(5, "ok");
    home.hook("Stop", "my own words");
    c.advance(5_000);
    passes(&c, 6);
    assert_eq!(copies_of(&pastes, note.id), 2, "pasted once more");
    assert_eq!(for_human(&c, project), None);
}

/// T-2654 finding 5: a launch's first message held for the person over a paste its window drew
/// nothing of, then read whole in the inbox, is read at the next look and holds nothing; the pane's
/// mark stays.
#[test]
fn a_first_message_held_over_an_unentered_paste_and_read_whole_holds_nothing() {
    let (c, _home, project, chief, pastes, cut) = resumed_chief_turned_back();
    *c.host.paste_refused_as.borrow_mut() = None;
    c.host.unechoed_pastes.set(1);
    let before = copies_of(&pastes, cut);
    until_copies(&c, &pastes, cut, before + 1);
    assert_eq!(copies_of(&pastes, cut), before + 1, "pasted with no Enter");
    let sent = pastes.borrow().last().cloned().unwrap();
    snap(&c, rows(&sent));
    run(&c, 4);
    let held = c.dispatcher.held_back(chief).expect("held for the person");
    assert!(held.reason.contains("will not paste it again"), "{held:?}");
    chief_reads(&c, project, cut);
    run(&c, 4);
    assert_eq!(c.message(cut).state, "read");
    assert!(
        c.dispatcher.held_back(chief).is_none(),
        "the read holds nothing"
    );
    assert_eq!(copies_of(&pastes, cut), before + 1, "nothing pasted again");
}

/// T-2654 finding 5: an ordinary message read whole while its unentered paste was at the host is
/// read, and no hold of it is published: it waits for nothing.
#[test]
fn a_message_read_whole_while_its_unentered_paste_was_at_the_host_is_held_nowhere() {
    let (_home, c, project, pastes) = chief_unechoed(1);
    let stalled = c
        .host
        .request_holds
        .hold(|args| args[0] == "pane.write_paste");
    let note = c.note_from_consensflow(project, "chief", "first note");
    passes(&c, 3);
    assert_eq!(c.message(note.id).state, "delivering");
    chief_reads(&c, project, note.id);
    stalled.open();
    c.settle();
    assert_eq!(c.message(note.id).state, "read");
    let chief = c.id(project, "chief");
    assert!(c.dispatcher.held_back(chief).is_none());
    assert!(
        held_reasons(&c, note.id).is_empty(),
        "{:?}",
        held_reasons(&c, note.id)
    );
    assert_eq!(pastes.borrow().len(), 1);
}

/// T-2654 finding 6: a worker's first brief its window drew nothing of three times is held for the
/// person past the launch's time: neither it nor its task fails, and the window stays.
#[test]
fn a_brief_held_after_three_unentered_pastes_outlives_the_launch_and_fails_nothing() {
    let (_home, c, project, brief, pastes) = agy_worker_given(10, 0);
    until_pasted(&c, &pastes, 3);
    passes(&c, 4);
    assert_eq!(copies_of(&pastes, brief), 3);
    let killed = c.host.killed().len();
    for _ in 0..40 {
        c.advance(10_000);
        passes(&c, 1);
    }
    assert_eq!(copies_of(&pastes, brief), 3, "no fourth");
    assert_eq!(c.message(brief).state, "delivering", "owed still");
    assert_ne!(c.task(project, 1).task.state, "failed");
    assert_eq!(c.host.killed().len(), killed, "the window stays");
    let zeus = c.id(project, "zeus");
    let held = c.dispatcher.held_back(zeus).expect("held for the person");
    assert!(held.reason.contains("three pastes in a row"), "{held:?}");
}

/// T-2654 finding 7: the settle after a paste that got no Enter is counted on the clock that does
/// not step: the machine's time set forward sends nothing early.
#[test]
fn the_settle_after_an_unentered_paste_is_not_cut_short_by_a_clock_set_forward() {
    let (_home, c, _project, brief, pastes) = agy_worker_given(1, 3_000);
    c.step_wall(60_000);
    passes(&c, 3);
    assert_eq!(
        copies_of(&pastes, brief),
        1,
        "pasted again within the settle"
    );
    for _ in 0..4 {
        c.advance(1_000);
        passes(&c, 2);
    }
    assert_eq!(copies_of(&pastes, brief), 2, "once more past it");
}

/// T-2654 finding 7: the settle holds only a paste the look licenses: a screen changed within it
/// holds the window for the person at once.
#[test]
fn a_screen_changed_within_the_settle_holds_the_window_for_the_person_at_once() {
    let (_home, c, project, brief, pastes) = agy_worker_given(1, 3_000);
    let sent = pastes.borrow()[0].clone();
    snap_asking(&c, rows(&sent));
    passes(&c, 2);
    let zeus = c.id(project, "zeus");
    let held = c.dispatcher.held_back(zeus).expect("held");
    assert!(held.reason.contains("will not paste it again"), "{held:?}");
    assert_eq!(copies_of(&pastes, brief), 1);
}

/// T-2654 finding 8: the ledger's giving back of the message fails once: the pane is marked all
/// the same, and the message is given back at the next look and goes once more on the screen as it
/// was.
#[test]
fn a_giving_back_that_fails_once_is_made_at_the_next_look() {
    let (_home, c, project, pastes) = chief_unechoed(1);
    crate::fixtures::fail_next_retry(&c);
    let note = c.note_from_consensflow(project, "chief", "first note");
    until_pasted(&c, &pastes, 1);
    passes(&c, 2);
    c.advance(5_000);
    passes(&c, 6);
    assert_eq!(copies_of(&pastes, note.id), 2, "pasted once more");
    let asked = paste_requests(&c);
    assert_eq!(asked[0]["at"], asked[1]["at"], "on the screen as it was");
    assert_eq!(handed_events(&c, note.id), 1);
}

/// The count of `delivery.begun` events of `message` that say it was sent by hand.
fn sent_by_hand(c: &Context, message: i64) -> i64 {
    c.ledger
        .borrow()
        .sqlite()
        .query_row(
            "SELECT COUNT(*) FROM event WHERE kind = 'delivery.begun'
               AND json_extract(data, '$.message') = ? AND json_extract(data, '$.sentByHand')",
            [message],
            |row| row.get::<_, i64>(0),
        )
        .unwrap()
}

/// T-2657 finding 3: where the copy stands is read before the delivery begins. A read of it that
/// fails leaves the note queued, never begun with nothing pasted, and the next look pastes it.
#[test]
fn a_boundary_read_that_fails_leaves_the_note_queued_and_it_goes_at_the_next_look() {
    let (_home, c, project, pastes) = chief_unechoed(0);
    let failed = crate::fixtures::fail_next_transcript_boundary(&c);
    let note = c.note_from_consensflow(project, "chief", "a note");
    for _ in 0..10 {
        if failed.get() {
            break;
        }
        let _ = c.pass();
    }
    assert!(failed.get(), "the read failed once");
    assert_eq!(c.message(note.id).state, "queued", "never begun");
    assert_eq!(pastes.borrow().len(), 0, "nothing pasted");
    for _ in 0..10 {
        if !pastes.borrow().is_empty() {
            break;
        }
        let _ = c.pass();
    }
    assert_eq!(pastes.borrow().len(), 1, "pasted at a later look");
    assert_ne!(c.message(note.id).state, "queued");
}

/// T-2654 finding 8: the ledger's confirmation of a paste the person sent fails once: the mark
/// stands, and the next look confirms it as sent by hand. Nothing is pasted again.
#[test]
fn a_confirmation_by_hand_that_fails_once_is_made_at_the_next_look() {
    let (home, c, project, pastes) = chief_unechoed(1);
    let note = c.note_from_consensflow(project, "chief", "first note");
    until_pasted(&c, &pastes, 1);
    let sent = pastes.borrow()[0].clone();
    crate::fixtures::fail_next_confirm_by_hand(&c);
    home.hook("PreInvocation", &sent);
    home.user(2, &sent);
    home.say(3, "done");
    home.hook("Stop", &sent);
    c.advance(5_000);
    passes(&c, 8);
    assert_eq!(pastes.borrow().len(), 1, "never pasted again");
    assert_eq!(sent_by_hand(&c, note.id), 1, "confirmed as sent by hand");
}

/// T-2654 finding 8: a note withdrawn after its paste got no Enter, which the person then sent: it
/// arrived all the same, and its receipt says so.
#[test]
fn a_withdrawn_note_the_person_sent_is_confirmed_as_arrived_after_all() {
    let (home, c, project, pastes) = chief_unechoed(1);
    let note = c.note_from_consensflow(project, "chief", "first note");
    until_pasted(&c, &pastes, 1);
    let sent = pastes.borrow()[0].clone();
    c.ledger
        .borrow_mut()
        .cancel_message(note.id, "withdrawn by the test")
        .unwrap();
    home.hook("PreInvocation", &sent);
    home.user(2, &sent);
    home.say(3, "done");
    home.hook("Stop", &sent);
    passes(&c, 2);
    // The next note drives the window's next delivery, which reads the record.
    c.note_from_consensflow(project, "chief", "second note");
    c.advance(5_000);
    passes(&c, 6);
    assert_eq!(sent_by_hand(&c, note.id), 1);
    let receipt = c.message(note.id).receipt;
    assert_eq!(
        receipt["cancelled"],
        json!(cf_ledger::WITHDRAWN_AFTER_HANDED),
        "{receipt}"
    );
    assert_eq!(copies_of(&pastes, note.id), 1);
}

/// An agy chief whose board turn on a first note is over and whose person then sent `own` lines of
/// their own (agy's reader leaves them out of the task's items), with a second note pasted with no
/// Enter after them: its pastes, and the second note.
fn chief_unentered_after_own_lines(
    own: &[&str],
) -> (Home, Context, i64, Rc<RefCell<Vec<String>>>, i64) {
    let (home, c, project, pastes) = chief_unechoed(0);
    let first = c.note_from_consensflow(project, "chief", "first note");
    until_pasted(&c, &pastes, 1);
    let sent = pastes.borrow()[0].clone();
    home.hook("PreInvocation", &sent);
    home.user(2, &sent);
    home.say(3, "noted");
    home.hook("Stop", &sent);
    passes(&c, 4);
    assert_ne!(c.message(first.id).state, "queued");
    for (at, line) in own.iter().enumerate() {
        home.hook("PreInvocation", line);
        home.user(4 + 2 * at, line);
        home.say(5 + 2 * at, "ok");
        home.hook("Stop", line);
    }
    passes(&c, 4);
    c.host.unechoed_pastes.set(1);
    let note = c.note_from_consensflow(project, "chief", "second note");
    until_copies(&c, &pastes, note.id, 1);
    assert_eq!(copies_of(&pastes, note.id), 1);
    assert_eq!(c.message(note.id).state, "queued");
    (home, c, project, pastes, note.id)
}

/// T-2657 finding 4: agy's record written again with the person's two old lines after the task's
/// turn renumbered (steps 4 and 6 now 8 and 10) sends nothing: the mark stands, the screen that
/// changed since holds the window for the person, and nothing is pasted again.
#[test]
fn old_lines_after_the_tasks_turn_renumbered_lift_no_mark() {
    let (home, c, project, pastes, note) = chief_unentered_after_own_lines(&["mine A", "mine B"]);
    let late = pastes.borrow().last().cloned().unwrap();
    snap_asking(&c, rows(&late));
    let first = pastes.borrow()[0].clone();
    fs::write(&home.transcript, "").unwrap();
    home.user(0, OPENING);
    home.say(1, "ready");
    home.user(2, &first);
    home.say(3, "noted");
    home.user(8, "mine A");
    home.say(9, "ok");
    home.user(10, "mine B");
    home.say(11, "ok");
    for _ in 0..6 {
        c.advance(5_000);
        passes(&c, 2);
    }
    assert_eq!(copies_of(&pastes, note), 1, "nothing pasted again");
    assert_eq!(sent_by_hand(&c, note), 0);
    assert!(for_human(&c, project).is_some(), "held for the person");
}

/// T-2657 finding 4: the person sends the paste with its header edited so that agy's reader reads
/// it as a line of their own after the task's turn, never in the copy: its words are the paste's,
/// so it is confirmed as sent by hand, and never pasted again.
#[test]
fn a_paste_sent_with_its_header_edited_after_an_earlier_board_turn_is_confirmed_by_hand() {
    let (home, c, _project, pastes, note) = chief_unentered_after_own_lines(&[]);
    let edited = format!("[ConsensFlow m-{note} please read the second note");
    let tail = cf_proto::panes::word_tail(rows(""), cf_proto::panes::TAIL_LINES);
    c.host.set_snapshot(json!({
        "bottom": rows(""), "tail": tail, "typed": 12, "unsent": false, "pasteInFlight": false,
        "quietMs": 60000, "screenQuietMs": 60000, "typedQuietMs": 60000, "enterNeedsEcho": true
    }));
    home.hook("PreInvocation", &edited);
    home.user(4, &edited);
    home.say(5, "ok");
    home.hook("Stop", &edited);
    c.advance(5_000);
    passes(&c, 6);
    assert_eq!(sent_by_hand(&c, note), 1, "confirmed as sent by hand");
    assert_eq!(copies_of(&pastes, note), 1, "never pasted again");
}

/// T-2657 finding 6: a worker's brief held for the person after three pastes its window drew nothing
/// of outlives one gap of 200 s between two passes (past the launch's time): neither it nor its
/// task fails, and the window stays.
#[test]
fn a_brief_held_over_unentered_pastes_outlives_one_long_gap_between_passes() {
    let (_home, c, project, brief, pastes) = agy_worker_given(10, 0);
    until_pasted(&c, &pastes, 3);
    passes(&c, 4);
    assert_eq!(copies_of(&pastes, brief), 3);
    let zeus = c.id(project, "zeus");
    assert!(
        c.dispatcher.held_back(zeus).is_some(),
        "held for the person"
    );
    let killed = c.host.killed().len();
    c.advance(200_000);
    passes(&c, 3);
    assert_eq!(c.host.killed().len(), killed, "the window stays");
    assert_eq!(c.message(brief).state, "delivering", "owed still");
    assert_ne!(c.task(project, 1).task.state, "failed");
    assert_eq!(copies_of(&pastes, brief), 3, "no fourth");
}

/// T-2657 finding 8: the last note, withdrawn after its paste got no Enter, which the person then
/// sent, with nothing more queued: the look that copies the send confirms it as arrived after all.
#[test]
fn a_withdrawn_last_note_the_person_sent_is_confirmed_with_nothing_queued() {
    let (home, c, project, pastes) = chief_unechoed(1);
    let note = c.note_from_consensflow(project, "chief", "last note");
    until_pasted(&c, &pastes, 1);
    let sent = pastes.borrow()[0].clone();
    c.ledger
        .borrow_mut()
        .cancel_message(note.id, "withdrawn by the test")
        .unwrap();
    home.hook("PreInvocation", &sent);
    home.user(2, &sent);
    home.say(3, "done");
    home.hook("Stop", &sent);
    c.advance(5_000);
    passes(&c, 6);
    assert_eq!(sent_by_hand(&c, note.id), 1, "confirmed as arrived");
    let receipt = c.message(note.id).receipt;
    assert_eq!(
        receipt["cancelled"],
        json!(cf_ledger::WITHDRAWN_AFTER_HANDED),
        "{receipt}"
    );
    assert_eq!(copies_of(&pastes, note.id), 1);
}
