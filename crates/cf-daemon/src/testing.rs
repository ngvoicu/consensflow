//! What the daemon's unit tests stand on: a home in a temporary folder, a
//! real ledger in it with a project, a chief, a worker and a question the
//! worker put to the chief, the windows' tokens, and the context a handler of
//! the agents' API is given over them; the engine's executor as the daemon
//! runs it, driven on the local set a test is in; and the daemon's end of a
//! bridge with the app's end for the test.

use std::cell::{Cell, RefCell};
use std::io;
use std::rc::Rc;

use bytes::Bytes;
use cf_base::refusal::Refusal;
use cf_bridge::local::{Bridge, BridgeBuilder};
use cf_engine::Finished;
use cf_ledger::{
    open_ledger, MessageView, NewChief, NewMember, NewProject, NewQuestion, Options, ProjectView,
};
use cf_proto::bridge::Role;
use futures_util::stream;
use http_body_util::StreamBody;
use hyper::body::Frame;
use hyper::Method;
use tokio::sync::mpsc;

use crate::api::answer::{Answer, Content, Failure};
use crate::api::body::Body;
use crate::api::context::{Closing, Context};
use crate::api::credentials::Credentials;
use crate::api::request::Request;
use crate::errors::Errors;
use crate::files::{Log, Trace};
use crate::host::daemon_bridge;
use crate::seams::DaemonSpawn;

/// Where the engine's work runs in a test: the daemon's own, on a home of its
/// own, with its driver spawned on the local set the caller is in.
pub struct Worked {
    pub spawn: Rc<DaemonSpawn>,
    /// The home, which holds the log and the trace until it goes.
    pub home: tempfile::TempDir,
}

/// The engine's work for a test, run by the daemon's executor and its driver.
/// Called inside the local set the test runs in.
pub fn worked() -> Worked {
    let home = tempfile::tempdir().unwrap();
    let errors = Rc::new(Errors::new(
        Rc::new(Log::new(home.path())),
        Rc::new(Trace::new(home.path())),
    ));
    let spawn = Rc::new(DaemonSpawn::new(errors));
    spawn.drive();
    Worked { home, spawn }
}

/// The daemon's end of a bridge and the app's, over memory: the test is the
/// app (`Role::Host`) and asks what the page asks. Both connections run on
/// the local set the caller is in.
pub fn bridge_pair() -> (Bridge, Bridge) {
    connected(BridgeBuilder::new(Role::Daemon))
}

/// [`bridge_pair`], the daemon's end built as the daemon builds it
/// ([`daemon_bridge`]): the work the frames of a read woke is run to its end
/// before the next read.
pub fn bridge_pair_over(spawn: &Rc<DaemonSpawn>) -> (Bridge, Bridge) {
    connected(daemon_bridge(spawn))
}

fn connected(daemon: BridgeBuilder) -> (Bridge, Bridge) {
    let (daemon_end, app_end) = tokio::io::duplex(256 * 1024);
    let (daemon_input, daemon_output) = tokio::io::split(daemon_end);
    let (app_input, app_output) = tokio::io::split(app_end);
    let (daemon, daemon_connection) = daemon.connect(daemon_input, daemon_output);
    let (app, app_connection) = BridgeBuilder::new(Role::Host).connect(app_input, app_output);
    tokio::task::spawn_local(daemon_connection);
    tokio::task::spawn_local(app_connection);
    (daemon, app)
}

/// A place for what the daemon says on its error output, which the test reads.
#[derive(Clone, Default)]
pub struct Said(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl Said {
    /// Everything said so far.
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap_or_else(|e| e.into_inner())).into_owned()
    }
}

