//! One task per member session, at every door: a session takes one task at a
//! time, whichever door gives it (a follow-up, a reopen, a task named for it,
//! or what waited on the board for its needs), refused or made to wait in the
//! one rule and words; and a window's stop is the stop of the task that window
//! works on.

use cf_ledger::LedgerError;

use crate::fixture::{world, World};

/// A task opened for the standard workers and given to a session of zeus,
/// its brief received and its result recorded: the session and the task.
fn done_by_a_session(w: &mut World) -> (String, i64) {
    let task = w.open("Parser").task.number;
    let moved = w.assign(task, "zeus");
    let session = moved.task.assignee.clone().expect("a session");
    w.deliver(moved.message.expect("its brief").id);
    w.ledger
        .record_result(w.project, task, "Parser, done")
        .expect("a result");
    assert_eq!(w.state(task), "done");
    (session, task)
}

/// A follow-up of `after` for its session, delivered and at work: the task. The chief
/// has accepted `after` (a follow-up of a task still undecided waits for that), and
/// the window is free, so the follow-up goes to it now.
fn at_work_on_a_follow_up(w: &mut World, after: i64, body: &str) -> i64 {
    if w.state(after) == "done" {
        w.ledger
            .accept_task(w.project, after, "chief")
            .expect("accepted");
    }
    let given = w.follow_up(after, body, &[]).expect("a follow-up");
    w.deliver(given.message.expect("its brief").id);
    assert_eq!(w.state(given.task.number), "working");
    given.task.number
}

/// What a follow-up, or a task named for the session, is refused: it can be
/// opened for a tier instead.
const GIVING_ANOTHER: &str = "giving it another task; or open the task for its tier";

/// What a task sent back is refused: it is that task and cannot be opened for a
/// tier, but what it needs can be given as a new one.
fn sending_back(number: i64) -> String {
    format!("sending T-{number} back; or open a new task for its tier")
}

/// A door's refusal of a session that is spoken for: always `session-busy`,
/// naming the task its window holds (`held`, in `state`), what to do about
/// it, and what the door was refused (`door`).
fn assert_busy(refused: LedgerError, session: &str, held: (i64, &str), door: &str) {
    assert_eq!(refused.code(), Some("session-busy"));
    let (number, state) = held;
    let free_it = if state == "paused" {
        format!("resume T-{number} and wait for its result, or cancel T-{number}")
    } else {
        format!("wait for its result, or cancel T-{number}")
    };
    assert_eq!(
        refused.to_string(),
        format!("@{session}'s window holds T-{number}, {state}: {free_it}, before {door}")
    );
}

/// The task a session's window is asked to stop for, and how many times.
fn stop_of(w: &World, session: &str) -> Option<(i64, i64)> {
    w.ledger
        .stop_of(w.id(session))
        .expect("a read")
        .map(|stop| (stop.number, stop.seq))
}

/// Whether the session's window has a task in hand.
fn in_hand(w: &World, session: &str) -> bool {
    w.ledger.has_task_in_hand(w.id(session)).expect("a read")
}

/// The head of the session's queue is delivered.
fn deliver_next(w: &mut World, session: &str) {
    let head = w.next(session).expect("something for the window");
    w.deliver(head);
}

#[test]
fn a_follow_up_is_refused_while_its_session_is_on_its_work_and_goes_once_it_is_free() {
    let mut w = world();
    let (session, a) = done_by_a_session(&mut w);
    let b = at_work_on_a_follow_up(&mut w, a, "Tests");

    let refused = w
        .follow_up(a, "More tests", &[])
        .expect_err("the session is on its work");
    assert_busy(refused, &session, (b, "working"), GIVING_ANOTHER);
    assert!(
        w.ledger.task(w.project, b + 1).expect("a read").is_none(),
        "nothing of the refused task is left"
    );

    // Its result is in: the window takes nothing new until the chief has decided it
    // (T-1118), so a follow-up waits for it, and goes when it is accepted.
    w.ledger
        .record_result(w.project, b, "Tests, done")
        .expect("a result");
    let more = w
        .follow_up(a, "More tests", &[])
        .expect("it waits for the result");
    assert_eq!(more.task.state, "open");
    assert_eq!(more.task.blocked_by, [b]);
    assert!(more.message.is_none());
    w.ledger
        .accept_task(w.project, b, "chief")
        .expect("accepted");
    assert_eq!(w.state(more.task.number), "queued");
    assert_eq!(
        w.next(&session).map(|head| w.message(head).task_number),
        Some(Some(more.task.number))
    );
}

#[test]
fn a_task_is_not_reopened_onto_a_session_that_has_another_and_is_told_what_a_reopen_can_do() {
    let mut w = world();
    let (session, a) = done_by_a_session(&mut w);
    // B is named for the session that did A (a follow-up of A, undecided, would wait
    // for it), and is at work.
    let b = w
        .give_to(&session, &[], "Tests")
        .expect("the session is free");
    w.deliver(b.message.expect("its brief").id);
    let b = b.task.number;
    assert_eq!(w.state(b), "working");

    // A is sent back to the session that is on B: refused, in the words of a task
    // sent back, which cannot be opened for a tier. A follow-up of A waits instead:
    // A is not decided, and the session takes it when A is accepted.
    let reopened = w
        .ledger
        .reopen_task(w.project, a, "chief", "More")
        .expect_err("the session is on its work");
    assert_busy(reopened, &session, (b, "working"), &sending_back(a));
    let followed = w.follow_up(a, "More tests", &[]).expect("it waits for A");
    assert_eq!(w.state(followed.task.number), "open");
    assert_eq!(
        w.state(a),
        "done",
        "nothing of the refused reopening is left"
    );
    assert_eq!(w.next(&session), None, "no words for the window");

    // So A can never be paused behind B's window, and B's window is asked nothing.
    w.ledger
        .pause_task(w.project, a, Some("chief"), None)
        .expect_err("a task that is done is not paused");
    assert_eq!(stop_of(&w, &session), Some((b, 0)));

    // Once B is over, the session is free for A again.
    w.ledger
        .record_result(w.project, b, "Tests, done")
        .expect("a result");
    let words = w
        .ledger
        .reopen_task(w.project, a, "chief", "More")
        .expect("the session is free")
        .message
        .expect("its words");
    w.deliver(words.id);
    assert_eq!(w.state(a), "working");
}

