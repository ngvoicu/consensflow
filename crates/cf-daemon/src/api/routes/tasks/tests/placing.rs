//! A task is placed under no feature, lead or copy: the fields that once did are refused in
//! their own words, never dropped, and the feature routes are no task command.

use hyper::Method;
use serde_json::json;

use super::{post, refused};
use crate::api::routes::tests::support::api;
use crate::testing::scene;

/// `lead`, `feature`, `of`, `openFeature` and `here` are refused `no-longer-a-field`, the first
/// found named in that order, and nothing is made: a dropped `lead` would turn a handed brief
/// into a task for the pool.
#[tokio::test]
async fn a_field_that_placed_a_task_is_refused_and_makes_nothing() {
    let scene = scene();
    let count = || {
        let board = scene
            .context
            .ledger
            .borrow()
            .board(scene.project.id)
            .expect("the board");
        board.open.len()
            + board
                .lanes
                .iter()
                .map(|lane| lane.tasks.len())
                .sum::<usize>()
    };
    let before = count();
    for (body, named) in [
        (json!({ "body": "x", "lead": "lead-1" }), "lead"),
        (
            json!({ "tier": "standard", "body": "x", "lead": "@lead-1" }),
            "lead",
        ),
        (
            json!({ "tier": "standard", "body": "x", "feature": 9 }),
            "feature",
        ),
        (json!({ "tier": "standard", "body": "x", "of": 3 }), "of"),
        (json!({ "body": "x", "openFeature": true }), "openFeature"),
        (json!({ "body": "x", "openFeature": false }), "openFeature"),
        (
            json!({ "tier": "standard", "body": "x", "here": true }),
            "here",
        ),
        (
            json!({ "tier": "standard", "body": "x", "of": 3, "lead": "lead-1" }),
            "lead",
        ),
        (
            json!({ "tier": "standard", "body": "x", "here": true, "feature": 9 }),
            "feature",
        ),
    ] {
        let said = post(&scene, &scene.chief, &body.to_string()).await;
        let words = format!(
            "{named} is no longer a field: ConsensFlow places no task under a feature, a lead or a copy"
        );
        assert_eq!(
            refused(&said),
            (400, "no-longer-a-field", words.as_str()),
            "{body}"
        );
    }
    // A plan's section is refused the same way, in its section's name.
    let said = post(
        &scene,
        &scene.chief,
        &json!({ "plan": [{ "name": "a", "tier": "standard", "body": "x", "feature": 9 }] })
            .to_string(),
    )
    .await;
    assert_eq!(said.0, 400, "{said:?}");
    assert_eq!(said.1["error"], "no-longer-a-field", "{said:?}");
    assert!(
        said.1["message"]
            .as_str()
            .is_some_and(|words| words.starts_with("section a: feature is no longer a field")),
        "{said:?}"
    );
    assert_eq!(count(), before);
}

/// `decide`, `look`, `land` and `check` are no task command: each is answered as any other word
/// that is none, and nothing moves.
#[tokio::test]
async fn the_feature_routes_are_no_task_command() {
    let scene = scene();
    let said = post(
        &scene,
        &scene.chief,
        r#"{"tier":"standard","body":"Lexer"}"#,
    )
    .await;
    assert_eq!(said.0, 201, "{said:?}");
    for route in ["decide", "look", "land", "check"] {
        let said = api(
            &scene,
            Method::POST,
            &format!("/api/tasks/1/{route}"),
            &scene.chief,
            &json!({ "body": "x", "passed": true }).to_string(),
        )
        .await;
        assert_eq!(
            refused(&said),
            (
                404,
                "unknown-route",
                format!("no such command: POST /api/tasks/1/{route}").as_str()
            ),
            "{route}"
        );
    }
    let task = scene
        .context
        .ledger
        .borrow()
        .task(scene.project.id, 1)
        .unwrap()
        .unwrap();
    assert_eq!(task.task.state, "open");
}
