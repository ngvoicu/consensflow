//! What a removal must never do (leads step 10b, design `leads-removal-handover` sections 4 and
//! 7): show a held brief's words, rewrite a message a window may have read, give a never-approved
//! message to its recipient, lose a follow-up, leave mail with someone who no longer decides it,
//! fail the person's later decision, or let its summary be withdrawn.
//! Each test was red on the first build of 10b (`ba8810cec`), found by its review (T-2653).

use cf_ledger::{Address, NewNote, NewTask, Read};

use super::fixture::{world, world_gated, World, LEAD, OTHER};
use super::removal::{every_row, remove, summary_to, try_remove};

fn message_of(w: &World, number: i64, id: i64) -> cf_ledger::MessageView {
    w.thread(number)
        .messages
        .into_iter()
        .find(|m| m.id == id)
        .expect("the message")
}

fn carrier(w: &World, id: i64) -> Option<i64> {
    w.ledger
        .sqlite()
        .query_row("SELECT carried_by FROM message WHERE id = ?", [id], |row| {
            row.get(0)
        })
        .unwrap()
}

/// A task the chief gave a lead (a 3.0.7 handed feature's rows), still at the gate, passes lead-1
/// to the chief to lead-2: its brief stays held, and lead-2's summary names it by number only.
#[test]
fn a_held_brief_stays_held_along_a_chain() {
    let mut w = world_gated(true);
    let f = w.hand(LEAD).unwrap();
    let brief = f.message.unwrap().id;
    remove(&mut w, LEAD, Some("chief"));
    let removed = remove(&mut w, "chief", Some(OTHER));
    let m = message_of(&w, f.task.number, brief);
    assert_eq!((m.state.as_str(), m.recipient.as_str()), ("gated", OTHER));
    assert!(!w
        .ledger
        .sees_brief(w.project, f.task.number, OTHER)
        .unwrap());
    let body = &summary_to(&removed, &w, OTHER).body;
    assert!(!body.contains(&f.task.title), "{body}");
    assert!(body.contains(&format!("T-{}", f.task.number)), "{body}");
}

/// An ordinary brief at the gate keeps its gate when the person turns approval off before the
/// removal: it is addressed again, never written anew, and its title is not in the summary.
#[test]
fn a_held_ordinary_brief_keeps_its_gate_across_the_move() {
    let mut w = world_gated(true);
    let t = w
        .create(NewTask {
            from: LEAD.into(),
            to: Some("chief".into()),
            body: "Private ordinary brief".into(),
            ..Default::default()
        })
        .unwrap();
    let brief = t.message.unwrap();
    assert_eq!(brief.state, "gated");
    w.ledger.set_gate(w.project, false).unwrap();
    let removed = remove(&mut w, "chief", Some(OTHER));
    let briefs: Vec<_> = w
        .thread(t.task.number)
        .messages
        .into_iter()
        .filter(|m| m.kind == "task" && m.state != "cancelled")
        .collect();
    assert_eq!(briefs.len(), 1, "{briefs:?}");
    assert_eq!(briefs[0].id, brief.id, "the same brief, addressed again");
    assert_eq!(
        (briefs[0].state.as_str(), briefs[0].recipient.as_str()),
        ("gated", OTHER)
    );
    let body = &summary_to(&removed, &w, OTHER).body;
    assert!(!body.contains("Private ordinary brief"), "{body}");
}

/// An own step that waits for a need, inherited: when the need is met, its brief comes from the
/// one who wrote it, and the gate holds it as it held that author's.
#[test]
fn an_inherited_own_step_is_briefed_by_its_author_through_the_gate() {
    let mut w = world_gated(true);
    let dep = w.under("chief", "advisor", None).unwrap().task.number;
    let worker = w.assign(dep);
    let note = w
        .thread(dep)
        .messages
        .into_iter()
        .find(|m| m.kind == "task")
        .unwrap();
    w.ledger.approve_message(note.id, "human").unwrap();
    w.arrives(dep);
    let step = w
        .create(NewTask {
            from: LEAD.into(),
            to: Some(LEAD.into()),
            needs: vec![dep as u64],
            body: "Private own step".into(),
            ..Default::default()
        })
        .unwrap()
        .task;
    let removed = remove(&mut w, LEAD, Some(OTHER));
    assert!(!summary_to(&removed, &w, OTHER).body.contains(&step.title));
    w.done(dep, &worker, "Complete").unwrap();
    let result = w
        .thread(dep)
        .messages
        .into_iter()
        .find(|m| m.kind == "result")
        .unwrap();
    w.ledger.approve_message(result.id, "human").unwrap();
    w.ledger.accept_task(w.project, dep, "chief").unwrap();
    let n = w
        .thread(step.number)
        .messages
        .into_iter()
        .find(|m| m.kind == "task")
        .unwrap();
    assert_eq!(
        (n.state.as_str(), n.sender.as_deref(), n.recipient.as_str()),
        ("gated", Some(LEAD), OTHER)
    );
}

