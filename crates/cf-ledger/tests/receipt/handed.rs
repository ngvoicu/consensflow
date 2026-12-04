//! A hand-over begun is let go to its window by its transport, and the ledger
//! marks it so in the write that admits it (`messages/delivery.rs`'s `admit`):
//! only while the project is open and nothing of its paste was withdrawn since
//! it was begun. A reader of a closed project reads only what a window was handed
//! (Sol's review of 2026-10-16, round 7: a delivery begun before the Close was
//! read whole after it, though it never went in).

use cf_ledger::{Claim, GivenUp, HandOver};

use crate::fixture::{world, World};
use crate::queued_tells::{queued, tell};

/// T-1 given to zeus and at work, paused by the chief, a note of the chief's kept
/// for its window meanwhile, and the words that resume it, which carry the note,
/// begun: the words and the note.
fn resumed_with_a_note(w: &mut World) -> (i64, i64) {
    let created = w.give("zeus", "Parser");
    let (task, brief) = (created.task.number, created.message.expect("a brief").id);
    w.deliver(brief);
    w.pause(task);
    let note = w.note("chief", "zeus", task, "Use tabs");
    let words = w.resume(task, "Go on").message.expect("its words").id;
    let begun = w.begin(words);
    let carried: Vec<i64> = begun.carried.iter().map(|row| row.id).collect();
    assert_eq!(carried, [note.id], "the words carry the note");
    (words, note.id)
}

#[test]
fn a_hand_over_goes_while_the_project_is_open_and_marks_the_message_and_what_it_carries_handed() {
    let mut w = world();
    let (words, note) = resumed_with_a_note(&mut w);
    assert!(
        w.ledger.handed_over(w.project).unwrap().is_empty(),
        "begun is not handed"
    );

    assert_eq!(w.ledger.admit(words, &[note]).unwrap(), HandOver::Admitted);

    assert_eq!(w.ledger.handed_over(w.project).unwrap(), [note, words]);
    assert_eq!(w.states(&[words, note]), ["delivering", "queued"]);
}

#[test]
fn a_hand_over_of_a_closed_project_goes_nowhere_and_hands_nothing() {
    let mut w = world();
    let (words, note) = resumed_with_a_note(&mut w);
    w.ledger
        .set_project_state(w.project, "suspended")
        .expect("closed");

    assert_eq!(w.ledger.admit(words, &[note]).unwrap(), HandOver::Closed);

    assert!(w.ledger.handed_over(w.project).unwrap().is_empty());
}

#[test]
fn a_hand_over_whose_message_or_a_row_of_its_paste_was_withdrawn_since_it_began_goes_nowhere() {
    let mut w = world();
    let (words, note) = resumed_with_a_note(&mut w);
    w.ledger
        .cancel_message(note, "the chief took it back")
        .expect("withdrawn");
    assert_eq!(
        w.ledger.admit(words, &[note]).unwrap(),
        HandOver::Withdrawn,
        "a row of its paste"
    );

    let mut w = world();
    let (words, note) = resumed_with_a_note(&mut w);
    w.ledger
        .cancel_message(words, "the chief took it back")
        .expect("withdrawn");
    assert_eq!(
        w.ledger.admit(words, &[note]).unwrap(),
        HandOver::Withdrawn,
        "the message"
    );
    assert!(w.ledger.handed_over(w.project).unwrap().is_empty());
}

/// One that goes back to its queue was handed nothing: it is handed again, or not
/// at all. Tried again; or told words whose paste failed while their task was
/// paused, kept for its resume (main's `kept_for_resume`; Calliope's review of the
/// merge, T-408: they kept their mark, and a reader of the closed project read
/// them whole).
#[test]
fn a_hand_over_sent_back_to_its_queue_is_handed_no_more() {
    let mut w = world();
    let (words, note) = resumed_with_a_note(&mut w);
    w.ledger.admit(words, &[note]).unwrap();

    w.ledger
        .retry_delivery(words, "the window went", true)
        .expect("tried again");

    assert!(w.ledger.handed_over(w.project).unwrap().is_empty());

    let mut w = world();
    let (task, _, brief) = queued(&mut w);
    w.begin(brief);
    let told = tell(&mut w, task, "Use the v2 grammar").id;
    w.confirm(brief);
    w.begin(told);
    assert_eq!(w.ledger.admit(told, &[]).unwrap(), HandOver::Admitted);
    w.ledger
        .pause_task(w.project, task, Some("human"), None)
        .expect("the human pauses");

    let (_, given_up) = w
        .ledger
        .give_up_delivery(told, "refused by the window")
        .expect("settled");

    assert_eq!(given_up, GivenUp::Kept);
    assert_eq!(w.message(told).state, "queued");
    assert!(
        !w.ledger.handed_over(w.project).unwrap().contains(&told),
        "kept for the resume, and handed nothing"
    );
}