#[test]
fn a_task_named_for_a_session_is_refused_while_it_is_on_its_work_and_goes_once_it_is_free() {
    let mut w = world();
    let (session, a) = done_by_a_session(&mut w);
    let b = w
        .give_to(&session, &[], "Tests")
        .expect("the session is free");
    assert_eq!(w.state(b.task.number), "queued");

    // Spoken for, the second is refused whether it would go to the window now
    // or wait on the board for what it needs.
    for needs in [&[][..], &[a][..]] {
        let refused = w
            .give_to(&session, needs, "More")
            .expect_err("the session has a task");
        assert_busy(refused, &session, (b.task.number, "queued"), GIVING_ANOTHER);
    }
    assert!(
        w.ledger
            .task(w.project, b.task.number + 1)
            .expect("a read")
            .is_none(),
        "nothing of the refused tasks is left"
    );

    w.deliver(b.message.expect("its brief").id);
    w.ledger
        .record_result(w.project, b.task.number, "Tests, done")
        .expect("a result");
    let more = w
        .give_to(&session, &[], "More")
        .expect("the session is free");
    assert_eq!(w.state(more.task.number), "queued");
}

#[test]
fn the_rule_is_a_member_sessions_and_the_chief_and_a_members_own_lane_are_held_to_none() {
    let mut w = world();
    // A member's own lane and the chief's take tasks by name, one after another
    // (only a ledger's own callers name a participant: `cf` names the chief itself).
    for to in ["zeus", "chief"] {
        let (one, two) = (w.give(to, "One"), w.give(to, "Two"));
        assert_eq!(
            (w.state(one.task.number), w.state(two.task.number)),
            ("queued".to_owned(), "queued".to_owned()),
            "@{to} is no session"
        );
    }
}

#[test]
fn a_task_opened_for_a_tier_goes_to_a_session_of_its_own_whatever_its_member_has_in_hand() {
    let mut w = world();
    let first = w.open("Parser").task.number;
    let second = w.open("Lexer").task.number;
    let (first, second) = (w.assign(first, "zeus"), w.assign(second, "zeus"));
    let sessions = [&first, &second].map(|moved| moved.task.assignee.clone().expect("a session"));
    assert_ne!(sessions[0], sessions[1], "a new session at each assignment");
    assert!(sessions.iter().all(|session| in_hand(&w, session)));
}

#[test]
fn a_follow_up_waiting_for_what_it_needs_leaves_its_session_free_to_every_door() {
    // What gave the session a second task once, and was refused while a follow-up
    // waited on the board for it: another follow-up, for the window at once or
    // waiting on the board as well, a task sent back to it, and one named for it,
    // in either way. Each door, in a world of its own.
    type Door = fn(&mut World, &str, i64) -> Result<(), LedgerError>;
    let doors: [(&str, Door); 5] = [
        ("a follow-up", |w, _, a| {
            w.follow_up(a, "Tests", &[]).map(drop)
        }),
        ("a follow-up, waiting", |w, _, a| {
            w.follow_up(a, "Tests, waiting", &[a]).map(drop)
        }),
        ("a task sent back", |w, _, a| {
            w.ledger
                .reopen_task(w.project, a, "chief", "More")
                .map(drop)
        }),
        ("a task by name", |w, session, _| {
            w.give_to(session, &[], "By name").map(drop)
        }),
        ("a task by name, waiting", |w, session, a| {
            w.give_to(session, &[a], "By name, waiting").map(drop)
        }),
    ];
    for (door, give) in doors {
        let mut w = world();
        let (session, a) = done_by_a_session(&mut w);
        // A follow-up that waits on the board for A to be accepted: the session
        // is free of A (its result is in), and nothing of this one reached it.
        let later = w
            .follow_up(a, "Later", &[a])
            .expect("a follow-up")
            .task
            .number;
        assert!(!in_hand(&w, &session), "nothing of it reached the window");
        give(&mut w, &session, a).unwrap_or_else(|refused| panic!("{door}: {refused}"));
        assert_eq!(w.state(later), "open", "{door}: the follow-up still waits");
    }
}

