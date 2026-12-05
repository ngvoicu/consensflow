//! The engine's notices with a lead in the project (the leads design, section 3; step 5 of the
//! build): each goes to the task's decider, and the chief hears none of a lead's. With no lead
//! every one is as `no_lead.rs`, `unproven.rs`, `resume.rs` and `nothing_to_stop.rs` have it.

use std::rc::Rc;

use cf_engine::delivery_text::marker_of;
use cf_engine::testing::Context;
use cf_harness::contract::Over;
use cf_harness::records::Role;
use cf_ledger::{NewLead, NewNote, NewTask};
use serde_json::json;

/// The kit's arrival window, and a moment past it.
const PAST_ARRIVAL: i64 = 31_000;

const COULDNT: &str = "'s arrival couldn't be proven from the record; it was not pasted again.";

/// A lead of the project, made as the ledger alone makes one until the page's step.
fn with_a_lead(context: &Context, project: i64) -> String {
    context
        .ledger
        .borrow_mut()
        .add_lead(
            project,
            &NewLead {
                harness: "claude-code".into(),
                model: None,
                effort: None,
                model_name: None,
                scope: "the site".into(),
                own_hands: false,
            },
        )
        .expect("a lead")
        .handle
}

fn gives(context: &Context, project: i64, from: &str, to: &str, body: &str) -> i64 {
    context
        .create_task(
            project,
            NewTask {
                from: from.to_owned(),
                to: Some(to.to_owned()),
                body: body.to_owned(),
                ..NewTask::default()
            },
        )
        .task
        .number
}

/// A task `from` gave the standard workers.
fn gives_by_tier(context: &Context, project: i64, from: &str, body: &str) -> i64 {
    // A lead's task that changes files goes under a feature of its own.
    let feature = from.starts_with("lead-").then(|| {
        context
            .ledger
            .borrow_mut()
            .open_feature(
                project,
                &cf_ledger::NewFeature {
                    owner: from.to_owned(),
                    requester: from.to_owned(),
                    brief: "Parser".to_owned(),
                    // The kit's project is no repository: its features have no copy.
                    no_copy_because: Some(
                        "the project's folder is no git repository's root".to_owned(),
                    ),
                    ..cf_ledger::NewFeature::default()
                },
            )
            .expect("its feature")
            .number
    });
    context
        .create_task(
            project,
            NewTask {
                feature,
                from: from.to_owned(),
                pool: Some("worker".to_owned()),
                tier: Some("standard".to_owned()),
                body: body.to_owned(),
                ..NewTask::default()
            },
        )
        .task
        .number
}

/// What ConsensFlow itself said to `handle`: the notes with no sender, oldest first.
fn told(context: &Context, project: i64, handle: &str, words: &str) -> Vec<String> {
    let mut said: Vec<_> = context
        .inbox(context.id(project, handle))
        .into_iter()
        .filter(|message| message.sender.is_none() && message.kind == "note")
        .collect();
    said.sort_by_key(|message| message.id);
    said.into_iter()
        .map(|message| message.body)
        .filter(|body| body.contains(words))
        .collect()
}

/// The window of `handle` shows nothing it is pasted, and a user item quotes message `id`'s
/// header after the hand-over, so the proof of its arrival cannot be made.
fn arrives_unproven(context: &Context, handle: &str, id: i64) {
    context.pass().unwrap();
    assert_eq!(context.message(id).state, "delivering");
    let words = format!("Why is \"{}· note from @x]\" still queued?", marker_of(id));
    let said = context.adapter.item(Role::User, &words);
    context.adapter.with(handle, |agent| agent.items.push(said));
    context.advance(PAST_ARRIVAL);
    context.pass().unwrap();
    context.pass().unwrap();
    assert_eq!(context.message(id).receipt["unproven"], json!(true));
}

