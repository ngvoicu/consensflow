//! Starts over a 3.0.7 ledger (no-git §5): the first writes only the withdrawal of what was held
//! and leaves a landed landing as it was; a second writes nothing; no notice names a copy; a
//! deleted project says nothing of copies, and nothing on disk goes with it.

use super::{world, World, COPY_WORDS, LEAD, OTHER};

/// Every 3.0.7 state at once: a landing held at the gate, one the person approved and that
/// landed (its note read), a copy marked busy, and a copy-era member at work with a
/// conversation. The landed note's id, the copy-era session's and its folder.
fn every_state(w: &mut World) -> (i64, i64, std::path::PathBuf) {
    w.held_landing(LEAD);
    let (_, landed) = w.held_landing(OTHER);
    w.ledger
        .sqlite()
        .execute("UPDATE message SET state = 'read' WHERE id = ?", [landed])
        .unwrap();
    let number = w.task();
    let (session, copy, folder) = w.copy_session("amber-pine", number);
    w.at_work(number, session, "working");
    w.ledger.start_conversation(session, "claude-code").unwrap();
    w.ledger
        .sqlite()
        .execute(
            "UPDATE copy SET busy = 'land', busy_task = ?1, busy_by = ?2 WHERE id = ?3",
            rusqlite::params![number, LEAD, copy],
        )
        .unwrap();
    (landed, session, folder)
}

/// A start, and then the first launch of the copy-era session: all a 3.0.7 ledger is put
/// through.
fn boot_and_launch(w: &mut World, session: i64) {
    w.boot();
    w.ledger.leave_old_copy(session).unwrap();
}

/// The rows and the events a step wrote, by SQLite's own count of the changes it made.
fn total_changes(w: &World) -> i64 {
    w.count("SELECT total_changes()")
}

#[test]
fn second_boot_writes_nothing() {
    let mut w = world(true);
    let (landed, session, folder) = every_state(&mut w);
    let read = w.message(landed);
    assert_eq!(read, ("read".to_owned(), Some("landing".to_owned())));

    boot_and_launch(&mut w, session);
    // The first start withdraws what was held and nothing else: what landed stays landed.
    assert_eq!(
        w.message(landed),
        read,
        "a landing that landed is not withdrawn"
    );

    w.reopen();
    let written = w.written();
    let changes = total_changes(&w);
    assert!(w.ledger.withdraw_held_landings().unwrap().is_empty());
    assert!(!w.ledger.leave_old_copy(session).unwrap());
    assert_eq!(w.written(), written);
    assert_eq!(
        total_changes(&w),
        changes,
        "no row written, changed or deleted"
    );
    assert_eq!(w.message(landed), read);
    super::still_there(&folder);
}

#[test]
fn no_notice_names_a_copy() {
    let mut w = world(true);
    let before = w.last_message();
    let (_, session, _) = every_state(&mut w);
    let fixture = w.last_message();
    // The person's word on a third held landing before the start, and the removal of a lead
    // with one held: the gate's withdrawal and the removal's.
    let (_, third) = w.held_landing(LEAD);
    w.ledger.decline_message(third, "human").unwrap();
    w.held_landing(OTHER);
    let other = w.id(OTHER);
    let features: Vec<(i64, String)> = {
        let db = w.ledger.sqlite();
        let mut read = db
            .prepare(
                "SELECT t.number FROM task t JOIN feature f ON f.task_id = t.id
                  WHERE t.assignee_id = ? ORDER BY t.number",
            )
            .unwrap();
        read.query_map([other], |row| row.get(0))
            .unwrap()
            .map(|number| (number.unwrap(), "chief".to_owned()))
            .collect()
    };
    assert_eq!(features.len(), 2);
    w.ledger
        .remove_coordinator(
            w.project,
            other,
            &cf_ledger::Handover {
                features,
                rest: Some("chief".to_owned()),
            },
        )
        .unwrap();
    boot_and_launch(&mut w, session);
    boot_and_launch(&mut w, session);

    let held: Vec<i64> = {
        let db = w.ledger.sqlite();
        let mut read = db
            // The 3.0.7 landings' own notes (each its owner's to itself), and the fixture's.
            .prepare("SELECT id FROM message WHERE sender_id IS recipient_id OR id <= ?")
            .unwrap();
        read.query_map([fixture], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    let bodies: Vec<(i64, String)> = {
        let db = w.ledger.sqlite();
        let mut read = db
            .prepare("SELECT id, body FROM message WHERE id > ? ORDER BY id")
            .unwrap();
        read.query_map([before], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    // What ConsensFlow wrote: every message but the 3.0.7 landings' own notes.
    let written: Vec<&String> = bodies
        .iter()
        .filter(|(id, _)| !held.contains(id))
        .map(|(_, body)| body)
        .collect();
    assert!(
        written
            .iter()
            .any(|body| body.starts_with("A held landing for")),
        "{written:?}"
    );
    assert!(
        written
            .iter()
            .any(|body| body.starts_with("ConsensFlow reopened your window")),
        "{written:?}"
    );
    for body in written {
        for word in COPY_WORDS {
            assert!(!body.contains(word), "{word:?} in {body}");
        }
    }
}

#[test]
fn a_deleted_project_reports_no_copies() {
    let mut w = world(false);
    let (_, _, folder) = every_state(&mut w);
    // The branch 3.0.7 made for it, as git keeps one in the project's repository.
    let branch = w
        .home
        .path()
        .join("app")
        .join(".git")
        .join("refs")
        .join("heads")
        .join("cf");
    std::fs::create_dir_all(&branch).unwrap();
    std::fs::write(
        branch.join("T-1"),
        "0123456789012345678901234567890123456789\n",
    )
    .unwrap();
    w.ledger
        .set_project_state(w.project, "suspended")
        .expect("closed");

    let deleted = w.ledger.delete_project(w.project).expect("deleted");

    let said = serde_json::to_value(&deleted).unwrap();
    assert!(said.get("copies").is_none(), "{said}");
    assert!(!said.to_string().contains("copies"), "{said}");
    super::still_there(&folder);
    assert!(branch.join("T-1").exists(), "its branch stays");
}
