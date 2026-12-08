//! A message is read by right, by ids (leads step 10a): the heir of a removed coordinator's
//! question reads it through `GET /api/inbox/m`, and a chief added after a removed one reads
//! nothing of the old one's, though both were `@chief`. Red on main: the route compares handles.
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
use cf_ledger::{HandOver, NewChief, NewFeature, NewLead, NewQuestion, NewTask, QuestionTo};
use fixture::{world, World};
use hyper::Method;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;

/// The members' windows the engine holds open in a case: participant, task number, generation.
type Windows = Rc<RefCell<Vec<(i64, i64, i64)>>>;

struct Case {
    c: Context,
    p: i64,
    windows: Windows,
    _dir: tempfile::TempDir,
}

fn into_case(w: World) -> Case {
    let World {
        ledger,
        dir,
        project,
        ..
    } = w;
    let windows: Windows = Rc::default();
    let open = Rc::clone(&windows);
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
        fact_window: Rc::new(move |participant, number| {
            open.borrow()
                .iter()
                .find(|window| window.0 == participant && window.1 == number)
                .map(|window| window.2)
        }),
        closing: Default::default(),
        log: Rc::new(Log::new(dir.path())),
        trace: Rc::new(Trace::new(dir.path())),
        cf: Rc::new(|_| cf_proto::cf_word::CfWord::of_word("cf").unwrap()),
        specs_folder: Rc::new(|_, _| None),
        ordinary_specs: Rc::new(|_, _| Ok(None)),
        tooling_calls: false,
    };
    Case {
        c,
        p: project,
        windows,
        _dir: dir,
    }
}

fn lead(w: &mut World, scope: &str) -> String {
    w.ledger
        .add_lead(
            w.project,
            &NewLead {
                harness: "codex".into(),
                model: None,
                effort: None,
                model_name: None,
                scope: scope.into(),
                own_hands: false,
            },
        )
        .unwrap()
        .handle
}

/// A feature `owner` opened itself, with no copy.
fn feature(w: &mut World, owner: &str, brief: &str) -> i64 {
    w.ledger
        .open_feature(
            w.project,
            &NewFeature {
                owner: owner.into(),
                requester: owner.into(),
                brief: brief.into(),
                no_copy_because: Some("this project's folder is no git repository's root".into()),
                ..NewFeature::default()
            },
        )
        .unwrap()
        .number
}