/// A project with a lead whose window is open and at rest, taking nothing it is pasted.
fn lead_whose_window_takes_nothing(context: &Context) -> (i64, String) {
    let project = context.with_staff(&["zeus"]);
    let lead = with_a_lead(context, project.id);
    // A first note opens the lead's window, as any message does.
    context.note_from_consensflow(project.id, &lead, "Hello");
    context.pass().unwrap();
    context.pass().unwrap();
    context.adapter.with(&lead, |agent| {
        agent.arrive = false;
        agent.settled = true;
    });
    (project.id, lead)
}

#[test]
fn a_note_to_a_lead_with_no_task_that_arrived_unproven_tells_the_lead_once_and_no_one_else() {
    let context = Context::new();
    let (project, lead) = lead_whose_window_takes_nothing(&context);
    let note = context.note_from_consensflow(project, &lead, "Lost");
    arrives_unproven(&context, &lead, note.id);
    assert_eq!(
        told(&context, project, &lead, COULDNT),
        [format!(
            "m-{id}{COULDNT} @{lead} can read it with `cf inbox read m-{id}`.",
            id = note.id
        )]
    );
    assert!(told(&context, project, "chief", COULDNT).is_empty());
    assert!(told(&context, project, "human", COULDNT).is_empty());
}

#[test]
fn a_result_to_a_lead_that_arrived_unproven_tells_the_lead_once_and_not_the_chief() {
    let context = Context::new();
    let (project, lead) = lead_whose_window_takes_nothing(&context);
    let number = gives(&context, project, &lead, "zeus", "Parser");
    context.pass().unwrap();
    context.pass().unwrap();
    context.adapter.answer("zeus", "Parsed");
    context.pass().unwrap();
    let result = context
        .task(project, number)
        .messages
        .iter()
        .find(|message| message.kind == "result")
        .expect("a result")
        .id;
    arrives_unproven(&context, &lead, result);
    assert_eq!(
        told(&context, project, &lead, COULDNT),
        [format!(
            "m-{result}{COULDNT} @{lead} can read it with `cf inbox read m-{result}`."
        )]
    );
    assert!(told(&context, project, "chief", COULDNT).is_empty());
}

#[test]
fn a_features_brief_the_chief_sent_a_lead_that_arrived_unproven_tells_the_chief_then_the_lead() {
    let context = Context::new();
    let (project, lead) = lead_whose_window_takes_nothing(&context);
    let number = gives(&context, project, "chief", &lead, "Ship the site");
    let brief = context.task(project, number).messages[0].id;
    arrives_unproven(&context, &lead, brief);
    let chief = told(&context, project, "chief", COULDNT);
    assert_eq!(
        chief,
        [format!(
            "m-{brief}{COULDNT} @{lead} can read it with `cf inbox read m-{brief}`."
        )]
    );
    assert_eq!(
        told(
            &context,
            project,
            &lead,
            "'s arrival couldn't be proven from your window's record"
        )
        .len(),
        1
    );
}

#[test]
fn a_members_note_on_a_leads_task_that_arrived_unproven_tells_the_lead_then_the_member() {
    let context = Context::new();
    let (project, lead) = lead_whose_window_takes_nothing(&context);
    let number = gives(&context, project, &lead, "zeus", "Parser");
    context.pass().unwrap();
    context.pass().unwrap();
    let session = context.task(project, number).messages[0].recipient.clone();
    context.adapter.with("zeus", |agent| {
        agent.settled = true;
        agent.arrive = false;
    });
    let note = context
        .ledger
        .borrow_mut()
        .note(
            project,
            &NewNote {
                from: Some(lead.clone()),
                to: session.clone(),
                body: "Mind the tests".to_owned(),
                task: Some(number),
            },
        )
        .expect("a note");
    arrives_unproven(&context, "zeus", note.id);
    assert_eq!(told(&context, project, &lead, COULDNT).len(), 1);
    assert!(told(&context, project, "chief", COULDNT).is_empty());
    assert_eq!(
        told(&context, project, &session, "couldn't be proven").len(),
        1
    );
}

