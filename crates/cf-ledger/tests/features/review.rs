//! The fix round after the step's review (T-2501), one block per finding.

use cf_ledger::{MessageView, NewTask};

use crate::fixture::{refused, world, world_gated, World, LEAD, OTHER};

/// The notes of task `number` that `to` was sent.
fn notes_to(w: &World, number: i64, to: &str) -> Vec<String> {
    w.thread(number)
        .messages
        .into_iter()
        .filter(|m| m.kind == "note" && m.recipient == to)
        .map(|m| m.body)
        .collect()
}

fn results(w: &World, number: i64) -> Vec<MessageView> {
    w.thread(number)
        .messages
        .into_iter()
        .filter(|m| m.kind == "result")
        .collect()
}

/// A worker's task under `feature`, done by its window and accepted by `by`.
fn finished_child(w: &mut World, by: &str, feature: i64) -> i64 {
    let child = w.under(by, "worker", Some(feature)).expect("a task");
    let number = child.task.number;
    w.assign(number);
    w.arrives(number);
    w.ledger
        .record_finished(w.project, number, "Built", (0, 0))
        .expect("finished");
    number
}

fn follow_up(
    w: &mut World,
    from: &str,
    after: i64,
) -> Result<cf_ledger::TaskCreated, cf_ledger::LedgerError> {
    w.create(NewTask {
        from: from.into(),
        after: Some(after),
        body: "The next step".into(),
        ..NewTask::default()
    })
}

// 1: every way a task gets a feature asks the one rule of the feature's owner and state.

#[test]
fn a_follow_up_adds_nothing_under_a_feature_that_is_over() {
    for over in ["accepted", "cancelled", "deleted"] {
        let mut w = world();
        let feature = w.open(LEAD).number;
        let child = finished_child(&mut w, LEAD, feature);
        match over {
            "cancelled" => {
                w.ledger
                    .cancel_task(w.project, feature, LEAD)
                    .expect("cancelled");
            }
            _ => {
                w.done(feature, LEAD, "Ready.").expect("finished");
                w.ledger
                    .accept_task(w.project, feature, "chief")
                    .expect("accepted");
                if over == "deleted" {
                    w.ledger
                        .delete_tasks(w.project, &[feature])
                        .expect("deleted");
                }
            }
        }
        let before = w.count("SELECT count(*) FROM task");

        let (code, words) = refused(follow_up(&mut w, LEAD, child));

        let expected = if over == "deleted" {
            "task-deleted"
        } else {
            "invalid-transition"
        };
        assert_eq!(code, expected, "{over}: {words}");
        assert_eq!(w.count("SELECT count(*) FROM task"), before, "{over}");
    }
}

#[test]
fn a_follow_up_under_a_done_feature_is_taken_and_only_its_owner_adds_one() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    let child = finished_child(&mut w, LEAD, feature);
    w.done(feature, LEAD, "Ready.").expect("finished");

    // Another lead is not the child's decider, which a follow-up asks before the feature.
    let (code, _) = refused(follow_up(&mut w, OTHER, child));
    assert_eq!(code, "not-yours-to-decide");
    follow_up(&mut w, LEAD, child).expect("a done feature takes it");
}

#[test]
fn a_task_under_a_feature_that_is_over_is_not_sent_back() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    let child = finished_child(&mut w, LEAD, feature);
    w.ledger
        .cancel_task(w.project, feature, LEAD)
        .expect("cancelled");

    for by in [LEAD, "human"] {
        let (code, words) = refused(w.ledger.reopen_task(w.project, child, by, "Again"));
        assert_eq!(code, "invalid-transition", "{by}: {words}");
    }
    assert_eq!(w.thread(child).task.state, "done");
}

// 2 (step 16's rule): a writer's --of is judged by the copy its window would open in.