/// A note the brief carries, not seen, follows its brief to the inheritor.
#[test]
fn a_carried_note_follows_its_brief() {
    let mut w = world();
    let t = w
        .create(NewTask {
            from: LEAD.into(),
            to: Some(LEAD.into()),
            body: "Draft the plan".into(),
            ..Default::default()
        })
        .unwrap();
    let brief = t.message.unwrap().id;
    let note = w
        .ledger
        .note(
            w.project,
            &NewNote {
                from: Some("human".into()),
                to: LEAD.into(),
                task: Some(t.task.number),
                body: "Retain these instructions".into(),
            },
        )
        .unwrap()
        .id;
    assert_eq!(carrier(&w, note), Some(brief));
    remove(&mut w, LEAD, Some(OTHER));
    let now = message_of(&w, t.task.number, note);
    assert_eq!(
        now.recipient,
        OTHER,
        "{} under {:?}",
        now.state,
        carrier(&w, note)
    );
    let brief = message_of(&w, t.task.number, brief);
    assert_eq!(
        (brief.recipient.as_str(), brief.state.as_str()),
        (OTHER, "queued")
    );
}

/// A carried note its window read alone keeps its recipient when its brief moves.
#[test]
fn a_carried_note_read_alone_is_never_rewritten() {
    let mut w = world_gated(true);
    let f = w.hand(LEAD).unwrap();
    let brief = f.message.unwrap().id;
    let note = w
        .ledger
        .note(
            w.project,
            &NewNote {
                from: Some("human".into()),
                to: LEAD.into(),
                task: Some(f.task.number),
                body: "Changes".into(),
            },
        )
        .unwrap()
        .id;
    let lead = w.id(LEAD);
    assert_eq!(carrier(&w, note), Some(brief));
    w.ledger
        .receive_read(
            lead,
            &[note],
            Read::Inbox,
            &cf_proto::cf_word::CfWord::bare(),
        )
        .unwrap();
    let before = message_of(&w, f.task.number, note);
    assert_eq!(before.state, "read");
    remove(&mut w, LEAD, Some(OTHER));
    let after = message_of(&w, f.task.number, note);
    assert_eq!(
        (after.recipient, after.state, after.receipt),
        (before.recipient, before.state, before.receipt)
    );
    assert_eq!(carrier(&w, note), None, "let go of the brief that moved");
    // The task goes to the one inheritor, and its brief with it.
    assert_eq!(message_of(&w, f.task.number, brief).recipient, OTHER);
}

/// The person reopened a task given to the chief with new words: they reach the inheritor.
#[test]
fn a_reopens_words_follow_the_task() {
    let mut w = world();
    let t = w
        .create(NewTask {
            from: "human".into(),
            to: Some("chief".into()),
            body: "Original assignment".into(),
            ..Default::default()
        })
        .unwrap()
        .task
        .number;
    w.arrives(t);
    w.done(t, "chief", "Ready").unwrap();
    let fix = "Keep the signed appendix";
    let follow = w
        .ledger
        .reopen_task(w.project, t, "human", fix)
        .unwrap()
        .message
        .unwrap();
    assert!(follow.body.contains(fix));
    remove(&mut w, "chief", Some(OTHER));
    let now = message_of(&w, t, follow.id);
    assert_eq!(
        (now.recipient.as_str(), now.state.as_str()),
        (OTHER, "queued")
    );
    let active = w
        .thread(t)
        .messages
        .into_iter()
        .filter(|m| m.kind == "task" && m.state == "queued")
        .count();
    assert_eq!(active, 1, "the follow-up alone, never a second brief");
}

