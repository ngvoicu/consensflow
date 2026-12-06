//! What its recipient read whole with `cf inbox read`, or answered, is never
//! typed into its window after (T-260). Seen on 2026-10-22 on this board: a
//! member's question waited in the chief's queue while the chief was in a turn,
//! the chief read it with `cf inbox read` and answered it with `cf answer`, and
//! when its turn ended the question was typed in, "Run in your shell: cf answer
//! m-…", as if new (m-2927, m-2931, m-3103). The rules, as the chief decided:
//! - a queued message its recipient read with `cf inbox read` is `read`, and is
//!   not the head of its queue after: a question, a result or a note alike, but
//!   never a task's words or a note that says a conversation its role, which
//!   only their paste proves;
//! - a note that says a conversation its role and was delivered (its paste cut
//!   to its opening and `cf inbox read`, T-1021) and is then read in the inbox is
//!   `read`, and its role recorded as what the conversation was told, in one
//!   write: unless a later note says it a role, or its conversation began after
//!   it was delivered;
//! - a message read whole while its paste is still on its way (`delivering`, as a
//!   window reads a message the moment it has it, before the daemon has seen the
//!   paste arrive) keeps the read, in its receipt, and is not received by it: when the
//!   paste is confirmed, a note that says a conversation its role is `read` and the
//!   role recorded, in the write that confirms it; any other message is what its
//!   paste made it (`delivered`), with the read in its receipt. When the paste is
//!   given back instead, a message a read in the inbox receives is `read`, and not
//!   typed in again; a note that says a role waits for its paste, the read kept;
//! - a question already answered is never typed in, however it was read: still
//!   queued when it is answered, or put back in the queue by a paste that was not
//!   proved, it is `read`, its receipt naming the answer; one the asker's own
//!   window answered first is withdrawn, as one held at the gate is.

use cf_ledger::{GivenUp, MessageView, Read, ReceiptHold};
use serde_json::{json, Value};

use crate::fixture::{world, World};

/// A task given to zeus, its brief received, and the question zeus asks the
/// chief about it, which waits in the chief's queue: the task, the question.
fn asked(w: &mut World) -> (i64, MessageView) {
    let created = w.give("zeus", "Parser");
    let (task, brief) = (created.task.number, created.message.expect("a brief").id);
    w.deliver(brief);
    let question = w.ask("zeus", task, "Which grammar?");
    assert_eq!(w.states(&[question.id]), ["queued"]);
    assert_eq!(w.next("chief"), Some(question.id));
    (task, question)
}

/// The chief reads messages whole with `cf inbox read`.
fn read_in_the_inbox(w: &mut World, ids: &[i64]) {
    let chief = w.id("chief");
    w.ledger
        .receive_read(chief, ids, Read::Inbox, &cf_proto::cf_word::CfWord::bare())
        .expect("read in the inbox");
}

#[test]
fn a_question_the_chief_read_in_its_inbox_and_answered_is_never_the_head_of_its_queue() {
    let mut w = world();
    let (task, question) = asked(&mut w);
    read_in_the_inbox(&mut w, &[question.id]);
    assert_eq!(w.states(&[question.id]), ["read"]);
    assert_eq!(w.receipt(question.id), json!({ "read": "inbox" }));
    assert_eq!(
        w.next("chief"),
        None,
        "the chief has it: it is not typed in"
    );
    assert_eq!(w.state(task), "waiting", "a read is no answer");

    let answer = w.answer(question.id, "The new one");
    assert_eq!(
        w.states(&[question.id, answer.id]),
        ["read", "queued"],
        "the answer goes to zeus, and the question stays as it was read"
    );
    assert_eq!(w.receipt(question.id), json!({ "read": "inbox" }));
    assert_eq!(w.next("chief"), None);
    assert_eq!(w.next("zeus"), Some(answer.id));
}

#[test]
fn a_question_answered_as_it_waited_is_read_naming_its_answer_and_never_typed_in() {
    let mut w = world();
    let (_, question) = asked(&mut w);
    // The chief answers it with no `cf inbox read`: from the list, or the task's thread.
    let answer = w.answer(question.id, "The new one");
    assert_eq!(w.states(&[question.id]), ["read"]);
    assert_eq!(w.receipt(question.id), json!({ "answered": answer.id }));
    assert_eq!(w.next("chief"), None);
    assert!(
        w.ledger.pending(w.id("chief")).expect("a read").is_empty(),
        "nothing is on its way to the chief"
    );
}