/// The member's window cannot open at the Resume.
fn resume_that_fails_for(context: &Context, project: i64, session: &str) {
    context.adapter.with(session, |agent| agent.settled = true);
    context.close_project(project).unwrap();
    let failed = session.to_owned();
    *context.adapter.prepare.borrow_mut() = Some(Rc::new(move |launch| {
        if launch["participant"]["handle"] == failed {
            Err("failed".into())
        } else {
            Ok(())
        }
    }));
    context.resume_project(project).unwrap();
}

#[test]
fn a_resume_that_fails_for_a_leads_task_tells_the_lead_alone() {
    let context = Context::new();
    let project = context.with_staff(&["zeus"]).id;
    let lead = with_a_lead(&context, project);
    let number = gives_by_tier(&context, project, &lead, "Parser");
    context.pass().unwrap();
    context.pass().unwrap();
    let session = context
        .task(project, number)
        .task
        .assignee
        .expect("a session");
    resume_that_fails_for(&context, project, &session);
    assert_eq!(context.task(project, number).task.state, "paused");
    let words = format!("@{session}'s window could not be opened");
    assert_eq!(told(&context, project, &lead, &words).len(), 1);
    assert!(
        told(&context, project, "chief", &words).is_empty(),
        "{:?}",
        told(&context, project, "chief", &words)
    );
}

/// A lead's task at work in zeus's window, paused by the lead and resumed while the turn
/// ignores the rounds, so the resume's words wait after its stop is paid.
fn resume_words_wait(context: &Context, from: &str, project: i64) {
    let number = gives(context, project, from, "zeus", "Parser");
    context.pass().unwrap();
    context.pass().unwrap();
    assert_eq!(context.task(project, number).task.state, "working");
    context.adapter.busy("zeus");
    context
        .ledger
        .borrow_mut()
        .pause_task(project, number, Some(from), None)
        .expect("paused");
    context
        .ledger
        .borrow_mut()
        .resume_task(project, number, Some(from), "Go on with the parser")
        .expect("resumed");
    for _ in 0..4 {
        context.pass().unwrap();
        context.advance(3_100);
    }
    context.advance(120_000);
    context.pass().unwrap();
    context
        .adapter
        .with("zeus", |agent| agent.over = Over::Held);
    context.pass().unwrap();
    context.advance(120_000);
    context.pass().unwrap();
}

#[test]
fn resume_words_that_wait_on_a_leads_task_are_told_to_the_lead_and_not_the_chief() {
    for requester in ["lead", "human"] {
        let context = Context::new();
        let project = context.with_staff(&["zeus"]).id;
        let lead = with_a_lead(&context, project);
        let from = if requester == "lead" {
            lead.clone()
        } else {
            "human".to_owned()
        };
        resume_words_wait(&context, &from, project);
        let waiting = "resume words";
        let (decider, other) = if requester == "lead" {
            (lead.as_str(), "chief")
        } else {
            ("chief", lead.as_str())
        };
        assert_eq!(
            told(&context, project, decider, waiting).len(),
            1,
            "{requester}"
        );
        assert!(
            told(&context, project, other, waiting).is_empty(),
            "{requester}"
        );
    }
}

#[test]
fn a_question_on_a_leads_task_is_reminded_to_the_lead_whoever_else_speaks_of_the_task() {
    let context = Context::new();
    let project = context.with_staff(&["zeus"]).id;
    let lead = with_a_lead(&context, project);
    let number = gives(&context, project, &lead, "zeus", "Parser");
    context.pass().unwrap();
    context.pass().unwrap();
    let session = context.task(project, number).messages[0].recipient.clone();
    context.adapter.answer("zeus", "Should I stop here?");
    context.pass().unwrap();
    context.pass().unwrap();
    context.pass().unwrap();
    context
        .ledger
        .borrow_mut()
        .note(
            project,
            &NewNote {
                from: Some("chief".to_owned()),
                to: session,
                body: "I saw it".to_owned(),
                task: Some(number),
            },
        )
        .expect("a note");
    context.advance(30 * 60_000);
    context.pass().unwrap();
    assert_eq!(told(&context, project, &lead, "has waited").len(), 1);
    assert!(told(&context, project, "chief", "has waited").is_empty());
}