/// A task `from` gives the standard workers (under `under` where it is a lead's), given to a
/// session of zeus: the task, the session and its brief.
fn given_by(w: &mut World, from: &str, under: Option<i64>) -> (i64, String, i64) {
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
    (t, given.task.assignee.unwrap(), given.message.unwrap().id)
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

fn id(c: &Context, p: i64, handle: &str) -> i64 {
    c.ledger
        .borrow()
        .project(p)
        .unwrap()
        .unwrap()
        .participants
        .into_iter()
        .find(|participant| participant.handle == handle)
        .unwrap()
        .id
}

fn token(c: &Context, p: i64, handle: &str) -> String {
    c.credentials.issue(p, id(c, p, handle)).unwrap()
}

fn req(method: Method, path: &str, credential: &str, body: Option<&str>) -> Request {
    let body = match body {
        Some(text) => Body::new(futures_util::stream::iter(vec![Ok(bytes::Bytes::from(
            text.to_owned(),
        ))])),
        None => Body::new(futures_util::stream::empty()),
    };
    Request::new(method, path, Some(format!("Bearer {credential}")), body).unwrap()
}

async fn call(c: &Context, r: Request) -> (u16, Value) {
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

async fn post(c: &Context, path: &str, auth: &str, body: Value) -> (u16, Value) {
    call(c, req(Method::POST, path, auth, Some(&body.to_string()))).await
}

async fn get(c: &Context, path: &str, auth: &str) -> (u16, Value) {
    call(c, req(Method::GET, path, auth, None)).await
}

#[tokio::test]
async fn the_heir_reads_a_removed_chiefs_question_and_a_new_chief_reads_none_of_its_mail() {
    let mut w = world();
    assert_eq!(lead(&mut w, "the site"), "lead-1");
    let (task, session, brief) = given_by(&mut w, "chief", None);
    let case = into_case(w);
    let (c, p) = (&case.c, case.p);
    take(c, brief);
    let question = c
        .ledger
        .borrow_mut()
        .ask_to(
            p,
            &NewQuestion {
                from: Some(session.clone()),
                body: Some("Which dialect?".into()),
                task: Some(task),
                ..NewQuestion::default()
            },
            &QuestionTo::TaskGiver,
        )
        .unwrap()
        .id;
    {
        let mut l = c.ledger.borrow_mut();
        l.begin_delivery(question).unwrap();
        l.confirm_delivery(question, Some(&json!({"test":"received"})))
            .unwrap();
    }
    let old = token(c, p, "chief");
    let path = format!("/api/inbox/{question}");
    assert_eq!(get(c, &path, &old).await.0, 200, "the chief reads its own");
    let (chief, heir) = (id(c, p, "chief"), id(c, p, "lead-1"));
    cf_ledger::testing::retire_for_tests(&mut c.ledger.borrow_mut(), p, chief, &[], heir).unwrap();
    let added = c
        .ledger
        .borrow_mut()
        .add_chief(
            p,
            &NewChief {
                harness: "claude-code".into(),
                model: None,
                effort: None,
                model_name: None,
            },
            None,
        )
        .unwrap();
    assert_ne!(added.id, chief);
    let new = c.credentials.issue(p, added.id).unwrap();
    let (status, body) = get(c, &path, &new).await;
    assert_eq!(
        status, 404,
        "the new chief reads none of the old one's mail: {body}"
    );
    let (status, body) = get(c, &path, &token(c, p, "lead-1")).await;
    assert_eq!(status, 200, "its heir reads it: {body}");
    assert_eq!(
        get(c, &path, &token(c, p, &session)).await.0,
        200,
        "its asker"
    );
}

/// Leads step 10c: a removed chief's window acts no longer. Its token, revoked or still held, is
/// refused 401 once its removal is written (the participant it names left the project); a chief
/// added after it is a participant of its own, `@chief`, whose token is its own.
#[tokio::test]
async fn a_removed_chiefs_window_token_is_refused_and_a_chief_added_after_it_has_its_own() {
    let mut w = world();
    assert_eq!(lead(&mut w, "the site"), "lead-1");
    let case = into_case(w);
    let (c, p) = (&case.c, case.p);
    let chief = id(c, p, "chief");
    let old = token(c, p, "chief");
    let whoami = |credential: &str| req(Method::GET, "/api/whoami", credential, None);
    assert_eq!(caller_of(c, &whoami(&old)).unwrap().participant.id, chief);
    let removed = c
        .ledger
        .borrow_mut()
        .remove_coordinator(p, chief, &cf_ledger::Handover::default())
        .unwrap();
    assert_eq!(removed.who.handle, "chief-1");
    let refused = caller_of(c, &whoami(&old)).unwrap_err().answer();
    assert_eq!(refused.status, 401, "held, the old token is refused");
    c.credentials.revoke(&old);
    assert_eq!(
        caller_of(c, &whoami(&old)).unwrap_err().answer().status,
        401
    );
    let added = c
        .ledger
        .borrow_mut()
        .add_chief(
            p,
            &NewChief {
                harness: "claude-code".into(),
                model: None,
                effort: None,
                model_name: None,
            },
            None,
        )
        .unwrap();
    assert_ne!(added.id, chief);
    let new = c.credentials.issue(p, added.id).unwrap();
    let caller = caller_of(c, &whoami(&new)).unwrap();
    assert_eq!(
        (caller.participant.id, caller.participant.handle.as_str()),
        (added.id, "chief")
    );
    assert_eq!(
        caller_of(c, &whoami(&old)).unwrap_err().answer().status,
        401
    );
}