/// The owner's report of 2026-10-14 (ConsensFlow 3.0.3): T-43, a follow-up for a
/// session, waited on the board for T-41 and T-42, and T-44, a follow-up for the
/// same session that the chief put before it, was refused, though the window was
/// idle. It goes to the window as soon as the task they follow is accepted (since
/// T-1118 a follow-up of a task with its result in waits for that), and T-43 goes
/// after it, once what it needs is accepted.
#[test]
fn a_follow_up_put_before_one_that_waits_goes_to_the_window_first_and_the_waiting_one_after_it() {
    let mut w = world();
    let (session, a) = done_by_a_session(&mut w);
    let needs = [w.open("Lexer").task.number, w.open("Docs").task.number];
    let later = w.follow_up(a, "Later", &needs).expect("a follow-up");
    assert_eq!(later.task.assignee.as_deref(), Some(session.as_str()));
    let later = later.task.number;
    assert_eq!(w.state(later), "open");

    let first = w
        .follow_up_before(a, "First", &[later])
        .expect("taken, though a follow-up waits for the session");
    assert_eq!(first.task.assignee.as_deref(), Some(session.as_str()));
    let first = first.task.number;
    assert_eq!(
        w.state(first),
        "open",
        "it waits for A, which is not decided"
    );
    w.ledger
        .accept_task(w.project, a, "chief")
        .expect("accepted");
    assert_eq!(w.state(first), "queued", "A is accepted: the window has it");
    assert_eq!(w.state(later), "open", "and the other waits for it");
    deliver_next(&mut w, &session);
    assert_eq!(w.state(first), "working");
    w.ledger
        .record_result(w.project, first, "First, done")
        .expect("a result");
    w.ledger
        .accept_task(w.project, first, "chief")
        .expect("accepted");
    assert_eq!(w.state(later), "open", "it waits for what it needed too");

    for need in needs {
        let moved = w.assign(need, "diana");
        w.deliver(moved.message.expect("its brief").id);
        w.ledger
            .record_result(w.project, need, "Done")
            .expect("a result");
        w.ledger
            .accept_task(w.project, need, "chief")
            .expect("accepted");
    }
    assert_eq!(w.state(later), "queued");
    deliver_next(&mut w, &session);
    assert_eq!(w.state(later), "working");
}

/// A follow-up paused while it waited on the board for its needs, whose session
/// was given another task since: its resume is refused while the other is in
/// hand, as a door is, and the window takes it once the other is over.
#[test]
fn a_waiting_follow_up_paused_is_not_resumed_into_a_session_at_work_on_another() {
    let mut w = world();
    let (session, a) = done_by_a_session(&mut w);
    let later = w
        .follow_up(a, "Later", &[a])
        .expect("a follow-up")
        .task
        .number;
    // First is put before the one that waits, which the chief says: it goes first, once
    // A is accepted.
    let first = w
        .follow_up_before(a, "First", &[later])
        .expect("a follow-up put before the waiting one")
        .task
        .number;
    w.ledger
        .accept_task(w.project, a, "chief")
        .expect("accepted");
    assert_eq!(w.state(first), "queued");
    deliver_next(&mut w, &session);
    assert_eq!(w.state(first), "working");
    w.pause(later);
    assert_eq!(w.state(later), "paused");

    let refused = w
        .ledger
        .resume_task(w.project, later, Some("chief"), "Go on")
        .expect_err("the session is on its work");
    assert_busy(
        refused,
        &session,
        (first, "working"),
        &format!("resuming T-{later}"),
    );
    assert_eq!(w.state(later), "paused");
    assert_eq!(w.state(first), "working");

    // The other is over: a paused task is not released, and its resume goes to
    // the window.
    w.ledger
        .record_result(w.project, first, "First, done")
        .expect("a result");
    w.ledger
        .accept_task(w.project, first, "chief")
        .expect("accepted");
    assert_eq!(w.state(later), "paused");
    w.resume(later, "Go on");
    assert_eq!(w.state(later), "queued");
    deliver_next(&mut w, &session);
    assert_eq!(w.state(later), "working");
}

/// A session that follow-ups wait for on the board is not deleted: their release
/// would queue them for a session no window opens for again. Once they are
/// cancelled, it is.
#[test]
fn a_session_that_follow_ups_wait_for_is_not_deleted_until_they_are_cancelled() {
    let mut w = world();
    let (session, a) = done_by_a_session(&mut w);
    let waiting =
        ["Later", "Last"].map(|body| w.follow_up(a, body, &[a]).expect("a follow-up").task.number);
    let refused = w
        .ledger
        .end_session(w.project, &session, "human")
        .expect_err("follow-ups wait for it");
    assert_eq!(refused.code(), Some("session-busy"));
    assert_eq!(
        refused.to_string(),
        format!(
            "@{session} has work waiting for it on the board (T-{}, T-{}): cancel it first",
            waiting[0], waiting[1]
        )
    );
    for number in waiting {
        w.ledger
            .cancel_task(w.project, number, "chief")
            .expect("cancelled");
    }
    w.ledger
        .end_session(w.project, &session, "human")
        .expect("deleted");
}

/// A session that did A, with two follow-ups waiting on the board for A to be
/// accepted, given one after the other: the session, A, the first and the
/// second.
fn two_follow_ups_for_one_session(w: &mut World) -> (String, i64, i64, i64) {
    let (session, a) = done_by_a_session(w);
    let [first, second] = ["First", "Second"]
        .map(|body| w.follow_up(a, body, &[a]).expect("a follow-up").task.number);
    (session, a, first, second)
}

/// A is accepted: the first is given to the session, and the second, which is
/// as ready, waits for it. Their session, the first and the second.
fn first_goes_and_second_waits(w: &mut World) -> (String, i64, i64) {
    let (session, a, first, second) = two_follow_ups_for_one_session(w);
    w.ledger
        .accept_task(w.project, a, "chief")
        .expect("accepted");
    assert_eq!(
        (w.state(first), w.state(second)),
        ("queued".to_owned(), "open".to_owned()),
        "one task is given to the session, the other waits for it"
    );
    (session, first, second)
}

