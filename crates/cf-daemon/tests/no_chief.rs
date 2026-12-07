//! A project its leads coordinate with no chief, through the windows' own doors (leads step
//! 23a): a member's question goes to whoever decides its task, the person for the person's task,
//! never held at the gate on its way to them; a lead's is held there as with a chief; a hand-over
//! called off moves a question to the task it is bound to again, and the gate with it, both ways;
//! a member's note with no task goes to the person; a lead's mail to `@chief` is refused, and
//! writes nothing.

#![allow(dead_code)]
#![allow(clippy::unwrap_used, clippy::expect_used)]
#[path = "../../cf-ledger/tests/receipt/fixture.rs"]
mod fixture;
use cf_daemon::{
    api::{
        answer::Content,
        body::Body,
        callers::caller_of,
        context::Context,
        credentials::Credentials,
        request::Request,
        routes::{dispatch, recognize},
    },
    files::{Log, Trace},
};
use cf_engine::seams::QuestionWindowStart;
use cf_ledger::{HandOver, NewFeature, NewLead, NewTask};
use fixture::{gated_world, leads_only_world, World};
use hyper::Method;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;

const LEAD: &str = "lead-1";

fn into_context(w: World) -> (Context, i64, tempfile::TempDir) {
    let World {
        ledger,
        dir,
        project,
        ..
    } = w;
    let c = Context {
        ledger: Rc::new(RefCell::new(ledger)),
        credentials: Rc::new(Credentials::new()),
        kick: Rc::new(|| {}),
        changed: Rc::new(|| {}),
        finish: Rc::new(|_, _, _| panic!("unused finish")),
        copies_because: Rc::new(|_| Box::pin(async { Ok(None) })),
        opening: Rc::new(|_, _| panic!("unused opening")),
        counting: Rc::new(|_, _| Box::pin(async { Ok(None) })),
        accepting: Rc::new(|_, _, _, _| panic!("this case brings no copy in")),
        landing: Rc::new(|_, _, _, _| panic!("this case lands no feature")),
        checking: Rc::new(|_, _, _, _| panic!("this case checks no feature")),
        held: Rc::new(|_| None),
        fact_window: Rc::new(|_, _| None),
        closing: Default::default(),
        log: Rc::new(Log::new(dir.path())),
        trace: Rc::new(Trace::new(dir.path())),
        cf: Rc::new(|_| cf_proto::cf_word::CfWord::of_word("cf").unwrap()),
        specs_folder: Rc::new(|_, _| None),
        ordinary_specs: Rc::new(|_, _| Ok(None)),
        tooling_calls: false,
    };
    (c, project, dir)
}

/// A member window's credential, its question window started where its holding is now.
fn issued(c: &Context, p: i64, member: i64) -> String {
    let start = QuestionWindowStart::from_ledger(&c.ledger.borrow(), member).unwrap();
    c.credentials.issue_for_window(p, member, start).unwrap()
}

/// A coordinator's credential.
fn token(c: &Context, p: i64, handle: &str) -> String {
    c.credentials.issue(p, id(c, p, handle)).unwrap()
}

fn id(c: &Context, p: i64, handle: &str) -> i64 {
    c.ledger
        .borrow()
        .sqlite()
        .query_row(
            "SELECT id FROM participant WHERE project_id = ? AND handle = ?",
            rusqlite::params![p, handle],
            |row| row.get(0),
        )
        .unwrap()
}

async fn post(c: &Context, path: &str, auth: &str, body: Value) -> (u16, Value) {
    let r = Request::new(
        Method::POST,
        path,
        Some(format!("Bearer {auth}")),
        Body::new(futures_util::stream::iter(vec![Ok(bytes::Bytes::from(
            body.to_string(),
        ))])),
    )
    .unwrap();
    let caller = caller_of(c, &r).unwrap();
    let route = recognize(&r.method, &r.path).unwrap();
    let answer = dispatch(c, &caller, route, r)
        .await
        .unwrap_or_else(|e| e.answer());
    let Content::Json(body) = answer.content else {
        panic!("expected JSON")
    };
    (answer.status, body)
}

