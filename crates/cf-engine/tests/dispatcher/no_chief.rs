//! A project its leads coordinate with no chief (leads step 23a): it opens, closes and resumes
//! with each lead's window once and no chief's; the chief's own moves are refused; what the
//! chief would hear of no task's giver goes to the person, once; and a chief the person adds
//! is launched once, with the leads' windows untouched.

use std::rc::Rc;

use cf_engine::testing::Context;
use cf_engine::{SwitchTo, SwitchWhen};
use cf_ledger::{NewChief, NewTask};
use serde_json::{json, Value};

use crate::fixtures::notes;

fn passes(context: &Context, count: usize) {
    for _ in 0..count {
        context.pass().unwrap();
    }
}

/// A project of two leads, lead-1 and lead-2, and zeus, with no chief.
fn leads_only(context: &Context) -> i64 {
    context
        .open_project(json!({
            "directory": "/work/app",
            "name": "app",
            "leads": [
                { "harness": "claude-code", "model": "claude-opus-5", "scope": "the site", "ownHands": false },
                { "harness": "claude-code", "model": "claude-sonnet-5", "scope": "the api", "ownHands": false },
            ],
            "staff": [{ "agent": "zeus", "harness": "claude-code", "roles": ["worker"], "tier": "standard" }],
        }))
        .unwrap()
        .expect("the project")
        .id
}

/// The handles of the launches prepared from the `from`th on.
fn launched(context: &Context, from: usize) -> Vec<String> {
    context.adapter.prepared()[from..]
        .iter()
        .map(|launch| launch["participant"]["handle"].as_str().unwrap().to_owned())
        .collect()
}

fn chief() -> NewChief {
    NewChief {
        harness: "claude-code".into(),
        model: Some("claude-opus-5".into()),
        effort: None,
        model_name: None,
    }
}

fn told(context: &Context, project: i64, handle: &str, words: &str) -> Vec<String> {
    notes(context, context.id(project, handle))
        .into_iter()
        .filter(|body| body.contains(words))
        .collect()
}

#[test]
fn a_project_of_leads_opens_closes_and_resumes_each_lead_once_and_no_chief() {
    let context = Context::new();
    let project = leads_only(&context);
    passes(&context, 6);
    assert_eq!(launched(&context, 0), ["lead-1", "lead-2"]);
    assert!(context
        .project(project)
        .participants
        .iter()
        .all(|p| p.role != "chief"));
    context.adapter.answer("lead-1", "Ready.");
    context.adapter.answer("lead-2", "Ready.");
    passes(&context, 4);
    let before = context.adapter.prepared().len();
    context.close_project(project).unwrap();
    context.resume_project(project).unwrap();
    passes(&context, 6);
    assert_eq!(launched(&context, before), ["lead-1", "lead-2"]);
    // A restart and a Resume open them once again, and nothing else.
    context.adapter.answer("lead-1", "Ready.");
    context.adapter.answer("lead-2", "Ready.");
    passes(&context, 4);
    context.close_project(project).unwrap();
    context.ledger.borrow_mut().suspend_for_restart().unwrap();
    let restarted = context.make();
    restarted.settle_after_restart().unwrap();
    let before = context.adapter.prepared().len();
    restarted.resume_project(project).unwrap();
    for _ in 0..6 {
        restarted.pass().unwrap();
    }
    assert_eq!(launched(&context, before), ["lead-1", "lead-2"]);
}

#[test]
fn a_chief_named_without_a_model_is_refused_and_nothing_is_made() {
    let context = Context::new();
    let refused = context
        .open_project(json!({
            "directory": "/work/app",
            "name": "app",
            "chief": { "harness": "claude-code" },
            "leads": [{ "harness": "codex", "model": "gpt-5", "scope": "the api", "ownHands": false }],
            "staff": [],
        }))
        .unwrap_err();
    assert_eq!(refused.refusal().code, "no-chief-model", "{refused}");
    assert!(context.ledger.borrow().projects().unwrap().is_empty());
    assert!(context.adapter.prepared().is_empty());
}