#[test]
fn a_question_answered_while_its_paste_was_on_its_way_is_not_queued_again_when_it_is_retried() {
    let mut w = world();
    let (_, question) = asked(&mut w);
    w.begin(question.id);
    let answer = w.answer(question.id, "The new one");
    assert_eq!(
        w.states(&[question.id]),
        ["delivering"],
        "a paste on its way is the window's to settle"
    );
    w.ledger
        .retry_delivery(question.id, "the marker was not seen", false)
        .expect("retried");
    assert_eq!(w.states(&[question.id]), ["read"]);
    assert_eq!(w.receipt(question.id), json!({ "answered": answer.id }));
    assert_eq!(w.next("chief"), None);
}

#[test]
fn a_question_with_no_answer_retried_is_queued_again() {
    let mut w = world();
    let (_, question) = asked(&mut w);
    w.begin(question.id);
    w.ledger
        .retry_delivery(question.id, "the marker was not seen", false)
        .expect("retried");
    assert_eq!(w.states(&[question.id]), ["queued"]);
    assert_eq!(w.next("chief"), Some(question.id));
}

#[test]
fn a_question_the_askers_own_window_answered_first_is_withdrawn() {
    let mut w = world();
    let created = w.give("zeus", "Parser");
    let (task, brief) = (created.task.number, created.message.expect("a brief").id);
    w.deliver(brief);
    let question = w.ask_with_options("zeus", task);
    let zeus = w.id("zeus");
    let answer = w
        .ledger
        .answer(question.id, zeus, None, Some(&json!([["red"]])))
        .expect("the window's own answer");
    assert_eq!(w.states(&[question.id, answer.id]), ["cancelled", "read"]);
    assert_eq!(
        w.message(question.id).reason.as_deref(),
        Some("answered by @zeus")
    );
    assert_eq!(w.next("chief"), None);
}

#[test]
fn a_result_or_a_note_read_in_the_inbox_is_read_and_never_typed_in() {
    let mut w = world();
    let task = w.open("Parser").task.number;
    let moved = w.assign(task, "zeus");
    w.deliver(moved.message.expect("its brief").id);
    let result = w
        .ledger
        .record_result(w.project, task, "Parser, done")
        .expect("a result")
        .message
        .expect("its result");
    let note = w.note("zeus", "chief", task, "The tests are slow");
    assert_eq!(w.states(&[result.id, note.id]), ["queued", "queued"]);
    read_in_the_inbox(&mut w, &[result.id, note.id]);
    assert_eq!(w.states(&[result.id, note.id]), ["read", "read"]);
    assert_eq!(w.receipt(result.id), json!({ "read": "inbox" }));
    assert_eq!(w.next("chief"), None);
    assert_eq!(w.state(task), "done", "a read is no decision");
    // The decision then leaves the result as it was read: the chief had it.
    w.ledger
        .accept_task(w.project, task, "chief")
        .expect("accepted");
    assert_eq!(w.states(&[result.id]), ["read"]);
}

#[test]
fn a_tasks_words_or_a_role_read_in_the_inbox_wait_for_their_paste() {
    let mut w = world();
    let created = w.give("zeus", "Parser");
    let brief = created.message.expect("a brief").id;
    let zeus = w.id("zeus");
    w.ledger
        .receive_read(
            zeus,
            &[brief],
            Read::Inbox,
            &cf_proto::cf_word::CfWord::bare(),
        )
        .expect("read in the inbox");
    assert_eq!(w.states(&[brief]), ["queued"]);
    assert_eq!(w.next("zeus"), Some(brief));
    assert_eq!(w.state(created.task.number), "queued");

    let role = w
        .ledger
        .note_role(w.project, "chief", "You are the chief now.", "the role")
        .expect("a role");
    read_in_the_inbox(&mut w, &[role.id]);
    assert_eq!(w.states(&[role.id]), ["queued"]);
    assert_eq!(w.next("chief"), Some(role.id));
}

/// The chief's conversation, and a note that says it `role`, written: its paste
/// was cut, so it is not recorded as told when it goes in.
fn role_written(w: &mut World, role: &str) -> (i64, MessageView) {
    let chief = w.id("chief");
    let conversation = match w.ledger.current_conversation(chief).expect("read") {
        Some(conversation) => conversation,
        None => w
            .ledger
            .start_conversation(chief, "codex")
            .expect("a conversation"),
    };
    let note = w
        .ledger
        .note_role(w.project, "chief", "Read it all with cf inbox read.", role)
        .expect("a role");
    (conversation.id, note)
}