/// The same, with the first at work, and the second waiting behind it.
fn second_waits_behind_the_first(w: &mut World) -> (String, i64, i64) {
    let (session, first, second) = first_goes_and_second_waits(w);
    deliver_next(w, &session);
    assert_eq!(w.state(first), "working");
    assert_eq!(w.state(second), "open", "the session is at work");
    (session, first, second)
}

/// The second is released and taken.
fn second_goes(w: &mut World, session: &str, second: i64) {
    assert_eq!(w.state(second), "queued");
    deliver_next(w, session);
    assert_eq!(w.state(second), "working");
}

#[test]
fn a_release_to_a_session_that_has_another_in_hand_waits_and_goes_once_that_tasks_result_is_accepted(
) {
    let mut w = world();
    let (session, first, second) = second_waits_behind_the_first(&mut w);
    w.ledger
        .record_result(w.project, first, "First, done")
        .expect("a result");
    assert_eq!(
        w.state(second),
        "open",
        "the window takes nothing new while the first result waits for the chief (T-1118)"
    );
    w.ledger
        .accept_task(w.project, first, "chief")
        .expect("accepted");
    second_goes(&mut w, &session, second);
}

#[test]
fn a_release_to_a_session_that_has_another_in_hand_waits_and_goes_when_that_task_is_called_off() {
    let mut w = world();
    let (session, first, second) = second_waits_behind_the_first(&mut w);
    w.ledger
        .cancel_task(w.project, first, "chief")
        .expect("called off");
    second_goes(&mut w, &session, second);
}

#[test]
fn a_release_to_a_session_that_has_another_in_hand_waits_and_goes_when_that_task_fails() {
    let mut w = world();
    let (session, first, second) = second_waits_behind_the_first(&mut w);
    w.ledger
        .fail_task(w.project, first, "its pane died")
        .expect("failed");
    second_goes(&mut w, &session, second);
}

#[test]
fn a_release_to_a_session_that_has_another_in_hand_waits_and_goes_when_that_tasks_delivery_fails_for_good(
) {
    let mut w = world();
    let (session, first, second) = first_goes_and_second_waits(&mut w);
    // The first's brief is on its way into the window when the delivery is given up.
    let brief = w.next(&session).expect("the first's brief");
    w.begin(brief);
    w.ledger
        .fail_delivery(brief, "its window never came up")
        .expect("given up");
    assert_eq!(w.state(first), "failed");
    second_goes(&mut w, &session, second);
}

#[test]
fn a_release_to_a_session_that_has_another_in_hand_waits_and_goes_when_that_task_is_taken_back_for_its_tier(
) {
    let mut w = world();
    // A is done and accepted: what a task can wait for.
    let (_, a) = done_by_a_session(&mut w);
    w.ledger
        .accept_task(w.project, a, "chief")
        .expect("accepted");
    // Docs is given to a session of diana and is at work on it; a task that
    // waited for A is handed to that session as an older ledger could have, and
    // waits for it, though it is as ready as can be.
    let docs = w.open("Docs").task.number;
    let moved = w.assign(docs, "diana");
    let session = moved.task.assignee.clone().expect("a session");
    w.deliver(moved.message.expect("its brief").id);
    let later = w.open_needing("Later", &[a]).task.number;
    w.hand_to(later, &session);
    assert_eq!(w.state(later), "open");

    // Docs goes back to the board for its tier, and the session is free.
    w.ledger
        .release_task(w.project, docs, "its member is out of quota")
        .expect("taken back");
    assert_eq!(w.state(docs), "open");
    second_goes(&mut w, &session, later);
}

#[test]
fn a_task_waiting_for_a_session_stays_through_what_does_not_free_it() {
    let mut w = world();
    let (session, first, second) = second_waits_behind_the_first(&mut w);
    // A pause keeps the session spoken for, and so does an acceptance elsewhere.
    w.ledger
        .pause_task(w.project, first, Some("chief"), None)
        .expect("paused");
    assert_eq!(w.state(second), "open");
    let other = w.open("Docs").task.number;
    let other = w.assign(other, "diana");
    w.deliver(other.message.expect("its brief").id);
    let other = other.task.number;
    w.ledger
        .record_result(w.project, other, "Docs, done")
        .expect("a result");
    w.ledger
        .accept_task(w.project, other, "chief")
        .expect("accepted");
    assert_eq!(w.state(second), "open", "its session still holds the first");
    assert_eq!(w.next(&session), None);
}

#[test]
fn a_pause_of_a_task_the_window_was_never_given_is_not_a_stop_of_its_window() {
    let mut w = world();
    let (session, a) = done_by_a_session(&mut w);
    // B follows A, and is paused before any words of it reach the window: the
    // window's last words were A's, and a stop of B is nothing it could pay.
    let b = w
        .follow_up(a, "Tests", &[])
        .expect("a follow-up")
        .task
        .number;
    w.ledger
        .pause_task(w.project, b, Some("human"), None)
        .expect("the human pauses it");
    assert_eq!(stop_of(&w, &session), None, "nothing was given it of B");

    // The words that resume B are the first it is given: B is its task from
    // then on, and its stop is the pause that came before them.
    let words = w.resume(b, "Go on").message.expect("its words");
    w.deliver(words.id);
    assert_eq!(w.state(b), "working");
    assert_eq!(stop_of(&w, &session), Some((b, 1)));
    w.ledger
        .pause_task(w.project, b, Some("human"), None)
        .expect("the human pauses B");
    assert_eq!(
        stop_of(&w, &session),
        Some((b, 2)),
        "and its next pause is a stop of it"
    );
}