fn count(c: &Context, table: &str) -> i64 {
    c.ledger
        .borrow()
        .sqlite()
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

/// A brief taken into its window: the task is at work.
fn take(c: &Context, brief: i64) {
    let mut l = c.ledger.borrow_mut();
    l.begin_delivery(brief).unwrap();
    assert_eq!(l.admit(brief, &[]).unwrap(), HandOver::Admitted);
    l.question_brief_handed_over(brief).unwrap();
    l.confirm_delivery(brief, Some(&json!({"test":"received"})))
        .unwrap();
}

/// A brief handed over into its window, its taking not yet known.
fn handed(c: &Context, brief: i64) {
    let mut l = c.ledger.borrow_mut();
    l.begin_delivery(brief).unwrap();
    assert_eq!(l.admit(brief, &[]).unwrap(), HandOver::Admitted);
    l.question_brief_handed_over(brief).unwrap();
}

/// lead-1's feature, with no copy: who a message goes to is asked here, not git.
fn feature(w: &mut World) -> i64 {
    w.ledger
        .open_feature(
            w.project,
            &NewFeature {
                owner: LEAD.into(),
                requester: LEAD.into(),
                brief: "The site".into(),
                no_copy_because: Some("this project's folder is no git repository's root".into()),
                ..NewFeature::default()
            },
        )
        .unwrap()
        .number
}

/// A task `from` gives the standard workers, at work in a new session of zeus once the person
/// lets a gated brief go: the task, the session and its brief.
fn given_by(w: &mut World, from: &str) -> (i64, String, i64) {
    let under = (from == LEAD).then(|| feature(w));
    let t = w
        .ledger
        .create_task(
            w.project,
            &NewTask {
                feature: under,
                from: from.into(),
                pool: Some("worker".into()),
                tier: Some("standard".into()),
                body: "Parser".into(),
                ..NewTask::default()
            },
        )
        .unwrap()
        .task
        .number;
    let given = w.assign(t, "zeus");
    let brief = given.message.unwrap();
    if brief.state == "gated" {
        w.ledger.approve_message(brief.id, "human").unwrap();
    }
    (t, given.task.assignee.unwrap(), brief.id)
}

/// `from`'s next task for the same session, its brief on its way: the task and the brief.
fn follow_up(c: &Context, p: i64, from: &str, session: &str, under: Option<i64>) -> (i64, i64) {
    let next = c
        .ledger
        .borrow_mut()
        .create_task(
            p,
            &NewTask {
                feature: under,
                from: from.into(),
                to: Some(session.into()),
                body: "Distinct next brief".into(),
                ..NewTask::default()
            },
        )
        .unwrap();
    let brief = next.message.unwrap();
    if brief.state == "gated" {
        c.ledger
            .borrow_mut()
            .approve_message(brief.id, "human")
            .unwrap();
    }
    (next.task.number, brief.id)
}

fn message(c: &Context, id: i64) -> cf_ledger::MessageView {
    c.ledger.borrow().message(id).unwrap().unwrap()
}

#[tokio::test]
async fn a_members_question_goes_to_its_tasks_decider_and_waits_at_the_gate_only_for_a_lead() {
    for gate in [false, true] {
        for from in ["human", LEAD] {
            let mut w = leads_only_world(gate);
            let (task, session, brief) = given_by(&mut w, from);
            let (c, p, _dir) = into_context(w);
            take(&c, brief);
            let auth = issued(&c, p, id(&c, p, &session));
            let (status, body) = post(
                &c,
                "/api/questions",
                &auth,
                json!({ "body": "Which grammar?" }),
            )
            .await;
            assert_eq!(status, 201, "gate={gate} {from}: {body}");
            assert_eq!(body["message"]["task"].as_i64(), Some(task));
            let q = message(&c, body["message"]["id"].as_i64().unwrap());
            let held = gate && from == LEAD;
            assert_eq!(
                (q.recipient.as_str(), q.state == "gated"),
                (from, held),
                "gate={gate} {from}"
            );
        }
    }
}

#[tokio::test]
async fn a_members_note_with_no_task_goes_to_the_person() {
    let mut w = leads_only_world(false);
    let (task, session, brief) = given_by(&mut w, LEAD);
    let (c, p, _dir) = into_context(w);
    take(&c, brief);
    let auth = issued(&c, p, id(&c, p, &session));
    {
        let mut l = c.ledger.borrow_mut();
        l.record_result(p, task, "Result").unwrap();
        l.accept_task(p, task, LEAD).unwrap();
    }
    let (status, body) = post(&c, "/api/notes", &auth, json!({ "body": "Done here." })).await;
    assert_eq!(status, 201, "{body}");
    let note = message(&c, body["message"]["id"].as_i64().unwrap());
    assert_eq!((note.recipient.as_str(), note.task_number), ("human", None));
}

/// The window held `first`'s task, `second`'s follow-up is handed into it, and a question is
/// asked while it goes: it is the second's, and the gate holds it only where it is a lead's.
/// The hand-over is called off: the question is the first's, and the gate follows it.
#[tokio::test]
async fn a_hand_over_called_off_moves_a_question_and_its_gate_both_ways() {
    for (first, second) in [(LEAD, "human"), ("human", LEAD)] {
        let mut w = leads_only_world(true);
        let (old, session, brief) = given_by(&mut w, first);
        let under = (second == LEAD).then(|| feature(&mut w));
        let (c, p, _dir) = into_context(w);
        take(&c, brief);
        c.ledger
            .borrow_mut()
            .record_result(p, old, "Result")
            .unwrap();
        let (next, brief) = follow_up(&c, p, second, &session, under);
        let auth = issued(&c, p, id(&c, p, &session));
        handed(&c, brief);
        let (status, body) = post(
            &c,
            "/api/questions",
            &auth,
            json!({ "body": "Asked during the send" }),
        )
        .await;
        assert_eq!(
            (status, body["message"]["task"].as_i64()),
            (201, Some(next)),
            "{first}->{second}: {body}"
        );
        let q = body["message"]["id"].as_i64().unwrap();
        let before = message(&c, q);
        assert_eq!(
            (before.recipient.as_str(), before.state == "gated"),
            (second, second == LEAD),
            "{first}->{second}: during the send"
        );
        c.ledger.borrow_mut().question_brief_refused(brief).unwrap();
        let after = message(&c, q);
        assert_eq!(
            (after.recipient.as_str(), after.state == "gated"),
            (first, first == LEAD),
            "{first}->{second}: called off: {}",
            after.state
        );
    }
}

#[tokio::test]
async fn a_leads_mail_to_the_chief_is_refused_and_its_unnamed_mail_keeps_its_words() {
    let w = leads_only_world(false);
    let (c, p, _dir) = into_context(w);
    let one = token(&c, p, LEAD);
    let before = (count(&c, "event"), count(&c, "message"));
    for lead in [LEAD, "lead-2"] {
        let auth = token(&c, p, lead);
        for (path, body) in [
            ("/api/notes", json!({ "named": "@chief", "body": "hi" })),
            ("/api/questions", json!({ "body": "@chief hi" })),
        ] {
            let (status, answer) = post(&c, path, &auth, body).await;
            assert_eq!(
                (status, answer["error"].as_str(), answer["message"].as_str()),
                (
                    409,
                    Some("no-chief"),
                    Some("this project has no chief: tell the person here")
                ),
                "{lead} {path}"
            );
        }
    }
    let (status, body) = post(
        &c,
        "/api/notes",
        &one,
        json!({ "named": "@zeus", "body": "hi" }),
    )
    .await;
    assert_eq!(
        (status, body["error"].as_str(), body["message"].as_str()),
        (
            400,
            Some("not-named"),
            Some("name the task or who it is for: cf tell T-3 \"…\" · cf tell @chief \"…\"")
        )
    );
    let (status, body) = post(&c, "/api/questions", &one, json!({ "body": "plain" })).await;
    assert_eq!(
        (status, body["error"].as_str()),
        (403, Some("ask-in-your-terminal"))
    );
    assert_eq!(
        (count(&c, "event"), count(&c, "message")),
        before,
        "nothing written"
    );
}

/// Review T-2615, 2: with a chief and a lead and the gate on, a question the person let go to
/// one coordinator stays let go when a called-off hand-over moves it to the other, both ways:
/// the person is never asked twice for the same words.
#[tokio::test]
async fn a_question_let_go_between_two_coordinators_stays_let_go_when_it_moves() {
    for (first, second) in [(LEAD, "chief"), ("chief", LEAD)] {
        let mut w = gated_world();
        w.ledger
            .add_lead(
                w.project,
                &NewLead {
                    harness: "codex".into(),
                    model: None,
                    effort: None,
                    model_name: None,
                    scope: "the site".into(),
                    own_hands: false,
                },
            )
            .unwrap();
        let (old, session, brief) = given_by(&mut w, first);
        let under = (second == LEAD).then(|| feature(&mut w));
        let (c, p, _dir) = into_context(w);
        take(&c, brief);
        c.ledger
            .borrow_mut()
            .record_result(p, old, "Result")
            .unwrap();
        let (next, brief) = follow_up(&c, p, second, &session, under);
        let auth = issued(&c, p, id(&c, p, &session));
        handed(&c, brief);
        let (status, body) = post(
            &c,
            "/api/questions",
            &auth,
            json!({ "body": "Asked during the send" }),
        )
        .await;
        assert_eq!(
            (status, body["message"]["task"].as_i64()),
            (201, Some(next)),
            "{first}->{second}: {body}"
        );
        let q = body["message"]["id"].as_i64().unwrap();
        let asked = message(&c, q);
        assert_eq!(
            (asked.recipient.as_str(), asked.state.as_str()),
            (second, "gated"),
            "{first}->{second}"
        );
        c.ledger.borrow_mut().approve_message(q, "human").unwrap();
        assert_eq!(message(&c, q).state, "queued", "{first}->{second}");
        c.ledger.borrow_mut().question_brief_refused(brief).unwrap();
        let moved = message(&c, q);
        assert_eq!(
            (moved.recipient.as_str(), moved.state.as_str()),
            (first, "queued"),
            "{first}->{second}: called off"
        );
    }
}

/// Review T-2615, 4: a question already read when its hand-over is called off stays with who
/// read it, the person or a lead, who may still answer it; the task's decider again is told its
/// words once.
#[tokio::test]
async fn a_read_question_across_a_called_off_hand_over_stays_with_its_reader_on_either_side() {
    for (first, second) in [(LEAD, "human"), ("human", LEAD)] {
        let mut w = leads_only_world(false);
        let (old, session, brief) = given_by(&mut w, first);
        let under = (second == LEAD).then(|| feature(&mut w));
        let (c, p, _dir) = into_context(w);
        take(&c, brief);
        c.ledger
            .borrow_mut()
            .record_result(p, old, "Result")
            .unwrap();
        let (_next, brief) = follow_up(&c, p, second, &session, under);
        let auth = issued(&c, p, id(&c, p, &session));
        handed(&c, brief);
        let (status, body) = post(
            &c,
            "/api/questions",
            &auth,
            json!({ "body": "Asked during the send" }),
        )
        .await;
        assert_eq!(status, 201, "{first}->{second}: {body}");
        let q = body["message"]["id"].as_i64().unwrap();
        assert_eq!(message(&c, q).recipient, second);
        // Its reader has it: the person on the page, a lead in its window.
        if second == "human" {
            c.ledger.borrow_mut().mark_read(q).unwrap();
        } else {
            let mut l = c.ledger.borrow_mut();
            l.begin_delivery(q).unwrap();
            l.confirm_delivery(q, Some(&json!({"test":"received"})))
                .unwrap();
        }
        c.ledger.borrow_mut().question_brief_refused(brief).unwrap();
        assert_eq!(
            message(&c, q).recipient,
            second,
            "{first}->{second}: a read question stays with its reader"
        );
        let told: Vec<String> = c
            .ledger
            .borrow()
            .inbox(id(&c, p, first), 100)
            .unwrap()
            .into_iter()
            .filter(|m| m.kind == "note" && m.body.contains("Asked during the send"))
            .map(|m| m.body)
            .collect();
        assert_eq!(told.len(), 1, "{first}->{second}: {told:?}");
        assert!(told[0].contains(&format!("m-{q}")), "{told:?}");
        let reader = id(&c, p, second);
        let answer = c
            .ledger
            .borrow_mut()
            .answer(q, reader, Some(&json!("Use PEG")), None)
            .unwrap();
        assert_eq!(answer.task_number, Some(old), "{first}->{second}");
    }
}

/// Review T-2615, 4: a member's note whose request arrived while its window held one task, and
/// whose words came after the window moved on to a task another decider gives, is filed on the
/// task held at arrival and goes to that task's decider, in a project with no chief.
#[tokio::test]
async fn a_late_note_is_filed_on_the_task_held_at_arrival_and_goes_to_its_decider() {
    for (first, second) in [(LEAD, "human"), ("human", LEAD)] {
        let mut w = leads_only_world(false);
        let (old, session, brief) = given_by(&mut w, first);
        let under = (second == LEAD).then(|| feature(&mut w));
        let (c, p, _dir) = into_context(w);
        take(&c, brief);
        let auth = issued(&c, p, id(&c, p, &session));
        let (send, words) = tokio::sync::oneshot::channel::<bytes::Bytes>();
        let request = Request::new(
            Method::POST,
            "/api/notes",
            Some(format!("Bearer {auth}")),
            Body::new(futures_util::stream::once(async move {
                Ok(words.await.expect("the body"))
            })),
        )
        .unwrap();
        let caller = caller_of(&c, &request).unwrap();
        let route = recognize(&request.method, &request.path).unwrap();
        let noted = dispatch(&c, &caller, route, request);
        let moved = async {
            c.ledger
                .borrow_mut()
                .record_result(p, old, "Result")
                .unwrap();
            let (next, brief) = follow_up(&c, p, second, &session, under);
            take(&c, brief);
            send.send(bytes::Bytes::from(
                json!({ "body": "Late words" }).to_string(),
            ))
            .unwrap();
            next
        };
        let (answered, _next) = tokio::join!(noted, moved);
        let answered = answered.unwrap_or_else(|e| e.answer());
        let Content::Json(body) = answered.content else {
            panic!("expected JSON")
        };
        assert_eq!(answered.status, 201, "{first}->{second}: {body}");
        let note = message(&c, body["message"]["id"].as_i64().unwrap());
        assert_eq!(
            (note.recipient.as_str(), note.task_number),
            (first, Some(old)),
            "{first}->{second}: filed on the task held at arrival"
        );
    }
}