/// The chief's conversation, and a note that says it `role`, delivered: its paste
/// was cut, so it is not recorded as told.
fn role_delivered(w: &mut World, role: &str) -> (i64, MessageView) {
    let (conversation, note) = role_written(w, role);
    w.deliver(note.id);
    (conversation, note)
}

/// The same note with its paste on its way: begun, not yet proved by the window's record.
fn role_on_its_way(w: &mut World, role: &str) -> (i64, MessageView) {
    let (conversation, note) = role_written(w, role);
    w.begin(note.id);
    (conversation, note)
}

/// `handle` reads `ids` whole, the way `via` says: how many the ledger received.
fn reads(w: &mut World, handle: &str, ids: &[i64], via: Read) -> usize {
    let reader = w.id(handle);
    w.ledger
        .receive_read(reader, ids, via, &cf_proto::cf_word::CfWord::bare())
        .expect("a read was said")
}

fn told(w: &World, conversation: i64) -> Option<String> {
    w.ledger.conversation_role_text(conversation).expect("read")
}

#[test]
fn a_held_receipt_survives_reopen_and_only_the_recipients_inbox_read_settles_it() {
    let mut w = world();
    let (_, question) = asked(&mut w);
    w.begin(question.id);
    w.ledger.note_handed_once(question.id, true, None).unwrap();
    assert_eq!(
        w.ledger.hold_for_receipt(question.id).unwrap(),
        ReceiptHold::Held
    );
    w.edit(|_| {});
    assert_eq!(reads(&mut w, "zeus", &[question.id], Read::Inbox), 0);
    assert_eq!(reads(&mut w, "chief", &[question.id], Read::Task), 0);
    assert_eq!(w.states(&[question.id]), ["delivering"]);
    assert_eq!(reads(&mut w, "chief", &[question.id], Read::Inbox), 1);
    assert_eq!(w.states(&[question.id]), ["read"]);
    assert_eq!(w.receipt(question.id), json!({"read": "inbox"}));
}

#[test]
fn an_uncertain_handoff_does_not_release_the_queue_on_an_inbox_read() {
    let mut w = world();
    let (_, question) = asked(&mut w);
    w.begin(question.id);
    w.ledger.note_handed_once(question.id, false, None).unwrap();
    assert_eq!(reads(&mut w, "chief", &[question.id], Read::Inbox), 0);
    w.edit(|_| {});
    assert_eq!(
        w.ledger.hold_for_receipt(question.id).unwrap(),
        ReceiptHold::No
    );
    assert_eq!(w.states(&[question.id]), ["delivering"]);
}

/// T-2587 A2: a whole inbox read kept while the hand-over was on its way is received by the
/// hold, in the same write: the recipient has the words, the hand-over is over, and the record
/// had its arrival window. The order of the read and the hold decides nothing.
#[test]
fn a_read_kept_before_the_receipt_hold_is_received_by_the_hold() {
    let mut w = world();
    let (task, question) = asked(&mut w);
    w.begin(question.id);
    w.ledger.note_handed_once(question.id, true, None).unwrap();
    assert_eq!(reads(&mut w, "chief", &[question.id], Read::Inbox), 0);
    assert_eq!(w.states(&[question.id]), ["delivering"]);
    assert_eq!(
        w.ledger.hold_for_receipt(question.id).unwrap(),
        ReceiptHold::Read
    );
    assert_eq!(w.states(&[question.id]), ["read"]);
    assert_eq!(w.receipt(question.id), json!({"read": "inbox"}));
    assert_eq!(w.next("chief"), None, "nothing of it waits in the queue");
    assert_eq!(w.state(task), "waiting", "its task is reconciled");
}

/// T-2587 A1: a hand-over whose answer was uncertain, ended by its window, is held at the hold,
/// and one whole read in the inbox receives it.
#[test]
fn a_hand_over_ended_by_its_window_is_held_and_one_read_receives_it() {
    let mut w = world();
    let (_, question) = asked(&mut w);
    w.begin(question.id);
    w.ledger.note_handed_once(question.id, false, None).unwrap();
    assert_eq!(
        w.ledger.hold_for_receipt(question.id).unwrap(),
        ReceiptHold::No
    );
    assert!(w.ledger.hand_over_ended(question.id).unwrap());
    assert_eq!(
        w.ledger.hold_for_receipt(question.id).unwrap(),
        ReceiptHold::Held
    );
    assert_eq!(w.states(&[question.id]), ["delivering"]);
    assert_eq!(reads(&mut w, "chief", &[question.id], Read::Inbox), 1);
    assert_eq!(w.states(&[question.id]), ["read"]);
    assert_eq!(w.receipt(question.id), json!({"read": "inbox"}));
}