#[test]
fn the_chiefs_own_moves_are_refused_with_no_chief() {
    let context = Context::new();
    let project = leads_only(&context);
    passes(&context, 4);
    let refused = context.reopen_chief(project).unwrap_err();
    assert_eq!(
        (refused.refusal().code, refused.to_string()),
        ("no-chief", format!("no chief in project {project}"))
    );
    let refused = context
        .switch_chief(
            project,
            SwitchTo {
                harness: "claude-code".into(),
                model: "claude-opus-5".into(),
                effort: None,
                model_name: None,
            },
            SwitchWhen::Now,
            false,
        )
        .unwrap_err();
    assert_eq!(
        (refused.refusal().code, refused.to_string()),
        ("no-chief", format!("no chief in project {project}"))
    );
}

#[test]
fn a_chief_added_to_an_open_project_is_launched_once_as_the_chief_and_no_lead_moves() {
    let context = Context::new();
    let project = leads_only(&context);
    passes(&context, 6);
    context.adapter.answer("lead-1", "Ready.");
    context.adapter.answer("lead-2", "Ready.");
    passes(&context, 4);
    let lead_panes: Vec<_> = ["lead-1", "lead-2"]
        .map(|lead| context.dispatcher.pane(context.id(project, lead)))
        .to_vec();
    let before = context.adapter.prepared().len();
    let added = context.add_chief(project, chief(), None).unwrap();
    assert_eq!(
        (added.handle.as_str(), added.role.as_str()),
        ("chief", "chief")
    );
    passes(&context, 6);
    let new: Vec<Value> = context.adapter.prepared()[before..].to_vec();
    assert_eq!(launched(&context, before), ["chief"], "{new:?}");
    assert_eq!(new[0]["role"], "chief");
    // Each lead hears of its chief once, at rest, by its role's news.
    let leads = ["lead-1", "lead-2"].map(|lead| context.id(project, lead));
    let news = |context: &Context| {
        leads.map(|lead| context.ledger.borrow().role_notes_to(lead).unwrap().len())
    };
    assert_eq!(news(&context), [1, 1]);
    context.adapter.answer("chief", "Ready.");
    passes(&context, 6);
    assert_eq!(news(&context), [1, 1], "told once");
    assert_eq!(
        ["lead-1", "lead-2"]
            .map(|lead| context.dispatcher.pane(context.id(project, lead)))
            .to_vec(),
        lead_panes,
        "the leads' windows stay"
    );
    // A second is refused and launches nothing.
    let before = context.adapter.prepared().len();
    let refused = context.add_chief(project, chief(), None).unwrap_err();
    assert_eq!(refused.refusal().code, "chief-exists");
    let mut bad = chief();
    bad.model = None;
    assert_eq!(
        context
            .add_chief(project, bad, None)
            .unwrap_err()
            .refusal()
            .code,
        "no-chief-model"
    );
    passes(&context, 4);
    assert_eq!(context.adapter.prepared().len(), before);
}

#[test]
fn a_chief_added_to_a_closed_project_is_launched_by_its_resume_once() {
    let context = Context::new();
    let project = leads_only(&context);
    passes(&context, 6);
    context.adapter.answer("lead-1", "Ready.");
    context.adapter.answer("lead-2", "Ready.");
    passes(&context, 4);
    context.close_project(project).unwrap();
    let before = context.adapter.prepared().len();
    context.add_chief(project, chief(), Some(true)).unwrap();
    passes(&context, 4);
    assert_eq!(launched(&context, before), Vec::<String>::new());
    context.resume_project(project).unwrap();
    passes(&context, 6);
    assert_eq!(launched(&context, before), ["chief", "lead-1", "lead-2"]);
    let chief = &context.adapter.prepared()[before];
    assert!(
        chief["instructions"]
            .as_str()
            .unwrap()
            .ends_with(" own hands"),
        "its own hands, said with it: {chief}"
    );
}

