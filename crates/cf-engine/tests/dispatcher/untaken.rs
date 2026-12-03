//! A message its window has not taken, told once by the pass (T-2542): a launch's brief handed
//! to a Claude Code window that never showed it sat "delivering" for twelve minutes with nothing
//! said to anyone (iym's T-212), and three messages whose windows could not be read sat so for
//! hours after a restart (m-21099, m-21101, m-21156). Whoever gave the task hears it once, with
//! the way on they have; the task's card says it while it lasts; and the pass that skips a
//! participant held by its own work for over a minute says so in the log.

use cf_engine::delivery_text::marker_of;
use cf_engine::testing::{Context, Gate};
use cf_harness::contract::FirstMessage;
use cf_ledger::NewTask;
use serde_json::json;

use crate::fixtures::notes;
use crate::work_in_flight::looks_at;

/// How long the notice waits.
const UNTAKEN_MS: i64 = 5 * 60_000;
/// The arrival window of the test's limits.
const ARRIVAL_MS: i64 = 30_000;

/// A context whose windows are delivered their first message once up.
fn delivered() -> Context {
    let context = Context::new();
    context.adapter.first.set(FirstMessage::Delivered);
    context
}

/// Passes of the dispatcher, each settled.
fn passes(context: &Context, count: usize) {
    for _ in 0..count {
        context.pass().unwrap();
        context.settle();
    }
}

/// Time going by, `ms` of it, a pass every 20 s.
fn wait(context: &Context, ms: i64) {
    let mut left = ms;
    while left > 0 {
        let step = left.min(20_000);
        context.advance(step);
        passes(context, 1);
        left -= step;
    }
}

/// A project with zeus on its staff, T-1's brief given to zeus by `from`, and its window's
/// hand-over of the brief held by the test: the brief is handed over (`handed_at`) and its
/// window's work never ends, as iym's T-212's did.
fn handed_and_held(context: &Context, from: &str) -> (i64, i64, Gate) {
    let project = context.with_staff(&["zeus"]).id;
    let brief = context
        .create_task(
            project,
            NewTask {
                from: from.to_owned(),
                to: Some("zeus".to_owned()),
                body: "Parser".to_owned(),
                ..NewTask::default()
            },
        )
        .message
        .expect("its brief")
        .id;
    let marker = marker_of(brief);
    let taking = context.adapter.deliver_holds.hold(move |args| {
        args[0]["text"]
            .as_str()
            .is_some_and(|text| text.contains(&marker))
    });
    passes(context, 3);
    assert_eq!(context.message(brief).state, "delivering");
    (project, brief, taking)
}

/// A project with zeus on its staff, T-1's brief given to zeus by `from` and handed over once
/// its window was up, its record never showing it; then every look at zeus's window held by the
/// test, so that its steps never end and the passes go on without them, as iym's T-212's did.
fn handed_and_unlooked(context: &Context, from: &str) -> (i64, i64, Gate) {
    let project = context.with_staff(&["zeus"]).id;
    let brief = context
        .create_task(
            project,
            NewTask {
                from: from.to_owned(),
                to: Some("zeus".to_owned()),
                body: "Parser".to_owned(),
                ..NewTask::default()
            },
        )
        .message
        .expect("its brief")
        .id;
    passes(context, 1);
    context.adapter.with("zeus", |agent| agent.arrive = false);
    context.host.set_snapshot(json!({ "screenQuietMs": 5000 }));
    passes(context, 2);
    assert_eq!(context.message(brief).state, "delivering");
    let launch = context.adapter.agent("zeus").launch;
    let looks = context.adapter.observe_holds.hold(looks_at(launch));
    passes(context, 2);
    (project, brief, looks)
}

/// The notes ConsensFlow wrote `handle` of project `project` that hold `words`.
fn told(context: &Context, project: i64, handle: &str, words: &str) -> Vec<String> {
    notes(context, context.id(project, handle))
        .into_iter()
        .filter(|body| body.contains(words))
        .collect()
}

/// The warnings of the log that begin with `words`.
fn logged(context: &Context, words: &str) -> Vec<String> {
    context
        .log
        .warnings
        .borrow()
        .iter()
        .filter(|line| line.starts_with(words))
        .cloned()
        .collect()
}

