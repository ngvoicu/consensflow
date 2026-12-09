//! The page's operations on the bridge, asked as the app asks them: every
//! one is registered and answers, `ping` says the bridge is up, and the rules
//! of how an operation answers hold whatever serves it: `ok` first, a kick
//! after a success and never after a failure, and a panic at any poll an
//! `{ok: false}` with the bridge going on. An operation is the engine's work:
//! begun where its frame is read, and run on the executor. What each
//! operation answers is held to Node's recordings (`tests/page/`).

use std::cell::{Cell, RefCell};
use std::time::Duration;

use cf_bridge::local::Bridge;
use cf_engine::runtime::next_turn;
use cf_engine::testing::Context;
use serde_json::json;
use tokio::task::LocalSet;

use super::*;
use crate::testing::{bridge_pair_over, worked, Worked};

struct Rig {
    kicks: Rc<Cell<u32>>,
    page: Rc<Page>,
    spawn: Rc<DaemonSpawn>,
    /// The engine and the ledger the page is given.
    kit: Context,
    /// The System Settings panes the page asked to open, which none is.
    opened: Rc<RefCell<Vec<crate::computer_use::Pane>>>,
    home: tempfile::TempDir,
}

/// Called inside the local set the test runs in: the executor's driver is
/// spawned on it.
fn rig() -> Rig {
    rig_over(Env::default(), None)
}

/// A rig whose page is given `env`, and `engine` for the engine where a test
/// stands its own in the dispatcher's place. Its specs viewer opens nothing:
/// no test opens a browser.
fn rig_over(env: Env, engine: Option<Rc<dyn Engine>>) -> Rig {
    let opens_nothing: Opener =
        Rc::new(|_, _| Box::pin(async { Err("a test opens no file".to_owned()) }));
    rig_with(env, engine, Specs::opening_with(opens_nothing))
}

/// A rig as [`rig_over`] makes one, its specs viewer given `specs`.
fn rig_with(env: Env, engine: Option<Rc<dyn Engine>>, specs: Specs) -> Rig {
    rig_of(env, engine, specs, Context::new())
}

/// A rig as [`rig_with`] makes one, over the engine kit `kit`.
fn rig_of(env: Env, engine: Option<Rc<dyn Engine>>, specs: Specs, kit: Context) -> Rig {
    rig_listing(
        env,
        engine,
        specs,
        kit,
        Rc::new(crate::models::tests_support::NoAdapters),
    )
}

/// A rig as [`rig_of`] makes one, the page's model lists read through `adapters`.
fn rig_listing(
    env: Env,
    engine: Option<Rc<dyn Engine>>,
    specs: Specs,
    kit: Context,
    adapters: Rc<dyn cf_engine::seams::Adapters>,
) -> Rig {
    let Worked { home, spawn } = worked();
    let kicks = Rc::new(Cell::new(0));
    let counted = Rc::clone(&kicks);
    let opened = Rc::new(RefCell::new(Vec::new()));
    let noted = Rc::clone(&opened);
    let grants_of = crate::computer_use::grants_of(&env);
    let env_of_models = env.clone();
    let page = Rc::new(Page {
        ledger: Rc::clone(&kit.ledger),
        engine: engine.unwrap_or_else(|| Rc::new(Rc::clone(&kit.dispatcher))),
        env,
        kick: Rc::new(move || counted.set(counted.get() + 1)),
        specs,
        computer_use: ComputerUsePage {
            machine: Rc::clone(&kit.computer_use) as Rc<_>,
            open: Rc::new(move |pane| {
                noted.borrow_mut().push(pane);
                Box::pin(async { Ok(()) })
            }),
            grants_of,
        },
        models: Rc::new(crate::models::ModelLists::new(adapters, env_of_models)),
        halt: crate::halt::Halt::new(),
    });
    Rig {
        home,
        kicks,
        page,
        spawn,
        kit,
        opened,
    }
}

/// What the app asks, and gets back.
async fn ask(app: &Bridge, operation: &str, body: Value) -> Value {
    tokio::time::timeout(
        Duration::from_secs(5),
        app.request(operation, body, Some(Duration::from_secs(5))),
    )
    .await
    .expect("answered")
    .expect("the bridge is up")
}

/// Serves each operation as `serve` says.
fn serving(
    serve: impl Fn(Rc<Page>, PageOperation, Value) -> LocalBoxFuture<'static, Served> + 'static,
) -> Rc<Serve> {
    Rc::new(serve)
}

