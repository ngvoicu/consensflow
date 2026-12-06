//! `cf task done` is checked in the write (the leads design, section 4; step 3 of the build):
//! the route reads the task before the request's body comes, and the window's removal can land
//! meanwhile; the write refuses it then, and nothing moves.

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
use cf_ledger::{NewLead, NewTask};
use fixture::{world, World};
use hyper::Method;
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;

fn into_context(w: World) -> (Context, tempfile::TempDir) {
    let World { ledger, dir, .. } = w;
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
    (c, dir)
}

#[tokio::test]
async fn a_window_removed_while_its_cf_task_done_is_on_its_way_finishes_nothing() {
    let mut w = world();
    let lead = w
        .ledger
        .add_lead(
            w.project,
            &NewLead {
                harness: "claude-code".into(),
                model: None,
                effort: None,
                model_name: None,
                scope: "the site".into(),
                own_hands: false,
            },
        )
        .unwrap()
        .handle;
    let feature = w
        .ledger
        .open_feature(
            w.project,
            &cf_ledger::NewFeature {
                owner: lead.clone(),
                requester: lead.clone(),
                brief: "The site".into(),
                ..cf_ledger::NewFeature::default()
            },
        )
        .unwrap()
        .number;
    let task = w
        .ledger
        .create_task(
            w.project,
            &NewTask {
                feature: Some(feature),
                from: lead,
                pool: Some("worker".into()),
                tier: Some("standard".into()),
                body: "Parser".into(),
                ..NewTask::default()
            },
        )
        .unwrap()
        .task
        .number;
    let given = w.assign(task, "zeus");
    w.deliver(given.message.unwrap().id);
    let session = given.task.assignee.unwrap();
    let (p, window) = (w.project, w.id(&session));
    let (c, _dir) = into_context(w);
    let start = QuestionWindowStart::from_ledger(&c.ledger.borrow(), window).unwrap();
    let auth = c.credentials.issue_for_window(p, window, start).unwrap();
    let (send, words) = tokio::sync::oneshot::channel::<bytes::Bytes>();
    let request = Request::new(
        Method::POST,
        &format!("/api/tasks/{task}/done"),
        Some(format!("Bearer {auth}")),
        Body::new(futures_util::stream::once(async move {
            Ok(words.await.expect("the body"))
        })),
    )
    .unwrap();
    let caller = caller_of(&c, &request).unwrap();
    let route = recognize(&request.method, &request.path).unwrap();
    let done = dispatch(&c, &caller, route, request);
    let removed = async {
        c.ledger
            .borrow()
            .sqlite()
            .execute(
                "UPDATE participant SET left_at = '2026-11-28T09:00:00.000Z' WHERE id = ?",
                [window],
            )
            .unwrap();
        send.send(bytes::Bytes::from(
            json!({ "body": "It is done" }).to_string(),
        ))
        .unwrap();
    };
    let (answered, ()) = tokio::join!(done, removed);
    let answered = answered.unwrap_or_else(|e| e.answer());
    let Content::Json(body) = answered.content else {
        panic!("expected JSON")
    };
    assert_eq!(answered.status, 403, "{body}");
    assert_eq!(body["error"], "not-yours", "{body}");
    let state = c.ledger.borrow().task(p, task).unwrap().unwrap().task.state;
    assert_eq!(state, "working", "nothing moved");
}
