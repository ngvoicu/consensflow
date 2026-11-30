//! Who decides a task, at the route (leads step 3): the task's decider alone, said before any
//! work is done, and again by the write. A lead is made through the ledger's own private
//! `add_lead`, and given its window's token as a window gets one.

use cf_ledger::{NewLead, NewTask};
use hyper::Method;

use super::{post, refused};
use crate::api::routes::tests::support::{api, state_of};
use crate::testing::{scene, Scene};

/// A lead of the scene's project, and its window's token.
fn lead_with_a_window(scene: &Scene) -> (String, String) {
    let mut ledger = scene.context.ledger.borrow_mut();
    let made = ledger
        .add_lead(
            scene.project.id,
            &NewLead {
                harness: "claude-code".into(),
                model: None,
                effort: None,
                model_name: None,
                scope: "the pages".into(),
                own_hands: false,
            },
        )
        .expect("a lead");
    let token = scene
        .context
        .credentials
        .issue(scene.project.id, made.id)
        .expect("a token");
    (made.handle, token)
}

/// A worker's task from `from`; a lead's goes under a feature of its own, which a lead's
/// task that changes files must.
fn open_for(scene: &Scene, from: &str) -> i64 {
    let feature = from.starts_with("lead-").then(|| {
        scene
            .context
            .ledger
            .borrow_mut()
            .open_feature(
                scene.project.id,
                &cf_ledger::NewFeature {
                    owner: from.to_owned(),
                    requester: from.to_owned(),
                    brief: "The pages".to_owned(),
                    ..cf_ledger::NewFeature::default()
                },
            )
            .expect("its feature")
            .number
    });
    scene
        .context
        .ledger
        .borrow_mut()
        .create_task(
            scene.project.id,
            &NewTask {
                feature,
                from: from.to_owned(),
                pool: Some("worker".to_owned()),
                tier: Some("standard".to_owned()),
                body: "Lexer".to_owned(),
                ..NewTask::default()
            },
        )
        .expect("a task")
        .task
        .number
}

#[tokio::test]
async fn a_lead_does_not_decide_the_chief_s_task_and_the_chief_does_not_decide_a_lead_s() {
    let scene = scene();
    let (lead, token) = lead_with_a_window(&scene);
    let chiefs = open_for(&scene, "chief");
    let leads = open_for(&scene, &lead);
    for verb in ["cancel", "pause", "edit", "tell"] {
        let said = post(
            &scene,
            &token,
            &format!("{chiefs}/{verb}"),
            r#"{"body":"x"}"#,
        )
        .await;
        assert_eq!(
            refused(&said),
            (
                403,
                "not-yours-to-decide",
                format!("T-{chiefs} was added by @chief: only @chief may {verb} it").as_str()
            ),
            "a lead's {verb} of the chief's task"
        );
        let said = post(
            &scene,
            &scene.chief,
            &format!("{leads}/{verb}"),
            r#"{"body":"x"}"#,
        )
        .await;
        assert_eq!(
            refused(&said),
            (
                403,
                "not-yours-to-decide",
                format!("T-{leads} was added by @{lead}: only @{lead} may {verb} it").as_str()
            ),
            "the chief's {verb} of a lead's task"
        );
    }
    assert_eq!(
        (state_of(&scene, chiefs), state_of(&scene, leads)),
        ("open".to_owned(), "open".to_owned())
    );
    assert_eq!(scene.kicks.get(), 0, "nothing was done");
    let said = post(&scene, &token, &format!("{leads}/cancel"), "{}").await;
    assert_eq!(said.0, 200, "{said:?}");
    assert_eq!(state_of(&scene, leads), "cancelled");
}

#[tokio::test]
async fn a_member_is_still_refused_in_main_s_words_and_a_lead_may_not_finish_what_is_not_its_own() {
    let scene = scene();
    let (_lead, token) = lead_with_a_window(&scene);
    let chiefs = open_for(&scene, "chief");
    let said = post(&scene, &scene.zeus, &format!("{chiefs}/cancel"), "{}").await;
    assert_eq!(
        refused(&said),
        (
            403,
            "not-a-coordinator",
            format!("only the chief or @chief may cancel T-{chiefs}").as_str()
        )
    );
    let said = api(
        &scene,
        Method::POST,
        &format!("/api/tasks/{chiefs}/finish"),
        &token,
        "{}",
    )
    .await;
    assert_eq!(said.1["error"], "not-yours-to-decide");
    assert!(
        scene.finishings.asked.borrow().is_empty(),
        "the pane was not looked at"
    );
}

#[tokio::test]
async fn a_bulk_decision_with_a_task_that_is_not_the_caller_s_is_refused_whole() {
    let scene = scene();
    let (lead, _token) = lead_with_a_window(&scene);
    let mine = open_for(&scene, "chief");
    let theirs = open_for(&scene, &lead);
    let said = api(
        &scene,
        Method::POST,
        "/api/tasks",
        &scene.chief,
        &format!(r#"{{"action":"cancel","tasks":[{mine},{theirs}]}}"#),
    )
    .await;
    assert_eq!(
        refused(&said),
        (
            403,
            "not-yours-to-decide",
            format!("T-{theirs} was added by @{lead}: only @{lead} may cancel it").as_str()
        )
    );
    assert_eq!(
        (state_of(&scene, mine), state_of(&scene, theirs)),
        ("open".to_owned(), "open".to_owned())
    );
}