/// A human's T-1 at work in zeus's window, and the Resume that cannot open it again: the
/// person, its giver and its decider, hears it once.
#[test]
fn a_resume_that_fails_for_the_persons_task_tells_the_person_once() {
    let context = Context::new();
    let project = leads_only(&context);
    let number = context
        .create_task(
            project,
            NewTask {
                from: "human".into(),
                pool: Some("worker".into()),
                tier: Some("standard".into()),
                body: "Parser".into(),
                ..NewTask::default()
            },
        )
        .task
        .number;
    passes(&context, 4);
    let session = context
        .task(project, number)
        .task
        .assignee
        .expect("a session");
    context.adapter.with(&session, |agent| agent.settled = true);
    context.close_project(project).unwrap();
    let failed = session.clone();
    *context.adapter.prepare.borrow_mut() = Some(Rc::new(move |launch| {
        if launch["participant"]["handle"] == failed {
            Err("failed".into())
        } else {
            Ok(())
        }
    }));
    context.resume_project(project).unwrap();
    assert_eq!(context.task(project, number).task.state, "paused");
    let words = format!("@{session}'s window could not be opened");
    assert_eq!(told(&context, project, "human", &words).len(), 1);
}

/// The member's window, as the test agent was given it.
fn saw(context: &Context, handle: &str) -> String {
    let items = context.adapter.agent(handle).items;
    let texts: Vec<&str> = items.iter().map(|item| &*item.text).collect();
    texts.join("\n")
}

fn asks_the_person(context: &Context, project: i64, session: &str, words: &str) -> i64 {
    context
        .ledger
        .borrow_mut()
        .ask_to(
            project,
            &cf_ledger::NewQuestion {
                from: Some(session.to_owned()),
                body: Some(words.to_owned()),
                ..cf_ledger::NewQuestion::default()
            },
            &cf_ledger::QuestionTo::TaskGiver,
        )
        .expect("asked")
        .id
}

/// Review T-2615, 4: the person's answer, given by `Ledger::answer` as the page gives it, is
/// pasted into the member's window that asked, read whole there, and its task works again; and
/// once that task is accepted, the person's answer to a question with no task reaches the same
/// window.
#[test]
fn the_persons_answer_reaches_the_members_window_on_its_task_and_with_no_task() {
    let context = Context::new();
    let project = leads_only(&context);
    let number = context
        .create_task(
            project,
            NewTask {
                from: "human".into(),
                pool: Some("worker".into()),
                tier: Some("standard".into()),
                body: "Parser".into(),
                ..NewTask::default()
            },
        )
        .task
        .number;
    passes(&context, 2);
    let session = context
        .task(project, number)
        .task
        .assignee
        .expect("a session");
    let human = context.id(project, "human");
    // The turn ends on a question: it is the person's, as its task is, and the task waits.
    context.adapter.answer(
        "zeus",
        "Should I continue with the live runs, or stop here so you can review the findings first?",
    );
    passes(&context, 2);
    assert_eq!(context.task(project, number).task.state, "waiting");
    let question = context
        .inbox(human)
        .into_iter()
        .find(|m| m.kind == "question")
        .expect("the person's question")
        .id;
    let answer = context
        .ledger
        .borrow_mut()
        .answer(question, human, Some(&json!("ANSI.")), None)
        .expect("the person answers")
        .id;
    passes(&context, 3);
    assert!(
        saw(&context, "zeus").contains(&format!("· T-{number} · answer from @human]\nANSI.")),
        "{}",
        saw(&context, "zeus")
    );
    assert!(
        matches!(context.message(answer).state.as_str(), "delivered" | "read"),
        "{}",
        context.message(answer).state
    );
    assert_eq!(context.task(project, number).task.state, "working");

    // The task's result, the person's accept, and a question with no task from the same window.
    context.adapter.answer("zeus", "Parsed, in ANSI.");
    passes(&context, 2);
    assert_eq!(context.task(project, number).task.state, "done");
    context
        .ledger
        .borrow_mut()
        .accept_task(project, number, "human")
        .expect("accepted");
    passes(&context, 2);
    let taskless = asks_the_person(&context, project, &session, "Anything else?");
    let asked = context.message(taskless);
    assert_eq!(
        (asked.recipient.as_str(), asked.task_number),
        ("human", None)
    );
    let answer = context
        .ledger
        .borrow_mut()
        .answer(taskless, human, Some(&json!("Nothing else.")), None)
        .expect("the person answers")
        .id;
    passes(&context, 3);
    assert!(
        saw(&context, "zeus").contains("answer from @human]\nNothing else."),
        "{}",
        saw(&context, "zeus")
    );
    assert!(
        matches!(context.message(answer).state.as_str(), "delivered" | "read"),
        "{}",
        context.message(answer).state
    );
}

