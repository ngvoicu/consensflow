//! `POST /api/answers`: what it reads and in what order, whom it refuses,
//! and that the dispatcher is woken once the answer is written and never
//! for one that was refused.

use cf_ledger::MessageView;
use hyper::Method;
use serde_json::{json, Value};

use super::*;
use crate::api::callers::caller_of;
use crate::api::routes::tests::support::{
    api, note_for_zeus, project_is, question_on, session_task_at_work, state_of, working_question,
    working_task,
};
use crate::api::waits::WAITS;
use crate::testing::{request, said, scene, Scene};

/// `POST /api/answers` from the window of `token`, with `body` as its text.
async fn post(scene: &Scene, token: &str, body: &str) -> (u16, Value) {
    let asked = request(Method::POST, "/api/answers", Some(token), body);
    let caller = caller_of(&scene.context, &asked).unwrap();
    said(handle(&scene.context, &caller, asked).await)
}

/// The answer to the scene's question, as zeus's inbox holds it, or none while it waits.
fn answer_to(scene: &Scene) -> Option<cf_ledger::MessageView> {
    let zeus = scene
        .project
        .participants
        .iter()
        .find(|participant| participant.handle == "zeus")
        .unwrap()
        .id;
    let inbox = scene.context.ledger.borrow().inbox(zeus, 100).unwrap();
    inbox
        .into_iter()
        .filter(|message| message.kind == "answer" && message.reply_to == Some(scene.question.id))
        .filter(|message| message.state != "cancelled")
        .min_by_key(|message| message.id)
}

#[tokio::test]
async fn the_chief_answers_in_words_and_the_answer_is_created_and_the_dispatcher_woken() {
    let scene = scene();
    let body = json!({ "question": scene.question.id, "body": "The first." }).to_string();
    let (status, said) = post(&scene, &scene.chief, &body).await;
    assert_eq!(status, 201);
    let message = &said["message"];
    assert_eq!(message["kind"], "answer");
    assert_eq!(message["sender"], "chief");
    assert_eq!(message["recipient"], "zeus");
    assert_eq!(message["preview"], "The first.");
    assert_eq!(scene.kicks.get(), 1, "woken once, after the write");
    assert_eq!(
        answer_to(&scene).map(|found| found.body),
        Some("The first.".to_owned())
    );
}

#[tokio::test]
async fn the_answer_route_refuses_a_question_whose_task_was_taken_back() {
    let scene = scene();
    let number = session_task_at_work(&scene);
    let (question, old) = {
        let mut ledger = scene.context.ledger.borrow_mut();
        let old = ledger
            .task(scene.project.id, number)
            .unwrap()
            .unwrap()
            .task
            .assignee
            .unwrap();
        let question = ledger
            .ask(
                scene.project.id,
                &cf_ledger::NewQuestion {
                    from: Some(old.clone()),
                    to: "chief".to_owned(),
                    task: Some(number),
                    body: Some("Which format?".to_owned()),
                    ..cf_ledger::NewQuestion::default()
                },
            )
            .unwrap();
        ledger.begin_delivery(question.id).unwrap();
        ledger.confirm_delivery(question.id, None).unwrap();
        ledger
            .release_task(scene.project.id, number, "by @human")
            .unwrap();
        (question, old)
    };
    let body = json!({ "question": question.id, "body": "Use JSON" }).to_string();
    let (status, said) = post(&scene, &scene.chief, &body).await;
    assert_eq!(status, 409, "{said}");
    assert_eq!(said["error"], "question-moved");
    let words = said["message"].as_str().unwrap();
    assert!(
        words.contains("open")
            && words.contains("standard")
            && !words.contains("starts over without the old conversation")
            && words.contains("cf tell T-1"),
        "{words}"
    );
    assert_eq!(scene.kicks.get(), 0, "a refusal wakes no delivery");
    let ledger = scene.context.ledger.borrow();
    let old_id = ledger
        .project(scene.project.id)
        .unwrap()
        .unwrap()
        .participants
        .into_iter()
        .find(|p| p.handle == old)
        .unwrap()
        .id;
    assert!(ledger
        .pending(old_id)
        .unwrap()
        .iter()
        .all(|m| m.reply_to != Some(question.id)));
}

#[tokio::test]
async fn the_answer_may_be_by_choices() {
    let scene = scene();
    // The question has options to choose from.
    let asked = scene
        .context
        .ledger
        .borrow_mut()
        .ask(
            scene.project.id,
            &cf_ledger::NewQuestion {
                from: Some("zeus".to_owned()),
                to: "chief".to_owned(),
                questions: Some(json!([{
                    "question": "Which?",
                    "header": "Pick",
                    "options": [{ "label": "A" }, { "label": "B" }]
                }])),
                ..cf_ledger::NewQuestion::default()
            },
        )
        .unwrap();
    let body = json!({ "question": asked.id, "choices": [["A"]] }).to_string();
    let (status, said) = post(&scene, &scene.chief, &body).await;
    assert_eq!(status, 201, "{said}");
    assert_eq!(said["message"]["choices"], json!([["A"]]));
}