#[test]
fn a_writer_is_not_given_another_features_copy_through_a_task_that_reads_it() {
    let mut w = world();
    let mine = w.open(LEAD).number;
    let theirs = w.open(OTHER).number;
    let worker = w.under(OTHER, "worker", Some(theirs)).expect("a task");
    w.assign(worker.task.number);
    // A review of this lead's feature that reads the other's copy.
    let review = w
        .create(NewTask {
            from: LEAD.into(),
            pool: Some("reviewer".into()),
            tier: Some("standard".into()),
            feature: Some(mine),
            of: Some(worker.task.number),
            body: "Read theirs".into(),
            ..NewTask::default()
        })
        .expect("a reader reads anyone's");
    w.assign(review.task.number);

    for feature in [Some(mine), None] {
        let from = if feature.is_some() { LEAD } else { "chief" };
        let (code, words) = refused(w.create(NewTask {
            from: from.into(),
            pool: Some("worker".into()),
            tier: Some("standard".into()),
            feature,
            of: Some(review.task.number),
            body: "Write there".into(),
            ..NewTask::default()
        }));
        assert_eq!(code, "of-across-features", "{words}");
    }
}

// 3: the overseer's copy of a feature's result is not the owner's to withdraw.

#[test]
fn the_owners_cancel_leaves_the_chiefs_result_and_tells_the_chief_once() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    w.done(feature, LEAD, "It is built.").expect("finished");
    assert_eq!(
        refused(w.ledger.accept_task(w.project, feature, LEAD)).0,
        "not-yours-to-decide"
    );
    assert_eq!(
        refused(w.ledger.reopen_task(w.project, feature, LEAD, "Again")).0,
        "not-yours-to-decide"
    );
    w.ledger
        .cancel_task(w.project, feature, LEAD)
        .expect("cancelled");
    let result = results(&w, feature);
    assert_eq!(result.len(), 1);
    assert_eq!(
        (result[0].recipient.as_str(), result[0].state.as_str()),
        ("chief", "queued")
    );
    assert_eq!(
        notes_to(&w, feature, "chief"),
        [format!(
            "@lead-1 cancelled T-{feature}, whose result is yours to read."
        )]
    );
}

#[test]
fn a_cancel_after_the_person_sent_a_feature_back_still_leaves_the_chiefs_result() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    w.done(feature, LEAD, "It is built.").expect("finished");
    w.ledger
        .reopen_task(w.project, feature, "human", "One more thing")
        .expect("sent back");

    w.ledger
        .cancel_task(w.project, feature, LEAD)
        .expect("cancelled");

    assert_eq!(results(&w, feature)[0].state, "queued");
}

// 4: a feature's result is its owner's words, never the decider's.

#[test]
fn accepting_a_failed_feature_writes_no_result_and_tells_who_it_concerns() {
    // Handed by the chief, which accepts it: the owner is told what was checked.
    let mut w = world();
    let feature = w.hand(LEAD).expect("handed").task.number;
    w.ledger
        .fail_task(w.project, feature, "its window died")
        .expect("failed");
    w.ledger
        .accept_failed_task(w.project, feature, "chief", "I ran it myself.")
        .expect("accepted");

    assert!(results(&w, feature).is_empty());
    assert_eq!(w.thread(feature).task.state, "accepted");
    let told = notes_to(&w, feature, LEAD);
    assert!(
        told.iter().any(|note| note.contains("I ran it myself.")),
        "{told:?}"
    );

    // Opened by the lead and accepted by the person: the chief is told once.
    let mut w = world();
    let feature = w.open(LEAD).number;
    w.ledger
        .fail_task(w.project, feature, "its window died")
        .expect("failed");
    w.ledger
        .accept_failed_task(w.project, feature, "human", "It is fine.")
        .expect("accepted");

    assert!(results(&w, feature).is_empty());
    assert_eq!(
        notes_to(&w, feature, "chief")
            .iter()
            .filter(|note| note.contains("accepted"))
            .count(),
        1
    );
}

// 5 and 6: what a gate holds, and what it declines.

#[test]
fn cancelling_a_handed_feature_before_its_brief_passed_names_its_number_alone() {
    let mut w = world_gated(true);
    let feature = w.hand(LEAD).expect("handed").task.number;

    w.ledger
        .cancel_task(w.project, feature, "chief")
        .expect("cancelled");

    let told = notes_to(&w, feature, LEAD);
    assert_eq!(told, [format!("@chief cancelled T-{feature}.")]);
}