#[test]
fn a_stop_paid_for_one_task_never_hides_a_later_stop_of_the_task_the_window_goes_on_with() {
    let mut w = world();
    let (session, a) = done_by_a_session(&mut w);
    let b = at_work_on_a_follow_up(&mut w, a, "Tests");
    w.ledger
        .pause_task(w.project, b, Some("human"), None)
        .expect("the human pauses B");
    assert_eq!(stop_of(&w, &session), Some((b, 1)));

    // B is called off, and the window goes on with the next follow-up.
    w.ledger
        .cancel_task(w.project, b, "chief")
        .expect("called off");
    let c = at_work_on_a_follow_up(&mut w, a, "More");
    assert_eq!(
        stop_of(&w, &session),
        Some((c, 0)),
        "B's stop, paid or not, is not the one of the task it works on now"
    );

    // C is paused once, and the stop that is the window's is C's.
    w.ledger
        .pause_task(w.project, c, Some("human"), None)
        .expect("the human pauses it");
    assert_eq!(stop_of(&w, &session), Some((c, 1)));
}

#[test]
fn each_stop_says_who_asked_it_and_one_consensflow_asked_says_nobody() {
    // A close of a window that ignored a stop is told to whoever asked the stop as
    // well as to whoever gave the task (the chief's call on T-644).
    let mut w = world();
    let task = w.open("Parser").task.number;
    let moved = w.assign(task, "zeus");
    w.deliver(moved.message.expect("its brief").id);
    w.ledger
        .pause_task(w.project, task, Some("chief"), None)
        .expect("the chief's pause");
    w.ledger
        .resume_task(w.project, task, Some("chief"), "On")
        .expect("resumed");
    w.ledger
        .pause_task(w.project, task, Some("human"), None)
        .expect("the human's pause");
    w.ledger
        .resume_task(w.project, task, Some("human"), "On")
        .expect("resumed");
    w.ledger
        .hold_task(w.project, task, "2030-01-01T00:00:00.000Z", "out of quota")
        .expect("held");
    let asked = |seq| {
        w.ledger
            .stop_asked_by(w.project, task, seq)
            .expect("the ledger read")
    };
    assert_eq!(
        [asked(1), asked(2), asked(3), asked(4)],
        [
            Some("chief".to_owned()),
            Some("human".to_owned()),
            None,
            None
        ]
    );
}

/// A session with a task done and not decided, and another task paused in its window:
/// the session, the done one and the paused one. A follow-up goes into no window that
/// holds a result the chief has not decided (T-1118), so the paused task is one named
/// for the session, the door that gives a window a task whatever it holds (`cf` names the
/// chief itself only, so this is a ledger's caller). A window that holds a paused task is
/// spoken for, and what the refusals say of it is not "still on its work".
fn done_beside_a_paused_task(w: &mut World, body: &str) -> (String, i64, i64) {
    let (session, done) = done_by_a_session(w);
    let named = w
        .give_to(&session, &[], body)
        .expect("a task named for the session, which holds nothing");
    w.deliver(named.message.expect("its brief").id);
    let paused = named.task.number;
    w.pause(paused);
    assert_eq!(w.state(paused), "paused");
    (session, done, paused)
}

/// The report of 2026-11-02: T-8, a follow-up of the done T-6, was paused in
/// T-6's window, and the chief, sending T-6 back, was told the window "is still
/// on its work: wait for its result". It was not: it held a paused task, which
/// waits for the chief's resume. Every door says which task holds the window,
/// in which state, and how the chief frees it. A follow-up is not one of them while
/// T-6 is undecided: it waits for T-6.
#[test]
fn every_door_names_the_paused_task_that_holds_the_window_and_how_to_free_it() {
    let mut w = world();
    let (session, a, b) = done_beside_a_paused_task(&mut w, "Tests");

    let reopened = w
        .ledger
        .reopen_task(w.project, a, "chief", "More")
        .expect_err("the window holds a paused task");
    let named = w
        .give_to(&session, &[], "More tests")
        .expect_err("the window holds a paused task");
    assert_busy(reopened, &session, (b, "paused"), &sending_back(a));
    assert_busy(named, &session, (b, "paused"), GIVING_ANOTHER);
    // A follow-up waits for the result the chief has not decided; it is not refused.
    let followed = w
        .follow_up(a, "More tests", &[])
        .expect("a follow-up of a done task waits");
    assert_eq!(followed.task.state, "open");
    assert_eq!(
        w.state(a),
        "done",
        "nothing of the refused reopening is left"
    );
    assert_eq!(w.next(&session), None, "no words for the window");

    // What the refusal says to do works: resumed and done, or cancelled, T-b frees
    // the window and T-a goes back to it.
    w.resume(b, "Go on");
    deliver_next(&mut w, &session);
    w.ledger
        .record_result(w.project, b, "Tests, done")
        .expect("a result");
    let words = w
        .ledger
        .reopen_task(w.project, a, "chief", "More")
        .expect("the window is free")
        .message
        .expect("its words");
    assert_eq!(words.recipient, session, "to the window that did it");
}

