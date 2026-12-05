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

/// A worker's task of the lead's under its feature `feature`, given to zeus, its copy and the
/// feature's made, and its result in: its number.
fn done_under(scene: &Scene, lead: &str, feature: i64) -> i64 {
    let mut ledger = scene.context.ledger.borrow_mut();
    let project = scene.project.id;
    let number = ledger
        .create_task(
            project,
            &cf_ledger::NewTask {
                from: lead.into(),
                pool: Some("worker".into()),
                tier: Some("standard".into()),
                feature: Some(feature),
                body: "Build it".into(),
                ..cf_ledger::NewTask::default()
            },
        )
        .expect("added")
        .task
        .number;
    let zeus = scene.id("zeus");
    let session = ledger
        .assign_task(project, number, zeus)
        .expect("assigned")
        .task
        .assignee
        .expect("a session");
    let copy = |sql: &str, number: i64| -> Option<i64> {
        ledger
            .sqlite()
            .query_row(sql, [number], |row| row.get(0))
            .expect(sql)
    };
    let own = copy("SELECT copy_id FROM task WHERE number = ?", number).expect("its copy");
    let features = copy(
        "SELECT f.copy_id FROM feature f JOIN task t ON t.id = f.task_id WHERE t.number = ?",
        feature,
    )
    .expect("the feature's copy");
    for (id, branch) in [
        (features, format!("cf/T-{feature}")),
        (own, format!("cf/T-{number}")),
    ] {
        if ledger.copy(id).expect("read").named_at.is_none() {
            ledger
                .copy_named(
                    id,
                    &cf_ledger::Named {
                        folder: format!("/copies/{branch}"),
                        branch,
                        base: "b0".into(),
                    },
                )
                .expect("named");
            ledger.copy_made(id, &[]).expect("made");
        }
    }
    let brief = ledger
        .task(project, number)
        .expect("read")
        .expect("the task")
        .messages
        .iter()
        .find(|message| message.kind == "task" && message.state == "queued")
        .expect("its brief")
        .id;
    ledger.begin_delivery(brief).expect("begins");
    ledger.confirm_delivery(brief, None).expect("confirmed");
    let session = ledger
        .sqlite()
        .query_row(
            "SELECT id FROM participant WHERE handle = ?",
            [&session],
            |row| row.get(0),
        )
        .expect("the session");
    ledger
        .record_result_by(project, number, session, "Built")
        .expect("done");
    number
}

#[tokio::test]
async fn an_accept_of_a_task_with_a_copy_goes_to_the_engines_bring_in_and_says_what_was_brought() {
    let scene = scene();
    let (handle, token) = lead(&scene);
    let feature = open(&scene, &token).await;
    let number = done_under(&scene, &handle, feature);
    let said = task(&scene, &token, number, "accept", json!({})).await;
    assert_eq!(said.0, 200, "{said:?}");
    assert_eq!(said.1["task"]["state"], json!("accepted"));
    assert_eq!(
        said.1["brought"],
        json!({ "head": "brought-head", "into": format!("cf/T-{feature}") })
    );
    assert_eq!(*scene.accepts.borrow(), vec![(number, handle.clone())]);
    // The chief is not its decider: refused before the engine is asked.
    let other = done_under(&scene, &handle, feature);
    let said = task(&scene, &scene.chief, other, "accept", json!({})).await;
    assert_eq!(refused(&said).1, "not-yours-to-decide", "{said:?}");
    assert_eq!(scene.accepts.borrow().len(), 1);
}

