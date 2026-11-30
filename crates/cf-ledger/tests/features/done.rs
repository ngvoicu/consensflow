//! A feature finished by its owner: one result, to its overseer, with the board's facts first.

use crate::fixture::{refused, world, World, LEAD, OTHER};

/// The result messages of a task, as (recipient, sender, state).
fn results(w: &World, number: i64) -> Vec<(String, Option<String>, String)> {
    w.thread(number)
        .messages
        .into_iter()
        .filter(|m| m.kind == "result")
        .map(|m| (m.recipient, m.sender, m.state))
        .collect()
}

#[test]
fn a_leads_feature_gives_the_chief_one_result_and_stays_to_be_decided() {
    let mut w = world();
    let feature = w.open(LEAD).number;

    let done = w.done(feature, LEAD, "It is built.").expect("finished");

    assert_eq!(done.state, "done");
    assert_eq!(
        results(&w, feature),
        [("chief".into(), Some(LEAD.into()), "queued".into())]
    );
    let (code, _) = refused(w.done(feature, LEAD, "Again"));
    assert_eq!(code, "invalid-transition");
    assert_eq!(results(&w, feature).len(), 1);
}

#[test]
fn the_chiefs_own_feature_goes_to_the_person_and_is_not_its_own_step() {
    let mut w = world();
    let feature = w.open("chief").number;

    let done = w
        .done(feature, "chief", "Built by hand.")
        .expect("finished");

    // An own step is accepted by its own `done`; a feature waits for who oversees it.
    assert_eq!(done.state, "done");
    assert_eq!(
        results(&w, feature),
        [("human".into(), Some("chief".into()), "queued".into())]
    );
}

#[test]
fn a_handed_feature_gives_the_chief_its_result() {
    let mut w = world();
    let feature = w.hand(LEAD).expect("handed").task.number;
    w.arrives(feature);

    w.done(feature, LEAD, "Done.").expect("finished");

    assert_eq!(
        results(&w, feature),
        [("chief".into(), Some(LEAD.into()), "queued".into())]
    );
}

#[test]
fn the_boards_facts_stand_before_the_owners_words() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    let accepted = w.under(LEAD, "researcher", Some(feature)).expect("a task");
    w.assign(accepted.task.number);
    w.arrives(accepted.task.number);
    w.ledger
        .record_finished(w.project, accepted.task.number, "Found", (0, 0))
        .expect("finished");
    w.ledger
        .accept_task(w.project, accepted.task.number, LEAD)
        .expect("accepted");
    w.under(LEAD, "worker", Some(feature)).expect("still open");

    w.done(feature, LEAD, "Verified by running it.")
        .expect("finished");

    let body = w
        .thread(feature)
        .messages
        .into_iter()
        .find(|m| m.kind == "result")
        .expect("the result")
        .body;
    let expected = format!(
        "@lead-1's feature T-{feature}: Resume, as lead-1 understood it\n\
         Asked: its brief and decisions are on the task (cf task get T-{feature}).\n\
         Changed: not counted (its branch and folder are not made yet).\n\
         Tasks under it: 1 accepted (T-{a}), 1 open (T-{o}).\n\
         Landed: not landed.\n\
         Checked: not checked.\n\
         \n\
         Verified by running it.",
        a = accepted.task.number,
        o = accepted.task.number + 1,
    );
    assert_eq!(body, expected);
}

#[test]
fn a_feature_with_no_branch_says_why_and_lands_and_checks_are_the_rows() {
    let mut w = world();
    let feature = w
        .ledger
        .open_feature(
            w.project,
            &cf_ledger::NewFeature {
                owner: LEAD.into(),
                requester: LEAD.into(),
                brief: "Resume".into(),
                no_copy_because: Some("this project's folder is no git repository's root".into()),
                ..cf_ledger::NewFeature::default()
            },
        )
        .expect("opened")
        .number;
    // The rows a landing and a check write (steps 20 and 21 write them).
    let task: i64 = w.count(&format!("SELECT id FROM task WHERE number = {feature}"));
    let chief = w.id("chief");
    let lead = w.id(LEAD);
    w.ledger
        .sqlite()
        .execute_batch(&format!(
            "INSERT INTO feature_landing (feature_id, head, branch, target_was, by_id, at)
               VALUES ({task}, 'e4f5a6b', 'main', 'a1b2c3d', {lead}, 'x');
             INSERT INTO feature_check (feature_id, head, result, by_id, words, recorded_by_id, at)
               VALUES ({task}, 'e4f5a6b', 'passed', {chief}, 'ran it', {chief}, 'x');"
        ))
        .expect("rows");

    w.done(feature, LEAD, "Ready.").expect("finished");

    let body = w
        .thread(feature)
        .messages
        .into_iter()
        .find(|m| m.kind == "result")
        .expect("the result")
        .body;
    assert!(
        body.contains("Changed: no branch: this project's folder is no git repository's root.\n"),
        "{body}"
    );
    assert!(body.contains("Tasks under it: none.\n"), "{body}");
    assert!(body.contains("Landed: e4f5a6b on main.\n"), "{body}");
    assert!(
        body.contains("Checked: e4f5a6b passed by @chief.\n"),
        "{body}"
    );
}

#[test]
fn sent_back_and_finished_again_gives_a_second_result() {
    let mut w = world();
    let feature = w.hand(LEAD).expect("handed").task.number;
    w.arrives(feature);
    w.done(feature, LEAD, "First.").expect("finished");
    w.ledger
        .reopen_task(w.project, feature, "chief", "The draft is lost")
        .expect("sent back");
    w.arrives(feature);

    w.done(feature, LEAD, "Fixed.").expect("finished again");

    assert_eq!(results(&w, feature).len(), 2);
}

#[test]
fn only_the_owner_finishes_a_feature_and_no_other_way_takes_its_words() {
    let mut w = world();
    let feature = w.open(LEAD).number;
    for who in [OTHER, "chief"] {
        let (code, words) = refused(w.done(feature, who, "Mine"));
        assert_eq!(code, "not-your-feature", "{who}");
        assert_eq!(
            words,
            format!("T-{feature} is @lead-1's feature: only @lead-1 may finish it")
        );
    }
    // The finish at a word, and the collector's own record, take no words of an owner.
    let finish = w
        .ledger
        .record_finished(w.project, feature, "Taken", (0, 0));
    assert_eq!(refused(finish).0, "own-work");
    let collected = w.ledger.record_result(w.project, feature, "Collected");
    assert_eq!(refused(collected).0, "own-work");
    assert_eq!(w.thread(feature).task.state, "working");
    assert!(results(&w, feature).is_empty());
}
