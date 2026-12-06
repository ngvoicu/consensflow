//! Coordinators talking, and a question of fact to a member's window (design `leads`, section 8;
//! step 11a of the build): `cf tell @name`, `cf ask @name`, `cf ask T-n` and their answers, through
//! the API's own routes, on a ledger with a chief and two leads.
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
use cf_ledger::{HandOver, NewFeature, NewLead, NewTask};
use fixture::{gated_world, world, World};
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

fn events(c: &Context) -> i64 {
    c.ledger
        .borrow()
        .sqlite()
        .query_row("SELECT COUNT(*) FROM event", [], |r| r.get(0))
        .unwrap()
}

fn messages(c: &Context) -> i64 {
    c.ledger
        .borrow()
        .sqlite()
        .query_row("SELECT COUNT(*) FROM message", [], |r| r.get(0))
        .unwrap()
}

fn reminders(c: &Context) -> i64 {
    c.ledger
        .borrow()
        .sqlite()
        .query_row("SELECT COUNT(*) FROM question_reminder", [], |r| r.get(0))
        .unwrap()
}

fn row(c: &Context, message: i64) -> cf_ledger::MessageView {
    c.ledger.borrow().message(message).unwrap().unwrap()
}

/// A chief, lead-1 (holding two features of its own) and lead-2.
fn three(w: &mut World) -> (i64, i64) {
    assert_eq!(lead(w, "the site"), "lead-1");
    assert_eq!(lead(w, "the docs"), "lead-2");
    (
        feature(w, "lead-1", "Landing page"),
        feature(w, "lead-1", "Pricing page"),
    )
}