/// A role and a task's words keep their own rules: a read of them before the hold is not
/// received by it; and a thread's read of an answer (`cf task get`) is no inbox read.
#[test]
fn a_role_or_a_tasks_words_kept_before_the_hold_are_not_received_by_it() {
    let mut w = world();
    let (conversation, note) = role_on_its_way(&mut w, "the long role");
    w.ledger.note_handed_once(note.id, true, None).unwrap();
    assert_eq!(reads(&mut w, "chief", &[note.id], Read::Inbox), 0);
    assert_eq!(
        w.ledger.hold_for_receipt(note.id).unwrap(),
        ReceiptHold::Held
    );
    assert_eq!(w.states(&[note.id]), ["delivering"]);
    assert_eq!(told(&w, conversation), None);

    let mut w = world();
    let brief = w.give("zeus", "Parser").message.unwrap();
    w.begin(brief.id);
    w.ledger.note_handed_once(brief.id, true, None).unwrap();
    assert_eq!(reads(&mut w, "zeus", &[brief.id], Read::Inbox), 0);
    assert_eq!(
        w.ledger.hold_for_receipt(brief.id).unwrap(),
        ReceiptHold::Held
    );
    assert_eq!(w.states(&[brief.id]), ["delivering"]);

    // A kept inbox read in the receipt of a task's words, or of a role (as a row of an older
    // daemon could hold it): the hold receives neither.
    let mut w = world();
    let brief = w.give("zeus", "Parser").message.unwrap();
    w.begin(brief.id);
    let (_, role) = role_on_its_way(&mut w, "the long role");
    for id in [brief.id, role.id] {
        w.edit(|db| {
            db.execute(
                "UPDATE message SET receipt = ?1 WHERE id = ?2",
                rusqlite::params![
                    json!({"readEarly": "inbox", "handoffFinished": true}).to_string(),
                    id
                ],
            )
            .unwrap();
        });
        assert_eq!(w.ledger.hold_for_receipt(id).unwrap(), ReceiptHold::Held);
        assert_eq!(w.states(&[id]), ["delivering"]);
    }

    let mut w = world();
    let (_, question) = asked(&mut w);
    let answer = w.answer(question.id, "The new one");
    w.begin(answer.id);
    w.ledger.note_handed_once(answer.id, true, None).unwrap();
    assert_eq!(reads(&mut w, "zeus", &[answer.id], Read::Task), 0);
    assert_eq!(
        w.ledger.hold_for_receipt(answer.id).unwrap(),
        ReceiptHold::Held
    );
    assert_eq!(w.states(&[answer.id]), ["delivering"]);
}

/// The window's end marks only a hand-over on its way: a message queued, read or delivered is
/// left as it was.
#[test]
fn hand_over_ended_writes_nothing_of_a_message_not_on_its_way() {
    let mut w = world();
    let (_, question) = asked(&mut w);
    let before = w.receipt(question.id);
    assert!(!w.ledger.hand_over_ended(question.id).unwrap());
    assert_eq!(w.states(&[question.id]), ["queued"]);
    assert_eq!(w.receipt(question.id), before);
    read_in_the_inbox(&mut w, &[question.id]);
    let read = w.receipt(question.id);
    assert!(!w.ledger.hand_over_ended(question.id).unwrap());
    assert_eq!(
        (w.states(&[question.id]), w.receipt(question.id)),
        (vec!["read".to_owned()], read)
    );
    let brief = w.give("diana", "Lexer").message.unwrap();
    w.deliver(brief.id);
    let delivered = w.receipt(brief.id);
    assert!(!w.ledger.hand_over_ended(brief.id).unwrap());
    assert_eq!(w.receipt(brief.id), delivered);
}