#[tokio::test]
async fn a_text_of_several_lines_answers_a_question_with_options_whole() {
    // T-637: the lines were read as one answer each, and a question with one set of options
    // refused a heredoc with "one answer per question (1)".
    let scene = scene();
    let asked = scene
        .context
        .ledger
        .borrow_mut()
        .ask(
            scene.project.id,
            &cf_ledger::NewQuestion {
                from: Some("zeus".to_owned()),
                to: "chief".to_owned(),
                questions: Some(json!([{
                    "question": "Which?",
                    "header": "Pick",
                    "options": [{ "label": "Approve live tests" }, { "label": "Offline only" }]
                }])),
                ..cf_ledger::NewQuestion::default()
            },
        )
        .unwrap();
    let words = "Approve live tests, with these:\n- the cheap models only\n- stop at the first red";
    let body = json!({ "question": asked.id, "body": words }).to_string();
    let (status, said) = post(&scene, &scene.chief, &body).await;
    assert_eq!(status, 201, "{said}");
    assert_eq!(said["message"]["choices"], json!([[words]]));
}

#[tokio::test]
async fn an_answer_that_is_too_many_lines_for_the_questions_says_how_many_it_has() {
    let scene = scene();
    let asked = scene
        .context
        .ledger
        .borrow_mut()
        .ask(
            scene.project.id,
            &cf_ledger::NewQuestion {
                from: Some("zeus".to_owned()),
                to: "chief".to_owned(),
                questions: Some(json!([
                    { "question": "Which?", "header": "One", "options": [{ "label": "A" }] },
                    { "question": "And?", "header": "Two", "options": [{ "label": "B" }] },
                ])),
                ..cf_ledger::NewQuestion::default()
            },
        )
        .unwrap();
    let body = json!({ "question": asked.id, "body": "A\nB\nC" }).to_string();
    let (status, said) = post(&scene, &scene.chief, &body).await;
    assert_eq!(status, 400, "{said}");
    assert!(
        said["message"]
            .as_str()
            .unwrap()
            .contains("this ask has 2 questions; give one answer to each, one line each"),
        "{said}"
    );
}

