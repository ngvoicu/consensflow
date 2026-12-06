//! A question of fact in a member's window (the leads design, section 8; step 11a of the build):
//! a coordinator that does not decide T-1 asks its window (`cf ask T-1 "…"`). It goes in at the
//! window's rest, while T-1 is at work, waiting or paused; the window answers it with `cf answer`,
//! and the turn it began is never the task's result, report, question or earlier turn. A fact
//! that can no longer reach the window it was asked of is cancelled, its asker told, and nothing
//! is launched for it.

use std::rc::Rc;

use cf_engine::testing::Context;
use cf_harness::records::Role;
use cf_ledger::{NewLead, NewTask};
use cf_proto::ledger::MessageView;

const FACT: &str = "Which branch did you start from?";
/// Over the 500 characters an earlier turn must be to be joined to a result.
const REPLY: &str = "FACT-REPLY: I started from main at 3120ea7 and made no other branch. FACT-REPLY: I started from main at 3120ea7 and made no other branch. FACT-REPLY: I started from main at 3120ea7 and made no other branch. FACT-REPLY: I started from main at 3120ea7 and made no other branch. FACT-REPLY: I started from main at 3120ea7 and made no other branch. FACT-REPLY: I started from main at 3120ea7 and made no other branch. FACT-REPLY: I started from main at 3120ea7 and made no other branch. FACT-REPLY: I started from main at 3120ea7 and made no other branch. FACT-REPLY: I started from main at 3120ea7 and made no other branch. FACT-REPLY: I started from main at 3120ea7 and made no other branch.";
const RESULT: &str = "The parser is done: 12 tests pass.";

/// The write-up of the turn the job held, over the 500 characters an earlier turn must be.
const WRITE_UP: &str = "# The parser is built\n\nThe grammar v2 parser is written and its unit tests run in the background: the lexer, the precedence table and the error recovery are in, and the fixtures of the old parser pass unchanged. What is left is the integration run, which takes a few minutes, and the notes for the changelog. Nothing else is open, the tree holds no stray files, and the branch is ready to be looked at once the run ends. The tests were started with the project's own runner, so their result is in its output file.";

/// A project with zeus and lead-1, and T-1 the chief gave zeus, at work: the project's id.
fn at_work(context: &Context) -> i64 {
    let project = context.with_staff(&["zeus"]);
    context
        .ledger
        .borrow_mut()
        .add_lead(
            project.id,
            &NewLead {
                harness: "claude-code".into(),
                model: None,
                effort: None,
                model_name: None,
                scope: "the site".into(),
                own_hands: false,
            },
        )
        .expect("a lead");
    context.pass().unwrap();
    context.create_task(
        project.id,
        NewTask {
            from: "chief".into(),
            to: Some("zeus".into()),
            body: "Parser".into(),
            ..NewTask::default()
        },
    );
    context.pass().unwrap();
    context.pass().unwrap();
    assert_eq!(context.task(project.id, 1).task.state, "working");
    project.id
}

/// Lead-1 asks T-1's window a question of fact, the window as the engine holds it now.
fn ask_fact(context: &Context, project: i64) -> MessageView {
    let engine = Rc::clone(&context.dispatcher);
    let lead = context.id(project, "lead-1");
    context
        .ledger
        .borrow_mut()
        .ask_fact(project, lead, 1, FACT, &|participant, number| {
            engine.fact_window(participant, number)
        })
        .expect("the fact is taken")
}

/// The window answers the fact: `cf answer` in a tool, then words of its own, and its turn ends.
fn answers_the_fact(context: &Context, project: i64, fact: &MessageView) {
    let worker = context.id(project, "zeus");
    let answer = context
        .ledger
        .borrow_mut()
        .answer(fact.id, worker, Some(&serde_json::json!(REPLY)), None)
        .expect("answered");
    let tool = context
        .adapter
        .item(Role::Tool, &format!("m-{} answered @lead-1.", answer.id));
    context.adapter.with("zeus", |agent| agent.items.push(tool));
    context.adapter.answer("zeus", REPLY);
}