/// What a paste carried is its own again once its carrier is given up, and handed
/// nothing: it goes again in another paste, or not at all.
#[test]
fn what_a_paste_carried_is_handed_no_more_once_its_carrier_is_given_up() {
    let mut w = world();
    let (words, note) = resumed_with_a_note(&mut w);
    w.ledger.admit(words, &[note]).unwrap();

    w.ledger
        .fail_delivery(words, "the window refused it")
        .expect("given up");

    assert_eq!(w.message(note).state, "queued");
    assert!(!w.ledger.handed_over(w.project).unwrap().contains(&note));
}

/// Both reviews of 2026-10-17: a start let go of what a carrier carried with its
/// marks, and a reader of the closed project read it as handed. What a start lets
/// go of (rows an earlier build left queued under a carrier it delivered) is handed
/// nothing.
#[test]
fn what_a_start_lets_go_of_is_handed_no_more() {
    let mut w = world();
    let (words, note) = resumed_with_a_note(&mut w);
    w.ledger.admit(words, &[note]).unwrap();
    w.ledger
        .write_raw(&format!(
            "UPDATE message SET state = 'delivered' WHERE id = {words}"
        ))
        .expect("as an earlier build left it");

    // The ledger is opened again.
    w.edit(|_| {});

    assert_eq!(w.message(note).state, "queued");
    assert!(!w.ledger.handed_over(w.project).unwrap().contains(&note));
}

/// A carrier on its way when the app quit keeps what it carried, handed with it:
/// the rows rode in its paste, and the start settles them with it (main's B5: let
/// go of, they went again on their own after a paste that had them). Tried again,
/// as the start does where the window's record shows nothing of it, nothing of it
/// stays handed.
#[test]
fn what_a_carrier_on_its_way_at_a_stop_carried_stays_handed_until_the_start_settles_it() {
    let mut w = world();
    let (words, note) = resumed_with_a_note(&mut w);
    w.ledger.admit(words, &[note]).unwrap();

    // The app quits with the words on their way, and the ledger is opened again.
    w.edit(|_| {});
    assert_eq!(w.states(&[words, note]), ["delivering", "queued"]);
    assert!(w.ledger.handed_over(w.project).unwrap().contains(&note));

    w.ledger
        .retry_delivery(words, "the daemon stopped before it arrived", true)
        .expect("tried again");
    assert!(w.ledger.handed_over(w.project).unwrap().is_empty());
}

/// Astra's review of 2026-10-17: a message delivered before migration 0022 has
/// no mark, and one its window takes back out of its conversation was read as
/// handed nothing. It was delivered, so it was handed, and so was what its paste
/// carried: the window holds them in its input box.
#[test]
fn a_message_taken_back_was_handed_whether_or_not_its_transport_marked_it() {
    let mut w = world();
    let (words, note) = resumed_with_a_note(&mut w);
    // Delivered as before 0022: no transport marked it.
    w.confirm(words);
    assert!(w.ledger.handed_over(w.project).unwrap().is_empty());

    w.ledger
        .take_back(words, "the window took it back")
        .expect("taken back");

    assert_eq!(w.states(&[words, note]), ["queued", "queued"]);
    assert_eq!(w.ledger.handed_over(w.project).unwrap(), [note, words]);
}

/// A door's claim is a hand-over begun at its window, as a paste let go is.
#[test]
fn an_answer_a_door_claimed_is_handed_over() {
    let mut w = world();
    let created = w.give("zeus", "Parser");
    let (task, brief) = (created.task.number, created.message.expect("a brief").id);
    w.deliver(brief);
    let question = w.ask_with_options("zeus", task);
    let answer = w.choose(question.id, "blue");
    assert!(w.ledger.handed_over(w.project).unwrap().is_empty());
    let zeus = w.id("zeus");

    let claimed = w.ledger.claim_answer(question.id, zeus).unwrap();

    assert!(matches!(claimed, Claim::Answered(..)));
    assert_eq!(w.ledger.handed_over(w.project).unwrap(), [answer.id]);
}

