//! Who reads and who sees, at the route (leads step 6). Every coordinator reads the board, any
//! thread, and what a member's window did; what a coordinator's own window did on a task it holds
//! is that coordinator's alone. A brief waiting for approval is seen by who wrote it, and the
//! human's by the chief. A lead is made through the ledger's own private `add_lead`, and given
//! its window's token as a window gets one.

use cf_ledger::{NewLead, NewTask};
use hyper::Method;
use serde_json::{json, Value};

use super::super::GATED;
use super::{get, refused};
use crate::api::routes::tests::support::{api, project_is};
use crate::api::waits::WAITS;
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

/// A task `from` gave `to` by name, with `body` as its brief: its number and its brief's id.
fn given(scene: &Scene, from: &str, to: &str, body: &str) -> (i64, i64) {
    let created = scene
        .context
        .ledger
        .borrow_mut()
        .create_task(
            scene.project.id,
            &NewTask {
                from: from.to_owned(),
                to: Some(to.to_owned()),
                body: body.to_owned(),
                ..NewTask::default()
            },
        )
        .expect("a task by name");
    (created.task.number, created.message.expect("a brief").id)
}

/// The brief `id` handed to its window, and `count` items its window wrote after it.
fn worked(scene: &Scene, id: i64, handle: &str, count: usize) {
    let mut ledger = scene.context.ledger.borrow_mut();
    ledger.begin_delivery(id).expect("begun");
    ledger
        .confirm_delivery(id, Some(&json!({ "item": "test" })))
        .expect("delivered");
    let project = ledger.project(scene.project.id).unwrap().unwrap();
    let window = project
        .participants
        .iter()
        .find(|p| p.handle == handle)
        .expect("the window")
        .id;
    let conversation = ledger.start_conversation(window, "claude-code").unwrap();
    let items: Vec<Value> = (1..=count)
        .map(|at| json!({ "id": format!("i{at}"), "role": "assistant", "text": format!("item {at}"), "complete": true }))
        .collect();
    ledger.copy_transcript(conversation.id, &items, 0).unwrap();
}

fn transcript(number: i64) -> String {
    format!("{number}/transcript")
}

fn not_yours_to_read(number: i64, whose: &str) -> String {
    format!("T-{number} is in @{whose}'s own conversation: ask it (cf ask @{whose} \"…\")")
}

#[tokio::test]
async fn the_chief_and_another_lead_read_a_lead_s_member_s_transcript_and_thread() {
    let scene = scene();
    let (lead, own) = lead_with_a_window(&scene);
    let (_, sibling) = lead_with_a_window(&scene);
    let (number, brief) = given(&scene, &lead, "zeus", "Parser");
    worked(&scene, brief, "zeus", 3);
    for token in [&scene.chief, &sibling, &own] {
        let (status, said) = get(&scene, token, &transcript(number)).await;
        assert_eq!((status, &said["total"]), (200, &json!(3)), "{said}");
        let (status, said) = get(&scene, token, &number.to_string()).await;
        assert_eq!(status, 200, "{said}");
        assert_eq!(said["task"]["body"], "Parser");
        assert_eq!(said["task"]["messages"][0]["id"], brief, "the thread");
    }
}

#[tokio::test]
async fn a_feature_s_transcript_is_its_lead_s_alone_and_the_chief_s_own_step_the_chief_s() {
    let scene = scene();
    let (lead, own) = lead_with_a_window(&scene);
    let (_, sibling) = lead_with_a_window(&scene);
    let (feature, brief) = given(&scene, "chief", &lead, "The site");
    worked(&scene, brief, &lead, 2);
    // The plain read, a page and a search: each is the lead's alone.
    for asked in ["", "?page=1", "?find=item"] {
        let route = format!("{}{asked}", transcript(feature));
        for token in [&scene.chief, &sibling] {
            let said = get(&scene, token, &route).await;
            assert_eq!(
                refused(&said),
                (
                    403,
                    "not-yours-to-read",
                    not_yours_to_read(feature, &lead).as_str()
                ),
                "{route}"
            );
        }
        let (status, said) = get(&scene, &own, &route).await;
        assert_eq!(status, 200, "{route}: {said}");
    }
    let (status, said) = get(&scene, &own, &transcript(feature)).await;
    assert_eq!((status, &said["total"]), (200, &json!(2)), "{said}");
    // The thread is every coordinator's, the feature's included.
    let (status, _) = get(&scene, &scene.chief, &feature.to_string()).await;
    assert_eq!(status, 200);
    // What the chief's own window did on a task it holds is the chief's.
    let (humans, brief) = given(&scene, "human", "chief", "From the page");
    worked(&scene, brief, "chief", 1);
    let said = get(&scene, &own, &transcript(humans)).await;
    assert_eq!(
        refused(&said),
        (
            403,
            "not-yours-to-read",
            not_yours_to_read(humans, "chief").as_str()
        )
    );
    let (status, said) = get(&scene, &scene.chief, &transcript(humans)).await;
    assert_eq!((status, &said["total"]), (200, &json!(1)), "{said}");
    // And the chief's own step, which no member works on.
    let (step, _) = given(&scene, "chief", "chief", "Check the parser");
    let said = get(&scene, &own, &transcript(step)).await;
    assert_eq!(
        refused(&said),
        (
            403,
            "not-yours-to-read",
            not_yours_to_read(step, "chief").as_str()
        )
    );
    let (status, _) = get(&scene, &scene.chief, &transcript(step)).await;
    assert_eq!(status, 200);
}

