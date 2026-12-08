//! A removed coordinator's History and the meeting at a chief's removal (leads step 13b,
//! `[LEAD-37]`; `leads-contracts` section 2): the read of the history lets a removed lead or a
//! retired chief (`chief-N`) through, and no other departed participant; a chief's removal ends
//! the person's meeting in its write, and a chief added after has its mail at once; a lead's
//! removal keeps the chief's meeting.

use cf_ledger::{HistoryAsk, HistoryFrom, NewChief, HISTORY_SCAN_BYTES, PAGE_BYTES};
use serde_json::json;

use super::fixture::{refused, world, World, LEAD};
use super::removal::remove;

fn ask() -> HistoryAsk<'static> {
    HistoryAsk {
        from: HistoryFrom::Newest,
        find: None,
        tools: true,
        room: PAGE_BYTES,
        scan: HISTORY_SCAN_BYTES,
    }
}

fn pid(w: &World, handle: &str) -> i64 {
    w.ledger
        .sqlite()
        .query_row(
            "SELECT id FROM participant WHERE project_id = ? AND handle = ?",
            rusqlite::params![w.project, handle],
            |row| row.get(0),
        )
        .unwrap_or_else(|_| panic!("no @{handle}"))
}

/// A conversation of `handle` with one item of `text`.
fn said(w: &mut World, handle: &str, text: &str) {
    let id = pid(w, handle);
    let conversation = w
        .ledger
        .start_conversation(id, "claude-code")
        .expect("a conversation");
    w.ledger
        .copy_transcript(
            conversation.id,
            &[
                json!({ "id": format!("{handle}-{text}"), "role": "assistant", "text": text,
                      "complete": true, "at": "2026-12-08T09:00:00.000Z" }),
            ],
            0,
        )
        .expect("copied");
}

/// The texts of `handle`'s history, oldest first.
fn texts(w: &World, handle: &str) -> Vec<String> {
    let mut read = w
        .ledger
        .read_history(w.project, handle, &ask())
        .unwrap_or_else(|failed| panic!("@{handle}'s history: {failed}"))
        .entries
        .into_iter()
        .map(|row| row.item.text)
        .collect::<Vec<_>>();
    read.reverse();
    read
}

fn new_chief() -> NewChief {
    NewChief {
        harness: "claude-code".into(),
        model: None,
        effort: None,
        model_name: None,
    }
}

#[test]
fn a_removed_lead_s_history_is_read_by_its_handle_its_conversations_and_none() {
    let mut w = world();
    said(&mut w, LEAD, "first plan");
    said(&mut w, LEAD, "second plan");
    let part_of = {
        let read = w.ledger.read_history(w.project, LEAD, &ask()).unwrap();
        read.entries[0].key.clone()
    };
    remove(&mut w, LEAD, &[], None);
    assert_eq!(texts(&w, LEAD), ["first plan", "second plan"]);
    let part = w
        .ledger
        .read_history_part(w.project, LEAD, part_of.conversation, part_of.row, 0)
        .expect("a part of a removed lead's item");
    assert_eq!(part.text, "second plan");
    // lead-2 is removed with no conversation at all: an empty history, not a refusal.
    remove(&mut w, "lead-2", &[], None);
    assert_eq!(texts(&w, "lead-2"), Vec::<String>::new());
}

#[test]
fn a_retired_chief_s_history_is_its_own_and_the_new_chief_s_is_the_new_one_s() {
    let mut w = world();
    said(&mut w, "chief", "the old chief's plan");
    let old = pid(&w, "chief");
    let removed = remove(&mut w, "chief", &[], Some(LEAD));
    assert_eq!(removed.who.handle, "chief-1");
    assert_eq!(removed.who.id, old);
    assert_eq!(texts(&w, "chief-1"), ["the old chief's plan"]);
    w.ledger
        .add_chief(w.project, &new_chief(), None)
        .expect("a new chief");
    said(&mut w, "chief", "the new chief's plan");
    assert_eq!(texts(&w, "chief"), ["the new chief's plan"]);
    assert_eq!(texts(&w, "chief-1"), ["the old chief's plan"]);
    // The new chief's own `cf history` (its ended conversations) holds nothing of the old one's:
    // only the person's page opens a removed coordinator's History.
    said(&mut w, "chief", "the new chief's second plan");
    let agent_read = format!("{:?}", w.ledger.chief_history(w.project).unwrap());
    assert!(agent_read.contains("the new chief's plan"), "{agent_read}");
    assert!(!agent_read.contains("the old chief's plan"), "{agent_read}");
}

#[test]
fn a_member_who_left_is_still_refused_and_an_unknown_one_still_unknown() {
    let mut w = world();
    said(&mut w, "zeus", "zeus's plan");
    w.ledger.remove_member(w.project, "zeus").expect("left");
    let (code, words) = refused(w.ledger.read_history(w.project, "zeus", &ask()));
    assert_eq!(
        (code.as_str(), words.as_str()),
        ("member-left", "@zeus left the staff")
    );
    let (code, _) = refused(w.ledger.read_history_part(w.project, "zeus", 1, 1, 0));
    assert_eq!(code, "member-left");
    let (code, _) = refused(w.ledger.read_history(w.project, "nobody", &ask()));
    assert_eq!(code, "unknown-participant");
    let (code, _) = refused(w.ledger.read_history(w.project + 99, LEAD, &ask()));
    assert_eq!(code, "unknown-project");
}

fn meeting_events(w: &World) -> Vec<serde_json::Value> {
    w.ledger
        .events(w.project, 0, 5000)
        .unwrap()
        .into_iter()
        .filter(|event| event.kind == "project.meeting")
        .map(|event| event.data)
        .collect()
}

#[test]
fn a_chief_s_removal_ends_the_meeting_and_a_chief_added_after_has_its_mail_at_once() {
    let mut w = world();
    w.ledger.set_meeting(w.project, true).expect("a meeting");
    remove(&mut w, "chief", &[], Some(LEAD));
    let project = w.ledger.project(w.project).unwrap().unwrap();
    assert_eq!(project.meeting, None, "the meeting ended with its chief");
    assert_eq!(
        meeting_events(&w).last(),
        Some(&json!({ "on": false, "ended": "removed", "held": 0 }))
    );
    let chief = w
        .ledger
        .add_chief(w.project, &new_chief(), None)
        .expect("a new chief");
    let note = w
        .ledger
        .note(
            w.project,
            &cf_ledger::NewNote {
                from: Some("human".into()),
                to: "chief".into(),
                body: "Welcome aboard".into(),
                task: None,
            },
        )
        .expect("queued");
    assert_eq!(w.ledger.held_by_meeting(w.project).unwrap(), Vec::new());
    assert_eq!(
        w.ledger.next_delivery(chief.id).unwrap().map(|m| m.id),
        Some(note.id),
        "the new chief's mail goes in"
    );
}

#[test]
fn a_lead_s_removal_keeps_the_chief_s_meeting() {
    let mut w = world();
    w.ledger.set_meeting(w.project, true).expect("a meeting");
    remove(&mut w, LEAD, &[], None);
    let project = w.ledger.project(w.project).unwrap().unwrap();
    assert!(project.meeting.is_some(), "the chief's meeting goes on");
    assert_eq!(meeting_events(&w), [json!({ "on": true })]);
}