impl std::io::Write for Said {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// What the engine of a scene was asked to finish, and what it says of it: the task as
/// the ledger has it, done, and the jobs and agents a test says its harness still counted,
/// unless a test makes it refuse.
#[derive(Default)]
pub struct Finishings {
    /// The project, the task and who asked, in the order they came.
    pub asked: RefCell<Vec<(i64, i64, String)>>,
    pub refusal: RefCell<Option<Refusal>>,
    pub jobs: Cell<usize>,
    pub agents: Cell<usize>,
    /// What the scene's engine holds in the background, by participant: the task, its jobs
    /// and its agents.
    pub held: RefCell<Vec<(i64, i64, usize, usize)>>,
    /// The members' windows the scene's engine holds open: the participant, the task number
    /// its window is on and the window's generation.
    pub windows: RefCell<Vec<(i64, i64, i64)>>,
}

/// A project of two windows and a question waiting.
pub struct Scene {
    pub context: Rc<Context>,
    /// How many times the dispatcher was woken.
    pub kicks: Rc<Cell<u32>>,
    /// How many writes told the page without waking the dispatcher.
    pub changes: Rc<Cell<u32>>,
    /// What the scene's engine was asked to finish.
    pub finishings: Rc<Finishings>,
    pub project: ProjectView,
    /// Where the scene's engine says the project's specs are kept for its chief: none, where
    /// it has them off.
    pub specs_folder: Rc<RefCell<Option<String>>>,
    /// Why the scene's engine says a feature can have no copy: none, where it can.
    pub no_copy_because: Rc<RefCell<Option<String>>>,
    /// What the scene's engine carries into a feature it opens: where a test gives paths, the
    /// copy is named and made with them.
    pub carries: Rc<RefCell<Vec<String>>>,
    /// What the scene's engine counts of any feature's change: none, until a test says.
    pub change: Rc<RefCell<Option<cf_ledger::FeatureChange>>>,
    /// The features the scene's engine was asked to open, and the refusal it answers with
    /// where a test gives one.
    pub openings: Rc<RefCell<Vec<cf_ledger::NewFeature>>>,
    /// Each accept the API asked of the engine, as the task's number and who accepts; the
    /// scene's engine brings the copy in as the ledger's own two writes, at the head
    /// `brought-head`, or refuses with the refusal it is given.
    pub accepts: Rc<RefCell<Vec<(i64, String)>>>,
    pub accept_refusal: Rc<RefCell<Option<cf_base::refusal::Refusal>>>,
    pub opening_refusal: Rc<RefCell<Option<cf_base::refusal::Refusal>>>,
    /// The complete ordinary specs section the scene's engine supplies.
    pub ordinary_specs: Rc<RefCell<Option<String>>>,
    /// The chief's window's token.
    pub chief: String,
    /// The worker `zeus`'s window's token.
    pub zeus: String,
    /// The question `zeus` asked the chief, which waits for an answer.
    pub question: MessageView,
    /// The home, which holds the ledger, the log and the trace until the scene goes.
    pub _home: Rc<tempfile::TempDir>,
}

impl Drop for Scene {
    /// The test is over: the ledger lets go of its file before the home is removed, whatever else
    /// still holds the ledger (the finishing closure, a task left in a local set): Windows will
    /// not remove a folder from under a file that is open.
    fn drop(&mut self) {
        cf_ledger::Ledger::finish_test_fixture(&self.context.ledger);
    }
}

impl Scene {
    /// The id of `handle` in the project.
    pub fn id(&self, handle: &str) -> i64 {
        self.project
            .participants
            .iter()
            .find(|participant| participant.handle == handle)
            .unwrap_or_else(|| panic!("no @{handle}"))
            .id
    }

    /// The chief chooses `label` for `question`: the answer, queued for zeus.
    pub fn choose(&self, question: i64, label: &str) -> MessageView {
        let chief = self.id("chief");
        self.context
            .ledger
            .borrow_mut()
            .answer(question, chief, None, Some(&serde_json::json!([[label]])))
            .unwrap()
    }

    /// The next message the dispatcher would hand zeus's window, by its words.
    pub fn next_for_zeus(&self) -> Option<String> {
        let next = self
            .context
            .ledger
            .borrow()
            .next_delivery(self.id("zeus"))
            .unwrap();
        next.map(|message| message.body)
    }

    /// The door of zeus claims the answer to `question`, as its poll does.
    pub fn claim(&self, question: i64) {
        let zeus = self.id("zeus");
        let claimed = self
            .context
            .ledger
            .borrow_mut()
            .claim_answer(question, zeus)
            .unwrap();
        assert!(
            matches!(claimed, cf_ledger::Claim::Answered(_)),
            "{claimed:?}"
        );
    }