#[tokio::test]
async fn ping_says_the_bridge_is_up() {
    LocalSet::new()
        .run_until(async {
            let rig = rig();
            let (daemon, app) = bridge_pair_over(&rig.spawn);
            register(&daemon, &rig.page, &rig.spawn);
            assert_eq!(ask(&app, "ping", json!({})).await, json!({ "ok": true }));
        })
        .await;
}

#[tokio::test]
async fn every_operation_is_registered_and_asked_for_nothing_it_says_what_it_lacks() {
    LocalSet::new()
        .run_until(async {
            let rig = rig();
            let (daemon, app) = bridge_pair_over(&rig.spawn);
            register(&daemon, &rig.page, &rig.spawn);
            for operation in PageOperation::ALL {
                let name = operation.as_str();
                let answer = ask(&app, name, json!({})).await;
                if name == "projects.list" {
                    assert_eq!(answer, json!({ "ok": true, "projects": [] }));
                    continue;
                }
                // What is installed is the environment's to say, and the last staff the
                // ledger's: neither needs a home.
                if name == "harnesses.missing" || name == "staff.last" {
                    assert_eq!(answer["ok"], true, "{answer}");
                    continue;
                }
                // The rig has no home, so even the operations that need no body
                // are refused, and each says why: an operation nobody registered
                // would say `unknown-op`.
                assert_eq!(answer["ok"], false, "{name}");
                let error = answer["error"].as_str().unwrap_or_default();
                assert!(
                    !error.is_empty() && error != "unknown-op",
                    "{name}: {answer}"
                );
            }
            assert_eq!(rig.kicks.get(), 0, "nothing succeeded, nothing is woken");
        })
        .await;
}

#[tokio::test]
async fn what_the_app_does_not_forward_is_an_unknown_op() {
    LocalSet::new()
        .run_until(async {
            let rig = rig();
            let (daemon, app) = bridge_pair_over(&rig.spawn);
            register(&daemon, &rig.page, &rig.spawn);
            assert_eq!(
                ask(&app, "task.delete", json!({})).await,
                json!({ "ok": false, "error": "unknown-op" })
            );
        })
        .await;
}

#[tokio::test]
async fn a_success_is_ok_first_then_its_fields_and_a_change_wakes_the_dispatcher_once() {
    LocalSet::new()
        .run_until(async {
            let rig = rig();
            let (daemon, app) = bridge_pair_over(&rig.spawn);
            let serve = serving(|_, operation, body| {
                Box::pin(async move {
                    let mut fields = Map::new();
                    fields.insert("operation".to_owned(), json!(operation.as_str()));
                    fields.insert("body".to_owned(), body);
                    Ok(fields)
                })
            });
            register_with(&daemon, &rig.page, &rig.spawn, &serve);
            let answer = ask(&app, "project.open", json!({ "directory": "/work" })).await;
            let keys: Vec<&String> = answer.as_object().unwrap().keys().collect();
            assert_eq!(keys, ["ok", "operation", "body"]);
            assert_eq!(answer["ok"], true);
            assert_eq!(answer["body"], json!({ "directory": "/work" }));
            assert_eq!(rig.kicks.get(), 1);
        })
        .await;
}

#[tokio::test]
async fn an_operation_that_only_reads_wakes_nothing_and_a_failure_wakes_nothing_either() {
    LocalSet::new()
        .run_until(async {
            let rig = rig();
            let (daemon, app) = bridge_pair_over(&rig.spawn);
            let serve = serving(|_, operation, _| {
                Box::pin(async move {
                    if operation == PageOperation::ProjectDelete {
                        return Err("app is open: close it first".to_owned());
                    }
                    Ok(Map::new())
                })
            });
            register_with(&daemon, &rig.page, &rig.spawn, &serve);
            assert_eq!(
                ask(&app, "board.get", json!({})).await,
                json!({ "ok": true })
            );
            assert_eq!(
                ask(&app, "projects.list", json!({})).await,
                json!({ "ok": true })
            );
            assert_eq!(rig.kicks.get(), 0, "a read changes nothing");
            assert_eq!(
                ask(&app, "project.delete", json!({ "project": 1 })).await,
                json!({ "ok": false, "error": "app is open: close it first" })
            );
            assert_eq!(rig.kicks.get(), 0, "a refusal changes nothing");
            assert_eq!(
                ask(&app, "task.cancel", json!({})).await,
                json!({ "ok": true })
            );
            assert_eq!(rig.kicks.get(), 1);
        })
        .await;
}

