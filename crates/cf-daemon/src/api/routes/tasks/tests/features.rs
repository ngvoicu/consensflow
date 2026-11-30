//! What `cf feature open`, `--lead`, `--feature`, `--of` and `cf feature decide` send, and
//! what the routes answer.

use cf_ledger::NewLead;
use hyper::Method;
use serde_json::{json, Value};

use super::{post, refused};
use crate::api::routes::tests::support::api;
use crate::testing::{scene, Scene};

/// A lead of the scene's project, and its window's token.
fn lead(scene: &Scene) -> (String, String) {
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

async fn task(scene: &Scene, token: &str, number: i64, route: &str, body: Value) -> (u16, Value) {
    api(
        scene,
        Method::POST,
        &format!("/api/tasks/{number}/{route}"),
        token,
        &body.to_string(),
    )
    .await
}

async fn open(scene: &Scene, token: &str) -> i64 {
    let said = post(
        scene,
        token,
        &json!({ "openFeature": true, "body": "Resume\nKeep the draft" }).to_string(),
    )
    .await;
    assert_eq!(said.0, 201, "{said:?}");
    said.1["task"]["number"].as_i64().expect("a number")
}

#[tokio::test]
async fn a_coordinator_opens_a_feature_and_a_member_does_not() {
    let scene = scene();
    let (handle, token) = lead(&scene);
    let number = open(&scene, &token).await;

    let shown = api(
        &scene,
        Method::GET,
        &format!("/api/tasks/{number}"),
        &scene.chief,
        "",
    )
    .await;
    let view = &shown.1["task"];
    assert_eq!(view["feature"]["owner"], json!(handle));
    assert_eq!(view["feature"]["overseer"], json!("chief"));
    assert_eq!(view["title"], json!("Resume"));
    assert_eq!(view["state"], json!("working"));

    let said = post(&scene, &scene.zeus, r#"{"openFeature":true,"body":"x"}"#).await;
    assert_eq!(said.0, 403, "{said:?}");
}

#[tokio::test]
async fn the_chief_hands_a_lead_a_feature_with_lead_and_nothing_of_a_role() {
    let scene = scene();
    let (handle, _) = lead(&scene);

    let said = post(
        &scene,
        &scene.chief,
        &json!({ "lead": format!("@{handle}"), "body": "Build it" }).to_string(),
    )
    .await;
    assert_eq!(said.0, 201, "{said:?}");
    assert_eq!(said.1["task"]["assignee"], json!(handle));
    assert_eq!(said.1["task"]["feature"]["owner"], json!(handle));

    for body in [
        json!({ "lead": handle, "body": "x", "tier": "standard" }),
        json!({ "lead": handle, "body": "x", "review": true }),
        json!({ "lead": handle, "body": "x", "self": true }),
        json!({ "lead": handle, "body": "x", "after": 1 }),
    ] {
        let said = post(&scene, &scene.chief, &body.to_string()).await;
        assert_eq!(
            (said.0, said.1["error"].as_str()),
            (400, Some("lead-takes-new-work")),
            "{body}"
        );
    }
}

#[tokio::test]
async fn feature_and_of_reach_the_ledger_which_holds_a_lead_to_its_features() {
    let scene = scene();
    let (_, token) = lead(&scene);
    let number = open(&scene, &token).await;

    let said = post(&scene, &token, r#"{"tier":"standard","body":"Lexer"}"#).await;
    assert_eq!(refused(&said).1, "needs-a-feature", "{said:?}");

    let said = post(
        &scene,
        &token,
        &json!({ "tier": "standard", "body": "Lexer", "feature": number }).to_string(),
    )
    .await;
    assert_eq!(said.0, 201, "{said:?}");
    assert_eq!(said.1["task"]["under"], json!(format!("T-{number}")));

    let said = post(
        &scene,
        &token,
        &json!({ "tier": "standard", "body": "x", "feature": number, "of": number }).to_string(),
    )
    .await;
    assert_eq!(refused(&said).1, "of-feature-folder", "{said:?}");
}

#[tokio::test]
async fn the_owner_decides_and_finishes_and_another_is_told_it_is_not_theirs() {
    let scene = scene();
    let (handle, token) = lead(&scene);
    let number = open(&scene, &token).await;

    let said = task(
        &scene,
        &scene.chief,
        number,
        "decide",
        json!({ "body": "x" }),
    )
    .await;
    assert_eq!(
        refused(&said),
        (
            403,
            "not-your-feature",
            format!("T-{number} is @{handle}'s feature: only @{handle} may add a decision to it")
                .as_str()
        )
    );
    let said = task(
        &scene,
        &token,
        number,
        "decide",
        json!({ "body": "Keep the draft" }),
    )
    .await;
    assert_eq!(said.0, 201, "{said:?}");
    assert_eq!(said.1["message"]["state"], json!("read"));

    let said = task(&scene, &scene.chief, number, "done", json!({ "body": "x" })).await;
    assert_eq!(
        refused(&said),
        (
            403,
            "not-your-feature",
            format!("T-{number} is @{handle}'s feature: only @{handle} may finish it").as_str()
        )
    );
    let said = task(&scene, &token, number, "done", json!({ "body": "Done" })).await;
    assert_eq!(said.0, 200, "{said:?}");
    assert_eq!(said.1["task"]["state"], json!("done"));
}

#[tokio::test]
async fn a_placing_field_that_is_no_value_is_refused_and_makes_nothing() {
    let scene = scene();
    let count = || {
        scene
            .context
            .ledger
            .borrow()
            .board(scene.project.id)
            .expect("the board")
            .open
            .len()
    };
    let before = count();
    for body in [
        json!({ "tier": "standard", "body": "x", "lead": 3 }),
        json!({ "tier": "standard", "body": "x", "lead": "" }),
        json!({ "tier": "standard", "body": "x", "lead": null }),
        json!({ "tier": "standard", "body": "x", "feature": "T-1" }),
        json!({ "tier": "standard", "body": "x", "feature": null }),
        json!({ "tier": "standard", "body": "x", "of": 1.5 }),
        json!({ "tier": "standard", "body": "x", "of": true }),
    ] {
        let said = post(&scene, &scene.chief, &body.to_string()).await;
        assert_eq!(said.0, 400, "{body}: {said:?}");
    }
    assert_eq!(count(), before);
}

#[tokio::test]
async fn a_handed_feature_with_a_role_names_every_field_to_leave_out() {
    let scene = scene();
    let (handle, _) = lead(&scene);
    let mut body = json!({ "lead": handle, "body": "x", "design": true, "tier": "standard" });

    let said = post(&scene, &scene.chief, &body.to_string()).await;
    assert_eq!(
        refused(&said),
        (
            400,
            "lead-takes-new-work",
            "--lead hands a new feature, which takes its brief and --needs or --before alone: leave out --design and --tier"
        )
    );
    let fields = body.as_object_mut().expect("a body");
    fields.remove("design");
    fields.remove("tier");
    let said = post(&scene, &scene.chief, &body.to_string()).await;
    assert_eq!(said.0, 201, "{said:?}");
}

#[tokio::test]
async fn a_feature_of_a_project_that_can_have_no_copy_says_why_however_it_is_made() {
    let scene = scene();
    let (handle, token) = lead(&scene);
    let why = "the project's folder is no git repository's root";
    *scene.no_copy_because.borrow_mut() = Some(why.to_owned());

    let opened = open(&scene, &token).await;
    let handed = post(
        &scene,
        &scene.chief,
        &json!({ "lead": handle, "body": "The pages" }).to_string(),
    )
    .await;
    assert_eq!(handed.0, 201, "{handed:?}");
    let planned = post(
        &scene,
        &scene.chief,
        &json!({ "plan": [{ "name": "pages", "lead": handle, "body": "More pages" }] }).to_string(),
    )
    .await;
    assert_eq!(planned.0, 201, "{planned:?}");

    for number in [
        opened,
        handed.1["task"]["number"].as_i64().unwrap(),
        planned.1["tasks"][0]["task"]["number"].as_i64().unwrap(),
    ] {
        let shown = api(
            &scene,
            Method::GET,
            &format!("/api/tasks/{number}"),
            &scene.chief,
            "",
        )
        .await;
        let feature = &shown.1["task"]["feature"];
        assert_eq!(feature["noCopyBecause"], json!(why), "T-{number}");
        assert!(feature.get("copy").is_none(), "T-{number}: {feature}");
    }
}

#[tokio::test]
async fn a_feature_is_opened_by_the_engine_which_makes_its_copy() {
    let scene = scene();
    let (handle, token) = lead(&scene);
    *scene.no_copy_because.borrow_mut() = Some("the repository has submodules".to_owned());
    let number = open(&scene, &token).await;
    assert_eq!(
        scene.openings.borrow().as_slice(),
        [cf_ledger::NewFeature {
            owner: handle.clone(),
            requester: handle,
            title: None,
            brief: "Resume\nKeep the draft".to_owned(),
            no_copy_because: Some("the repository has submodules".to_owned()),
        }]
    );
    assert!(number > 0);

    // What the engine refuses, the command is answered with, and the board is told: a
    // feature may stand there as failed.
    *scene.opening_refusal.borrow_mut() = Some(cf_base::refusal::Refusal::with_status(
        "copy-failed",
        "T-9 is on the board as failed: its copy could not be made ready: git did not make it",
        409,
    ));
    let kicks = scene.kicks.get();
    let said = post(&scene, &token, r#"{"openFeature":true,"body":"x"}"#).await;
    assert_eq!(
        (said.0, said.1["error"].as_str()),
        (409, Some("copy-failed")),
        "{said:?}"
    );
    assert_eq!(
        said.1["message"].as_str(),
        Some(
            "T-9 is on the board as failed: its copy could not be made ready: git did not make it"
        ),
        "{said:?}"
    );
    assert_eq!(scene.kicks.get(), kicks + 1);
}

#[tokio::test]
async fn a_features_result_says_what_git_counted_of_its_change() {
    let scene = scene();
    let (_, token) = lead(&scene);
    let number = open(&scene, &token).await;
    // The scene's engine makes no copy: named and made as its making would.
    {
        let mut ledger = scene.context.ledger.borrow_mut();
        let copy = ledger.copies(scene.project.id).unwrap()[0].id;
        ledger
            .copy_named(
                copy,
                &cf_ledger::Named {
                    folder: "/copies/T".to_owned(),
                    branch: "cf/T-9".to_owned(),
                    base: "abc".to_owned(),
                },
            )
            .unwrap();
        ledger.copy_made(copy, &[]).unwrap();
    }
    *scene.change.borrow_mut() = Some(cf_ledger::FeatureChange {
        files: 1,
        added: 2,
        removed: 3,
        against: "main".to_owned(),
    });

    let said = task(&scene, &token, number, "done", json!({ "body": "Built." })).await;
    assert_eq!(said.0, 200, "{said:?}");

    let shown = api(
        &scene,
        Method::GET,
        &format!("/api/tasks/{number}"),
        &scene.chief,
        "",
    )
    .await;
    assert!(
        shown
            .1
            .to_string()
            .contains("on cf/T-9 in /copies/T: 1 file, 2 lines added, 3 removed, against main."),
        "{shown:?}"
    );
}

#[tokio::test]
async fn an_opened_feature_answers_with_what_was_carried_into_its_copy() {
    let scene = scene();
    let (_, token) = lead(&scene);
    *scene.carries.borrow_mut() = vec!["CLAUDE.md".to_owned()];
    let said = post(&scene, &token, r#"{"openFeature":true,"body":"Resume"}"#).await;
    assert_eq!(said.0, 201, "{said:?}");
    assert_eq!(said.1["carried"], json!(["CLAUDE.md"]), "{said:?}");
}