/// Review T-2615, 4: with no chief, each lead's window goes on its own: a note reaches an idle
/// lead while the other is at work, and one lead's window that exits leaves the other's and the
/// project up.
#[test]
fn an_idle_lead_takes_its_note_beside_a_busy_one_and_one_leads_exit_leaves_the_rest_up() {
    let context = Context::new();
    let project = leads_only(&context);
    passes(&context, 6);
    context.adapter.answer("lead-1", "Ready.");
    context.adapter.answer("lead-2", "Ready.");
    passes(&context, 4);
    // lead-1 is at work on the person's words, and stays so.
    let busy = context.note(project, "human", "lead-1", "Plan the site.");
    passes(&context, 3);
    assert!(
        matches!(
            context.message(busy.id).state.as_str(),
            "delivered" | "read"
        ),
        "{}",
        context.message(busy.id).state
    );
    let idle = context.note(project, "human", "lead-2", "Plan the api.");
    passes(&context, 3);
    assert!(
        matches!(
            context.message(idle.id).state.as_str(),
            "delivered" | "read"
        ),
        "an idle lead takes its note beside a busy one: {}",
        context.message(idle.id).state
    );
    context.adapter.answer("lead-2", "Planned.");
    passes(&context, 3);
    let lead_2 = context.id(project, "lead-2");
    let pane = context.dispatcher.pane(lead_2);
    assert!(pane.is_some());
    context.exit("lead-1");
    passes(&context, 4);
    assert_eq!(
        context.project(project).state,
        "open",
        "the project stays up"
    );
    assert_eq!(
        context.dispatcher.pane(lead_2),
        pane,
        "lead-2's window stays"
    );
    let after = context.note(project, "human", "lead-2", "And the reports.");
    passes(&context, 3);
    assert!(
        matches!(
            context.message(after.id).state.as_str(),
            "delivered" | "read"
        ),
        "{}",
        context.message(after.id).state
    );
}

/// Review T-2615, 5: a project opened with a chief and leads launches each coordinator as the
/// person asked for it: a first window of the chief's that goes before it is seen up is tried
/// again, as a lead's is, and never taken for a seat the person closed.
#[test]
fn a_new_projects_chief_beside_leads_whose_first_window_goes_before_up_is_tried_again() {
    for handle in ["chief", "lead-1"] {
        let context = Context::new();
        let project = context
            .open_project(json!({
                "directory": "/work/app",
                "name": "app",
                "chief": { "harness": "claude-code", "model": "claude-opus-5" },
                "leads": [
                    { "harness": "claude-code", "model": "claude-sonnet-5", "scope": "the site", "ownHands": false },
                ],
                "staff": [{ "agent": "zeus", "harness": "claude-code", "roles": ["worker"], "tier": "standard" }],
            }))
            .unwrap()
            .expect("the project")
            .id;
        context.settle();
        let id = context.id(project, handle);
        assert!(context.dispatcher.pane(id).is_some(), "{handle}");
        context.exit(handle);
        assert!(context.dispatcher.pane(id).is_none(), "{handle}");
        context.advance(5_000);
        passes(&context, 4);
        assert!(
            context.dispatcher.pane(id).is_some(),
            "{handle}: tried again"
        );
        assert!(
            told(&context, project, "human", "could not start").len() == 1,
            "{handle}: {:?}",
            notes(&context, context.id(project, "human"))
        );
    }
}