#[test]
fn a_role_read_after_a_receipt_hold_still_waits_for_paste_proof() {
    let mut w = world();
    let (conversation, note) = role_on_its_way(&mut w, "the long role");
    w.ledger.note_handed_once(note.id, true, None).unwrap();
    assert_eq!(
        w.ledger.hold_for_receipt(note.id).unwrap(),
        ReceiptHold::Held
    );
    assert_eq!(reads(&mut w, "chief", &[note.id], Read::Inbox), 0);
    assert_eq!(w.states(&[note.id]), ["delivering"]);
    assert_eq!(told(&w, conversation), None);
    w.confirm(note.id);
    assert_eq!(w.states(&[note.id]), ["read"]);
    assert_eq!(told(&w, conversation).as_deref(), Some("the long role"));
}

#[test]
fn a_new_delivery_does_not_inherit_the_previous_attempts_receipt_hold() {
    let mut w = world();
    let (_, question) = asked(&mut w);
    w.begin(question.id);
    w.ledger.note_handed_once(question.id, true, None).unwrap();
    assert_eq!(
        w.ledger.hold_for_receipt(question.id).unwrap(),
        ReceiptHold::Held
    );
    w.ledger
        .retry_delivery(question.id, "window changed", false)
        .unwrap();
    w.begin(question.id);
    assert_eq!(reads(&mut w, "chief", &[question.id], Read::Inbox), 0);
    assert_eq!(w.states(&[question.id]), ["delivering"]);
}

#[test]
fn a_task_brief_read_after_a_receipt_hold_still_waits_for_paste_proof() {
    let mut w = world();
    let brief = w.give("zeus", "Parser").message.unwrap();
    w.begin(brief.id);
    w.ledger.note_handed_once(brief.id, true, None).unwrap();
    assert_eq!(
        w.ledger.hold_for_receipt(brief.id).unwrap(),
        ReceiptHold::Held
    );
    assert_eq!(reads(&mut w, "zeus", &[brief.id], Read::Inbox), 0);
    assert_eq!(w.states(&[brief.id]), ["delivering"]);
}

#[test]
fn a_role_delivered_and_then_read_in_the_inbox_is_read_and_recorded_as_told_in_one_write() {
    let mut w = world();
    let (conversation, note) = role_delivered(&mut w, "the long role");
    assert_eq!(told(&w, conversation), None);
    let delivered = w.message(note.id);

    read_in_the_inbox(&mut w, &[note.id]);
    assert_eq!(w.states(&[note.id]), ["read"]);
    assert_eq!(told(&w, conversation).as_deref(), Some("the long role"));
    let read = w.message(note.id);
    assert_eq!(
        (read.delivered_at, read.receipt),
        (delivered.delivered_at, delivered.receipt),
        "when its paste went in, and the proof of it, are kept"
    );
    // A second read changes nothing.
    w.ledger
        .set_conversation_role_text(conversation, "since")
        .expect("written");
    read_in_the_inbox(&mut w, &[note.id]);
    assert_eq!(told(&w, conversation).as_deref(), Some("since"));
}

#[test]
fn a_role_read_in_the_inbox_is_recorded_only_from_its_recipient_and_only_in_the_inbox() {
    let mut w = world();
    let (conversation, note) = role_on_its_way(&mut w, "the role");
    w.confirm(note.id);
    let chief = w.id("chief");
    let zeus = w.id("zeus");
    w.ledger
        .receive_read(
            zeus,
            &[note.id],
            Read::Inbox,
            &cf_proto::cf_word::CfWord::bare(),
        )
        .expect("read by another");
    w.ledger
        .receive_read(
            chief,
            &[note.id],
            Read::Task,
            &cf_proto::cf_word::CfWord::bare(),
        )
        .expect("read in a thread");
    assert_eq!(w.states(&[note.id]), ["delivered"]);
    assert_eq!(told(&w, conversation), None);
}

#[test]
fn a_role_read_in_the_inbox_while_its_paste_is_on_its_way_is_kept_and_told_once_the_paste_is_confirmed(
) {
    let mut w = world();
    let (conversation, note) = role_on_its_way(&mut w, "the long role");
    assert_eq!(
        reads(&mut w, "chief", &[note.id], Read::Inbox),
        0,
        "kept, and not received: its paste is the window's to settle"
    );
    assert_eq!(
        w.states(&[note.id]),
        ["delivering"],
        "its paste is still on its way"
    );
    assert_eq!(
        told(&w, conversation),
        None,
        "nothing is told before the paste is proved"
    );
    assert_eq!(
        w.receipt(note.id),
        Value::Null,
        "a role keeps no read in its receipt: the part printed is logged, with its conversation (T-1513)"
    );

    let confirmed = w.confirm(note.id);
    assert_eq!(
        confirmed.state, "read",
        "the read is told by the confirmation"
    );
    assert_eq!(w.states(&[note.id]), ["read"]);
    assert_eq!(
        told(&w, conversation).as_deref(),
        Some("the long role"),
        "the conversation is told the role it read, in the write that confirms the paste"
    );
    assert_eq!(
        w.receipt(note.id),
        json!({ "item": format!("i-{}", note.id) }),
        "the proof of the paste is kept"
    );
    assert!(
        w.message(note.id).delivered_at.is_some(),
        "when its paste went in is kept"
    );
    assert_eq!(w.next("chief"), None);
}