/// Whether the window's record holds the fact's paste, with its words and how to answer it.
fn pasted(context: &Context, fact: &MessageView) -> bool {
    context.adapter.agent("zeus").items.iter().any(|item| {
        item.role == Role::User
            && item.text.contains(&format!("m-{} ", fact.id))
            && item.text.contains(FACT)
            && item
                .text
                .contains("A question of fact from @lead-1, who reads the project's evidence.")
            && item.text.contains(&format!("answer m-{} \"…\"", fact.id))
    })
}

fn results(context: &Context, project: i64) -> Vec<(String, String)> {
    context
        .task(project, 1)
        .messages
        .into_iter()
        .filter(|message| message.kind == "result")
        .map(|message| (message.recipient, message.body))
        .collect()
}

/// What was said to `handle` that holds `words`.
fn said_to(context: &Context, project: i64, handle: &str, words: &str) -> usize {
    context
        .inbox(context.id(project, handle))
        .into_iter()
        .filter(|message| message.body.contains(words))
        .count()
}

#[test]
fn a_fact_goes_into_a_held_window_at_rest_and_its_turn_is_no_part_of_the_result() {
    let context = Context::new();
    let project = at_work(&context);
    context.adapter.answer_leaving_a_job("zeus", WRITE_UP);
    context.pass().unwrap();
    context.pass().unwrap();
    assert_eq!(context.task(project, 1).task.state, "working", "held");
    let tries = context.task(project, 1).task.retry.clone();
    let fact = ask_fact(&context, project);
    context.pass().unwrap();
    context.pass().unwrap();
    assert!(
        pasted(&context, &fact),
        "the fact went in at the window's rest"
    );
    answers_the_fact(&context, project, &fact);
    // The job is still running: the answer's turn is no result and no hold of its own.
    context.adapter.with("zeus", |agent| agent.pending.jobs = 1);
    for _ in 0..3 {
        context.pass().unwrap();
    }
    let thread = context.task(project, 1);
    assert_eq!(thread.task.state, "working");
    assert_eq!(thread.task.retry, tries, "nothing of its tries moved");
    assert!(results(&context, project).is_empty());
    assert_eq!(
        said_to(&context, project, "chief", REPLY),
        0,
        "nothing of the reply to the giver"
    );
    // The answer reached the asker; the job's end wakes the window, and the result is the
    // write-up and the last turn, the fact's turn between them in neither.
    assert_eq!(said_to(&context, project, "lead-1", REPLY), 1);
    context.adapter.wake(
        "zeus",
        "<task-notification>tests passed</task-notification>",
    );
    context.adapter.with("zeus", |agent| {
        if let Some(item) = agent.items.last_mut() {
            item.synthetic = true;
        }
    });
    context.adapter.answer("zeus", RESULT);
    for _ in 0..3 {
        context.pass().unwrap();
    }
    let results = results(&context, project);
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].0, "chief");
    assert!(
        results[0].1.contains(WRITE_UP),
        "the held write-up is in it: {}",
        results[0].1
    );
    assert!(results[0].1.ends_with(RESULT), "{}", results[0].1);
    assert!(!results[0].1.contains("FACT-REPLY"), "{}", results[0].1);
}

#[test]
fn a_fact_goes_into_a_paused_window_and_its_turn_tells_the_giver_nothing() {
    let context = Context::new();
    let project = at_work(&context);
    context
        .adapter
        .answer_leaving_a_job("zeus", "Half a parser.");
    context.pass().unwrap();
    context.pause_task(project, 1);
    context.pass().unwrap();
    assert_eq!(context.task(project, 1).task.state, "paused");
    let notes_before = context.inbox(context.id(project, "chief")).len();
    let fact = ask_fact(&context, project);
    for _ in 0..3 {
        context.pass().unwrap();
    }
    assert!(
        pasted(&context, &fact),
        "a paused window takes a fact at its rest"
    );
    answers_the_fact(&context, project, &fact);
    for _ in 0..3 {
        context.pass().unwrap();
    }
    assert_eq!(context.task(project, 1).task.state, "paused");
    assert!(results(&context, project).is_empty());
    assert_eq!(said_to(&context, project, "chief", REPLY), 0);
    assert_eq!(
        context.inbox(context.id(project, "chief")).len(),
        notes_before,
        "the giver is told nothing of the fact's turn"
    );
    assert_eq!(said_to(&context, project, "lead-1", REPLY), 1);
}