#[tokio::test]
async fn an_engines_refusal_leaves_the_task_done_and_is_said_in_its_words() {
    let scene = scene();
    let (handle, token) = lead(&scene);
    let feature = open(&scene, &token).await;
    let number = done_under(&scene, &handle, feature);
    *scene.accept_refusal.borrow_mut() = Some(cf_base::refusal::Refusal::with_status(
        "merge-conflict",
        "T-2's work conflicts with T-1's branch in README.md",
        409,
    ));
    let said = task(&scene, &token, number, "accept", json!({})).await;
    assert_eq!(refused(&said).1, "merge-conflict", "{said:?}");
    let state = scene
        .context
        .ledger
        .borrow()
        .task(scene.project.id, number)
        .expect("read")
        .expect("the task")
        .task
        .state;
    assert_eq!(state, "done");
}

#[tokio::test]
async fn several_accepts_with_a_copy_among_them_go_one_by_one_in_the_order_named() {
    let scene = scene();
    let (handle, token) = lead(&scene);
    let feature = open(&scene, &token).await;
    let (first, second) = (
        done_under(&scene, &handle, feature),
        done_under(&scene, &handle, feature),
    );
    let said = post(
        &scene,
        &token,
        &json!({ "action": "accept", "tasks": [second, first] }).to_string(),
    )
    .await;
    assert_eq!(said.0, 200, "{said:?}");
    assert_eq!(
        *scene.accepts.borrow(),
        vec![(second, handle.clone()), (first, handle.clone())]
    );
    // The first refusal stops the rest and says which went.
    let (third, fourth) = (
        done_under(&scene, &handle, feature),
        done_under(&scene, &handle, feature),
    );
    *scene.accept_refusal.borrow_mut() = Some(cf_base::refusal::Refusal::with_status(
        "merge-conflict",
        "it conflicts",
        409,
    ));
    let said = post(
        &scene,
        &token,
        &json!({ "action": "accept", "tasks": [third, fourth] }).to_string(),
    )
    .await;
    let (status, code, words) = refused(&said);
    assert_eq!((status, code), (409, "merge-conflict"), "{said:?}");
    assert!(
        words.contains(&format!("T-{third} was not"))
            && words.contains(&format!("T-{fourth} left")),
        "{words}"
    );
    assert_eq!(
        scene.accepts.borrow().len(),
        3,
        "the fourth was never asked"
    );
}

/// A feature of the lead with `token`, its copy made by the scene's engine.
async fn made(scene: &Scene, token: &str) -> i64 {
    scene.carries.borrow_mut().push(".env".to_owned());
    open(scene, token).await
}

#[tokio::test]
async fn the_list_shows_features_without_disclosing_a_gated_check() {
    let scene = scene();
    let (_, token) = lead(&scene);
    let number = made(&scene, &token).await;
    scene
        .context
        .ledger
        .borrow()
        .sqlite()
        .execute(
            "UPDATE project SET gate = 1 WHERE id = ?",
            [scene.project.id],
        )
        .unwrap();
    let check = task(
        &scene,
        &scene.chief,
        number,
        "check",
        json!({"passed": false, "body": "secret defect words"}),
    )
    .await;
    assert_eq!(check.0, 200, "{check:?}");
    let get = api(
        &scene,
        Method::GET,
        &format!("/api/tasks/{number}"),
        &token,
        "",
    )
    .await;
    assert_eq!(get.0, 200);
    assert!(
        !get.1.to_string().contains("secret defect words"),
        "{get:?}"
    );
    let list = api(&scene, Method::GET, "/api/tasks", &token, "").await;
    assert_eq!(list.0, 200);
    assert!(
        !list.1.to_string().contains("secret defect words"),
        "{list:?}"
    );
    let chief = api(
        &scene,
        Method::GET,
        &format!("/api/tasks/{number}"),
        &scene.chief,
        "",
    )
    .await;
    assert!(chief.1.to_string().contains("secret defect words"));
    assert!(list.1.to_string().contains("\"feature\""), "{list:?}");
    let message: i64 = scene.context.ledger.borrow().sqlite().query_row("SELECT id FROM message WHERE task_id = (SELECT id FROM task WHERE project_id = ? AND number = ?) AND state = 'gated' AND body LIKE '%secret defect words%'", rusqlite::params![scene.project.id, number], |row| row.get(0)).unwrap();
    scene
        .context
        .ledger
        .borrow_mut()
        .approve_message(message, "human")
        .unwrap();
    for path in [format!("/api/tasks/{number}"), "/api/tasks".to_owned()] {
        let visible = api(&scene, Method::GET, &path, &token, "").await;
        assert!(
            visible.1.to_string().contains("secret defect words"),
            "{visible:?}"
        );
    }
    let another = task(
        &scene,
        &scene.chief,
        number,
        "check",
        json!({"passed": false, "body": "declined defect words"}),
    )
    .await;
    assert_eq!(another.0, 200, "{another:?}");
    let declined: i64 = scene.context.ledger.borrow().sqlite().query_row("SELECT id FROM message WHERE task_id = (SELECT id FROM task WHERE project_id = ? AND number = ?) AND state = 'gated' AND body LIKE '%declined defect words%'", rusqlite::params![scene.project.id, number], |row| row.get(0)).unwrap();
    scene
        .context
        .ledger
        .borrow_mut()
        .decline_message(declined, "human")
        .unwrap();
    for path in [format!("/api/tasks/{number}"), "/api/tasks".to_owned()] {
        let visible = api(&scene, Method::GET, &path, &token, "").await;
        assert!(
            visible.1.to_string().contains("declined defect words"),
            "{visible:?}"
        );
    }
}

