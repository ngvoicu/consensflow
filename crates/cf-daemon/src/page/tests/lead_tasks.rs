//! The human's own cancel, pause, resume and finish from the page on a task a lead gave (the
//! leads design, section 4; step 3 of the build): the page passes the person as the actor, who
//! is never refused, though the task is the lead's to decide on the board. A lead is made
//! through the ledger alone until the page's step.

use cf_harness::records::Pending;
use cf_ledger::{NewLead, NewTask};

use super::reading::home_with;
use super::*;

/// What the app asks and gets back, the engine's own work run meanwhile.
async fn asked(app: &Bridge, kit: &Context, operation: &str, body: Value) -> Value {
    let answer = ask(app, operation, body);
    tokio::pin!(answer);
    loop {
        tokio::select! {
            answer = &mut answer => return answer,
            () = tokio::task::yield_now() => kit.settle(),
        }
    }
}

/// A task a lead gave for the standard workers, under a feature of its own, at work in zeus's
/// session's window: the project, the lead and the task.
fn at_work(context: &Context) -> (i64, String, i64) {
    let project = context.with_tiers(&["zeus"]).id;
    let lead = context
        .ledger
        .borrow_mut()
        .add_lead(
            project,
            &NewLead {
                harness: "claude-code".into(),
                model: None,
                effort: None,
                model_name: None,
                scope: "the docs".into(),
                own_hands: false,
            },
        )
        .expect("a lead")
        .handle;
    let feature = context
        .ledger
        .borrow_mut()
        .open_feature(
            project,
            &cf_ledger::NewFeature {
                owner: lead.clone(),
                requester: lead.clone(),
                brief: "The docs".into(),
                // The kit's project is no repository: its features have no copy.
                no_copy_because: Some("the project's folder is no git repository's root".into()),
                ..cf_ledger::NewFeature::default()
            },
        )
        .expect("its feature")
        .number;
    let created = context.create_task(
        project,
        NewTask {
            feature: Some(feature),
            from: lead.clone(),
            pool: Some("worker".to_owned()),
            tier: Some("standard".to_owned()),
            body: "Serve the docs".to_owned(),
            ..NewTask::default()
        },
    );
    let number = created.task.number;
    context.pass().unwrap();
    context.pass().unwrap();
    assert_eq!(context.task(project, number).task.state, "working");
    (project, lead, number)
}

#[tokio::test]
async fn the_human_pauses_resumes_and_cancels_a_lead_s_task_from_the_page() {
    LocalSet::new()
        .run_until(async {
            let (_home, env) = home_with("[]");
            let rig = rig_over(env, None);
            let (daemon, app) = bridge_pair_over(&rig.spawn);
            register(&daemon, &rig.page, &rig.spawn);
            let context = &rig.kit;
            let (project, lead, number) = at_work(context);
            let task = json!({ "project": project, "task": number });
            let paused = asked(&app, context, "task.pause", task.clone()).await;
            assert_eq!(
                (paused["ok"].clone(), paused["task"]["state"].clone()),
                (json!(true), json!("paused")),
                "{paused}"
            );
            let resumed = asked(&app, context, "task.resume", task.clone()).await;
            assert_eq!(resumed["ok"], true, "{resumed}");
            assert_eq!(resumed["task"]["requester"], lead.as_str());
            let cancelled = asked(&app, context, "task.cancel", task).await;
            assert_eq!(cancelled["ok"], true, "{cancelled}");
            assert_eq!(context.task(project, number).task.state, "cancelled");
        })
        .await;
}

#[tokio::test]
async fn the_human_finishes_a_lead_s_task_from_the_page_and_the_result_is_the_lead_s() {
    LocalSet::new()
        .run_until(async {
            let (_home, env) = home_with("[]");
            let rig = rig_over(env, None);
            let (daemon, app) = bridge_pair_over(&rig.spawn);
            register(&daemon, &rig.page, &rig.spawn);
            let context = &rig.kit;
            let (project, lead, number) = at_work(context);
            context.adapter.answer_leaving(
                "zeus",
                "Serving on 8000",
                Pending {
                    jobs: 1,
                    ..Pending::default()
                },
            );
            context.pass().unwrap();
            let said = asked(
                &app,
                context,
                "task.finish",
                json!({ "project": project, "task": number }),
            )
            .await;
            assert_eq!(said["ok"], true, "{said}");
            assert_eq!(said["task"]["state"], "done");
            let result = context
                .task(project, number)
                .messages
                .into_iter()
                .find(|message| message.kind == "result")
                .expect("a result");
            assert_eq!(result.recipient, lead);
        })
        .await;
}