#[test]
fn a_fact_waits_behind_a_turn_that_ends_with_the_result_and_is_then_cancelled_and_told() {
    let context = Context::new();
    let project = at_work(&context);
    let fact = ask_fact(&context, project);
    // The worker is busy: the fact waits for its rest, and its turn ends with the result.
    context.adapter.answer("zeus", RESULT);
    for _ in 0..4 {
        context.pass().unwrap();
    }
    assert_eq!(
        results(&context, project),
        [("chief".to_owned(), RESULT.to_owned())]
    );
    assert!(
        !pasted(&context, &fact),
        "a done task's window takes no fact"
    );
    let now = context.message(fact.id);
    assert_eq!(now.state, "cancelled");
    let words = format!(
        "T-1's window closed before m-{} could be delivered",
        fact.id
    );
    assert_eq!(now.reason.as_deref(), Some(words.as_str()));
    assert_eq!(said_to(&context, project, "lead-1", &words), 1);
}

/// T-1 paused with its window at rest, then the window exits, a fact asked of it or not: the
/// windows launched after, and the fact where one was asked.
fn exit_after_pause(asked: bool) -> (usize, Option<MessageView>, Context, i64) {
    let context = Context::new();
    let project = at_work(&context);
    context
        .adapter
        .answer_leaving_a_job("zeus", "Half a parser.");
    context.pass().unwrap();
    context.pause_task(project, 1);
    context.pass().unwrap();
    let fact = asked.then(|| ask_fact(&context, project));
    let launches = context.adapter.prepared().len();
    context.exit("zeus");
    for _ in 0..4 {
        context.pass().unwrap();
    }
    let launched = context.adapter.prepared()[launches..]
        .iter()
        .filter(|launch| launch["participant"]["handle"] == "zeus")
        .count();
    (launched, fact, context, project)
}

#[test]
fn a_fact_whose_window_closed_is_cancelled_and_opens_no_window() {
    let (without, _, _, _) = exit_after_pause(false);
    let (with, fact, context, project) = exit_after_pause(true);
    let fact = fact.unwrap();
    assert_eq!(with, without, "no window opened for the fact");
    let now = context.message(fact.id);
    assert_eq!(now.state, "cancelled");
    assert!(!pasted(&context, &fact), "no later window reads it");
    let words = format!(
        "T-1's window closed before m-{} could be delivered",
        fact.id
    );
    assert_eq!(
        said_to(&context, project, "lead-1", &words),
        1,
        "its asker is told"
    );
    assert_eq!(context.task(project, 1).task.state, "paused");
}

#[test]
fn a_fact_goes_into_a_window_waiting_for_its_giver_and_its_turn_is_neither_result_nor_question() {
    let context = Context::new();
    let project = at_work(&context);
    context.adapter.answer(
        "zeus",
        "Should I continue with the live runs, or stop here so you can review the findings first?",
    );
    context.pass().unwrap();
    assert_eq!(context.task(project, 1).task.state, "waiting");
    let questions = |context: &Context| {
        context
            .inbox(context.id(project, "chief"))
            .into_iter()
            .filter(|message| message.kind == "question")
            .count()
    };
    assert_eq!(questions(&context), 1);
    let fact = ask_fact(&context, project);
    for _ in 0..3 {
        context.pass().unwrap();
    }
    assert!(
        pasted(&context, &fact),
        "a waiting window takes a fact at its rest"
    );
    answers_the_fact(&context, project, &fact);
    for _ in 0..4 {
        context.pass().unwrap();
    }
    assert_eq!(
        context.task(project, 1).task.state,
        "waiting",
        "still waiting for its giver"
    );
    assert!(results(&context, project).is_empty());
    assert_eq!(
        questions(&context),
        1,
        "the fact's turn asks the giver nothing"
    );
    assert_eq!(said_to(&context, project, "chief", REPLY), 0);
    assert_eq!(said_to(&context, project, "lead-1", REPLY), 1);
}