#[tokio::test]
async fn sibling_check_notes_follow_each_viewers_own_gate() {
    for chief_owns in [true, false] {
        let scene = scene();
        let (_, owner_token) = lead(&scene);
        let (_, recorder_token) = lead(&scene);
        let token = if chief_owns {
            &scene.chief
        } else {
            &owner_token
        };
        let number = made(&scene, token).await;
        scene
            .context
            .ledger
            .borrow()
            .sqlite()
            .execute(
                "UPDATE project SET gate = 1 WHERE id = ?",
                [scene.project.id],
            )
            .unwrap();
        let recorder = if chief_owns {
            &owner_token
        } else {
            &recorder_token
        };
        let check = task(
            &scene,
            recorder,
            number,
            "check",
            json!({"passed": false, "body": "sibling secret"}),
        )
        .await;
        assert_eq!(check.0, 200, "{check:?}");
        let human_token = scene
            .context
            .credentials
            .issue(scene.project.id, scene.id("human"))
            .unwrap();
        for viewer in [recorder, &human_token] {
            let shown = api(
                &scene,
                Method::GET,
                &format!("/api/tasks/{number}"),
                viewer,
                "",
            )
            .await;
            assert_eq!(shown.0, 200, "{shown:?}");
            assert_eq!(
                shown.1["task"]["feature"]["checked"][0]["words"],
                "sibling secret"
            );
            assert_eq!(
                shown.1["task"]["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|m| m["body"]
                        .as_str()
                        .is_some_and(|s| s.contains("sibling secret")))
                    .count(),
                2,
                "{shown:?}"
            );
        }
        if !chief_owns {
            let chief_note: i64 = scene.context.ledger.borrow().sqlite().query_row(
                "SELECT m.id FROM message m JOIN participant p ON p.id = m.recipient_id WHERE p.handle = 'chief' AND m.body LIKE '%sibling secret%' AND m.state = 'gated'", [], |r| r.get(0),
            ).unwrap();
            scene
                .context
                .ledger
                .borrow_mut()
                .approve_message(chief_note, "human")
                .unwrap();
            for path in [format!("/api/tasks/{number}"), "/api/tasks".to_owned()] {
                let shown = api(&scene, Method::GET, &path, &scene.chief, "").await;
                assert!(shown.1.to_string().contains("sibling secret"), "{shown:?}");
            }
            let shown = api(
                &scene,
                Method::GET,
                &format!("/api/tasks/{number}"),
                &scene.chief,
                "",
            )
            .await;
            assert!(
                shown.1["task"]["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|m| m["recipient"] == "chief"
                        && m["body"]
                            .as_str()
                            .is_some_and(|s| s.contains("sibling secret"))),
                "{shown:?}"
            );
            assert_eq!(
                shown.1["task"]["feature"]["checked"][0]["words"],
                "sibling secret"
            );
        }
        for path in [format!("/api/tasks/{number}"), "/api/tasks".to_owned()] {
            let hidden = api(&scene, Method::GET, &path, token, "").await;
            assert!(
                !hidden.1.to_string().contains("sibling secret"),
                "{hidden:?}"
            );
        }
        let recipient = if chief_owns { "chief" } else { "lead-1" };
        let owner_note: i64 = scene.context.ledger.borrow().sqlite().query_row(
            "SELECT m.id FROM message m JOIN participant p ON p.id = m.recipient_id WHERE p.handle = ? AND m.body LIKE '%sibling secret%' AND m.state = 'gated'", [recipient], |r| r.get(0),
        ).unwrap();
        scene
            .context
            .ledger
            .borrow_mut()
            .approve_message(owner_note, "human")
            .unwrap();
        for path in [format!("/api/tasks/{number}"), "/api/tasks".to_owned()] {
            let shown = api(&scene, Method::GET, &path, token, "").await;
            assert!(shown.1.to_string().contains("sibling secret"), "{shown:?}");
        }
    }
}