#[tokio::test]
async fn a_body_that_is_null_is_the_empty_one() {
    LocalSet::new()
        .run_until(async {
            let rig = rig();
            let (daemon, app) = bridge_pair_over(&rig.spawn);
            let given = Rc::new(RefCell::new(Vec::new()));
            let seen = Rc::clone(&given);
            let serve = serving(move |_, _, body| {
                seen.borrow_mut().push(body);
                Box::pin(async { Ok(Map::new()) })
            });
            register_with(&daemon, &rig.page, &rig.spawn, &serve);
            ask(&app, "staff.last", Value::Null).await;
            ask(&app, "staff.last", json!({ "a": 1 })).await;
            assert_eq!(*given.borrow(), [json!({}), json!({ "a": 1 })]);
        })
        .await;
}

#[tokio::test]
async fn an_operation_that_panics_at_its_first_poll_answers_not_ok_and_the_bridge_goes_on() {
    LocalSet::new()
        .run_until(async {
            let rig = rig();
            let (daemon, app) = bridge_pair_over(&rig.spawn);
            // It panics before it makes its future: nothing was awaited.
            let serve = serving(|_, operation, _| {
                if operation == PageOperation::BoardGet {
                    panic!("a bug before the first wait");
                }
                Box::pin(async { Ok(Map::new()) })
            });
            register_with(&daemon, &rig.page, &rig.spawn, &serve);
            assert_eq!(
                ask(&app, "board.get", json!({ "project": 1 })).await,
                json!({ "ok": false, "error": "a bug before the first wait" })
            );
            assert!(!daemon.closed(), "the bridge did not end over it");
            assert_eq!(ask(&app, "ping", json!({})).await, json!({ "ok": true }));
            assert_eq!(
                rig.kicks.get(),
                0,
                "a panic is a failure: nothing was woken"
            );
            assert_eq!(
                ask(&app, "member.add", json!({})).await,
                json!({ "ok": true })
            );
            let log = std::fs::read_to_string(rig.home.path().join("daemon.log")).unwrap();
            assert!(
                log.contains("error page operation board.get failed"),
                "{log}"
            );
            assert!(log.contains("panic: a bug before the first wait"), "{log}");
            let trace = crate::files::settled_trace(rig.home.path()).unwrap();
            assert!(
                trace.contains(
                    r#""reason":"page operation board.get failed: a bug before the first wait""#
                ),
                "{trace}"
            );
            assert_eq!(
                rig.kicks.get(),
                1,
                "only the success after it woke the dispatcher"
            );
        })
        .await;
}

#[tokio::test]
async fn an_operation_that_panics_after_a_wait_answers_not_ok_too() {
    LocalSet::new()
        .run_until(async {
            let rig = rig();
            let (daemon, app) = bridge_pair_over(&rig.spawn);
            let serve = serving(|_, _, _| {
                Box::pin(async {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                    panic!("a bug after a wait");
                })
            });
            register_with(&daemon, &rig.page, &rig.spawn, &serve);
            assert_eq!(
                ask(&app, "task.pause", json!({})).await,
                json!({ "ok": false, "error": "a bug after a wait" })
            );
            assert_eq!(rig.kicks.get(), 0);
            assert!(!daemon.closed());
        })
        .await;
}

#[tokio::test]
async fn operations_asked_together_begin_in_the_order_their_frames_were_read() {
    LocalSet::new()
        .run_until(async {
            let rig = rig();
            let (daemon, app) = bridge_pair_over(&rig.spawn);
            let began = Rc::new(RefCell::new(Vec::new()));
            let noted = Rc::clone(&began);
            let serve = serving(move |_, _, body| {
                // What it does before its first wait is done as its frame is read.
                noted.borrow_mut().push(body["n"].as_i64().unwrap());
                Box::pin(async {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                    Ok(Map::new())
                })
            });
            register_with(&daemon, &rig.page, &rig.spawn, &serve);
            let asked: Vec<_> = (0..8)
                .map(|n| {
                    app.request(
                        "member.add",
                        json!({ "n": n }),
                        Some(Duration::from_secs(5)),
                    )
                })
                .collect();
            for answer in futures_util::future::join_all(asked).await {
                assert_eq!(answer.unwrap(), json!({ "ok": true }));
            }
            assert_eq!(*began.borrow(), (0..8).collect::<Vec<i64>>());
        })
        .await;
}