/// The follow-up door of the same refusal: the window of an accepted task holds a
/// follow-up that was paused, and another follow-up of the task is refused in the words
/// that name it.
#[test]
fn a_follow_up_for_a_window_that_holds_a_paused_task_is_refused_naming_it() {
    let mut w = world();
    let (session, a) = done_by_a_session(&mut w);
    let b = at_work_on_a_follow_up(&mut w, a, "Tests");
    w.pause(b);
    assert_eq!(w.state(b), "paused");

    let refused = w
        .follow_up(a, "More tests", &[])
        .expect_err("the window holds a paused task");
    assert_busy(refused, &session, (b, "paused"), GIVING_ANOTHER);
}

#[test]
fn a_task_cancelled_frees_the_window_a_door_refused_for_it() {
    let mut w = world();
    let (session, a, b) = done_beside_a_paused_task(&mut w, "Tests");
    w.ledger
        .reopen_task(w.project, a, "chief", "More")
        .expect_err("the window holds a paused task");

    w.ledger
        .cancel_task(w.project, b, "chief")
        .expect("a paused task is cancelled");

    let words = w
        .ledger
        .reopen_task(w.project, a, "chief", "More")
        .expect("the window is free")
        .message
        .expect("its words");
    assert_eq!(words.recipient, session);
}

#[test]
fn the_refusal_names_the_task_that_is_at_work_before_one_that_waits_for_its_resume() {
    let mut w = world();
    // A ledger written before one task per session left a window with two: one
    // paused, and one at work. Resuming the paused one is refused while the other
    // is at work, so that is the one to wait for, though the paused one is older.
    let (session, a, paused) = done_beside_a_paused_task(&mut w, "Lexer");
    let working = w.open("Tests").task.number;
    let holder = w.id(&session);
    w.edit(|db| {
        db.execute(
            "UPDATE task SET assignee_id = ?, pool = NULL, tier = NULL, state = 'working'
             WHERE number = ?",
            rusqlite::params![holder, working],
        )
        .expect("the task is at work in the window");
    });
    assert_eq!(w.state(paused), "paused");

    let reopened = w
        .ledger
        .reopen_task(w.project, a, "chief", "More")
        .expect_err("the window holds two tasks");
    assert_busy(reopened, &session, (working, "working"), &sending_back(a));
}

#[test]
fn a_done_task_goes_back_to_the_window_that_did_it_when_the_window_holds_nothing() {
    let mut w = world();
    let (session, a) = done_by_a_session(&mut w);
    assert!(!in_hand(&w, &session), "a done task is not in hand");

    let sent = w
        .ledger
        .reopen_task(w.project, a, "chief", "More")
        .expect("the window holds nothing");

    let words = sent.message.expect("its words");
    assert_eq!(words.recipient, session, "the same window");
    assert_eq!(sent.task.assignee.as_deref(), Some(session.as_str()));
    assert_eq!(w.state(a), "queued");
    w.deliver(words.id);
    assert_eq!(w.state(a), "working");
}

/// A task paused under a session the human ended waits for its resume, not for a
/// follow-up: a follow-up of it is not queued behind it, to wait for an acceptance
/// that only a resume leads to, but meets the session it brings back, which holds the
/// paused task, in the words of any busy window.
#[test]
fn a_follow_up_of_a_task_paused_under_an_ended_session_brings_the_session_back_and_is_refused_for_the_paused_task(
) {
    let mut w = world();
    let task = w.open("Parser").task.number;
    let moved = w.assign(task, "zeus");
    let session = moved.task.assignee.clone().expect("a session");
    w.deliver(moved.message.expect("its brief").id);
    w.pause(task);
    w.ledger
        .end_session(w.project, &session, "human")
        .expect("the human ends a session whose task is paused");

    let refused = w
        .follow_up(task, "Tests", &[])
        .expect_err("the session holds the paused task");

    assert_busy(refused, &session, (task, "paused"), GIVING_ANOTHER);
    assert!(
        w.ledger
            .task(w.project, task + 1)
            .expect("a read")
            .is_none(),
        "nothing of the refused follow-up is left"
    );
}