#[test]
fn declining_a_reopen_of_a_handed_feature_tells_its_owner_once() {
    let mut w = world_gated(true);
    let handed = w.hand(LEAD).expect("handed");
    let feature = handed.task.number;
    let brief = handed.message.expect("its brief").id;
    w.ledger.approve_message(brief, "human").expect("approved");
    w.arrives(feature);
    w.done(feature, LEAD, "Done.").expect("finished");
    let result = results(&w, feature)[0].id;
    w.ledger.approve_message(result, "human").expect("approved");
    let moved = w
        .ledger
        .reopen_task(w.project, feature, "chief", "The draft is lost")
        .expect("sent back");
    let reopen = moved.message.expect("its words").id;

    w.ledger.decline_message(reopen, "human").expect("declined");

    assert_eq!(w.thread(feature).task.state, "cancelled");
    assert_eq!(
        notes_to(&w, feature, LEAD),
        [format!(
            "@human declined what @chief sent you on T-{feature}. It is cancelled."
        )]
    );
}

// 8: a combination that can't be made says so before anything else is looked for.

#[test]
fn of_with_after_is_refused_before_the_followed_task_is_looked_for() {
    let mut w = world();
    let (code, words) = refused(w.create(NewTask {
        from: LEAD.into(),
        after: Some(99),
        of: Some(98),
        body: "x".into(),
        ..NewTask::default()
    }));
    assert_eq!(code, "of-takes-a-new-window", "{words}");
}

// 3, as a class (T-2503): nothing the owner does, or that happens to the feature after,
// withdraws the overseer's copy of its result or a notice already queued to it.

/// The state of each result and note of task `number` for `to`, oldest first.
fn mail(w: &World, number: i64, to: &str) -> Vec<(String, String)> {
    w.thread(number)
        .messages
        .into_iter()
        .filter(|m| m.recipient == to && matches!(m.kind.as_str(), "result" | "note"))
        .map(|m| (m.kind, m.state))
        .collect()
}

fn queued(kinds: &[&str]) -> Vec<(String, String)> {
    kinds
        .iter()
        .map(|kind| ((*kind).to_owned(), "queued".to_owned()))
        .collect()
}

/// A feature of the lead's, sent back by the person before the chief read.
fn finished_and_sent_back(w: &mut World) -> i64 {
    let feature = w.open(LEAD).number;
    w.done(feature, LEAD, "It is built.").expect("finished");
    w.ledger
        .reopen_task(w.project, feature, "human", "One more thing")
        .expect("sent back");
    feature
}

#[test]
fn a_cancel_after_a_persons_reopen_leaves_the_chiefs_result_and_notice() {
    let mut w = world();
    let feature = finished_and_sent_back(&mut w);

    w.ledger
        .cancel_task(w.project, feature, LEAD)
        .expect("cancelled");

    assert_eq!(mail(&w, feature, "chief"), queued(&["result", "note"]));
    let notes = notes_to(&w, feature, "chief");
    assert!(notes[0].contains("cancelled"), "{notes:?}");
}

#[test]
fn reopened_work_that_fails_leaves_the_chiefs_result_and_notice() {
    for given_up in [true, false] {
        let mut w = world();
        let feature = finished_and_sent_back(&mut w);

        if given_up {
            w.ledger
                .give_up_task(w.project, feature, "it could not be delivered")
                .expect("given up");
        } else {
            w.ledger
                .fail_task(w.project, feature, "its window died")
                .expect("failed");
        }

        assert_eq!(
            mail(&w, feature, "chief"),
            if given_up {
                queued(&["result", "note"])
            } else {
                queued(&["result"])
            },
            "given up: {given_up}"
        );
    }
}

