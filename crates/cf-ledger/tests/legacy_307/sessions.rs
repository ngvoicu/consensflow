//! A session 3.0.7 ran in a copy (no-git §5.4): its window opens in the project's folder afresh,
//! once. Its conversation there ends and a marker says it was left; a member at work is told
//! once to read its task's transcript; a later call writes nothing; a coordinator never gets
//! one; the session's copy and its folder stay as they were.

use super::{afresh_words, world, World, COPY_WORDS, LEAD};

/// The `session.copy_left` markers of `session`: the conversation each names.
fn markers(w: &World, session: i64) -> Vec<Option<i64>> {
    let db = w.ledger.sqlite();
    let mut read = db
        .prepare(
            "SELECT json_extract(data, '$.conversation') FROM event
              WHERE kind = 'session.copy_left' AND json_extract(data, '$.session') = ?
              ORDER BY rowid",
        )
        .unwrap();
    read.query_map([session], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn copy_of(w: &World, session: i64) -> Option<i64> {
    w.ledger
        .sqlite()
        .query_row(
            "SELECT copy_id FROM participant WHERE id = ?",
            [session],
            |row| row.get(0),
        )
        .unwrap()
}

#[test]
fn a_session_that_ran_in_a_copy_opens_afresh_once() {
    let mut w = world(false);
    let (session, copy, folder) = w.copy_session("amber-pine", 1);
    let conversation = w.ledger.start_conversation(session, "claude-code").unwrap();
    let messages = w.count("SELECT count(*) FROM message");

    assert!(w.ledger.leave_old_copy(session).unwrap());

    assert!(w.ledger.current_conversation(session).unwrap().is_none());
    assert_eq!(markers(&w, session), vec![Some(conversation.id)]);
    assert_eq!(
        w.events("conversation.ended", "conversation", conversation.id),
        1
    );
    // At work on nothing: no note.
    assert_eq!(w.count("SELECT count(*) FROM message"), messages);
    // The session keeps its copy, and the copy its folder: nothing is moved or deleted.
    assert_eq!(copy_of(&w, session), Some(copy));
    super::still_there(&folder);

    // Once: the first conversation in the project's folder goes on.
    let fresh = w.ledger.start_conversation(session, "claude-code").unwrap();
    let written = w.written();
    assert!(!w.ledger.leave_old_copy(session).unwrap());
    assert_eq!(w.written(), written);
    assert_eq!(
        w.ledger
            .current_conversation(session)
            .unwrap()
            .map(|c| c.id),
        Some(fresh.id)
    );

    // One with no conversation now still gets its marker, and no note.
    let (bare, _, _) = w.copy_session("birch-lane", 2);
    assert!(w.ledger.leave_old_copy(bare).unwrap());
    assert_eq!(markers(&w, bare), vec![None]);
    assert_eq!(w.count("SELECT count(*) FROM message"), messages);
    let written = w.written();
    assert!(!w.ledger.leave_old_copy(bare).unwrap());
    assert_eq!(w.written(), written);

    // A coordinator never had a copy, and a session of today has none: neither is touched.
    for handle in ["chief", LEAD] {
        let id = w.id(handle);
        assert!(!w.ledger.leave_old_copy(id).unwrap(), "{handle}");
    }
    assert_eq!(w.written(), written);
    let number = w.task();
    let today = w
        .ledger
        .assign_task(w.project, number, w.zeus)
        .unwrap()
        .task
        .assignee
        .unwrap();
    let today = w.id(&today);
    w.ledger.start_conversation(today, "claude-code").unwrap();
    let written = w.written();
    assert!(!w.ledger.leave_old_copy(today).unwrap());
    assert!(w.ledger.current_conversation(today).unwrap().is_some());
    assert_eq!(w.written(), written);
    assert_eq!(
        w.count("SELECT count(*) FROM event WHERE kind = 'session.copy_left'"),
        2
    );
}

#[test]
fn a_copy_era_member_at_work_is_told_once_to_read_its_transcript() {
    for state in ["working", "waiting", "paused"] {
        let mut w = world(false);
        let number = w.task();
        let (session, _, folder) = w.copy_session("amber-pine", number);
        w.at_work(number, session, state);
        let conversation = w.ledger.start_conversation(session, "claude-code").unwrap();
        let before = w.last_message();

        assert!(w.ledger.leave_old_copy(session).unwrap(), "{state}");

        assert!(w.ledger.current_conversation(session).unwrap().is_none());
        assert_eq!(markers(&w, session), vec![Some(conversation.id)], "{state}");
        // Exactly one note, from ConsensFlow, on its task, in the words of §5.4.
        let words = afresh_words(number);
        assert!(
            words.contains(&format!("cf task get T-{number} --transcript")),
            "{words}"
        );
        assert_eq!(
            w.notes_to(session, &words),
            vec![(None, Some(number), "queued".to_owned())],
            "{state}"
        );
        let bodies = w.written_after(before);
        assert_eq!(bodies, vec![words.clone()], "{state}");
        for word in COPY_WORDS {
            assert!(!words.contains(word), "{state}: {words}");
        }
        super::still_there(&folder);

        // No second note: a second call and a second start write nothing.
        let written = w.written();
        assert!(!w.ledger.leave_old_copy(session).unwrap(), "{state}");
        assert!(w.boot().is_empty(), "{state}");
        assert!(!w.ledger.leave_old_copy(session).unwrap(), "{state}");
        assert_eq!(w.written(), written, "{state}");
    }
}