/// The title a caller's list gives task `number`.
async fn listed_title(scene: &Scene, token: &str, number: i64) -> String {
    let (status, said) = api(scene, Method::GET, "/api/tasks", token, "").await;
    assert_eq!(status, 200, "{said}");
    let cards = said["open"]
        .as_array()
        .unwrap()
        .iter()
        .chain(
            said["lanes"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|lane| lane["tasks"].as_array().unwrap()),
        )
        .cloned()
        .collect::<Vec<_>>();
    cards
        .iter()
        .find(|card| card["number"] == number)
        .unwrap_or_else(|| panic!("T-{number} in {said}"))["title"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// Whether `token`'s view of task `number` gives its brief: its words and title, in the task and
/// in the list. A view that does not give it has neither anywhere.
async fn sees(scene: &Scene, token: &str, number: i64, words: &str) -> bool {
    sees_held(scene, token, number, words, GATED).await
}

/// [`sees`], where a brief that is not given is held for `held` (the gate's, or the Resume's).
async fn sees_held(scene: &Scene, token: &str, number: i64, words: &str, held: &str) -> bool {
    let (status, said) = get(scene, token, &number.to_string()).await;
    assert_eq!(status, 200, "{said}");
    let listed = listed_title(scene, token, number).await;
    if said["task"]["body"] == words {
        assert_eq!(said["task"]["title"], words, "{said}");
        assert_eq!(listed, words);
        true
    } else {
        assert_eq!(said["task"]["body"], "", "{said}");
        assert_eq!(said["task"]["title"], held, "{said}");
        assert_eq!(listed, held);
        assert!(!said.to_string().contains(words), "{said}");
        false
    }
}

fn gated_scene() -> Scene {
    let scene = scene();
    scene
        .context
        .ledger
        .borrow_mut()
        .set_gate(scene.project.id, true)
        .unwrap();
    scene
}

#[tokio::test]
async fn a_lead_s_brief_waiting_for_approval_is_seen_by_the_lead_alone() {
    let scene = gated_scene();
    let (lead, own) = lead_with_a_window(&scene);
    let (_, sibling) = lead_with_a_window(&scene);
    let (leads, _) = given(&scene, &lead, "zeus", "Lexer");
    assert!(
        sees(&scene, &own, leads, "Lexer").await,
        "its author sees it"
    );
    assert!(
        !sees(&scene, &scene.chief, leads, "Lexer").await,
        "the chief does not"
    );
    assert!(
        !sees(&scene, &sibling, leads, "Lexer").await,
        "nor another lead"
    );
}

#[tokio::test]
async fn the_chief_s_brief_waiting_for_approval_is_the_chief_s_and_no_lead_s() {
    let scene = gated_scene();
    let (lead, own) = lead_with_a_window(&scene);
    let (chiefs, _) = given(&scene, "chief", "zeus", "Parser");
    assert!(sees(&scene, &scene.chief, chiefs, "Parser").await);
    assert!(!sees(&scene, &own, chiefs, "Parser").await);
    // A feature's brief too: the lead it is for does not see it before the person lets it go.
    let (feature, _) = given(&scene, "chief", &lead, "The site");
    assert!(sees(&scene, &scene.chief, feature, "The site").await);
    assert!(!sees(&scene, &own, feature, "The site").await);
}

#[tokio::test]
async fn the_human_s_brief_waiting_for_the_resume_is_shown_to_the_chief_and_no_lead() {
    let scene = scene();
    let (_, own) = lead_with_a_window(&scene);
    let (humans, _) = given(&scene, "human", "zeus", "Printer");
    project_is(&scene, "suspended");
    assert!(sees_held(&scene, &scene.chief, humans, "Printer", WAITS).await);
    assert!(!sees_held(&scene, &own, humans, "Printer", WAITS).await);
}

/// A removed lead's brief, its task now the chief's: the chief sees its number and state, and its
/// words once the person approved them.
#[tokio::test]
async fn a_removed_lead_s_gated_brief_is_the_chief_s_by_number_and_its_words_once_approved() {
    let scene = gated_scene();
    let (lead, _) = lead_with_a_window(&scene);
    let (number, brief) = given(&scene, &lead, "zeus", "Lexer");
    {
        let ledger = scene.context.ledger.borrow();
        let db = ledger.sqlite();
        db.execute(
            "UPDATE task SET added_by_id = requester_id,
               requester_id = (SELECT id FROM participant WHERE handle = 'chief')
             WHERE number = ?",
            [number],
        )
        .unwrap();
        db.execute(
            "UPDATE participant SET left_at = '2026-11-29T09:00:00.000Z' WHERE handle = ?",
            [&lead],
        )
        .unwrap();
    }
    let (status, said) = get(&scene, &scene.chief, &number.to_string()).await;
    assert_eq!(status, 200);
    assert_eq!(
        (&said["task"]["number"], &said["task"]["state"]),
        (&json!(number), &json!("queued"))
    );
    assert!(!sees(&scene, &scene.chief, number, "Lexer").await);
    scene
        .context
        .ledger
        .borrow_mut()
        .approve_message(brief, "human")
        .unwrap();
    assert!(sees(&scene, &scene.chief, number, "Lexer").await);
}