#[test]
fn what_the_person_does_after_leaves_the_chiefs_copy_even_at_the_gate() {
    for (gate, state) in [(true, "gated"), (false, "queued")] {
        for does in ["accept", "reopen", "cancel"] {
            let mut w = world_gated(gate);
            let feature = w.open(LEAD).number;
            w.done(feature, LEAD, "It is built.").expect("finished");
            assert_eq!(results(&w, feature)[0].state, state);

            match does {
                "accept" => {
                    w.ledger
                        .accept_task(w.project, feature, "human")
                        .expect("accepted");
                }
                "reopen" => {
                    w.ledger
                        .reopen_task(w.project, feature, "human", "Again")
                        .expect("sent back");
                }
                _ => {
                    w.ledger
                        .cancel_task(w.project, feature, "human")
                        .expect("cancelled");
                }
            }

            assert_eq!(results(&w, feature)[0].state, state, "{does}, gate {gate}");
        }
    }
}

#[test]
fn a_later_cancel_leaves_the_chief_the_note_of_a_handed_features_failure() {
    let mut w = world();
    let feature = w.hand(LEAD).expect("handed").task.number;
    w.arrives(feature);
    w.ledger
        .give_up_task(w.project, feature, "its window died")
        .expect("given up");
    assert_eq!(mail(&w, feature, "chief"), queued(&["note"]));

    w.ledger
        .cancel_task(w.project, feature, "human")
        .expect("cancelled");

    assert_eq!(mail(&w, feature, "chief")[0], queued(&["note"])[0]);
}

#[test]
fn the_overseers_own_decision_still_takes_its_unread_result() {
    let mut w = world();
    let feature = w.hand(LEAD).expect("handed").task.number;
    w.arrives(feature);
    w.done(feature, LEAD, "Done.").expect("finished");

    w.ledger
        .accept_task(w.project, feature, "chief")
        .expect("accepted");

    assert_eq!(results(&w, feature)[0].state, "cancelled");
}

#[test]
fn a_feature_failing_beside_other_tasks_keeps_a_note_of_its_own() {
    let mut w = world();
    let feature = w.hand(LEAD).expect("handed").task.number;
    w.arrives(feature);
    let other = w
        .under("chief", "researcher", None)
        .expect("a task")
        .task
        .number;
    w.assign(other);

    for number in [other, feature] {
        w.ledger
            .give_up_task_for_cause(w.project, number, "the API is down", "api")
            .expect("given up");
    }
    w.ledger
        .reopen_task(w.project, feature, "chief", "Again")
        .expect("sent back");

    assert!(
        notes_to(&w, feature, "chief")
            .iter()
            .any(|note| note.starts_with(&format!("T-{feature} failed"))),
        "{:?}",
        notes_to(&w, feature, "chief")
    );
    assert_eq!(mail(&w, feature, "chief")[0], queued(&["note"])[0]);
}

/// Leads step 10a (review blocker 4): a lead's own feature, sent back by the chief through the
/// gate, and the chief removed before the person declines the send-back: the decline is
/// written, and the chief's inheritor hears it in the chief's place. Red on ae733b358: the
/// notice to the chief went by its handle, refused `lead-removed`, and the send-back stayed at
/// the gate.
#[test]
fn declining_a_send_back_from_a_removed_chief_tells_its_inheritor() {
    let mut w = world_gated(true);
    let feature = w.open(LEAD).number;
    w.done(feature, LEAD, "Done.").expect("finished");
    for result in results(&w, feature) {
        if result.state == "gated" {
            w.ledger
                .approve_message(result.id, "human")
                .expect("approved");
        }
    }
    let reopen = w
        .ledger
        .reopen_task(w.project, feature, "chief", "The draft is lost")
        .expect("sent back")
        .message
        .expect("its words")
        .id;
    let (project, chief, heir) = (w.project, w.id("chief"), w.id(OTHER));
    cf_ledger::testing::retire_for_tests(&mut w.ledger, project, chief, &[], heir)
        .expect("retired");

    w.ledger.decline_message(reopen, "human").expect("declined");

    assert_eq!(w.thread(feature).task.state, "cancelled");
    let told = notes_to(&w, feature, OTHER);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("declined"), "{}", told[0]);
}