#[tokio::test]
async fn the_chief_records_a_check_through_the_route() {
    let scene = scene();
    let (_, token) = lead(&scene);
    let number = made(&scene, &token).await;
    let said = task(
        &scene,
        &scene.chief,
        number,
        "check",
        json!({"passed": true, "body": "ran it"}),
    )
    .await;
    assert_eq!(said.0, 200, "{said:?}");
    assert_eq!(said.1["task"]["feature"]["checked"][0]["result"], "passed");
}

#[tokio::test]
async fn a_denied_reopen_title_does_not_reopen_the_feature() {
    let scene = scene();
    let (handle, token) = lead(&scene);
    let number = made(&scene, &token).await;
    let lead_id: i64 = scene
        .context
        .ledger
        .borrow()
        .sqlite()
        .query_row(
            "SELECT id FROM participant WHERE project_id = ? AND handle = ?",
            rusqlite::params![scene.project.id, handle],
            |row| row.get(0),
        )
        .unwrap();
    scene
        .context
        .ledger
        .borrow_mut()
        .record_result_by(scene.project.id, number, lead_id, "Built")
        .unwrap();
    let said = task(
        &scene,
        &scene.chief,
        number,
        "reopen",
        json!({"body": "again", "title": "new title"}),
    )
    .await;
    assert_eq!(said.0, 403, "{said:?}");
    assert_eq!(
        scene
            .context
            .ledger
            .borrow()
            .task(scene.project.id, number)
            .unwrap()
            .unwrap()
            .task
            .state,
        "done"
    );
}