/// Named mail at the gate, cancelled by the removal, was never approved: its recipient never
/// reads it.
#[test]
fn named_mail_cancelled_at_the_gate_stays_unread() {
    let mut w = world_gated(true);
    let chief = w.id("chief");
    let lead = w.id(LEAD);
    let n = w
        .ledger
        .note_named(w.project, chief, &Address::Lead(lead), "Held note")
        .unwrap();
    let q = w
        .ledger
        .ask_named(w.project, chief, &Address::Lead(lead), "Held question")
        .unwrap();
    let back = w
        .ledger
        .ask_named(w.project, lead, &Address::Chief, "Held the other way")
        .unwrap();
    for id in [n.id, q.id] {
        assert!(!w.ledger.may_read(w.project, lead, id).unwrap());
    }
    assert!(!w.ledger.may_read(w.project, chief, back.id).unwrap());
    remove(&mut w, "chief", Some(OTHER));
    for id in [n.id, q.id] {
        assert_eq!(w.ledger.message(id).unwrap().unwrap().state, "cancelled");
        assert!(!w.ledger.may_read(w.project, lead, id).unwrap(), "m-{id}");
    }
    // Its sender still reads its own words.
    assert!(w.ledger.may_read(w.project, lead, back.id).unwrap());
}

/// The person cancels a task the removed chief gave a lead (a 3.0.7 handed feature's rows): the
/// cancel goes through, and the chief's inheritor is told.
#[test]
fn the_person_cancels_a_handed_task_after_the_chief_left() {
    let mut w = world_gated(true);
    let f = w.hand(LEAD).unwrap().task.number;
    // As 3.0.7 left a handed feature when the chief was removed: requester still chief-1,
    // handover rest row pointing to OTHER.
    let (chief, other) = (w.id("chief"), w.id(OTHER));
    w.ledger
        .sqlite()
        .execute_batch(&format!(
            "INSERT INTO handover (left_id, to_id, rest, after_id) VALUES ({chief}, {other}, 1, 0);
             UPDATE participant SET left_at = 'x', handle = 'chief-1' WHERE id = {chief};"
        ))
        .unwrap();
    let cancelled = w.ledger.cancel_task(w.project, f, "human");
    assert!(cancelled.is_ok(), "{:?}", cancelled.err());
    assert_eq!(w.thread(f).task.state, "cancelled");
    let told: Vec<String> = w
        .thread(f)
        .messages
        .into_iter()
        .filter(|m| m.kind == "note" && m.body.starts_with("@human cancelled"))
        .map(|m| m.recipient)
        .collect();
    assert!(
        told.iter().any(|r| r == OTHER),
        "the rest's inheritor: {told:?}"
    );
    assert!(
        !told.iter().any(|r| r.starts_with("chief")),
        "never one who left: {told:?}"
    );
}

/// A message at the gate whose hand-over was begun is no settled window.
#[test]
fn a_gated_message_handed_refuses_the_removal() {
    let mut w = world_gated(true);
    let t = w
        .create(NewTask {
            from: LEAD.into(),
            to: Some("chief".into()),
            body: "Private ordinary brief".into(),
            ..Default::default()
        })
        .unwrap();
    let brief = t.message.unwrap();
    assert_eq!(brief.state, "gated");
    w.ledger
        .sqlite()
        .execute(
            "UPDATE message SET handed_at = created_at WHERE id = ?",
            [brief.id],
        )
        .unwrap();
    let before = every_row(&w);
    let refused = try_remove(&mut w, "chief", Some(OTHER)).unwrap_err();
    assert_eq!(refused.code(), Some("handover-broken"));
    assert_eq!(every_row(&w), before);
}

