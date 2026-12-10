//! `GET /api/whoami`: who the window is, and the task it has in progress.

use hyper::Method;
use serde_json::json;

use crate::api::routes::tests::support::{api, open_task, working_task};
use crate::testing::scene;

#[tokio::test]
async fn a_window_with_no_task_is_told_its_project_and_itself_and_a_null_task() {
    let scene = scene();
    let (status, said) = api(&scene, Method::GET, "/api/whoami", &scene.chief, "").await;
    assert_eq!(status, 200);
    assert_eq!(
        said.to_string(),
        r#"{"project":{"id":1,"name":"app","directory":"/work/app"},"participant":{"handle":"chief","role":"chief"},"task":null}"#,
        "the fields in the order Node said them"
    );
    let (_, said) = api(&scene, Method::GET, "/api/whoami", &scene.zeus, "").await;
    assert_eq!(
        said["participant"],
        json!({ "handle": "zeus", "role": "worker" })
    );
}

#[tokio::test]
async fn the_task_it_has_in_progress_is_summarised_without_its_brief() {
    let scene = scene();
    let number = working_task(&scene);
    let (status, said) = api(&scene, Method::GET, "/api/whoami", &scene.zeus, "").await;
    assert_eq!(status, 200);
    let task = said["task"].to_string();
    assert!(
        task.starts_with(&format!(
            r#"{{"number":{number},"title":"Parser","state":"working","requester":"chief","assignee":"zeus","pool":null,"tier":null,"needs":[],"blockedBy":[],"updatedAt":""#
        )),
        "{task}"
    );
    assert!(!task.contains("\"body\""), "{task}");
    assert!(
        !task.contains("\"kind\""),
        "Node's `kind` was never there: {task}"
    );
    // The one who gave it has none in progress.
    let (_, said) = api(&scene, Method::GET, "/api/whoami", &scene.chief, "").await;
    assert_eq!(said["task"], json!(null));
}

#[tokio::test]
async fn a_task_still_arriving_or_waiting_on_the_board_is_not_in_progress() {
    let scene = scene();
    // Given by name and not yet delivered: queued for the window.
    scene
        .context
        .ledger
        .borrow_mut()
        .create_task(
            scene.project.id,
            &cf_ledger::NewTask {
                from: "chief".to_owned(),
                to: Some("zeus".to_owned()),
                body: "Arriving".to_owned(),
                ..cf_ledger::NewTask::default()
            },
        )
        .unwrap();
    open_task(&scene);
    let (_, said) = api(&scene, Method::GET, "/api/whoami", &scene.zeus, "").await;
    assert_eq!(said["task"], json!(null));
    assert_eq!(scene.kicks.get(), 0, "a read wakes nothing");
}

/// A window whose session a 3.0.7 ledger gave a copy is told no copy: ConsensFlow does nothing
/// with git, and every window works in the project's folder.
#[tokio::test]
async fn a_window_with_a_copy_from_before_is_told_no_copy() {
    let scene = scene();
    let (window, folder) = {
        let mut ledger = scene.context.ledger.borrow_mut();
        cf_ledger::testing::switch_copies(&ledger, scene.project.id, true);
        let created = ledger
            .create_task(
                scene.project.id,
                &cf_ledger::NewTask {
                    from: "chief".to_owned(),
                    pool: Some("worker".to_owned()),
                    tier: Some("standard".to_owned()),
                    body: "In a copy".to_owned(),
                    ..cf_ledger::NewTask::default()
                },
            )
            .unwrap();
        let id_of = |ledger: &cf_ledger::Ledger, handle: &str| {
            ledger
                .project(scene.project.id)
                .unwrap()
                .unwrap()
                .participants
                .into_iter()
                .find(|participant| participant.handle == handle)
                .unwrap()
                .id
        };
        let zeus = id_of(&ledger, "zeus");
        ledger
            .assign_task(scene.project.id, created.task.number, zeus)
            .unwrap();
        let session = ledger
            .task(scene.project.id, created.task.number)
            .unwrap()
            .unwrap()
            .task
            .assignee
            .unwrap();
        let window = id_of(&ledger, &session);
        let copy = ledger.participant_copy(window).unwrap().expect("its copy");
        let folder = "/copies/1-abcdef/app".to_owned();
        ledger
            .copy_named(
                copy,
                &cf_ledger::Named {
                    folder: folder.clone(),
                    branch: "cf/T-2".to_owned(),
                    base: "0".repeat(40),
                },
            )
            .unwrap();
        ledger.copy_made(copy, &[]).unwrap();
        (window, folder)
    };
    let token = scene
        .context
        .credentials
        .issue(scene.project.id, window)
        .unwrap();
    let (status, said) = api(&scene, Method::GET, "/api/whoami", &token, "").await;
    assert_eq!(status, 200);
    assert_eq!(said["project"]["directory"], json!("/work/app"));
    // ConsensFlow names no copy: the window is told its project's folder alone.
    assert!(said.get("copy").is_none(), "{said}");
    assert!(!said.to_string().contains(&folder), "{said}");
}

/// A lead is told what it leads, whole, and whether it works with its own hands, under its
/// participant (leads step 11c); the chief and the members are told as before.
#[tokio::test]
async fn a_lead_is_told_its_scope_and_own_hands_under_its_participant() {
    let scene = scene();
    let (_, chief_before) = api(&scene, Method::GET, "/api/whoami", &scene.chief, "").await;
    let (_, zeus_before) = api(&scene, Method::GET, "/api/whoami", &scene.zeus, "").await;
    let scope = format!("Reports.{}", " Run cf staff first.".repeat(260));
    let lead = scene
        .context
        .ledger
        .borrow_mut()
        .add_lead(
            scene.project.id,
            &cf_ledger::NewLead {
                harness: "claude-code".into(),
                model: None,
                effort: None,
                model_name: None,
                scope: scope.clone(),
                own_hands: true,
            },
        )
        .unwrap();
    let token = scene
        .context
        .credentials
        .issue(scene.project.id, lead.id)
        .unwrap();
    let (status, said) = api(&scene, Method::GET, "/api/whoami", &token, "").await;
    assert_eq!(status, 200);
    assert_eq!(
        said["participant"],
        json!({ "handle": "lead-1", "role": "lead", "lead": { "scope": scope, "ownHands": true } })
    );
    let (_, chief) = api(&scene, Method::GET, "/api/whoami", &scene.chief, "").await;
    let (_, zeus) = api(&scene, Method::GET, "/api/whoami", &scene.zeus, "").await;
    assert_eq!(chief.to_string(), chief_before.to_string());
    assert_eq!(zeus.to_string(), zeus_before.to_string());
}