#[tokio::test]
async fn an_operation_is_begun_where_its_frame_is_read_and_its_turns_end_before_the_next_frame() {
    LocalSet::new()
        .run_until(async {
            let rig = rig();
            let (daemon, app) = bridge_pair_over(&rig.spawn);
            let order: Rc<RefCell<Vec<String>>> = Rc::default();
            let noted = Rc::clone(&order);
            let serve = serving(move |_, _, body| {
                let (n, noted) = (body["n"].as_i64().unwrap(), Rc::clone(&noted));
                noted.borrow_mut().push(format!("begun {n}"));
                Box::pin(async move {
                    for turn in 0..3 {
                        noted.borrow_mut().push(format!("{n} turn {turn}"));
                        next_turn().await;
                    }
                    Ok(Map::new())
                })
            });
            register_with(&daemon, &rig.page, &rig.spawn, &serve);
            // The second frame is too long for the read of the first: it is
            // the next read, and finds the first operation's turns to run.
            let first = app.request(
                "member.add",
                json!({ "n": 1 }),
                Some(Duration::from_secs(5)),
            );
            let padding = "x".repeat(70_000);
            let second = app.request(
                "member.add",
                json!({ "n": 2, "padding": padding }),
                Some(Duration::from_secs(5)),
            );
            assert_eq!(first.await.unwrap(), json!({ "ok": true }));
            assert_eq!(second.await.unwrap(), json!({ "ok": true }));
            assert_eq!(
                *order.borrow(),
                [
                    "begun 1", "1 turn 0", "1 turn 1", "1 turn 2", "begun 2", "2 turn 0",
                    "2 turn 1", "2 turn 2"
                ]
            );
        })
        .await;
}

mod advisor_tool;
mod app_specs;
mod busy;
mod changes;
#[cfg(unix)]
mod claude_scan;
mod compaction;
mod computer_use;
mod copies;
mod deleting;
mod describing;
mod gate;
mod held;
mod history;
mod lead_switch;
mod lead_tasks;
mod leads;
mod meeting;
mod members;
mod models;
mod no_chief_page;
mod no_lead;
mod opening;
mod prompt_suggestion;
mod reading;
mod removal;
mod roles;
mod scripted;
mod specs;
mod staff_rules;
mod stopping;
mod suspended;
mod turns;
mod viewer;
mod wake_up;

/// An operation that changed something before the ledger broke, and ended after it, says that
/// it was done, the break after it: never that nothing was changed. One that only reads shows
/// nothing, for the ledger is shut.
#[tokio::test]
async fn a_change_made_before_the_break_is_reported_as_done_with_the_break_said_after_it() {
    LocalSet::new()
        .run_until(async {
            let rig = rig();
            let (daemon, app) = bridge_pair_over(&rig.spawn);
            let halt = std::sync::Arc::clone(&rig.page.halt);
            let serve = serving(move |_, operation, _| {
                let halt = std::sync::Arc::clone(&halt);
                Box::pin(async move {
                    // The change is committed; then the ledger breaks (another operation's).
                    halt.break_ledger();
                    let mut fields = Map::new();
                    fields.insert("operation".to_owned(), json!(operation.as_str()));
                    Ok(fields)
                })
            });
            register_with(&daemon, &rig.page, &rig.spawn, &serve);
            // Asked before the break: it makes its change, and the break comes before the answer.
            let deleted = ask(&app, "project.delete", json!({ "project": 1 })).await;
            assert_eq!(deleted["ok"], true, "{deleted}");
            let said = deleted["ledgerBroken"].as_str().unwrap();
            assert!(said.contains("can't save"), "{said}");
            assert!(!said.contains("nothing was changed"), "{said}");
            assert!(
                !deleted.to_string().contains("nothing was changed"),
                "{deleted}"
            );
            assert_eq!(rig.kicks.get(), 0, "nothing is woken after the break");
            // Asked after it: refused before it begins, and nothing was changed.
            let later = ask(&app, "project.delete", json!({ "project": 2 })).await;
            assert_eq!(later["ok"], false, "{later}");
            assert!(later["error"]
                .as_str()
                .unwrap()
                .contains("nothing was changed"));
        })
        .await;
}