#[tokio::test]
async fn a_note_and_a_question_go_each_way_among_the_chief_and_two_leads_with_no_task() {
    let mut w = world();
    let (one, two) = three(&mut w);
    let case = into_case(w);
    let (c, p) = (&case.c, case.p);
    // Lead-1 holds two features: its mail is about neither.
    let holding: Vec<i64> = c
        .ledger
        .borrow()
        .sqlite()
        .prepare("SELECT t.number FROM task t JOIN participant p ON p.id = t.assignee_id WHERE p.handle = 'lead-1' ORDER BY t.number")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(holding, [one, two]);
    let pairs = [
        ("chief", "lead-1"),
        ("chief", "lead-2"),
        ("lead-1", "chief"),
        ("lead-1", "lead-2"),
        ("lead-2", "chief"),
        ("lead-2", "lead-1"),
    ];
    for (from, to) in pairs {
        let (asker, answerer) = (token(c, p, from), token(c, p, to));
        let (status, told) = post(
            c,
            "/api/notes",
            &asker,
            json!({ "named": format!("@{to}"), "body": format!("note from {from}\n  indented") }),
        )
        .await;
        assert_eq!(status, 201, "{from} tells {to}: {told}");
        let note = row(c, told["message"]["id"].as_i64().unwrap());
        assert_eq!(
            (
                note.kind.as_str(),
                note.recipient.as_str(),
                note.sender.as_deref(),
                note.task_number
            ),
            ("note", to, Some(from), None)
        );
        assert_eq!(note.body, format!("note from {from}\n  indented"));
        let (status, asked) = post(
            c,
            "/api/questions",
            &asker,
            json!({ "body": format!("@{to} which branch,\n  {from}?"), "askedAt": 1 }),
        )
        .await;
        assert_eq!(status, 201, "{from} asks {to}: {asked}");
        assert_eq!(asked["mail"], "named");
        let question = row(c, asked["message"]["id"].as_i64().unwrap());
        assert_eq!(
            (
                question.kind.as_str(),
                question.recipient.as_str(),
                question.sender.as_deref(),
                question.task_number,
                question.urgent,
            ),
            ("question", to, Some(from), None, false)
        );
        assert_eq!(question.body, format!("which branch,\n  {from}?"));
        let (status, answered) = post(
            c,
            "/api/answers",
            &answerer,
            json!({ "question": question.id, "body": "wt/a" }),
        )
        .await;
        assert_eq!(status, 201, "{to} answers {from}: {answered}");
        let answer = row(c, answered["message"]["id"].as_i64().unwrap());
        assert_eq!(
            (
                answer.recipient.as_str(),
                answer.reply_to,
                answer.task_number,
                answer.state.as_str()
            ),
            (from, Some(question.id), None, "queued")
        );
        // The same question from standard input or a file: its name apart from its words.
        let (status, asked) = post(
            c,
            "/api/questions",
            &asker,
            json!({ "to": format!("@{to}"), "body": "@chief is no name here" }),
        )
        .await;
        assert_eq!(status, 201, "{asked}");
        let question = row(c, asked["message"]["id"].as_i64().unwrap());
        assert_eq!(
            (question.recipient.as_str(), question.body.as_str()),
            (to, "@chief is no name here")
        );
    }
    // Nothing reminds of a coordinator's question, and no task waits on one.
    assert_eq!(reminders(c), 0);
    let waiting: i64 = c
        .ledger
        .borrow()
        .sqlite()
        .query_row(
            "SELECT COUNT(*) FROM task WHERE state = 'waiting'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(waiting, 0);
}

#[tokio::test]
async fn names_that_are_no_coordinators_are_the_commands_of_main_and_the_rest_are_refused() {
    let mut w = world();
    three(&mut w);
    let (t, _, _) = given_by(&mut w, "chief", None);
    let case = into_case(w);
    let (c, p) = (&case.c, case.p);
    let (chief, one) = (token(c, p, "chief"), token(c, p, "lead-1"));
    let before = (events(c), messages(c));
    let terminal = json!({
        "error": "ask-in-your-terminal",
        "message": "ask the human here in your terminal: they read and answer you there",
    });
    // The chief's own name, a never-used lead, a member's handle, the human and nonsense:
    // the chief's ask is main's refusal.
    for word in [
        "@chief", "@lead-9", "@zeus", "@human", "@bogus", "plain", "t-1", "T-x",
    ] {
        let (status, body) = post(
            c,
            "/api/questions",
            &chief,
            json!({ "body": format!("{word} which branch?") }),
        )
        .await;
        assert_eq!((status, &body), (403, &terminal), "{word}");
    }
    // A chief's tell to no coordinator is its usage, in main's words; a lead's in its own.
    let (status, body) = post(
        c,
        "/api/notes",
        &chief,
        json!({ "named": "@bogus", "body": "hi" }),
    )
    .await;
    assert_eq!(
        (status, body["error"].as_str(), body["message"].as_str()),
        (
            400,
            Some("not-named"),
            Some("the chief names the task: cf tell T-3 \"…\"")
        )
    );
    let (status, body) = post(
        c,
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
    // A lead names itself.
    for (path, body) in [
        ("/api/notes", json!({ "named": "@lead-1", "body": "hi" })),
        ("/api/questions", json!({ "body": "@lead-1 hi" })),
    ] {
        let (status, answer) = post(c, path, &one, body).await;
        assert_eq!(
            (status, answer["error"].as_str(), answer["message"].as_str()),
            (400, Some("to-yourself"), Some("@lead-1 is you")),
            "{path}"
        );
    }
    // A blank question to a name: the ledger's own refusal.
    let (status, answer) = post(c, "/api/questions", &one, json!({ "body": "@lead-2" })).await;
    assert_eq!(
        (status, answer["error"].as_str()),
        (400, Some("invalid-text"))
    );
    // The chief asks a fact of a task it decides: main's words.
    let (status, answer) = post(
        c,
        "/api/questions",
        &chief,
        json!({ "body": format!("T-{t} which branch?") }),
    )
    .await;
    assert_eq!((status, &answer), (403, &terminal));
    // Nothing was written by any refusal.
    assert_eq!((events(c), messages(c)), before);
}

#[tokio::test]
async fn a_removed_lead_and_a_missing_chief_are_refused_in_the_contracts_words() {
    let mut w = world();
    three(&mut w);
    let case = into_case(w);
    let (c, p) = (&case.c, case.p);
    let one = token(c, p, "lead-1");
    // A question lead-2 put to lead-1 while it was in the project.
    let two = token(c, p, "lead-2");
    let (_, asked) = post(
        c,
        "/api/questions",
        &two,
        json!({ "body": "@lead-1 which branch?" }),
    )
    .await;
    let question = asked["message"]["id"].as_i64().unwrap();
    c.ledger
        .borrow()
        .sqlite()
        .execute(
            "UPDATE participant SET left_at = '2026-12-01T00:00:00.000Z' WHERE handle = 'lead-2'",
            [],
        )
        .unwrap();
    for (path, body) in [
        ("/api/notes", json!({ "named": "@lead-2", "body": "hi" })),
        ("/api/questions", json!({ "body": "@lead-2 hi" })),
        (
            "/api/answers",
            json!({ "question": question, "body": "wt/a" }),
        ),
    ] {
        let (status, answer) = post(c, path, &one, body).await;
        assert_eq!(
            (status, answer["error"].as_str(), answer["message"].as_str()),
            (409, Some("lead-removed"), Some("@lead-2 was removed")),
            "{path}"
        );
    }
    // With no chief in the project, a lead's @chief is refused.
    c.ledger
        .borrow()
        .sqlite()
        .execute(
            "UPDATE participant SET left_at = '2026-12-01T00:00:00.000Z' WHERE role = 'chief'",
            [],
        )
        .unwrap();
    for (path, body) in [
        ("/api/notes", json!({ "named": "@chief", "body": "hi" })),
        ("/api/questions", json!({ "body": "@chief hi" })),
    ] {
        let (status, answer) = post(c, path, &one, body).await;
        assert_eq!(
            (status, answer["error"].as_str(), answer["message"].as_str()),
            (
                409,
                Some("no-chief"),
                Some("this project has no chief: tell the person here")
            ),
            "{path}"
        );
    }
}

#[tokio::test]
async fn a_solo_chief_is_refused_before_its_body_is_read_and_one_with_leads_after() {
    let w = world();
    let case = into_case(w);
    let (c, p) = (&case.c, case.p);
    let chief = token(c, p, "chief");
    let (status, body) = call(
        c,
        req(Method::POST, "/api/questions", &chief, Some("{not json")),
    )
    .await;
    assert_eq!(
        (status, body["error"].as_str()),
        (403, Some("ask-in-your-terminal"))
    );
    let mut w = world();
    lead(&mut w, "the site");
    let case = into_case(w);
    let (c, p) = (&case.c, case.p);
    let chief = token(c, p, "chief");
    let (status, _) = call(
        c,
        req(Method::POST, "/api/questions", &chief, Some("{not json")),
    )
    .await;
    assert_eq!(
        status, 400,
        "a chief with a lead may name it: its body is read"
    );
}

#[tokio::test]
async fn a_members_to_is_the_first_of_its_words_and_names_nobody() {
    let mut w = world();
    three(&mut w);
    let (_, session, brief) = given_by(&mut w, "chief", None);
    let case = into_case(w);
    let (c, p) = (&case.c, case.p);
    take(c, brief);
    let member = token(c, p, &session);
    let (status, asked) = post(
        c,
        "/api/questions",
        &member,
        json!({ "to": "@lead-1", "body": "which branch?" }),
    )
    .await;
    assert_eq!(status, 201, "{asked}");
    let question = row(c, asked["message"]["id"].as_i64().unwrap());
    assert_eq!(
        (question.recipient.as_str(), question.body.as_str()),
        ("chief", "@lead-1 which branch?")
    );
    assert!(asked.get("mail").is_none());
}

#[tokio::test]
async fn a_fact_goes_to_the_open_window_of_anothers_task_and_its_answer_to_the_asker() {
    let mut w = world();
    let (one, _) = three(&mut w);
    let (t, session, brief) = given_by(&mut w, "lead-1", Some(one));
    let case = into_case(w);
    let (c, p) = (&case.c, case.p);
    take(c, brief);
    let worker = id(c, p, &session);
    case.windows.borrow_mut().push((worker, t, 7));
    let before = c.ledger.borrow().task(p, t).unwrap().unwrap().task;
    let feature_before = c.ledger.borrow().task(p, one).unwrap().unwrap();
    for (from, state) in [("chief", "working"), ("lead-2", "working")] {
        let asker = token(c, p, from);
        let (status, asked) = post(
            c,
            "/api/questions",
            &asker,
            json!({ "body": format!("T-{t} which branch did you start from?"), "askedAt": 1 }),
        )
        .await;
        assert_eq!(status, 201, "{from}: {asked}");
        assert_eq!(asked["mail"], "fact");
        let fact = row(c, asked["message"]["id"].as_i64().unwrap());
        assert_eq!(
            (
                fact.kind.as_str(),
                fact.recipient.as_str(),
                fact.sender.as_deref(),
                fact.task_number,
                fact.urgent,
                fact.is_fact(),
            ),
            ("question", session.as_str(), Some(from), None, false, true)
        );
        assert_eq!(fact.body, "which branch did you start from?");
        let event = c.ledger.borrow().fact_of(p, fact.id).unwrap().unwrap();
        assert_eq!(event["task"], t);
        assert_eq!(event["window"], worker);
        assert_eq!(event["generation"], 7);
        // The worker answers it: the answer is the asker's, and nothing of the task moved.
        let member = token(c, p, &session);
        let (status, answered) = post(
            c,
            "/api/answers",
            &member,
            json!({ "question": fact.id, "body": "from main at 3120ea7" }),
        )
        .await;
        assert_eq!(status, 201, "{answered}");
        let answer = row(c, answered["message"]["id"].as_i64().unwrap());
        assert_eq!(
            (answer.recipient.as_str(), answer.task_number),
            (from, None)
        );
        let now = c.ledger.borrow().task(p, t).unwrap().unwrap().task;
        assert_eq!(now.state, state);
        assert_eq!(now, before, "the task is as it was");
    }
    assert_eq!(reminders(c), 0);
    // The feature it sits under, its checks and their independence are as they were.
    let feature_after = c.ledger.borrow().task(p, one).unwrap().unwrap();
    assert_eq!(feature_after, feature_before);
}

#[tokio::test]
async fn a_chief_whose_only_lead_left_is_refused_lead_removed_not_sent_to_its_terminal() {
    let mut w = world();
    lead(&mut w, "the site");
    let case = into_case(w);
    let (c, p) = (&case.c, case.p);
    let chief = token(c, p, "chief");
    c.ledger
        .borrow()
        .sqlite()
        .execute(
            "UPDATE participant SET left_at = '2026-12-01T00:00:00.000Z' WHERE handle = 'lead-1'",
            [],
        )
        .unwrap();
    let (status, body) = post(c, "/api/questions", &chief, json!({ "body": "@lead-1 hi" })).await;
    assert_eq!(
        (status, body["error"].as_str()),
        (409, Some("lead-removed"))
    );
}

#[tokio::test]
async fn a_fact_to_a_closed_window_or_no_members_task_is_refused_and_nothing_is_queued() {
    let mut w = world();
    let (one, _) = three(&mut w);
    let (t, session, brief) = given_by(&mut w, "lead-1", Some(one));
    let case = into_case(w);
    let (c, p) = (&case.c, case.p);
    let chief = token(c, p, "chief");
    let two = token(c, p, "lead-2");
    let before = (events(c), messages(c));
    let ask = |words: String| json!({ "body": words });
    // Still queued: its window has not got it.
    let (status, body) = post(c, "/api/questions", &chief, ask(format!("T-{t} hi"))).await;
    assert_eq!(
        (status, body["error"].as_str(), body["message"].as_str()),
        (
            409,
            Some("no-window"),
            Some(format!("T-{t}'s window is closed: read what it did (cf task get T-{t} --transcript) or ask @lead-1").as_str())
        )
    );
    take(c, brief);
    let worker = id(c, p, &session);
    // At work, its window not open (or open on another task).
    case.windows.borrow_mut().push((worker, t + 100, 3));
    let (status, body) = post(c, "/api/questions", &two, ask(format!("T-{t} hi"))).await;
    assert_eq!((status, body["error"].as_str()), (409, Some("no-window")));
    // No such task.
    let (status, body) = post(c, "/api/questions", &chief, ask("T-999 hi".into())).await;
    assert_eq!(
        (status, body["error"].as_str(), body["message"].as_str()),
        (
            404,
            Some("unknown-task"),
            Some("no task T-999 in this project")
        )
    );
    // Its own decider asks: main's words.
    let lead = token(c, p, "lead-1");
    case.windows.borrow_mut().push((worker, t, 3));
    let (status, body) = post(c, "/api/questions", &lead, ask(format!("T-{t} hi"))).await;
    assert_eq!(
        (status, body["error"].as_str()),
        (403, Some("ask-in-your-terminal"))
    );
    // A feature is in its owner's own conversation.
    let (status, body) = post(c, "/api/questions", &two, ask(format!("T-{one} hi"))).await;
    assert_eq!(
        (status, body["error"].as_str(), body["message"].as_str()),
        (
            409,
            Some("ask-the-coordinator"),
            Some(
                format!("T-{one} is in @lead-1's own conversation: ask it (cf ask @lead-1 \"…\")")
                    .as_str()
            )
        )
    );
    // The refusals wrote nothing; the take wrote its own rows.
    let _ = before;
    let written = (events(c), messages(c));
    let (status, _) = post(c, "/api/questions", &two, ask("T-999 hi".into())).await;
    assert_eq!(status, 404);
    assert_eq!((events(c), messages(c)), written);
}

#[tokio::test]
async fn a_fact_meant_for_an_earlier_window_is_cancelled_and_its_asker_told_never_read() {
    let mut w = world();
    let (one, _) = three(&mut w);
    let (t, session, brief) = given_by(&mut w, "lead-1", Some(one));
    let case = into_case(w);
    let (c, p) = (&case.c, case.p);
    take(c, brief);
    let worker = id(c, p, &session);
    case.windows.borrow_mut().push((worker, t, 7));
    let chief = token(c, p, "chief");
    let (_, asked) = post(
        c,
        "/api/questions",
        &chief,
        json!({ "body": format!("T-{t} which branch?") }),
    )
    .await;
    let fact = asked["message"]["id"].as_i64().unwrap();
    // The window opened again: another generation reads its inbox.
    case.windows.borrow_mut().clear();
    case.windows.borrow_mut().push((worker, t, 8));
    let member = token(c, p, &session);
    let (status, body) = get(
        c,
        &format!("/api/inbox/m-{fact}").replace("m-", ""),
        &member,
    )
    .await;
    assert_eq!(
        (status, body["error"].as_str()),
        (404, Some("unknown-message"))
    );
    let (status, _) = post(
        c,
        "/api/answers/read",
        &member,
        json!({ "answers": [fact], "via": "inbox" }),
    )
    .await;
    assert!(status < 300);
    let cancelled = row(c, fact);
    assert_eq!(cancelled.state, "cancelled");
    let words = format!("T-{t}'s window closed before m-{fact} could be delivered");
    assert_eq!(cancelled.reason.as_deref(), Some(words.as_str()));
    let told: Vec<_> = c
        .ledger
        .borrow()
        .inbox(id(c, p, "chief"), 100)
        .unwrap()
        .into_iter()
        .filter(|message| message.body == words)
        .collect();
    assert_eq!(told.len(), 1, "the asker is told once");
    assert_eq!(told[0].sender, None);
}

#[tokio::test]
async fn with_approval_a_note_a_question_and_an_answer_each_wait_for_the_human() {
    let mut w = gated_world();
    three(&mut w);
    let case = into_case(w);
    let (c, p) = (&case.c, case.p);
    let (chief, one) = (token(c, p, "chief"), token(c, p, "lead-1"));
    let (_, told) = post(
        c,
        "/api/notes",
        &chief,
        json!({ "named": "@lead-1", "body": "hi" }),
    )
    .await;
    let (_, asked) = post(
        c,
        "/api/questions",
        &chief,
        json!({ "body": "@lead-1 which branch?" }),
    )
    .await;
    let (note, question) = (
        told["message"]["id"].as_i64().unwrap(),
        asked["message"]["id"].as_i64().unwrap(),
    );
    assert_eq!(row(c, note).state, "gated");
    assert_eq!(row(c, question).state, "gated");
    // Held, a note and a question are passed on, never declined.
    for held in [note, question] {
        let refused = c
            .ledger
            .borrow_mut()
            .decline_message(held, "human")
            .unwrap_err();
        assert_eq!(refused.code(), Some("not-declinable"));
        c.ledger
            .borrow_mut()
            .approve_message(held, "human")
            .unwrap();
        assert_eq!(row(c, held).state, "queued");
    }
    let (_, answered) = post(
        c,
        "/api/answers",
        &one,
        json!({ "question": question, "body": "wt/a" }),
    )
    .await;
    let answer = answered["message"]["id"].as_i64().unwrap();
    assert_eq!(row(c, answer).state, "gated");
    assert_eq!(answered["message"]["state"], "gated");
    // Declined, the question takes another answer, which waits too.
    c.ledger
        .borrow_mut()
        .decline_message(answer, "human")
        .unwrap();
    let (status, again) = post(
        c,
        "/api/answers",
        &one,
        json!({ "question": question, "body": "wt/b" }),
    )
    .await;
    assert_eq!(status, 201, "{again}");
    let again = again["message"]["id"].as_i64().unwrap();
    assert_eq!(row(c, again).state, "gated");
    c.ledger
        .borrow_mut()
        .approve_message(again, "human")
        .unwrap();
    assert_eq!(
        (
            row(c, again).state.as_str(),
            row(c, again).recipient.as_str()
        ),
        ("queued", "chief")
    );
    assert_eq!(reminders(c), 0);
}

#[tokio::test]
async fn a_leads_question_to_the_chief_read_whole_while_its_paste_is_in_flight_starts_no_reminder()
{
    let mut w = world();
    three(&mut w);
    let case = into_case(w);
    let (c, p) = (&case.c, case.p);
    let (one, chief) = (token(c, p, "lead-1"), token(c, p, "chief"));
    let (_, asked) = post(
        c,
        "/api/questions",
        &one,
        json!({ "body": "@chief which branch?" }),
    )
    .await;
    let question = asked["message"]["id"].as_i64().unwrap();
    c.ledger.borrow_mut().begin_delivery(question).unwrap();
    assert_eq!(row(c, question).state, "delivering");
    let (status, _) = get(c, &format!("/api/inbox/{question}"), &chief).await;
    assert_eq!(status, 200);
    let (status, _) = post(
        c,
        "/api/answers/read",
        &chief,
        json!({ "answers": [question], "via": "inbox" }),
    )
    .await;
    assert!(status < 300, "{status}");
    assert_eq!(
        reminders(c),
        0,
        "a coordinator's question waits for nothing"
    );
}