/// Only a pause asks a window to stop (T-1199): the chief's pause counts a stop of the
/// task its window works on; a hold for quota, the daemon's resume after it, the reopen
/// of the task once done and its words being given count none, so a window that waited
/// out a hold at work owes nothing when the task is back in its hands.
#[test]
fn a_hold_a_resume_and_a_reopen_ask_no_stop_and_only_a_pause_counts_one() {
    let mut w = world();
    let task = w.open("Parser").task.number;
    let moved = w.assign(task, "zeus");
    let session = moved.task.assignee.clone().expect("a session");
    w.deliver(moved.message.expect("its brief").id);
    assert_eq!(stop_of(&w, &session), Some((task, 0)));

    w.hold(task);
    assert_eq!(w.state(task), "paused", "held");
    assert_eq!(
        stop_of(&w, &session),
        Some((task, 0)),
        "a hold asks no stop"
    );
    let resumed = w.daemon_resumes(task);
    assert_eq!(
        stop_of(&w, &session),
        Some((task, 0)),
        "nor does its resume"
    );
    w.deliver(resumed.message.expect("its words").id);
    w.ledger
        .record_result(w.project, task, "Parser, done")
        .expect("a result");
    w.ledger
        .reopen_task(w.project, task, "chief", "And the lexer")
        .expect("sent back");
    assert_eq!(stop_of(&w, &session), Some((task, 0)), "nor a reopen");

    w.pause(task);
    assert_eq!(stop_of(&w, &session), Some((task, 1)), "a pause does");
    let held_after: Vec<(String, Option<i64>)> = w
        .ledger
        .events(w.project, 0, 500)
        .expect("the log")
        .into_iter()
        .filter(|event| event.kind == "task.state" && event.data["to"] == "paused")
        .map(|event| {
            (
                event.data["because"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                event.data["stop"].as_i64(),
            )
        })
        .collect();
    assert_eq!(
        held_after,
        [("out of quota".to_owned(), None), (String::new(), Some(1))],
        "the hold's move names no stop; the pause's names the one it asked"
    );
}

/// The words that resume a paused task, given up before its window had them, pause it
/// again with no stop asked (T-1199): a resume never interrupts a window, and one whose
/// words never went in has nothing of them to stop.
#[test]
fn a_resume_whose_words_never_went_in_is_paused_again_with_no_stop_asked() {
    let mut w = world();
    let task = w.open("Parser").task.number;
    let moved = w.assign(task, "zeus");
    let session = moved.task.assignee.clone().expect("a session");
    w.deliver(moved.message.expect("its brief").id);
    w.pause(task);
    assert_eq!(stop_of(&w, &session), Some((task, 1)));
    let resumed = w.resume(task, "Carry on");
    let words = resumed.message.expect("its words");
    w.begin(words.id);
    w.ledger
        .fail_delivery(words.id, "the window never came up")
        .expect("given up");
    assert_eq!(w.state(task), "paused", "paused again");
    assert_eq!(
        stop_of(&w, &session),
        Some((task, 1)),
        "and no stop asked for it"
    );
}

/// A tell, or the chief's pause, to a task ConsensFlow holds for quota takes the hold over
/// (T-1220's P1-1): a stop is asked as by any pause, and the hold's time is gone, so the
/// daemon resumes nothing at the reset.
#[test]
fn a_tell_or_a_pause_of_a_held_task_asks_a_stop_and_ends_the_hold() {
    for by_tell in [true, false] {
        let mut w = world();
        let task = w.open("Parser").task.number;
        let moved = w.assign(task, "zeus");
        let session = moved.task.assignee.clone().expect("a session");
        w.deliver(moved.message.expect("its brief").id);
        w.hold(task);
        assert_eq!(stop_of(&w, &session), Some((task, 0)), "a hold asks none");
        if by_tell {
            w.ledger
                .ask(
                    w.project,
                    &cf_ledger::NewQuestion {
                        from: Some("chief".to_owned()),
                        to: session.clone(),
                        body: Some("Use the v2 grammar".to_owned()),
                        task: Some(task),
                        urgent: true,
                        ..cf_ledger::NewQuestion::default()
                    },
                )
                .expect("told");
        } else {
            w.pause(task);
        }
        assert_eq!(stop_of(&w, &session), Some((task, 1)), "by_tell {by_tell}");
        assert_eq!(w.state(task), "paused");
        let due = w
            .ledger
            .held_tasks_due("2099-01-01T00:00:00.000Z")
            .expect("a read");
        assert!(
            due.is_empty(),
            "the hold is over: {due:?} (by_tell {by_tell})"
        );
    }
}

#[test]
fn idle_retirement_keeps_a_session_whose_task_was_taken_back() {
    let mut w = world();
    let number = w.open("Parser").task.number;
    let assigned = w.assign(number, "zeus");
    let session = assigned.task.assignee.unwrap();
    let id = w.id(&session);
    w.deliver(assigned.message.unwrap().id);
    w.ledger
        .release_task(w.project, number, "by @human")
        .unwrap();
    let db = w.ledger.sqlite();
    let tasks: i64 = db
        .query_row(
            "SELECT count(*) FROM task WHERE assignee_id = ?1",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tasks, 0, "the task was moved away, not deleted");
    assert_eq!(w.ledger.retire_idle_sessions(&[]).unwrap(), 0);
    assert!(w
        .ledger
        .project(w.project)
        .unwrap()
        .unwrap()
        .participants
        .iter()
        .any(|p| p.id == id));
    assert!(!w.ledger.retire_idle_session(id).unwrap());
}

#[test]
fn idle_retirement_respects_work_messages_questions_and_open_windows() {
    for guard in [
        "open window",
        "board accepted",
        "board cancelled",
        "board failed",
        "open",
        "queued",
        "working",
        "waiting",
        "paused",
        "done",
        "queued message",
        "delivering message",
        "gated message",
        "question",
    ] {
        let mut w = world();
        let (session, number) = done_by_a_session(&mut w);
        let id = w.id(&session);
        w.ledger.accept_task(w.project, number, "chief").unwrap();
        let db = w.ledger.sqlite();
        if !guard.starts_with("board ") {
            db.execute(
                "UPDATE task SET deleted_at = 'now' WHERE project_id = ?1 AND number = ?2",
                rusqlite::params![w.project, number],
            )
            .unwrap();
        } else {
            // A prior deleted card makes this session eligible for retirement;
            // the remaining board card must still keep it visible.
            deleted_task_for_session(db, w.project, id);
        }
        db.execute(
            "UPDATE message SET state = 'delivered' WHERE recipient_id = ?1",
            [id],
        )
        .unwrap();
        db.execute(
            "UPDATE question_holding SET closed = 1 WHERE participant_id = ?1",
            [id],
        )
        .unwrap();
        match guard {
            "board accepted" | "board cancelled" | "board failed" => {
                let state = guard.split_whitespace().last().unwrap();
                db.execute(
                    "UPDATE task SET state = ?1 WHERE project_id = ?2 AND number = ?3",
                    rusqlite::params![state, w.project, number],
                )
                .unwrap();
            }
            "open" | "queued" | "working" | "waiting" | "paused" | "done" => {
                db.execute(
                    "UPDATE task SET state = ?1 WHERE project_id = ?2 AND number = ?3",
                    rusqlite::params![guard, w.project, number],
                )
                .unwrap();
            }
            "queued message" | "delivering message" | "gated message" => {
                let state = guard.split_whitespace().next().unwrap();
                db.execute("UPDATE message SET state = ?1 WHERE id = (SELECT id FROM message WHERE recipient_id = ?2 LIMIT 1)", rusqlite::params![state, id]).unwrap();
            }
            "question" => {
                let task_id: i64 = db
                    .query_row(
                        "SELECT id FROM task WHERE project_id = ?1 AND number = ?2",
                        rusqlite::params![w.project, number],
                        |row| row.get(0),
                    )
                    .unwrap();
                db.execute("INSERT OR REPLACE INTO question_holding (participant_id, run_id, task_id, first_brief_id, last_brief_id, closed) VALUES (?1, 'test', ?2, 1, 1, 0)", rusqlite::params![id, task_id]).unwrap();
            }
            _ => {}
        }
        let protected = if guard == "open window" {
            vec![id]
        } else {
            vec![]
        };
        assert_eq!(
            w.ledger.retire_idle_sessions(&protected).unwrap(),
            0,
            "{guard}"
        );
        assert!(
            w.ledger
                .project(w.project)
                .unwrap()
                .unwrap()
                .participants
                .iter()
                .any(|p| p.id == id),
            "{guard}"
        );
    }
}

#[test]
fn idle_retirement_keeps_a_busy_copy() {
    for busy in ["accept", "land"] {
        let mut w = world();
        let member = w.id("zeus");
        let db = w.ledger.sqlite();
        db.execute("INSERT INTO copy (project_id, task_number, busy, created_at) VALUES (?1, 999, ?2, 'now')", rusqlite::params![w.project, busy]).unwrap();
        let copy = db.last_insert_rowid();
        db.execute("INSERT INTO participant (project_id, handle, role, roles, harness, tier, member_id, copy_id, created_at) VALUES (?1, 'zeus-copy', 'worker', '[\"worker\"]', 'claude-code', 'standard', ?2, ?3, 'now')", rusqlite::params![w.project, member, copy]).unwrap();
        let id = db.last_insert_rowid();
        deleted_task_for_session(db, w.project, id);
        assert_eq!(w.ledger.retire_idle_sessions(&[]).unwrap(), 0, "{busy}");
        assert!(w
            .ledger
            .project(w.project)
            .unwrap()
            .unwrap()
            .participants
            .iter()
            .any(|p| p.id == id));
        w.ledger
            .sqlite()
            .execute("UPDATE copy SET busy = NULL WHERE id = ?1", [copy])
            .unwrap();
        assert_eq!(w.ledger.retire_idle_sessions(&[]).unwrap(), 1, "{busy}");
    }
}

fn deleted_task_for_session(db: &rusqlite::Connection, project: i64, session: i64) {
    db.execute(
        "INSERT INTO task (project_id, number, title, body, requester_id, assignee_id, state, created_at, updated_at, deleted_at)
         SELECT ?1, 1000000 + ?2, 'Finished', 'Finished', id, ?2, 'accepted', 'now', 'now', 'now'
         FROM participant WHERE project_id = ?1 AND role = 'chief'",
        rusqlite::params![project, session],
    ).unwrap();
}

#[test]
fn idle_retirement_returned_ids_are_atomic_and_exclude_protected_sessions() {
    let mut w = world();
    let member = w.id("zeus");
    let mut ids = Vec::new();
    for handle in ["retire-one", "retire-two", "retire-protected"] {
        let db = w.ledger.sqlite();
        db.execute(
            "INSERT INTO participant (project_id, handle, role, roles, harness, model, model_name, tier, member_id, created_at)
             SELECT project_id, ?1, 'worker', roles, harness, model, model_name, tier, id, 'now'
             FROM participant WHERE id = ?2",
            rusqlite::params![handle, member],
        ).unwrap();
        let id = db.last_insert_rowid();
        deleted_task_for_session(db, w.project, id);
        ids.push(id);
    }
    w.ledger.sqlite().execute_batch("CREATE TEMP TRIGGER reject_retirement BEFORE UPDATE OF left_at ON participant WHEN OLD.handle = 'retire-two' BEGIN SELECT RAISE(ABORT, 'injected'); END;").unwrap();
    assert!(w.ledger.retire_idle_sessions_with_ids(&[ids[2]]).is_err());
    let db = w.ledger.sqlite();
    let count = |sql: &str| db.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap();
    assert_eq!(
        count(
            "SELECT count(*) FROM participant WHERE member_id IS NOT NULL AND left_at IS NOT NULL"
        ),
        0
    );
    assert_eq!(
        count("SELECT count(*) FROM event WHERE kind = 'session.ended'"),
        0
    );
    db.execute_batch("DROP TRIGGER reject_retirement").unwrap();
    let mut retired = w.ledger.retire_idle_sessions_with_ids(&[ids[2]]).unwrap();
    retired.sort_unstable();
    assert_eq!(retired, ids[..2]);
    assert_eq!(
        w.ledger.retire_idle_sessions_with_ids(&[]).unwrap(),
        [ids[2]]
    );
}