    /// The chief pauses T-1.
    pub fn pause(&self) {
        self.context
            .ledger
            .borrow_mut()
            .pause_task(self.project.id, 1, Some("chief"), None)
            .unwrap();
    }

    /// T-1's window ends its turn with a result, and the chief accepts the task.
    pub fn accept(&self) {
        let mut ledger = self.context.ledger.borrow_mut();
        ledger.record_result(self.project.id, 1, "Done").unwrap();
        ledger.accept_task(self.project.id, 1, "chief").unwrap();
    }

    /// Message `id`, as the ledger has it now.
    pub fn message(&self, id: i64) -> MessageView {
        let found = self.context.ledger.borrow().message(id).unwrap();
        found.unwrap_or_else(|| panic!("no m-{id}"))
    }

    /// How many events of `kind` the project has logged.
    pub fn logged(&self, kind: &str) -> usize {
        let events = self
            .context
            .ledger
            .borrow()
            .events(self.project.id, 0, 500)
            .unwrap();
        events.iter().filter(|event| event.kind == kind).count()
    }
}

/// A scene with its ledger open on a file of its own.
pub fn scene() -> Scene {
    let home = Rc::new(tempfile::tempdir().unwrap());
    let mut ledger = open_ledger(&home.path().join("consensflow.db"), Options::default()).unwrap();
    ledger.keep_test_file_owner(Rc::clone(&home));
    let project = ledger
        .create_project(&NewProject {
            directory: "/work/app".to_owned(),
            name: "app".to_owned(),
            chief: Some(NewChief {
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
    ledger
        .add_member(
            project.id,
            &NewMember {
                model: Some("claude-sonnet-5".to_owned()),
                effort: None,
                model_name: Some("zeus".to_owned()),
                harness: "claude-code".to_owned(),
                designer: false,
                roles: vec!["worker".to_owned()],
                tier: "standard".to_owned(),
            },
        )
        .unwrap();
    let question = ledger
        .ask(
            project.id,
            &NewQuestion {
                from: Some("zeus".to_owned()),
                to: "chief".to_owned(),
                body: Some("Which?".to_owned()),
                ..NewQuestion::default()
            },
        )
        .unwrap();
    let project = ledger.project(project.id).unwrap().unwrap();
    let credentials = Credentials::new();
    let token = |handle: &str| {
        let participant = project
            .participants
            .iter()
            .find(|p| p.handle == handle)
            .unwrap();
        credentials.issue(project.id, participant.id).unwrap()
    };
    let (chief, zeus) = (token("chief"), token("zeus"));
    let kicks = Rc::new(Cell::new(0));
    let counted = Rc::clone(&kicks);
    let changes = Rc::new(Cell::new(0));
    let told = Rc::clone(&changes);
    let ledger = Rc::new(RefCell::new(ledger));
    let finishings = Rc::new(Finishings::default());
    let finishing = (Rc::clone(&finishings), Rc::clone(&ledger));
    let specs_folder: Rc<RefCell<Option<String>>> = Rc::default();
    let no_copy_because: Rc<RefCell<Option<String>>> = Rc::default();
    let openings: Rc<RefCell<Vec<cf_ledger::NewFeature>>> = Rc::default();
    let accepts: Rc<RefCell<Vec<(i64, String)>>> = Rc::default();
    let accepted_on = Rc::clone(&ledger);
    let accept_refusal: Rc<RefCell<Option<cf_base::refusal::Refusal>>> = Rc::default();
    let change: Rc<RefCell<Option<cf_ledger::FeatureChange>>> = Rc::default();
    let carries: Rc<RefCell<Vec<String>>> = Rc::default();
    let opening_refusal: Rc<RefCell<Option<cf_base::refusal::Refusal>>> = Rc::default();
    let opens = (
        Rc::clone(&ledger),
        Rc::clone(&openings),
        Rc::clone(&opening_refusal),
        Rc::clone(&carries),
    );
    let ordinary_specs: Rc<RefCell<Option<String>>> = Rc::default();
    let context = Rc::new(Context {
        ledger,
        credentials: Rc::new(credentials),
        kick: Rc::new(move || counted.set(counted.get() + 1)),
        changed: Rc::new(move || told.set(told.get() + 1)),
        finish: Rc::new(move |project, number, by| {
            let (finishings, ledger) = (Rc::clone(&finishing.0), Rc::clone(&finishing.1));
            Box::pin(async move {
                finishings.asked.borrow_mut().push((project, number, by));
                if let Some(refusal) = finishings.refusal.borrow().clone() {
                    return Err(refusal);
                }
                let mut thread = ledger.borrow().task(project, number).unwrap().unwrap();
                thread.task.state = "done".to_owned();
                Ok(Finished {
                    task: thread.task,
                    jobs: finishings.jobs.get(),
                    agents: finishings.agents.get(),
                    withdrawn: Vec::new(),
                })
            })
        }),
        copies_because: {
            let because = Rc::clone(&no_copy_because);
            Rc::new(move |_| {
                let because = because.borrow().clone();
                Box::pin(async move { Ok(because) })
            })
        },
        // The scene's engine makes no copy: it writes the rows.
        opening: Rc::new(move |project, feature| {
            let (ledger, asked, refusal, carries) = (
                Rc::clone(&opens.0),
                Rc::clone(&opens.1),
                Rc::clone(&opens.2),
                Rc::clone(&opens.3),
            );
            Box::pin(async move {
                asked.borrow_mut().push(feature.clone());
                if let Some(refusal) = refusal.borrow().clone() {
                    return Err(refusal);
                }
                let opened =
                    ledger
                        .borrow_mut()
                        .open_feature(project, &feature)
                        .map_err(|failed| match failed {
                            cf_ledger::LedgerError::Refused(refusal) => refusal,
                            other => cf_base::refusal::Refusal::with_status(
                                "ledger-failed",
                                other.to_string(),
                                500,
                            ),
                        });
                let carried = carries.borrow().clone();
                if let (Ok(task), false) = (&opened, carried.is_empty()) {
                    let mut ledger = ledger.borrow_mut();
                    let copy = ledger
                        .copies(project)
                        .unwrap()
                        .into_iter()
                        .find(|copy| copy.task_number == task.number)
                        .unwrap()
                        .id;
                    ledger
                        .copy_named(
                            copy,
                            &cf_ledger::Named {
                                folder: "/copies/T".to_owned(),
                                branch: "cf/T".to_owned(),
                                base: "abc".to_owned(),
                            },
                        )
                        .unwrap();
                    let carried: Vec<cf_ledger::Carried> = carried
                        .into_iter()
                        .map(|path| cf_ledger::Carried { path, sha256: None })
                        .collect();
                    ledger.copy_made(copy, &carried).unwrap();
                }
                opened
            })
        }),
        accepting: {
            let (ledger, asked, refusal) = (
                Rc::clone(&accepted_on),
                Rc::clone(&accepts),
                Rc::clone(&accept_refusal),
            );
            Rc::new(move |project, number, by, checked| {
                let (ledger, asked, refusal) =
                    (Rc::clone(&ledger), Rc::clone(&asked), Rc::clone(&refusal));
                Box::pin(async move {
                    asked.borrow_mut().push((number, by.clone()));
                    let plan = ledger
                        .borrow_mut()
                        .begin_accept(project, number, &by, checked.as_deref())
                        .map_err(scene_refusal)?;
                    let cf_ledger::AcceptPlan::Bring(bring) = plan else {
                        let mut ledger = ledger.borrow_mut();
                        let done = match checked.as_deref() {
                            Some(words) => ledger.accept_failed_task(project, number, &by, words),
                            None => ledger.accept_task(project, number, &by),
                        };
                        return done.map_err(scene_refusal);
                    };
                    if let Some(refused) = refusal.borrow().clone() {
                        ledger.borrow_mut().end_accept(bring.copy.id).unwrap();
                        return Err(refused);
                    }
                    let into = bring
                        .into
                        .as_ref()
                        .and_then(|into| into.branch.clone())
                        .unwrap_or_else(|| "main".to_owned());
                    let brought = ledger.borrow_mut().accept_brought(&cf_ledger::Brought {
                        project,
                        number,
                        by,
                        checked,
                        copy: bring.copy.id,
                        result: bring.result,
                        head: "brought-head".to_owned(),
                        into,
                    });
                    brought.map_err(scene_refusal)
                })
            })
        },
        landing: {
            let ledger = Rc::clone(&accepted_on);
            Rc::new(move |project, number, by, step| {
                let ledger = Rc::clone(&ledger);
                Box::pin(async move { landed_by_the_ledger(&ledger, project, number, &by, step) })
            })
        },
        checking: {
            let ledger = Rc::clone(&accepted_on);
            Rc::new(move |project, number, commit, mut check| {
                let ledger = Rc::clone(&ledger);
                Box::pin(async move {
                    check.head =
                        commit.unwrap_or_else(|| "0123456789012345678901234567890123456789".into());
                    ledger
                        .borrow_mut()
                        .check_feature(project, number, &check)
                        .map_err(scene_refusal)
                })
            })
        },
        counting: {
            let change = Rc::clone(&change);
            Rc::new(move |_, _| {
                let change = change.borrow().clone();
                Box::pin(async move { Ok(change) })
            })
        },
        held: {
            let finishings = Rc::clone(&finishings);
            Rc::new(move |participant| {
                finishings
                    .held
                    .borrow()
                    .iter()
                    .find(|held| held.0 == participant)
                    .map(|held| (held.1, held.2, held.3))
            })
        },
        fact_window: {
            let finishings = Rc::clone(&finishings);
            Rc::new(move |participant, number| {
                finishings
                    .windows
                    .borrow()
                    .iter()
                    .find(|window| window.0 == participant && window.1 == number)
                    .map(|window| window.2)
            })
        },
        closing: Closing::new(),
        log: Rc::new(Log::new(home.path())),
        trace: Rc::new(Trace::new(home.path())),
        cf: Rc::new(|participant| {
            crate::seams::cf_word_of(participant, "/bundle/bin/cf", cfg!(windows))
        }),
        specs_folder: {
            let folder = Rc::clone(&specs_folder);
            Rc::new(move |_, _| folder.borrow().clone())
        },
        ordinary_specs: {
            let section = Rc::clone(&ordinary_specs);
            Rc::new(move |_, _| Ok(section.borrow().clone()))
        },
        tooling_calls: false,
    });
    Scene {
        _home: home,
        context,
        kicks,
        changes,
        finishings,
        specs_folder,
        no_copy_because,
        openings,
        accepts,
        accept_refusal,
        change,
        carries,
        opening_refusal,
        ordinary_specs,
        project,
        chief,
        zeus,
        question,
    }
}

/// What sends the frames of a body [`sent_body`] made: a chunk or a failure at
/// a time, as the test chooses, and the end of the body when it is dropped.
pub struct Sending(mpsc::UnboundedSender<io::Result<Frame<Bytes>>>);

impl Sending {
    /// The next chunk of the body.
    pub fn chunk(&self, bytes: &[u8]) {
        let _ = self.0.send(Ok(Frame::data(Bytes::copy_from_slice(bytes))));
    }

    /// The connection fails, with `words`.
    pub fn fail(&self, words: &str) {
        let _ = self.0.send(Err(io::Error::other(words.to_owned())));
    }
}

/// A body as hyper hands one over, whose frames come when the test sends them:
/// what `Body::pumped` is given where a connection would give it hyper's own,
/// with the schedule in the test's hands.
pub fn sent_body() -> (
    Sending,
    impl hyper::body::Body<Data = Bytes, Error = io::Error> + Unpin + 'static,
) {
    let (sender, mut received) = mpsc::unbounded_channel();
    (
        Sending(sender),
        StreamBody::new(stream::poll_fn(move |context| received.poll_recv(context))),
    )
}

/// A request with `token` as its bearer, and `body` as the text it sends.
pub fn request(method: Method, target: &str, token: Option<&str>, body: &str) -> Request {
    let chunks = if body.is_empty() {
        Vec::new()
    } else {
        vec![Ok(bytes::Bytes::copy_from_slice(body.as_bytes()))]
    };
    Request::new(
        method,
        target,
        token.map(|token| format!("Bearer {token}")),
        Body::new(futures_util::stream::iter(chunks)),
    )
    .unwrap()
}

/// The JSON an answer carries, with its status.
pub fn said(answer: Result<Answer, Failure>) -> (u16, serde_json::Value) {
    let answer = answer.unwrap_or_else(|failure| failure.answer());
    match answer.content {
        Content::Json(body) => (answer.status, body),
        other => panic!("not JSON: {other:?}"),
    }
}

/// A ledger's refusal as the scene's engine answers it.
fn scene_refusal(failed: cf_ledger::LedgerError) -> cf_base::refusal::Refusal {
    match failed {
        cf_ledger::LedgerError::Refused(refusal) => refusal,
        other => cf_base::refusal::Refusal::with_status("ledger-failed", other.to_string(), 500),
    }
}

/// A look and a landing as the scene's engine makes them: the ledger's halves, with no git. A
/// look sees the feature's head `feature-head` on `main` at `main-head`; a landing lands it.
fn landed_by_the_ledger(
    ledger: &RefCell<cf_ledger::Ledger>,
    project: i64,
    number: i64,
    by: &str,
    step: crate::api::context::Step,
) -> Result<crate::api::context::Stepped, cf_base::refusal::Refusal> {
    use crate::api::context::{Step, Stepped};
    let mut ledger = ledger.borrow_mut();
    match step {
        Step::Look => {
            let to = ledger
                .feature_to_look(project, number, by)
                .map_err(scene_refusal)?;
            let look = cf_ledger::Look {
                head: "feature-head".to_owned(),
                target: "main-head".to_owned(),
                branch: "main".to_owned(),
            };
            ledger
                .looked(project, number, by, &look)
                .map_err(scene_refusal)?;
            Ok(Stepped::Looked(Box::new(cf_proto::ledger::FeatureLook {
                task: number,
                head: look.head,
                target: look.target,
                branch: look.branch,
                feature_branch: to.copy.branch.unwrap_or_default(),
                folder: to.copy.folder.unwrap_or_default(),
                commits: 1,
                subjects: vec!["Build it".to_owned()],
                files: vec![cf_proto::ledger::LookFile {
                    path: "src/a.rs".to_owned(),
                    added: Some(3),
                    removed: Some(1),
                }],
                unaccepted: Vec::new(),
            })))
        }
        Step::Land => match ledger
            .begin_landing(project, number, by, false)
            .map_err(scene_refusal)?
        {
            cf_ledger::LandingPlan::Held { message } => {
                Ok(Stepped::Land(cf_engine::LandAnswer::Held(message)))
            }
            cf_ledger::LandingPlan::Land { copy, look, .. } => {
                let task = ledger
                    .landed(&cf_ledger::Landed {
                        project,
                        number,
                        by: by.to_owned(),
                        copy: copy.id,
                        head: look.head.clone(),
                        branch: look.branch.clone(),
                        target_was: look.target.clone(),
                    })
                    .map_err(scene_refusal)?;
                Ok(Stepped::Land(cf_engine::LandAnswer::Landed {
                    task: Box::new(task),
                    head: look.head,
                    branch: look.branch,
                    target_was: look.target,
                }))
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows will not remove a folder from under a file that is open, and the scene's closures
    /// and a task left in a local set hold its ledger when the scene goes: the home stayed for
    /// good, with its `consensflow.db` (T-1333). The ledger lets go of its file with the scene.
    #[test]
    fn a_scene_leaves_nothing_of_its_home_though_something_still_holds_its_ledger() {
        let scene = scene();
        let home = scene._home.path().to_path_buf();
        assert!(
            home.join("consensflow.db").exists(),
            "the ledger's file is there"
        );
        let held = Rc::clone(&scene.context.ledger);
        drop(scene);
        assert!(
            !home.exists(),
            "the home of the scene is gone, the ledger held or not: {home:?}"
        );
        drop(held);
    }
}