#[test]
fn a_role_read_by_another_or_in_a_thread_while_its_paste_is_on_its_way_is_not_kept() {
    let mut w = world();
    let (conversation, note) = role_on_its_way(&mut w, "the role");
    assert_eq!(reads(&mut w, "zeus", &[note.id], Read::Inbox), 0);
    assert_eq!(reads(&mut w, "chief", &[note.id], Read::Task), 0);
    assert_eq!(w.receipt(note.id), Value::Null, "nothing was kept");
    w.confirm(note.id);
    assert_eq!(w.states(&[note.id]), ["delivered"]);
    assert_eq!(told(&w, conversation), None);
}

#[test]
fn a_role_read_again_in_a_later_conversation_while_its_paste_is_on_its_way_is_kept_for_that_one() {
    let mut w = world();
    let (first, note) = role_on_its_way(&mut w, "the long role");
    reads(&mut w, "chief", &[note.id], Read::Inbox);
    w.ledger.end_conversation(first).expect("ended");
    let chief = w.id("chief");
    let later = w
        .ledger
        .start_conversation(chief, "codex")
        .expect("another conversation");
    reads(&mut w, "chief", &[note.id], Read::Inbox);
    w.confirm(note.id);
    assert_eq!(w.states(&[note.id]), ["read"]);
    assert_eq!(told(&w, later.id).as_deref(), Some("the long role"));
    assert_eq!(told(&w, first), None);
}

#[test]
fn a_role_read_on_its_way_that_a_later_role_replaced_is_read_and_records_nothing() {
    let mut w = world();
    let (conversation, first) = role_on_its_way(&mut w, "the first role");
    reads(&mut w, "chief", &[first.id], Read::Inbox);
    let (_, later) = role_written(&mut w, "the later role");
    w.confirm(first.id);
    assert_eq!(w.states(&[first.id, later.id]), ["read", "queued"]);
    assert_eq!(
        told(&w, conversation),
        None,
        "the later one is the role now"
    );
}

#[test]
fn a_role_read_on_its_way_in_a_conversation_that_ended_before_the_paste_was_proved_tells_the_other_nothing(
) {
    let mut w = world();
    let (conversation, note) = role_on_its_way(&mut w, "the role");
    reads(&mut w, "chief", &[note.id], Read::Inbox);
    w.ledger.end_conversation(conversation).expect("ended");
    let chief = w.id("chief");
    let now = w
        .ledger
        .start_conversation(chief, "codex")
        .expect("another conversation");
    w.confirm(note.id);
    assert_eq!(
        w.states(&[note.id]),
        ["delivered"],
        "the other conversation was not shown what the read printed"
    );
    assert_eq!(told(&w, conversation), None);
    assert_eq!(told(&w, now.id), None);
}

#[test]
fn a_role_read_on_its_way_stays_with_the_note_when_its_paste_is_given_back_and_tells_the_role_when_it_goes_in(
) {
    let mut w = world();
    let (conversation, note) = role_on_its_way(&mut w, "the long role");
    reads(&mut w, "chief", &[note.id], Read::Inbox);
    w.ledger
        .retry_delivery(note.id, "the marker was not seen", true)
        .expect("given back");
    assert_eq!(
        w.states(&[note.id]),
        ["queued"],
        "a read does not receive a role: it waits for its paste"
    );
    assert_eq!(w.next("chief"), Some(note.id));
    assert_eq!(told(&w, conversation), None);

    // The same words go in again, or the record shows the first paste after all.
    w.begin(note.id);
    w.confirm(note.id);
    assert_eq!(w.states(&[note.id]), ["read"]);
    assert_eq!(told(&w, conversation).as_deref(), Some("the long role"));
}