/// Calliope's review of 2026-10-21, round 11: a row the chief took back after the
/// paste that carried it was handed over went in the paste all the same. Once the
/// paste arrives, the row reads delivered, its receipt naming the paste and saying
/// it was withdrawn after its hand-over: the record says what happened.
#[test]
fn a_row_withdrawn_after_its_paste_was_handed_over_reads_delivered_once_the_paste_arrives() {
    let mut w = world();
    let (words, note) = resumed_with_a_note(&mut w);
    assert_eq!(w.ledger.admit(words, &[note]).unwrap(), HandOver::Admitted);
    w.ledger
        .cancel_message(note, "the chief took it back")
        .expect("withdrawn");

    w.confirm(words);

    assert_eq!(w.states(&[words, note]), ["delivered", "delivered"]);
    let receipt = w.ledger.message(note).unwrap().expect("the note").receipt;
    assert_eq!(receipt["carrier"], words);
    assert_eq!(receipt["cancelled"], "after it was handed over");
}

/// A row withdrawn from a paste that went back to its queue was in no paste that
/// arrived: it stays withdrawn when the paste that goes then arrives.
#[test]
fn a_row_withdrawn_from_a_paste_sent_back_stays_withdrawn_when_the_next_paste_arrives() {
    let mut w = world();
    let (words, note) = resumed_with_a_note(&mut w);
    w.ledger.admit(words, &[note]).unwrap();
    w.ledger
        .cancel_message(note, "the chief took it back")
        .expect("withdrawn");
    w.ledger
        .retry_delivery(words, "its Enter was withheld", true)
        .expect("tried again");
    let begun = w.begin(words);
    assert!(begun.carried.is_empty(), "the paste goes again without it");
    assert_eq!(w.ledger.admit(words, &[]).unwrap(), HandOver::Admitted);

    w.confirm(words);

    assert_eq!(w.states(&[words, note]), ["delivered", "cancelled"]);
}

/// A paste that arrived and that its window then took back: a row of it that read
/// delivered only because the paste arrived after it was withdrawn is withdrawn
/// again, never kept to go once more.
#[test]
fn a_paste_taken_back_leaves_a_row_withdrawn_after_its_hand_over_withdrawn() {
    let mut w = world();
    let (words, note) = resumed_with_a_note(&mut w);
    w.ledger.admit(words, &[note]).unwrap();
    w.ledger
        .cancel_message(note, "the chief took it back")
        .expect("withdrawn");
    w.confirm(words);

    w.ledger
        .take_back(words, "the window took it back")
        .expect("taken back");

    assert_eq!(w.states(&[words, note]), ["queued", "cancelled"]);
}

/// Words whose Enter was withheld went back to their queue, and the words of the
/// next resume took them in (`fold`); then the window's record showed the human
/// sent them from the box. They are begun out of that carrier and arrive alone,
/// with the row their paste held: the carrier, taken back later by its window,
/// keeps nothing of them to go again.
#[test]
fn words_the_human_sent_from_the_box_leave_the_carrier_that_took_them_since() {
    let mut w = world();
    let (words, note) = resumed_with_a_note(&mut w);
    w.ledger.admit(words, &[note]).unwrap();
    w.pause(1);
    w.ledger
        .retry_delivery(words, "its Enter was withheld", true)
        .expect("given back");
    let next = w.resume(1, "Go on again").message.expect("its words").id;
    assert_eq!(w.states(&[words, note]), ["queued", "cancelled"]);

    let confirmed = w
        .ledger
        .confirm_sent_by_hand(words, &[note], &serde_json::json!({ "item": "u-1" }), false)
        .unwrap()
        .expect("confirmed");
    assert_eq!(confirmed.state, "delivered");
    assert_eq!(w.states(&[words, note]), ["delivered", "delivered"]);

    assert!(
        w.begin(next).carried.is_empty(),
        "nothing of them rides again"
    );
    w.ledger.admit(next, &[]).unwrap();
    w.confirm(next);
    w.ledger
        .take_back(next, "the window took it back")
        .expect("taken back");
    assert_eq!(
        w.states(&[words, note, next]),
        ["delivered", "delivered", "queued"]
    );
}