#[test]
fn a_brief_handed_over_that_its_window_never_shows_is_told_once_to_the_chief_that_gave_it() {
    let context = delivered();
    let (project, brief, taking) = handed_and_unlooked(&context, "chief");
    let zeus = context.message(brief).recipient;
    wait(&context, UNTAKEN_MS - 30_000);
    assert_eq!(
        told(&context, project, "chief", "was handed to"),
        Vec::<String>::new(),
        "not before its time"
    );
    wait(&context, 40_000);
    let said = format!(
        "T-1's brief (m-{brief}) was handed to @{zeus}'s window 5 min ago, and its record has not shown it. If the window shows no work on it, cancel the task with `cf task cancel T-1` and add it again with `cf task add`: it starts in a fresh window."
    );
    assert_eq!(
        told(&context, project, "chief", "was handed to"),
        std::slice::from_ref(&said)
    );
    // Its card says so, on zeus's lane.
    let lane = context.id(project, &zeus);
    assert_eq!(
        context.dispatcher.untaken_on(lane).unwrap(),
        Some(json!({
            "task": 1,
            "words": "its window has not taken its brief in 5 min: Reassign to start it fresh"
        }))
    );
    // Once.
    wait(&context, 10 * 60_000);
    assert_eq!(told(&context, project, "chief", "was handed to"), [said]);
    taking.open();
    context.settle();
    context.close();
}

#[test]
fn a_brief_the_person_gave_is_told_to_them_with_the_reassign_of_its_card() {
    let context = delivered();
    let (project, brief, taking) = handed_and_unlooked(&context, "human");
    let zeus = context.message(brief).recipient;
    wait(&context, UNTAKEN_MS + 20_000);
    assert_eq!(
        told(&context, project, "human", "was handed to"),
        [format!(
            "T-1's brief (m-{brief}) was handed to @{zeus}'s window 5 min ago, and its record has not shown it. If the window shows no work on it, Reassign T-1 from its card: it starts again in a fresh window."
        )]
    );
    taking.open();
    context.settle();
    context.close();
}

#[test]
fn a_pass_that_skips_a_participant_its_own_work_has_held_for_a_minute_says_so_once() {
    let context = delivered();
    let (_, brief, taking) = handed_and_held(&context, "chief");
    let zeus = context.message(brief).recipient;
    wait(&context, 40_000);
    assert_eq!(logged(&context, "a pass skipped"), Vec::<String>::new());
    wait(&context, 40_000);
    let lines = logged(&context, "a pass skipped");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].starts_with(&format!(
            "a pass skipped @{zeus}: its launch or delivery has held it for "
        )) && lines[0].ends_with(&format!(" s (m-{brief} on its way)")),
        "{lines:?}"
    );
    wait(&context, 2 * 60_000);
    assert_eq!(logged(&context, "a pass skipped").len(), 1, "once");
    taking.open();
    context.settle();
    context.close();
}

#[test]
fn a_message_whose_window_cannot_be_read_for_five_minutes_is_told_once() {
    let context = Context::new();
    let project = context.with_staff(&["zeus"]);
    context.pass().unwrap();
    context.adapter.with("chief", |agent| agent.arrive = false);
    let note = context.note(project.id, "zeus", "chief", "hello");
    context.pass().unwrap();
    assert_eq!(context.message(note.id).state, "delivering");
    // The pane host answers none of the reads of the chief's window, as after the restart.
    context
        .host
        .set_snapshot(json!({ "ok": false, "error": "deadline" }));
    for _ in 0..16 {
        context.advance(ARRIVAL_MS + 1_000);
        context.pass().unwrap();
    }
    assert_eq!(context.message(note.id).state, "delivering");
    // The note waits for the chief's own window: the human is told.
    let id = note.id;
    assert_eq!(
        told(&context, project.id, "human", "has waited"),
        [format!(
            "m-{id} to @chief has waited 5 min since its window could first not be read, and its record has not shown it. Look at the window."
        )]
    );
    for _ in 0..12 {
        context.advance(ARRIVAL_MS + 1_000);
        context.pass().unwrap();
    }
    assert_eq!(told(&context, project.id, "human", "has waited").len(), 1);
}

#[test]
fn a_brief_its_window_takes_in_time_or_whose_task_the_person_paused_is_told_of_by_nobody() {
    // In time: the record shows it.
    let context = delivered();
    let project = context.with_staff(&["zeus"]).id;
    let brief = context.give(project, "zeus", "Parser").message.unwrap().id;
    passes(&context, 3);
    wait(&context, 2 * UNTAKEN_MS);
    assert_eq!(context.message(brief).state, "delivered");
    assert!(told(&context, project, "chief", "was handed to").is_empty());
    assert!(told(&context, project, "human", "was handed to").is_empty());
    context.close();

    // Paused by the person while its window's looks hold.
    let context = delivered();
    let (project, _, taking) = handed_and_unlooked(&context, "chief");
    context
        .ledger
        .borrow_mut()
        .pause_task(project, 1, None, Some("the human paused it"))
        .unwrap();
    wait(&context, 2 * UNTAKEN_MS);
    assert!(told(&context, project, "chief", "was handed to").is_empty());
    assert!(told(&context, project, "human", "was handed to").is_empty());
    taking.open();
    context.settle();
    context.close();
}