#[test]
fn a_message_read_in_the_inbox_while_its_paste_is_on_its_way_is_what_its_paste_made_it_with_the_read_kept(
) {
    let mut w = world();
    for kind in ["question", "result", "note"] {
        let (task, message) = match kind {
            "question" => asked(&mut w),
            "result" => {
                let task = w.open("Parser").task.number;
                let moved = w.assign(task, "zeus");
                w.deliver(moved.message.expect("its brief").id);
                let result = w
                    .ledger
                    .record_result(w.project, task, "Parser, done")
                    .expect("a result")
                    .message
                    .expect("its result");
                (task, result)
            }
            _ => {
                let task = w.open("Lexer").task.number;
                let moved = w.assign(task, "diana");
                w.deliver(moved.message.expect("its brief").id);
                (task, w.note("diana", "chief", task, "The tests are slow"))
            }
        };
        w.begin(message.id);
        assert_eq!(
            reads(&mut w, "chief", &[message.id], Read::Inbox),
            0,
            "{kind}"
        );
        assert_eq!(w.states(&[message.id]), ["delivering"], "{kind}");
        w.confirm(message.id);
        assert_eq!(
            w.states(&[message.id]),
            ["delivered"],
            "{kind}: the window had it from the paste; a read adds nothing to that"
        );
        assert_eq!(
            w.receipt(message.id),
            json!({ "item": format!("i-{}", message.id), "readEarly": "inbox" }),
            "{kind}"
        );
        assert_eq!(w.next("chief"), None, "{kind} (task {task})");
    }
}

#[test]
fn a_message_read_in_the_inbox_while_its_paste_is_on_its_way_is_read_when_the_paste_is_given_back_and_never_typed_in_again(
) {
    let mut w = world();
    let (task, question) = asked(&mut w);
    w.begin(question.id);
    reads(&mut w, "chief", &[question.id], Read::Inbox);
    w.ledger
        .retry_delivery(question.id, "the marker was not seen", true)
        .expect("given back");
    assert_eq!(
        w.states(&[question.id]),
        ["read"],
        "the chief had it: a read in the inbox receives a queued one"
    );
    assert_eq!(w.receipt(question.id), json!({ "read": "inbox" }));
    assert_eq!(w.next("chief"), None);
    assert!(w.ledger.pending(w.id("chief")).expect("a read").is_empty());
    assert_eq!(w.state(task), "waiting", "a read is no answer");
}

#[test]
fn a_message_read_in_the_inbox_while_its_paste_is_on_its_way_is_read_and_not_failed_when_its_delivery_is_given_up(
) {
    let mut w = world();
    let (task, question) = asked(&mut w);
    w.begin(question.id);
    reads(&mut w, "chief", &[question.id], Read::Inbox);
    let (_, given_up) = w
        .ledger
        .give_up_delivery(question.id, "the window never took it")
        .expect("given up");
    assert_eq!(
        given_up,
        GivenUp::Withdrawn,
        "the chief has it: it did not fail"
    );
    assert_eq!(w.states(&[question.id]), ["read"]);
    assert_eq!(w.receipt(question.id), json!({ "read": "inbox" }));
    assert_eq!(w.next("chief"), None);
    assert_eq!(w.state(task), "waiting", "a read is no answer");
}

#[test]
fn a_role_read_while_its_paste_is_on_its_way_is_failed_as_any_when_its_delivery_is_given_up() {
    let mut w = world();
    let (conversation, note) = role_on_its_way(&mut w, "the role");
    reads(&mut w, "chief", &[note.id], Read::Inbox);
    let (_, given_up) = w
        .ledger
        .give_up_delivery(note.id, "the window never took it")
        .expect("given up");
    assert_eq!(given_up, GivenUp::Failed, "a read does not receive a role");
    assert_eq!(w.states(&[note.id]), ["failed"]);
    assert_eq!(told(&w, conversation), None);
}

#[test]
fn an_answer_read_in_a_thread_while_its_paste_is_on_its_way_is_read_when_the_paste_is_given_back() {
    let mut w = world();
    let (task, question) = asked(&mut w);
    let answer = w.answer(question.id, "The new one");
    w.begin(answer.id);
    assert_eq!(reads(&mut w, "zeus", &[answer.id], Read::Task), 0);
    assert_eq!(w.states(&[answer.id]), ["delivering"]);
    assert_eq!(w.state(task), "working", "the answer is on its way");
    w.ledger
        .retry_delivery(answer.id, "the marker was not seen", true)
        .expect("given back");
    assert_eq!(w.states(&[answer.id]), ["read"]);
    assert_eq!(w.receipt(answer.id), json!({ "read": "task" }));
    assert_eq!(w.next("zeus"), None);
    assert_eq!(
        w.state(task),
        "working",
        "the answer is received: the task it was awaited by goes on"
    );
}