/// The preview counts what the removal moves: a task the person gave, and a worker's finished
/// task the chief decides.
#[test]
fn the_preview_counts_given_tasks_and_results_to_oversee() {
    let mut w = world();
    let t = w
        .create(NewTask {
            from: "human".into(),
            to: Some("chief".into()),
            body: "Review".into(),
            ..Default::default()
        })
        .unwrap()
        .task
        .number;
    let done = w.under("chief", "advisor", None).unwrap().task.number;
    let session = w.assign(done);
    w.arrives(done);
    w.done(done, &session, "Ready for review").unwrap();
    let chief = w.id("chief");
    let leaving = w.ledger.leaving(w.project, chief).unwrap();
    assert_eq!(leaving.to_decide, 1);
    let removed = remove(&mut w, "chief", Some(OTHER));
    let mut moved: Vec<i64> = removed.moved.iter().map(|m| m.number).collect();
    moved.sort_unstable();
    assert_eq!(moved, vec![t, done]);
    assert_eq!(leaving.tasks as usize, removed.moved.len());
}

/// Every number a removal moved is in the summary, however many.
#[test]
fn the_summary_names_every_number() {
    let mut w = world();
    let mut numbers = Vec::new();
    for _ in 0..51 {
        numbers.push(w.under(LEAD, "advisor", None).unwrap().task.number);
    }
    let removed = remove(&mut w, LEAD, Some(OTHER));
    let body = &summary_to(&removed, &w, OTHER).body;
    for n in numbers {
        assert!(body.contains(&format!("T-{n} ")), "T-{n}: {body}");
    }
    assert!(!body.contains("more"), "{body}");
}

/// The longest scope a lead may have still gives a summary within a message's bound.
#[test]
fn the_summary_fits_a_message_with_the_longest_scope() {
    let mut w = world();
    let lead = w.id(LEAD);
    w.ledger
        .change_lead(w.project, lead, Some(&"x".repeat(1_000_000)), None)
        .unwrap();
    let t = w.under(LEAD, "advisor", None).unwrap().task.number;
    let removed = remove(&mut w, LEAD, Some(OTHER));
    let body = &summary_to(&removed, &w, OTHER).body;
    assert!(body.chars().count() <= 1_000_000, "{}", body.len());
    assert!(body.contains(&format!("T-{t} ")), "its numbers kept");
}

/// A human-requested task is the inheritor's to do, not to decide: the person decides it.
#[test]
fn a_given_task_is_the_inheritors_to_do_not_to_decide() {
    let mut w = world();
    let t = w
        .create(NewTask {
            from: "human".into(),
            to: Some("chief".into()),
            body: "Review the plan".into(),
            ..Default::default()
        })
        .unwrap()
        .task
        .number;
    let removed = remove(&mut w, "chief", Some(OTHER));
    let body = &summary_to(&removed, &w, OTHER).body;
    assert!(!body.contains("yours to decide"), "{body}");
    assert!(body.contains(&format!("T-{t} ")), "{body}");
}

/// A summary linked to its removal is withdrawn by nothing but its recipient's own removal.
#[test]
fn a_linked_summary_is_never_withdrawn() {
    let mut w = world();
    let removed = remove(&mut w, LEAD, Some(OTHER));
    let cancelled = w
        .ledger
        .withdraw_note(&removed.notes[0], "test of withdrawal")
        .unwrap();
    assert!(!cancelled);
    assert_eq!(
        w.ledger
            .message(removed.notes[0].id)
            .unwrap()
            .unwrap()
            .state,
        "queued"
    );
}

/// An own step's brief, which its author wrote to itself and the gate never judged, is judged
/// when it goes on to the inheritor: with approval on, it waits at the gate, its title held.
#[test]
fn an_own_steps_brief_meets_the_gate_on_its_way_to_another() {
    let mut w = world_gated(true);
    let t = w
        .create(NewTask {
            from: LEAD.into(),
            to: Some(LEAD.into()),
            body: "Private plan of mine".into(),
            ..Default::default()
        })
        .unwrap();
    let brief = t.message.unwrap();
    assert_eq!(brief.state, "queued", "its own words to itself");
    let removed = remove(&mut w, LEAD, Some(OTHER));
    let now = message_of(&w, t.task.number, brief.id);
    assert_eq!(
        (now.recipient.as_str(), now.state.as_str()),
        (OTHER, "gated")
    );
    let body = &summary_to(&removed, &w, OTHER).body;
    assert!(!body.contains("Private plan"), "{body}");
}