/// Calliope's review of 2026-10-21, round 12: words whose Enter was withheld went
/// back to their queue (their hand-over undone) and were withdrawn since, and the
/// human sent them from the box. The paste was admitted, or nothing would be in
/// the box: they arrived, and so did the note their paste held.
#[test]
fn words_given_back_then_withdrawn_that_the_human_sent_read_delivered_with_their_rows() {
    let mut w = world();
    let (words, note) = resumed_with_a_note(&mut w);
    w.ledger.admit(words, &[note]).unwrap();
    w.ledger
        .retry_delivery(words, "its Enter was withheld", true)
        .expect("given back");
    w.ledger
        .cancel_message(words, "superseded")
        .expect("withdrawn");
    w.ledger
        .cancel_message(note, "superseded")
        .expect("withdrawn");

    let confirmed = w
        .ledger
        .confirm_sent_by_hand(words, &[note], &serde_json::json!({ "item": "u-1" }), false)
        .unwrap()
        .expect("confirmed");

    assert_eq!(
        confirmed.receipt["cancelled"],
        cf_ledger::WITHDRAWN_AFTER_HANDED
    );
    assert_eq!(w.states(&[words, note]), ["delivered", "delivered"]);
}

/// The same review: words withdrawn on their way, the note in their paste with
/// them, and the human sent them from the box. Both arrived, in one write.
#[test]
fn words_withdrawn_on_their_way_that_the_human_sent_read_delivered_with_their_rows() {
    let mut w = world();
    let (words, note) = resumed_with_a_note(&mut w);
    w.ledger.admit(words, &[note]).unwrap();
    w.ledger
        .cancel_message(note, "the task was cancelled")
        .expect("withdrawn");
    w.ledger
        .cancel_message(words, "the task was cancelled")
        .expect("withdrawn");

    w.ledger
        .confirm_sent_by_hand(words, &[note], &serde_json::json!({ "item": "u-1" }), false)
        .unwrap()
        .expect("confirmed");

    assert_eq!(w.states(&[words, note]), ["delivered", "delivered"]);
    let note = w.ledger.message(note).unwrap().expect("the note");
    assert_eq!(note.receipt["carrier"], words);
}

/// The same review: a row reads delivered though withdrawn only if it was handed
/// with the paste that arrived. A row carried again since an earlier paste (one
/// taken back, `take_back`, keeps the mark of the paste before) and withdrawn
/// before the paste that carries it now was in no paste that arrived: it stays
/// withdrawn. The state is written as such a row would leave it; no path of this
/// build reaches it yet.
#[test]
fn a_row_handed_with_an_earlier_paste_stays_withdrawn_when_its_carrier_arrives() {
    let mut w = world();
    let (words, note) = resumed_with_a_note(&mut w);
    assert_eq!(w.ledger.admit(words, &[note]).unwrap(), HandOver::Admitted);
    w.ledger
        .write_raw(&format!(
            "UPDATE message SET handed_at = '2026-01-01T00:00:00.000Z' WHERE id = {note}"
        ))
        .unwrap();
    w.ledger
        .cancel_message(note, "the chief took it back")
        .expect("withdrawn");

    w.confirm(words);

    assert_eq!(w.states(&[words, note]), ["delivered", "cancelled"]);
}

/// T-2542: what the pass tells of as untaken are the messages handed to their window and on their
/// way still: none begun and not handed, none that arrived.
#[test]
fn the_messages_handed_and_not_shown_are_those_on_their_way_since_their_hand_over() {
    let mut w = world();
    let brief = w.give("zeus", "Parser").message.expect("a brief").id;
    w.begin(brief);
    assert!(
        w.ledger.handed_unshown(w.project).unwrap().is_empty(),
        "begun is not handed"
    );
    assert_eq!(w.ledger.admit(brief, &[]).unwrap(), HandOver::Admitted);
    let handed = w.ledger.handed_unshown(w.project).unwrap();
    assert_eq!(
        handed.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        [brief]
    );
    assert!(
        handed[0].1 > 0,
        "when it was handed over, in ms: {handed:?}"
    );
    w.confirm(brief);
    assert!(
        w.ledger.handed_unshown(w.project).unwrap().is_empty(),
        "one that arrived is not untaken"
    );
}