#[tokio::test]
async fn a_whole_number_in_any_spelling_names_the_question() {
    let scene = scene();
    let id = scene.question.id;
    let body = format!(r#"{{"question": {id}.0, "body": "Yes"}}"#);
    let (status, _) = post(&scene, &scene.chief, &body).await;
    assert_eq!(status, 201);
}

#[tokio::test]
async fn what_is_no_positive_whole_number_names_no_question_and_is_quoted_as_it_was_written() {
    let scene = scene();
    for (written, said) in [
        (r#"{"body":"x"}"#, "undefined"),
        (r#"{"question":null,"body":"x"}"#, "null"),
        (r#"{"question":"3","body":"x"}"#, "3"),
        (r#"{"question":0,"body":"x"}"#, "0"),
        (r#"{"question":-4,"body":"x"}"#, "-4"),
        (r#"{"question":2.5,"body":"x"}"#, "2.5"),
        (r#"{"question":true,"body":"x"}"#, "true"),
        (r#"{"question":[1,2],"body":"x"}"#, "1,2"),
        (r#"{"question":{"a":1},"body":"x"}"#, "[object Object]"),
        (
            r#"{"question":99999999999999999999,"body":"x"}"#,
            "100000000000000000000",
        ),
        (r#"{"question":1e21,"body":"x"}"#, "1e+21"),
    ] {
        let (status, body) = post(&scene, &scene.chief, written).await;
        assert_eq!(status, 404, "{written}");
        assert_eq!(
            body,
            json!({ "error": "unknown-message", "message": format!("no question m-{said} in this project") }),
            "{written}"
        );
    }
    assert_eq!(scene.kicks.get(), 0);
    assert!(answer_to(&scene).is_none());
}

#[tokio::test]
async fn a_message_that_is_no_question_or_is_of_another_project_is_not_answered() {
    let scene = scene();
    let note = scene
        .context
        .ledger
        .borrow_mut()
        .note(
            scene.project.id,
            &cf_ledger::NewNote {
                from: Some("chief".to_owned()),
                to: "zeus".to_owned(),
                body: "FYI".to_owned(),
                task: None,
            },
        )
        .unwrap();
    let body = json!({ "question": note.id, "body": "x" }).to_string();
    let (status, said) = post(&scene, &scene.zeus, &body).await;
    assert_eq!(
        (status, said["error"].as_str()),
        (404, Some("unknown-message"))
    );

    // The same question as a window of another project reads it: no such question there.
    let other = scene
        .context
        .ledger
        .borrow_mut()
        .create_project(&cf_ledger::NewProject {
            directory: "/work/other".to_owned(),
            name: "other".to_owned(),
            chief: Some(cf_ledger::NewChief {
                harness: "claude-code".to_owned(),
                model: Some("mybuilder".to_owned()),
                effort: None,
                model_name: None,
            }),
            leads: Vec::new(),
            staff: Vec::new(),
            gate: false,
            wake_up: None,
            specs: None,
            staff_rules: None,
            compaction: None,
            advisor_tool: false,
            prompt_suggestion: false,
            own_hands: false,
        })
        .unwrap();
    let chief = other
        .participants
        .iter()
        .find(|p| p.handle == "chief")
        .unwrap();
    let token = scene.context.credentials.issue(other.id, chief.id).unwrap();
    let body = json!({ "question": scene.question.id, "body": "x" }).to_string();
    let (status, said) = post(&scene, &token, &body).await;
    assert_eq!(status, 404);
    assert_eq!(
        said["message"],
        format!("no question m-{} in this project", scene.question.id)
    );
    assert_eq!(scene.kicks.get(), 0);
}

#[tokio::test]
async fn what_the_ledger_refuses_is_said_with_its_status_and_wakes_nothing() {
    let scene = scene();
    // An answer with no words and no choices.
    let body = json!({ "question": scene.question.id }).to_string();
    let (status, said) = post(&scene, &scene.chief, &body).await;
    assert!((400..500).contains(&status), "{status} {said}");
    assert!(said["error"].is_string() && said["message"].is_string());
    assert_eq!(scene.kicks.get(), 0);
    assert!(answer_to(&scene).is_none());
}

#[tokio::test]
async fn the_body_is_read_first_so_a_bad_one_is_refused_before_anything_is_asked_of_the_ledger() {
    let scene = scene();
    for (written, status, error) in [
        ("not json", 400, "invalid-json"),
        ("[1]", 400, "invalid-json"),
        (&"x".repeat(3 * 1024 * 1024), 413, "too-large"),
    ] {
        let (got, said) = post(&scene, &scene.chief, written).await;
        assert_eq!((got, said["error"].as_str()), (status, Some(error)));
    }
    assert_eq!(scene.kicks.get(), 0);
}

/// `POST /api/answers/<id>/receipt` from the window of `token`, with `body` as its text.
async fn receipt_from(scene: &Scene, token: &str, id: &str, body: &str) -> (u16, Value) {
    let target = format!("/api/answers/{id}/receipt");
    let asked = request(Method::POST, &target, Some(token), body);
    let caller = caller_of(&scene.context, &asked).unwrap();
    said(receipt(&scene.context, &caller, asked, id).await)
}

const HANDED_OVER: &str = r#"{"received":true}"#;
const NOT_HANDED_OVER: &str = r#"{"received":false}"#;

/// zeus's question on its working task, the chief's choice for it, and the
/// claim of zeus's door on that answer: the question's number and the answer.
fn claimed(scene: &Scene) -> (i64, MessageView) {
    let question = working_question(scene);
    let answer = scene.choose(question.id, "red");
    scene.claim(question.id);
    (question.id, answer)
}

#[tokio::test]
async fn a_door_that_handed_its_answer_over_makes_it_read_and_wakes_the_dispatcher() {
    let scene = scene();
    let (_, answer) = claimed(&scene);
    assert_eq!(state_of(&scene, 1), "working", "the answer is on its way");
    assert_eq!(scene.kicks.get(), 0);
    let (status, said) =
        receipt_from(&scene, &scene.zeus, &answer.id.to_string(), HANDED_OVER).await;
    assert_eq!(status, 200, "{said}");
    assert_eq!(said["message"]["id"], answer.id);
    assert_eq!(said["message"]["state"], "read");
    let read = scene.message(answer.id);
    assert_eq!(read.receipt, json!({ "door": true }));
    assert!(read.delivered_at.is_some());
    assert_eq!(state_of(&scene, 1), "working", "what it asked is answered");
    assert_eq!(scene.logged("message.read"), 1);
    assert_eq!(scene.next_for_zeus(), None, "nothing is left to paste");
    assert_eq!(scene.kicks.get(), 1);
}

#[tokio::test]
async fn an_answer_read_already_is_ok_and_writes_nothing_more_by_whichever_way_it_was_read() {
    let scene = scene();
    let (_, answer) = claimed(&scene);
    let id = answer.id.to_string();
    // The door's own receipt, said twice: a reply that was lost.
    for _ in 0..2 {
        let (status, said) = receipt_from(&scene, &scene.zeus, &id, HANDED_OVER).await;
        assert_eq!(
            (status, said["message"]["state"].as_str()),
            (200, Some("read"))
        );
    }
    assert_eq!(scene.logged("message.read"), 1, "read once");
    assert_eq!(scene.message(answer.id).receipt, json!({ "door": true }));

    // An answer `cf inbox read` served while the door held it, and then the door says so.
    let question = question_on(&scene, 1);
    let other = scene.choose(question.id, "blue");
    scene.claim(question.id);
    let zeus = scene.id("zeus");
    scene
        .context
        .ledger
        .borrow_mut()
        .receive_read(
            zeus,
            &[other.id],
            cf_ledger::Read::Inbox,
            &cf_proto::cf_word::CfWord::bare(),
        )
        .unwrap();
    let (status, _) = receipt_from(&scene, &scene.zeus, &other.id.to_string(), HANDED_OVER).await;
    assert_eq!(status, 200);
    assert_eq!(scene.message(other.id).receipt, json!({ "read": "inbox" }));
    assert_eq!(scene.logged("message.read"), 2, "each was read once");
}

#[tokio::test]
async fn an_answer_to_a_question_on_no_task_is_read_and_moves_no_task() {
    let scene = scene();
    let chief = scene.id("chief");
    let answer = scene
        .context
        .ledger
        .borrow_mut()
        .answer(scene.question.id, chief, Some(&json!("Yes")), None)
        .unwrap();
    let (status, said) =
        receipt_from(&scene, &scene.zeus, &answer.id.to_string(), HANDED_OVER).await;
    assert_eq!(status, 200, "{said}");
    assert_eq!(scene.message(answer.id).state, "read");
    assert_eq!(scene.kicks.get(), 1);
}

#[tokio::test]
async fn a_receipt_at_a_door_a_pause_shut_is_refused_and_the_answer_stays_to_come_as_a_message() {
    let scene = scene();
    let (_, answer) = claimed(&scene);
    // The pause voids the claim and shuts the door; the answer waits for the words that resume the task.
    scene.pause();
    let (status, said) =
        receipt_from(&scene, &scene.zeus, &answer.id.to_string(), HANDED_OVER).await;
    assert_eq!(status, 409);
    assert_eq!(
        said,
        json!({
            "error": "door-closed",
            "message": format!("m-{} is not answered here: it comes to you as a message", answer.id),
        })
    );
    assert_eq!(scene.message(answer.id).state, "queued");
    assert_eq!(scene.logged("message.read"), 0);
    assert_eq!(scene.kicks.get(), 0, "nothing was written");
}

#[tokio::test]
async fn a_receipt_for_an_answer_pasted_as_text_is_refused_whether_it_is_being_pasted_or_was() {
    let scene = scene();
    let (_, answer) = claimed(&scene);
    // The window rested before the door said anything: its claim is voided and the answer is pasted.
    let zeus = scene.id("zeus");
    {
        let mut ledger = scene.context.ledger.borrow_mut();
        ledger
            .release_claims(zeus, "its window is at rest")
            .unwrap();
        ledger.begin_delivery(answer.id).unwrap();
    }
    let id = answer.id.to_string();
    let (status, said) = receipt_from(&scene, &scene.zeus, &id, HANDED_OVER).await;
    assert_eq!((status, said["error"].as_str()), (409, Some("door-closed")));
    assert_eq!(scene.message(answer.id).state, "delivering");
    scene
        .context
        .ledger
        .borrow_mut()
        .confirm_delivery(answer.id, Some(&json!({ "item": "pasted" })))
        .unwrap();
    let (status, said) = receipt_from(&scene, &scene.zeus, &id, HANDED_OVER).await;
    assert_eq!((status, said["error"].as_str()), (409, Some("door-closed")));
    let pasted = scene.message(answer.id);
    assert_eq!(pasted.state, "delivered");
    assert_eq!(
        pasted.receipt,
        json!({ "item": "pasted" }),
        "the paste's receipt stands"
    );
    assert_eq!(scene.kicks.get(), 0);
}

#[tokio::test]
async fn a_door_that_did_not_hand_its_answer_over_gives_the_claim_back_and_wakes_the_dispatcher() {
    let scene = scene();
    let (_, answer) = claimed(&scene);
    assert_eq!(scene.next_for_zeus(), None, "claimed: the paste skips it");
    let (status, said) =
        receipt_from(&scene, &scene.zeus, &answer.id.to_string(), NOT_HANDED_OVER).await;
    assert_eq!(status, 200, "{said}");
    assert_eq!(said["message"]["state"], "queued");
    assert_eq!(
        scene.next_for_zeus(),
        Some("H: red".to_owned()),
        "the ledger's to deliver again"
    );
    assert_eq!(scene.logged("message.read"), 0);
    assert_eq!(state_of(&scene, 1), "working", "the answer is on its way");
    assert_eq!(scene.kicks.get(), 1);
}

/// A receipt says back the answer it was about: while the project is closed, a
/// window that says it was handed nothing of an answer still queued (claimed or
/// not) is told none of it, which would hand it over all the same (round 6's
/// look at every route that says a message's text).
#[tokio::test]
async fn while_the_project_is_closed_a_receipt_of_nothing_handed_says_none_of_the_answer() {
    let scene = scene();
    let question = working_question(&scene);
    let answer = scene.choose(question.id, "red");
    project_is(&scene, "suspended");

    let (status, said) =
        receipt_from(&scene, &scene.zeus, &answer.id.to_string(), NOT_HANDED_OVER).await;

    assert_eq!(status, 200, "{said}");
    assert_eq!(
        (&said["message"]["preview"], &said["message"]["choices"]),
        (&json!(WAITS), &Value::Null)
    );
    assert_eq!(scene.message(answer.id).state, "queued");
}

#[tokio::test]
async fn a_receipt_that_does_not_say_whether_it_was_handed_over_is_refused_and_changes_nothing() {
    let scene = scene();
    let (_, answer) = claimed(&scene);
    let id = answer.id.to_string();
    for written in [
        "{}",
        r#"{"received":"yes"}"#,
        r#"{"received":1}"#,
        r#"{"received":null}"#,
    ] {
        let (status, said) = receipt_from(&scene, &scene.zeus, &id, written).await;
        assert_eq!(status, 400, "{written}");
        assert_eq!(
            said,
            json!({ "error": "invalid-receipt", "message": "received is true (handed over) or false (not)" }),
            "{written}"
        );
    }
    for (written, status, error) in [
        ("not json", 400, "invalid-json"),
        ("[1]", 400, "invalid-json"),
        (&"x".repeat(3 * 1024 * 1024), 413, "too-large"),
    ] {
        let (got, said) = receipt_from(&scene, &scene.zeus, &id, written).await;
        assert_eq!((got, said["error"].as_str()), (status, Some(error)));
    }
    assert_eq!(scene.kicks.get(), 0);
    assert_eq!(scene.next_for_zeus(), None, "the claim stands");
}

#[tokio::test]
async fn only_the_one_an_answer_was_for_may_say_it_was_handed_over_and_only_of_an_answer() {
    let scene = scene();
    let (question, answer) = claimed(&scene);
    for (token, id) in [
        (&scene.chief, answer.id.to_string()),
        (&scene.zeus, question.to_string()),
        (&scene.zeus, "99999".to_owned()),
        (&scene.zeus, "99999999999999999999".to_owned()),
    ] {
        let (status, said) = receipt_from(&scene, token, &id, HANDED_OVER).await;
        assert_eq!(status, 404, "{id}");
        assert_eq!(said["error"], "unknown-message", "{id}");
    }
    let (_, said) = receipt_from(&scene, &scene.chief, &answer.id.to_string(), HANDED_OVER).await;
    assert_eq!(
        said["message"],
        format!("no answer m-{} for you", answer.id)
    );
    assert_eq!(scene.message(answer.id).state, "queued", "nothing was read");
    assert_eq!(scene.kicks.get(), 0);
}

/// `POST /api/answers/read` from the window of `token`, with `body` as its text.
async fn read_from(scene: &Scene, token: &str, body: &str) -> (u16, Value) {
    let asked = request(Method::POST, "/api/answers/read", Some(token), body);
    let caller = caller_of(&scene.context, &asked).unwrap();
    said(read(&scene.context, &caller, asked).await)
}

fn said_read(ids: &[i64], via: &str) -> String {
    json!({ "answers": ids, "via": via }).to_string()
}

#[tokio::test]
async fn answers_cf_wrote_whole_are_received_by_the_one_they_are_for_and_the_dispatcher_is_woken() {
    let scene = scene();
    let question = working_question(&scene);
    let first = scene.choose(question.id, "red");
    let other = question_on(&scene, 1);
    assert_eq!(state_of(&scene, 1), "waiting");
    // The first, said to have been read with `cf task get`: the other is unanswered.
    let (status, said) = read_from(&scene, &scene.zeus, &said_read(&[first.id], "task")).await;
    assert_eq!((status, said), (200, json!({})));
    let read = scene.message(first.id);
    assert_eq!(read.state, "read");
    assert_eq!(read.receipt, json!({ "read": "task" }));
    assert!(read.delivered_at.is_some());
    assert_eq!(
        state_of(&scene, 1),
        "waiting",
        "the other question has no answer yet"
    );
    assert_eq!(scene.logged("message.read"), 1);
    assert_eq!(scene.kicks.get(), 1, "the dispatcher is woken");
    // The other answer ends the wait, before `cf inbox read` receives it.
    let second = scene.choose(other.id, "blue");
    assert_eq!(state_of(&scene, 1), "working");
    let (status, _) = read_from(&scene, &scene.zeus, &said_read(&[second.id], "inbox")).await;
    assert_eq!(status, 200);
    assert_eq!(scene.message(second.id).receipt, json!({ "read": "inbox" }));
    assert_eq!(state_of(&scene, 1), "working");
    assert_eq!(scene.kicks.get(), 2);
}

#[tokio::test]
async fn an_answer_a_door_claimed_is_received_by_a_read_and_its_claim_is_given_up() {
    let scene = scene();
    let (_, answer) = claimed(&scene);
    assert_eq!(scene.next_for_zeus(), None, "claimed: the paste skips it");
    let (status, _) = read_from(&scene, &scene.zeus, &said_read(&[answer.id], "inbox")).await;
    assert_eq!(status, 200);
    assert_eq!(scene.message(answer.id).receipt, json!({ "read": "inbox" }));
    assert_eq!(state_of(&scene, 1), "working");
    assert_eq!(scene.next_for_zeus(), None, "nothing is left to paste");
}

#[tokio::test]
async fn what_is_not_a_queued_answer_for_the_caller_is_left_as_it_is_and_wakes_nothing() {
    let scene = scene();
    let (_, answer) = claimed(&scene);
    let note = note_for_zeus(&scene, 1, "Mind the tests");
    // Said by the chief, who is not the one it was for; a note; a message that is not there.
    let (status, _) = read_from(
        &scene,
        &scene.chief,
        &said_read(&[answer.id, scene.question.id], "task"),
    )
    .await;
    assert_eq!(status, 200);
    let (status, _) = read_from(
        &scene,
        &scene.zeus,
        &said_read(&[note.id, 99_999, -1, 0], "task"),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(scene.message(answer.id).state, "queued");
    assert_eq!(scene.message(note.id).state, "queued");
    assert_eq!(scene.logged("message.read"), 0);
    assert_eq!(scene.kicks.get(), 0);
    // An answer received is not received twice.
    read_from(&scene, &scene.zeus, &said_read(&[answer.id], "task")).await;
    read_from(&scene, &scene.zeus, &said_read(&[answer.id], "task")).await;
    assert_eq!(scene.logged("message.read"), 1);
    assert_eq!(scene.kicks.get(), 1);
}

#[tokio::test]
async fn a_result_named_in_a_read_is_left_queued_for_the_decision_that_ends_it() {
    let scene = scene();
    let task = working_task(&scene);
    let result = scene
        .context
        .ledger
        .borrow_mut()
        .record_result(scene.project.id, task, "Parser done")
        .unwrap()
        .message
        .unwrap();
    assert_eq!(
        (result.kind.as_str(), result.state.as_str()),
        ("result", "queued")
    );
    // The chief printed it whole with `cf task get`, and says so.
    let (status, said) = read_from(&scene, &scene.chief, &said_read(&[result.id], "task")).await;
    assert_eq!((status, said), (200, json!({})));
    assert_eq!(
        scene.message(result.id).state,
        "queued",
        "a thread's read is no decision: the paste still reminds the chief that one is due (a read in the inbox is another matter: T-260)"
    );
    assert_eq!(scene.logged("message.read"), 0);
    assert_eq!(scene.kicks.get(), 0);
}

/// What `cf inbox read` printed whole is the reader's, whatever its kind, and is
/// never typed in after it (T-260): a question, a result or a note named by a read
/// in the inbox is `read`, and the dispatcher is woken. A task's words are not:
/// only their paste proves them, and nothing is woken for them.
#[tokio::test]
async fn a_question_a_result_or_a_note_named_in_a_read_of_the_inbox_is_received_and_a_tasks_words_are_not(
) {
    let scene = scene();
    let task = working_task(&scene);
    let result = scene
        .context
        .ledger
        .borrow_mut()
        .record_result(scene.project.id, task, "Parser done")
        .unwrap()
        .message
        .unwrap();
    let chief = scene.id("chief");
    let note = scene
        .context
        .ledger
        .borrow_mut()
        .note(
            scene.project.id,
            &cf_ledger::NewNote {
                from: Some("zeus".to_owned()),
                to: "chief".to_owned(),
                body: "The tests are slow".to_owned(),
                task: Some(task),
            },
        )
        .unwrap();
    for (id, kind) in [
        (scene.question.id, "question"),
        (result.id, "result"),
        (note.id, "note"),
    ] {
        assert_eq!(scene.message(id).state, "queued", "{kind}");
        let kicks = scene.kicks.get();
        let (status, said) = read_from(&scene, &scene.chief, &said_read(&[id], "inbox")).await;
        assert_eq!((status, said), (200, json!({})), "{kind}");
        let read = scene.message(id);
        assert_eq!(read.state, "read", "{kind}");
        assert_eq!(read.receipt, json!({ "read": "inbox" }), "{kind}");
        assert_eq!(
            scene.kicks.get(),
            kicks + 1,
            "{kind}: the dispatcher is woken"
        );
    }
    assert_eq!(
        scene.context.ledger.borrow().next_delivery(chief).unwrap(),
        None,
        "nothing the chief read is left to paste"
    );

    let brief = scene
        .context
        .ledger
        .borrow_mut()
        .create_task(
            scene.project.id,
            &cf_ledger::NewTask {
                from: "chief".to_owned(),
                to: Some("zeus".to_owned()),
                body: "Lexer".to_owned(),
                ..cf_ledger::NewTask::default()
            },
        )
        .unwrap()
        .message
        .unwrap();
    let kicks = scene.kicks.get();
    let (status, _) = read_from(&scene, &scene.zeus, &said_read(&[brief.id], "inbox")).await;
    assert_eq!(status, 200);
    assert_eq!(scene.message(brief.id).state, "queued");
    assert_eq!(scene.kicks.get(), kicks, "nothing was read");
}

/// Where the read in the inbox (T-260) meets the Resume after the Close: a
/// question or a result for the chief that no window was handed waits for the
/// Resume, and `cf inbox read` is refused it (409 `waits`) with none of its
/// text, so nothing of it is received. Once the project is open again it is
/// served whole, and the read of it receives it, as any read in the inbox does.
#[tokio::test]
async fn a_question_or_a_result_that_waits_for_the_resume_is_received_by_a_read_in_the_inbox_only_once_it_is_served(
) {
    let scene = scene();
    let task = working_task(&scene);
    let result = scene
        .context
        .ledger
        .borrow_mut()
        .record_result(scene.project.id, task, "Parser done")
        .unwrap()
        .message
        .unwrap();
    for (message, kind) in [(scene.question.clone(), "question"), (result, "result")] {
        let reads = scene.logged("message.read");
        let target = format!("/api/inbox/{}", message.id);
        project_is(&scene, "suspended");
        let (status, said) = api(&scene, Method::GET, &target, &scene.chief, "").await;
        assert_eq!(
            (status, &said["error"]),
            (409, &json!("waits")),
            "{kind}: {said}"
        );
        assert_eq!(
            said["message"]
                .as_str()
                .map(|text| text.contains(&message.body)),
            Some(false),
            "{kind}"
        );
        assert_eq!(scene.message(message.id).state, "queued", "{kind}");
        assert_eq!(
            scene.logged("message.read"),
            reads,
            "{kind}: a refused read receives nothing"
        );

        project_is(&scene, "open");
        let (status, said) = api(&scene, Method::GET, &target, &scene.chief, "").await;
        assert_eq!(
            (status, &said["message"]["body"]),
            (200, &json!(message.body)),
            "{kind}"
        );
        let (status, _) = read_from(&scene, &scene.chief, &said_read(&[message.id], "inbox")).await;
        assert_eq!(status, 200, "{kind}");
        let read = scene.message(message.id);
        assert_eq!(
            (read.state.as_str(), &read.receipt),
            ("read", &json!({ "read": "inbox" })),
            "{kind}"
        );
    }
    assert_eq!(scene.logged("message.read"), 2);
}

#[tokio::test]
async fn an_answer_held_for_the_human_is_not_received_by_being_named() {
    let scene = scene();
    let question = working_question(&scene);
    scene
        .context
        .ledger
        .borrow_mut()
        .set_gate(scene.project.id, true)
        .unwrap();
    let answer = scene.choose(question.id, "red");
    assert_eq!(answer.state, "gated");
    read_from(&scene, &scene.zeus, &said_read(&[answer.id], "task")).await;
    assert_eq!(scene.message(answer.id).state, "gated");
    assert_eq!(scene.kicks.get(), 0);
}

#[tokio::test]
async fn a_read_that_names_no_answers_is_ok_and_one_that_is_no_list_of_numbers_or_names_no_way_is_refused(
) {
    let scene = scene();
    let (_, answer) = claimed(&scene);
    let (status, said) = read_from(&scene, &scene.zeus, &said_read(&[], "task")).await;
    assert_eq!((status, said), (200, json!({})));
    let id = answer.id;
    for written in [
        "{}".to_owned(),
        r#"{"answers":[1]}"#.to_owned(),
        json!({ "answers": [id], "via": "list" }).to_string(),
        json!({ "answers": [id], "via": 3 }).to_string(),
        json!({ "via": "task" }).to_string(),
        json!({ "answers": id, "via": "task" }).to_string(),
        json!({ "answers": [id, "7"], "via": "task" }).to_string(),
        json!({ "answers": [id, 2.5], "via": "task" }).to_string(),
        json!({ "answers": [null], "via": "task" }).to_string(),
    ] {
        let (status, said) = read_from(&scene, &scene.zeus, &written).await;
        assert_eq!(status, 400, "{written}");
        assert_eq!(said["error"], "invalid-read", "{written}");
    }
    for (written, status, error) in [
        ("not json", 400, "invalid-json"),
        ("[1]", 400, "invalid-json"),
        (&"x".repeat(3 * 1024 * 1024), 413, "too-large"),
    ] {
        let (got, said) = read_from(&scene, &scene.zeus, written).await;
        assert_eq!((got, said["error"].as_str()), (status, Some(error)));
    }
    assert_eq!(scene.next_for_zeus(), None, "the claim stands");
    assert_eq!(scene.kicks.get(), 0);
}

#[test]
fn a_message_number_is_a_whole_number_over_zero_and_within_what_a_message_holds() {
    let number = |text: &str| whole_and_positive(Some(&serde_json::from_str(text).unwrap()));
    assert_eq!(number("7"), Some(7));
    assert_eq!(number("7.0"), Some(7));
    assert_eq!(number("1e2"), Some(100));
    assert_eq!(number("9007199254740992"), Some(9_007_199_254_740_992));
    for text in [
        "0", "-1", "0.5", "7.5", "\"7\"", "null", "true", "[7]", "{}", "1e19", "-0",
    ] {
        assert_eq!(number(text), None, "{text}");
    }
    assert_eq!(whole_and_positive(None), None);
}

/// The chief's window's `cf`, as the scene's daemon says it starts a command there.
fn chiefs_cf(scene: &Scene) -> cf_proto::cf_word::CfWord {
    let chief = scene
        .project
        .participants
        .iter()
        .find(|participant| participant.role == "chief")
        .expect("a chief");
    (scene.context.cf)(chief)
}

/// A role whose words print in one part where a window's `cf` is the bare word, and in two
/// in the chief's window of the scene, whose `cf` is a path: lines that each name commands,
/// few enough that the bytes and not the lines cut it.
fn a_role_in_two_parts_only_in_the_chiefs_window(scene: &Scene) -> String {
    use cf_base::role_read::role_parts;
    let cf = chiefs_cf(scene);
    let mut lines = Vec::new();
    loop {
        let at = lines.len();
        lines.push(format!(
            "Run cf task get T-{at}, then cf inbox read m-{at}, then cf task list, before you answer."
        ));
        let words = lines.join("\n");
        if role_parts(&cf.in_text(&words)).len() > 1 {
            assert_eq!(role_parts(&words).len(), 1, "one part with a bare cf");
            return words;
        }
    }
}

/// A role note to the scene's chief that says `words`, delivered.
fn a_delivered_role(scene: &Scene, words: &str) -> i64 {
    let mut ledger = scene.context.ledger.borrow_mut();
    let role = ledger
        .note_role(
            scene.project.id,
            "chief",
            &chiefs_cf(scene).in_text(words),
            "the role",
        )
        .unwrap();
    ledger.begin_delivery(role.id).unwrap();
    ledger.confirm_delivery(role.id, None).unwrap();
    role.id
}

/// T-1513: `cf inbox read` prints a role over the bound in parts and says each it printed
/// with its number and how many there are: the ledger reads the role once every part was
/// printed, and the dispatcher is woken then. A part that is no whole number from 1 to the
/// parts, parts said of more than one message, or one of the two said without the other, is
/// refused, and changes nothing.
#[tokio::test]
async fn a_role_said_read_by_its_parts_is_read_once_every_part_is_and_a_bad_part_is_refused() {
    let scene = scene();
    let id = a_delivered_role(
        &scene,
        &a_role_in_two_parts_only_in_the_chiefs_window(&scene),
    );
    let part = |part: Value, parts: Value| {
        json!({ "answers": [id], "via": "inbox", "part": part, "parts": parts }).to_string()
    };
    for written in [
        part(json!(0), json!(2)),
        part(json!(3), json!(2)),
        part(json!("1"), json!(2)),
        part(json!(1.5), json!(2)),
        part(json!(1), json!(null)),
        part(json!(1), json!(0)),
        json!({ "answers": [id], "via": "inbox", "part": 1 }).to_string(),
        json!({ "answers": [id], "via": "inbox", "parts": 2 }).to_string(),
        json!({ "answers": [id, id], "via": "inbox", "part": 2, "parts": 2 }).to_string(),
    ] {
        let (status, said) = read_from(&scene, &scene.chief, &written).await;
        assert_eq!(status, 400, "{written}");
        assert_eq!(said["error"], "invalid-read", "{written}");
    }
    assert_eq!(scene.logged("message.part_read"), 0);
    let (status, said) = read_from(&scene, &scene.chief, &part(json!(2), json!(2))).await;
    assert_eq!((status, said), (200, json!({})));
    assert_eq!(scene.message(id).state, "delivered", "one part of two");
    assert_eq!(scene.logged("message.part_read"), 1);
    assert_eq!(scene.kicks.get(), 0);
    let (status, _) = read_from(&scene, &scene.chief, &part(json!(1), json!(2))).await;
    assert_eq!(status, 200);
    assert_eq!(scene.message(id).state, "read", "every part, in any order");
    assert_eq!(scene.kicks.get(), 1, "the dispatcher is woken");
}

/// T-1513 (review T-1521): a part of a role printed while its note is back in the queue (its
/// paste given back) is taken through the route as any part is, and counts: once every part
/// was printed and the paste goes in, the role is read, though no part was printed after it.
#[tokio::test]
async fn parts_of_a_role_printed_while_its_note_is_back_in_the_queue_count_once_its_paste_goes_in()
{
    let scene = scene();
    let id = {
        let mut ledger = scene.context.ledger.borrow_mut();
        let role = ledger
            .note_role(
                scene.project.id,
                "chief",
                &chiefs_cf(&scene).in_text(&a_role_in_two_parts_only_in_the_chiefs_window(&scene)),
                "the role",
            )
            .unwrap();
        ledger.begin_delivery(role.id).unwrap();
        ledger
            .retry_delivery(role.id, "the record never showed it", true)
            .unwrap();
        role.id
    };
    assert_eq!(scene.message(id).state, "queued");
    for part in [1, 2] {
        let written = json!({ "answers": [id], "via": "inbox", "part": part, "parts": 2 });
        let (status, said) = read_from(&scene, &scene.chief, &written.to_string()).await;
        assert_eq!((status, said), (200, json!({})), "part {part}");
        assert_eq!(scene.message(id).state, "queued", "part {part}");
    }
    assert_eq!(scene.logged("message.part_read"), 2);
    let mut ledger = scene.context.ledger.borrow_mut();
    ledger.begin_delivery(id).unwrap();
    ledger.confirm_delivery(id, None).unwrap();
    drop(ledger);
    assert_eq!(
        scene.message(id).state,
        "read",
        "every part was printed, then it went in"
    );
}

#[tokio::test]
async fn a_delivered_rendered_role_with_literal_cf_is_read_using_its_stored_part_count() {
    use cf_base::role_read::role_parts;
    let scene = scene();
    let cf = chiefs_cf(&scene);
    let prefix = "Document cf staff output";
    let words = format!("{prefix}{}", "x".repeat(28_899 - prefix.len()));
    assert_eq!(role_parts(&words).len(), 1);
    assert_eq!(role_parts(&cf.in_text(&words)).len(), 2);
    let id = {
        let mut ledger = scene.context.ledger.borrow_mut();
        let role = ledger
            .note_role(scene.project.id, "chief", &words, "the role")
            .unwrap();
        ledger.begin_delivery(role.id).unwrap();
        ledger.confirm_delivery(role.id, None).unwrap();
        role.id
    };
    assert_eq!(scene.message(id).state, "delivered");
    let wrong = json!({ "answers": [id], "via": "inbox", "part": 1, "parts": 2 });
    let (status, said) = read_from(&scene, &scene.chief, &wrong.to_string()).await;
    assert_eq!(status, 400);
    assert_eq!(said["error"], "invalid-read");
    assert_eq!(scene.message(id).state, "delivered");
    assert_eq!(scene.logged("message.part_read"), 0);
    let request = json!({ "answers": [id], "via": "inbox" });
    let (status, said) = read_from(&scene, &scene.chief, &request.to_string()).await;
    assert_eq!((status, said), (200, json!({})));
    assert_eq!(scene.message(id).state, "read");
    assert_eq!(scene.logged("message.part_read"), 1);
}

/// T-1513 (review T-1516): the daemon does not take a read's word for how many parts a role
/// is printed in. The ledger counts them as the caller's window's `cf` prints the note, and a
/// read that says another count, or says read whole a role that prints in two, is refused
/// with words that say why, logs nothing and reads nothing. The count is the window's: the
/// role here would be one part with a bare `cf`, and is two in the chief's window.
#[tokio::test]
async fn a_read_that_says_a_count_of_parts_the_window_does_not_print_is_refused_and_reads_nothing()
{
    let scene = scene();
    let id = a_delivered_role(
        &scene,
        &a_role_in_two_parts_only_in_the_chiefs_window(&scene),
    );
    for written in [
        json!({ "answers": [id], "via": "inbox", "part": 1, "parts": 1 }),
        json!({ "answers": [id], "via": "inbox" }),
        json!({ "answers": [id], "via": "inbox", "part": 3, "parts": 3 }),
    ] {
        let (status, said) = read_from(&scene, &scene.chief, &written.to_string()).await;
        assert_eq!(status, 400, "{written}");
        assert_eq!(said["error"], "invalid-read", "{written}");
        let parts = written["parts"].as_u64().unwrap_or(1);
        assert_eq!(
            said["message"],
            format!("m-{id} is printed in 2 parts in this window, not {parts}: a read says the part `cf inbox read` printed and how many it prints the note in"),
            "{written}"
        );
    }
    assert_eq!(scene.logged("message.part_read"), 0);
    assert_eq!(scene.message(id).state, "delivered");
    assert_eq!(scene.kicks.get(), 0);
    let short = a_delivered_role(&scene, "A short role.");
    let (status, _) = read_from(
        &scene,
        &scene.chief,
        &json!({ "answers": [short], "via": "inbox" }).to_string(),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(
        scene.message(short).state,
        "read",
        "a role in one part read whole"
    );
    assert_eq!(scene.kicks.get(), 1);
}