#[test]
fn a_leads_failed_turn_tells_the_human() {
    let context = Context::new();
    let (project, lead) = lead_whose_window_takes_nothing(&context);
    context.adapter.with(&lead, |agent| {
        agent.arrive = true;
        agent.settled = true;
    });
    context.note_from_consensflow(project, &lead, "Look");
    context.pass().unwrap();
    context.adapter.with(&lead, |agent| {
        agent.failed = true;
        agent.failure = Some("the model is busy".to_owned());
        agent.settled = true;
    });
    context.adapter.answer(&lead, "");
    context.pass().unwrap();
    context.pass().unwrap();
    let said = told(&context, project, "human", &lead);
    assert_eq!(said.len(), 1, "{said:?}");
}

/// T-n, the lead's, becomes the chief's, as a transfer or a hand-over called off leaves it.
/// Written through the open ledger: its run, and so its windows' questions, stay as they are.
fn is_the_chiefs_now(context: &Context) {
    context
        .ledger
        .borrow()
        .sqlite()
        .execute(
            "UPDATE task SET requester_id = (SELECT id FROM participant WHERE handle = 'chief')",
            [],
        )
        .expect("the chief's now");
}

/// An open question the lead holds stays its to answer, though the task is no longer its to
/// decide: its reminder offers no move on it.
#[test]
fn a_reminder_to_a_lead_that_no_longer_decides_the_task_offers_no_move_on_it() {
    let context = Context::new();
    let project = context.with_staff(&["zeus"]).id;
    let lead = with_a_lead(&context, project);
    let number = gives(&context, project, &lead, "zeus", "Parser");
    context.pass().unwrap();
    context.pass().unwrap();
    context.adapter.answer("zeus", "Should I stop here?");
    for _ in 0..3 {
        context.pass().unwrap();
    }
    is_the_chiefs_now(&context);
    context.advance(30 * 60_000);
    context.pass().unwrap();
    let said = told(&context, project, &lead, "has waited");
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].contains(&format!("T-{number} is @chief's to decide")),
        "{}",
        said[0]
    );
    for offered in ["cf tell", "cf task finish"] {
        assert!(!said[0].contains(offered), "{offered}: {}", said[0]);
    }
}

/// A closed question's reminders go to the task's decider of the day, never to the lead that
/// can act on it no more.
#[test]
fn a_closed_questions_reminder_goes_to_the_tasks_decider_of_the_day() {
    let context = Context::new();
    let project = context.with_staff(&["zeus"]).id;
    let lead = with_a_lead(&context, project);
    let number = gives(&context, project, &lead, "zeus", "Parser");
    context.pass().unwrap();
    context.pass().unwrap();
    context.adapter.answer("zeus", "Should I stop here?");
    for _ in 0..3 {
        context.pass().unwrap();
    }
    is_the_chiefs_now(&context);
    context.close_project(project).unwrap();
    context.resume_project(project).unwrap();
    for _ in 0..3 {
        context.pass().unwrap();
    }
    // The chief first hears the lead roster news. Finish that turn so the closed-question
    // note can arrive and start its reminder clock.
    context.adapter.answer("chief", "Read.");
    for _ in 0..3 {
        context.pass().unwrap();
    }
    let note = context
        .inbox(context.id(project, "chief"))
        .into_iter()
        .find(|message| {
            message.kind == "note" && message.body.contains(&format!("on T-{number} closed when"))
        })
        .expect("the chief's closed-question note");
    assert!(note.delivered_at.is_some(), "the chief received the note");
    context.advance(30 * 60_000);
    context.pass().unwrap();
    let said = told(&context, project, "chief", "has waited");
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].contains(&format!("cf tell T-{number}")),
        "{}",
        said[0]
    );
    assert!(told(&context, project, &lead, "has waited").is_empty());
}