#[test]
fn a_manual_finish_after_a_fact_turn_takes_the_write_up_and_never_the_facts_words() {
    let context = Context::new();
    let project = at_work(&context);
    context.adapter.answer_leaving_a_job("zeus", WRITE_UP);
    context.pass().unwrap();
    context.pass().unwrap();
    assert_eq!(context.task(project, 1).task.state, "working", "held");
    let fact = ask_fact(&context, project);
    for _ in 0..3 {
        context.pass().unwrap();
    }
    answers_the_fact(&context, project, &fact);
    context.adapter.with("zeus", |agent| agent.pending.jobs = 1);
    for _ in 0..3 {
        context.pass().unwrap();
    }
    assert!(results(&context, project).is_empty());
    context.finish_task(project, 1, "chief").unwrap();
    context.pass().unwrap();
    let results = results(&context, project);
    assert_eq!(results.len(), 1, "{results:?}");
    assert!(results[0].1.contains(WRITE_UP), "{}", results[0].1);
    assert!(!results[0].1.contains("FACT-REPLY"), "{}", results[0].1);
    assert_eq!(context.task(project, 1).task.state, "done");
}

#[test]
fn a_gated_fact_approved_after_its_window_closed_is_cancelled_its_asker_told_and_no_window_opens() {
    let context = Context::new();
    let project = context.with_staff(&["zeus"]);
    context
        .ledger
        .borrow_mut()
        .add_lead(
            project.id,
            &NewLead {
                harness: "claude-code".into(),
                model: None,
                effort: None,
                model_name: None,
                scope: "the site".into(),
                own_hands: false,
            },
        )
        .expect("a lead");
    context
        .ledger
        .borrow_mut()
        .set_gate(project.id, true)
        .unwrap();
    context.give(project.id, "zeus", "Parser");
    context.pass().unwrap();
    let brief = context.task(project.id, 1).messages[0].clone();
    context
        .ledger
        .borrow_mut()
        .approve_message(brief.id, "human")
        .unwrap();
    context.pass().unwrap();
    context.pass().unwrap();
    assert_eq!(context.task(project.id, 1).task.state, "working");
    context
        .adapter
        .answer_leaving_a_job("zeus", "Half a parser.");
    context.pass().unwrap();
    context.pause_task(project.id, 1);
    context.pass().unwrap();
    let fact = ask_fact(&context, project.id);
    assert_eq!(fact.state, "gated", "held for the human");
    // The window closes before the human decides, and the human passes it on.
    context.exit("zeus");
    let held = context.message(fact.id);
    if held.state == "gated" {
        context
            .ledger
            .borrow_mut()
            .approve_message(fact.id, "human")
            .unwrap();
    }
    let launches = context.adapter.prepared().len();
    for _ in 0..4 {
        context.pass().unwrap();
    }
    let now = context.message(fact.id);
    assert_eq!(now.state, "cancelled", "{now:?}");
    let words = format!(
        "T-1's window closed before m-{} could be delivered",
        fact.id
    );
    assert_eq!(said_to(&context, project.id, "lead-1", &words), 1);
    let zeus_launched = context.adapter.prepared()[launches..]
        .iter()
        .filter(|launch| launch["participant"]["handle"] == "zeus")
        .count();
    assert_eq!(zeus_launched, 0, "no window opened for the fact");
    assert!(!pasted(&context, &fact));
}
