//! The engine's finish at a word is checked in the write (the leads design, section 4; step 3 of
//! the build): the engine looks at the pane first, so who finishes is asked again where the
//! result is written. A window that is not the task's decider, or a lead removed meanwhile, is
//! refused there; nothing reaches this but the route's own check, which these cases leave out.

use cf_engine::testing::Context;
use cf_harness::records::Pending;
use cf_ledger::{NewLead, NewTask};

/// A job, as a reading counts it, which holds a turn's end until the task is finished.
const A_JOB: Pending = Pending {
    agents: 0,
    jobs: 1,
    retired: 0,
    noticed: 0,
};

fn a_lead(context: &Context, project: i64) -> String {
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

/// A task `lead` gave zeus, at work, its turn ended with a job still running.
fn at_work(context: &Context, project: i64, lead: &str) -> i64 {
    let number = context
        .create_task(
            project,
            NewTask {
                from: lead.to_owned(),
                to: Some("zeus".to_owned()),
                body: "Parser".to_owned(),
                ..NewTask::default()
            },
        )
        .task
        .number;
    context.pass().unwrap();
    context.pass().unwrap();
    context
        .adapter
        .answer_leaving("zeus", "Half of the parser", A_JOB);
    context.pass().unwrap();
    assert_eq!(context.task(project, number).task.state, "working");
    number
}

#[test]
fn the_engine_s_finish_is_refused_in_the_write_to_a_window_that_does_not_decide_the_task() {
    let context = Context::new();
    let project = context.with_staff(&["zeus"]).id;
    let lead = a_lead(&context, project);
    let sibling = a_lead(&context, project);
    context.pass().unwrap();
    let number = at_work(&context, project, &lead);
    for by in ["chief", sibling.as_str()] {
        let refused = context.finish_task(project, number, by).unwrap_err();
        let refusal = refused.refusal();
        assert_eq!(
            (refusal.code, refusal.message.as_str()),
            (
                "not-yours-to-decide",
                format!("T-{number} was added by @{lead}: only @{lead} may finish it").as_str()
            ),
            "{by}"
        );
        assert_eq!(context.task(project, number).task.state, "working", "{by}");
    }
    let finished = context
        .finish_task(project, number, &lead)
        .expect("its lead finishes it");
    assert_eq!(finished.task.state, "done");
}

#[test]
fn a_lead_removed_before_its_finish_is_written_is_refused_as_removed() {
    let context = Context::new();
    let project = context.with_staff(&["zeus"]).id;
    let lead = a_lead(&context, project);
    context.pass().unwrap();
    let number = at_work(&context, project, &lead);
    let gone = context.id(project, &lead);
    context
        .ledger
        .borrow()
        .sqlite()
        .execute(
            "UPDATE participant SET left_at = '2026-11-28T09:00:00.000Z' WHERE id = ?",
            [gone],
        )
        .expect("the lead is removed");
    let refused = context.finish_task(project, number, &lead).unwrap_err();
    let refusal = refused.refusal();
    assert_eq!(
        (refusal.code, refusal.message),
        ("lead-removed", format!("@{lead} was removed"))
    );
    assert_eq!(context.task(project, number).task.state, "working");
}

/// The lead is removed after the pane already gave back the worker's words and before the
/// finish's write (T-2465's probe): the write refuses it, and the task is as it was.
#[test]
fn a_lead_removed_after_the_pane_was_read_and_before_the_write_is_refused_as_removed() {
    let c = Context::new();
    let p = c.with_staff(&["zeus"]).id;
    let lead = a_lead(&c, p);
    c.pass().unwrap();
    let n = at_work(&c, p, &lead);
    let id = c.id(p, &lead);
    let gate = c.adapter.observe_holds.hold(|_| true);
    let first = c.recorder.events().len();
    let d = c.dispatcher.clone();
    let result = c
        .executor
        .start(async move { d.finish_task(p, n, &lead).await });
    c.settle();
    let events = c.recorder.events();
    let at = events
        .iter()
        .enumerate()
        .skip(first)
        .find(|(_, e)| e["method"] == "observe")
        .expect("the pane is looked at")
        .0;
    assert!(events[at].get("answer").is_none() && !result.ended());
    gate.open();
    let (ledger, recorder) = (c.ledger.clone(), c.recorder.clone());
    let removal = c.executor.start(async move {
        let events = recorder.events();
        let answer = &events[at]["answer"];
        assert!(
            answer["items"].to_string().contains("Half of the parser"),
            "the pane gave back the worker's words first: {answer}"
        );
        assert_eq!(
            ledger
                .borrow()
                .sqlite()
                .execute(
                    "UPDATE participant SET left_at = '2026-11-28T09:00:00.000Z' WHERE id = ?",
                    [id],
                )
                .unwrap(),
            1
        );
    });
    c.finish(removal);
    let refusal = c.finish(result).unwrap_err().refusal();
    assert_eq!(
        (
            refusal.status,
            refusal.code,
            c.task(p, n).task.state.as_str()
        ),
        (409, "lead-removed", "working")
    );
}