#[tokio::test]
async fn the_owner_looks_then_lands_through_the_routes_and_no_one_else_does() {
    let scene = scene();
    let (handle, token) = lead(&scene);
    let number = made(&scene, &token).await;
    let not_yours =
        |verb: &str| format!("T-{number} is @{handle}'s feature: only @{handle} may {verb}");
    for who in [&scene.chief, &scene.zeus] {
        let said = task(&scene, who, number, "look", json!({})).await;
        assert_eq!(
            refused(&said),
            (403, "not-your-feature", not_yours("look at it").as_str())
        );
        let said = task(&scene, who, number, "land", json!({})).await;
        assert_eq!(
            refused(&said),
            (403, "not-your-feature", not_yours("land it").as_str())
        );
    }
    let said = task(&scene, &token, number, "land", json!({})).await;
    assert_eq!(
        refused(&said),
        (
            409,
            "look-again",
            format!("you have not looked at T-{number} yet: cf feature look T-{number}").as_str()
        )
    );
    let said = task(&scene, &token, number, "look", json!({})).await;
    assert_eq!(said.0, 200, "{said:?}");
    assert_eq!(said.1["look"]["head"], json!("feature-head"));
    assert_eq!(said.1["look"]["branch"], json!("main"));
    let said = task(&scene, &token, number, "land", json!({})).await;
    assert_eq!(said.0, 200, "{said:?}");
    assert_eq!(
        said.1["landed"],
        json!({ "head": "feature-head", "branch": "main", "targetWas": "main-head" })
    );
    let shown = api(
        &scene,
        Method::GET,
        &format!("/api/tasks/{number}"),
        &scene.chief,
        "",
    )
    .await;
    let landed = &shown.1["task"]["feature"]["landed"];
    assert_eq!(landed.as_array().map(Vec::len), Some(1), "{shown:?}");
    assert_eq!(landed[0]["by"], json!(handle));
    assert!(shown.1["task"]["feature"].get("looked").is_none());
}

#[tokio::test]
async fn a_task_that_is_no_feature_is_neither_looked_at_nor_landed() {
    let scene = scene();
    let said = post(
        &scene,
        &scene.chief,
        r#"{"tier":"standard","body":"Lexer"}"#,
    )
    .await;
    assert_eq!(said.0, 201, "{said:?}");
    for route in ["look", "land"] {
        let said = task(&scene, &scene.chief, 1, route, json!({})).await;
        assert_eq!(
            refused(&said),
            (
                409,
                "not-a-feature",
                "T-1 is no feature (cf task list shows them)"
            ),
            "{route}"
        );
    }
}

#[tokio::test]
async fn with_approval_on_a_landing_is_held_and_answered_as_held() {
    let scene = scene();
    let (_, token) = lead(&scene);
    let number = made(&scene, &token).await;
    scene
        .context
        .ledger
        .borrow()
        .sqlite()
        .execute("UPDATE project SET gate = 1", [])
        .unwrap();
    let said = task(&scene, &token, number, "look", json!({})).await;
    assert_eq!(said.0, 200, "{said:?}");
    let said = task(&scene, &token, number, "land", json!({})).await;
    assert_eq!(said.0, 200, "{said:?}");
    assert_eq!(said.1["held"]["state"], json!("gated"), "{said:?}");
    assert!(said.1.get("landed").is_none());
}

#[tokio::test]
async fn a_leads_integrate_under_its_feature_is_taken() {
    // The old step 12's refusal of a lead's --integrate was never built: this pins it.
    let scene = scene();
    let (_, token) = lead(&scene);
    let feature = open(&scene, &token).await;
    let said = post(
        &scene,
        &token,
        &json!({ "integrate": true, "tier": "standard", "feature": feature, "body": "Merge main in" })
            .to_string(),
    )
    .await;
    assert_eq!(said.0, 201, "{said:?}");
    assert_eq!(said.1["task"]["pool"], json!("integrator"));
    assert_eq!(said.1["task"]["under"], json!(format!("T-{feature}")));
}

#[tokio::test]
async fn coordinator_examples_with_tiers_and_placement_pass_the_task_route() {
    let scene = scene();
    let (_, token) = lead(&scene);
    let number = open(&scene, &token).await;
    for role in [None, Some("frontend"), Some("architect"), Some("integrate")] {
        let mut body = json!({ "tier": "standard", "body": "Prepare", "feature": number });
        if let Some(role) = role {
            body[role] = json!(true);
        }
        let said = post(&scene, &token, &body.to_string()).await;
        assert_eq!(said.0, 201, "{body}: {said:?}");
    }
    for role in ["review", "test"] {
        let mut body = json!({ "tier": "standard", "body": "Check", "of": number });
        body[role] = json!(true);
        let said = post(&scene, &scene.chief, &body.to_string()).await;
        assert_eq!(said.0, 201, "{body}: {said:?}");
    }
}