#[test]
fn a_tasks_words_read_while_their_paste_is_on_its_way_keep_no_read() {
    let mut w = world();
    let created = w.give("zeus", "Parser");
    let brief = created.message.expect("a brief").id;
    w.begin(brief);
    assert_eq!(reads(&mut w, "zeus", &[brief], Read::Inbox), 0);
    assert_eq!(
        w.receipt(brief),
        Value::Null,
        "only their paste proves them"
    );
    w.ledger
        .retry_delivery(brief, "the marker was not seen", true)
        .expect("given back");
    assert_eq!(w.states(&[brief]), ["queued"]);
    assert_eq!(w.next("zeus"), Some(brief));
}

#[test]
fn a_role_read_in_the_inbox_after_a_later_one_was_written_is_read_and_records_nothing() {
    let mut w = world();
    let (conversation, first) = role_delivered(&mut w, "the first role");
    let (_, later) = role_delivered(&mut w, "the later role");
    read_in_the_inbox(&mut w, &[first.id]);
    assert_eq!(w.states(&[first.id]), ["read"]);
    assert_eq!(
        told(&w, conversation),
        None,
        "the later one is the role now"
    );
    read_in_the_inbox(&mut w, &[later.id]);
    assert_eq!(told(&w, conversation).as_deref(), Some("the later role"));
}

#[test]
fn a_role_read_in_the_inbox_by_a_conversation_that_began_after_it_was_delivered_records_nothing() {
    let mut w = world();
    let (conversation, note) = role_delivered(&mut w, "the role");
    w.ledger.end_conversation(conversation).expect("ended");
    let chief = w.id("chief");
    let now = w
        .ledger
        .start_conversation(chief, "codex")
        .expect("another conversation");
    read_in_the_inbox(&mut w, &[note.id]);
    assert_eq!(w.states(&[note.id]), ["read"]);
    assert_eq!(told(&w, now.id), None, "the note went into the other one");
}

#[test]
fn what_the_thread_of_cf_task_get_carried_receives_only_its_answers() {
    let mut w = world();
    let (_, question) = asked(&mut w);
    let chief = w.id("chief");
    w.ledger
        .receive_read(
            chief,
            &[question.id],
            Read::Task,
            &cf_proto::cf_word::CfWord::bare(),
        )
        .expect("read in a thread");
    assert_eq!(w.states(&[question.id]), ["queued"]);
    assert_eq!(w.next("chief"), Some(question.id));
}

#[test]
fn what_another_read_in_their_inbox_is_not_received() {
    let mut w = world();
    let (_, question) = asked(&mut w);
    let diana = w.id("diana");
    w.ledger
        .receive_read(
            diana,
            &[question.id],
            Read::Inbox,
            &cf_proto::cf_word::CfWord::bare(),
        )
        .expect("a read by another");
    assert_eq!(w.states(&[question.id]), ["queued"]);
}

/// How a paste went is kept in the `delivery.handed` event of its message (T-2591), beside the
/// message's number: the message is still handed once, and a read of the event's `message`
/// finds it.
#[test]
fn a_hand_over_keeps_its_paste_report() {
    use cf_proto::panes::{EnterReason, PasteReport};

    let mut w = world();
    let (_, question) = asked(&mut w);
    w.begin(question.id);
    let paste = PasteReport {
        bytes: 603,
        enter: EnterReason::Cap,
        waited_ms: 2003,
        pending_ms: 0,
        printed_while_written: 0,
        printed: 0,
        first_print_ms: None,
        quiet_ms: 2003,
        box_changed: None,
        read: 48_213_377,
        entered: true,
    };
    w.ledger
        .note_handed_once(question.id, true, Some(&paste))
        .unwrap();
    assert!(w.ledger.handed_once(question.id).unwrap());
    let kept: Vec<String> = w
        .ledger
        .sqlite()
        .prepare("SELECT data FROM event WHERE kind = 'delivery.handed'")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(kept.len(), 1);
    let event: Value = serde_json::from_str(&kept[0]).unwrap();
    assert_eq!(event["message"], json!(question.id));
    assert_eq!(event["paste"], json!(paste));
    assert_eq!(event["paste"]["enter"], json!("cap"));
    assert_eq!(event["paste"]["printed"], json!(0));
}
