//! The engine's other seams as Node's dispatcher suite made them: a token named
//! after its window's handle, each window's environment naming its participant,
//! the app's settings, a role text per role, and a trace, a log and
//! launch files that keep what they are told. Every call is written down in the
//! Node traces' shape.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use cf_harness::contract::{LaunchId, Work};
use cf_ledger::{Ledger, ParticipantView, ProjectView};
use cf_proto::cf_word::CfWord;
use cf_proto::specs::AppSpecs;
use cf_proto::trace::{TraceLine, Traced};
use serde_json::{json, Value};

use super::recorder::Recorder;
use crate::roles::ProjectSpecs;
use crate::seams::{
    AppSettings, Credentials, LaunchFiles, LaunchIds, Log, PaneEnv, QuestionWindowStart, Roles,
    Trace,
};

/// The model each fake member runs on, by the name a test gives it: what a launch of it is
/// given, as Node's roster gave its agent's (the kit's members are named by these names,
/// their models' names, [`super::context`]).
pub const MODELS: [(&str, &str); 6] = [
    ("apollo", "claude-opus-5"),
    ("zeus", "claude-opus-5"),
    ("diana", "gpt-5.6-luna"),
    ("hera", "muse-spark"),
    ("calliope", "claude-opus-5"),
    ("astraeus", "gpt-6-astra"),
];

/// A window's token, `token-<handle>`.
pub struct FakeCredentials {
    pub(crate) recorder: Recorder,
    pub(crate) ledger: Rc<RefCell<Ledger>>,
    /// Why the system gives no token, where a test says it does not.
    pub fails: RefCell<Option<String>>,
    /// The launch boundaries supplied with tokens, kept out of Node's trace.
    pub question_starts: RefCell<Vec<(i64, QuestionWindowStart)>>,
}

impl Credentials for FakeCredentials {
    fn issue_for_window(
        &self,
        project: i64,
        participant: i64,
        start: QuestionWindowStart,
    ) -> Result<String, String> {
        self.question_starts.borrow_mut().push((participant, start));
        self.issue(project, participant)
    }

    fn issue(&self, project: i64, participant: i64) -> Result<String, String> {
        if let Some(cause) = self.fails.borrow().clone() {
            return Err(cause);
        }
        let handle = self
            .ledger
            .borrow()
            .project(project)
            .ok()
            .flatten()
            .and_then(|found| found.participants.into_iter().find(|p| p.id == participant))
            .map(|found| found.handle)
            .unwrap_or_default();
        let token = format!("token-{handle}");
        self.recorder.called(
            "credentials",
            Some("issue"),
            json!([{ "participant": { "id": participant, "handle": handle }, "project": { "id": project } }]),
            json!(token),
        );
        Ok(token)
    }

    fn revoke(&self, token: &str) {
        self.recorder
            .called("credentials", Some("revoke"), json!([token]), Value::Null);
    }
}

/// The machine's computer use as a test says it is: by default a system where no
/// harness's computer use runs, so no launch is told of it.
#[derive(Default)]
pub struct FakeComputerUse {
    /// ConsensFlow's permissions; none where the system has no computer use.
    pub permissions: Cell<Option<crate::seams::ScreenPermissions>>,
    /// The folders where Claude Code's computer use is on.
    pub on_in: RefCell<HashSet<String>>,
    /// Whether Codex's computer use is set up.
    pub codex_set_up: Cell<bool>,
    /// How often each was asked of, permissions first.
    pub asked: Cell<(u32, u32)>,
    gate: RefCell<Option<super::executor::Gate>>,
    silent: Cell<bool>,
}

impl crate::seams::ComputerUse for FakeComputerUse {
    fn permissions(
        &self,
    ) -> cf_harness::contract::Work<
        '_,
        Result<Option<crate::seams::ScreenPermissions>, crate::seams::Waited>,
    > {
        let (permissions, claude) = self.asked.get();
        self.asked.set((permissions + 1, claude));
        Box::pin(async move {
            self.held().await?;
            Ok(self.permissions.get())
        })
    }

    fn claude<'a>(
        &'a self,
        directory: &'a str,
    ) -> cf_harness::contract::Work<
        'a,
        Result<cf_harness::claude::computer_use::ComputerUse, crate::seams::Waited>,
    > {
        let (permissions, claude) = self.asked.get();
        self.asked.set((permissions, claude + 1));
        Box::pin(async move {
            self.held().await?;
            Ok(cf_harness::claude::computer_use::ComputerUse {
                folder: directory.to_owned(),
                on: self.on_in.borrow().contains(directory),
            })
        })
    }

    fn codex(
        &self,
    ) -> cf_harness::contract::Work<
        '_,
        Result<cf_harness::codex::computer_use::ComputerUse, crate::seams::Waited>,
    > {
        Box::pin(async move {
            self.held().await?;
            Ok(cf_harness::codex::computer_use::ComputerUse {
                set_up: self.codex_set_up.get(),
            })
        })
    }
}

impl FakeComputerUse {
    /// Holds each ask of the system until the gate this answers opens, as a system
    /// that waits does: the ask is pending, and no thread is held.
    pub fn hold(&self) -> super::executor::Gate {
        let gate = super::executor::Gate::default();
        *self.gate.borrow_mut() = Some(gate.clone());
        gate
    }

    /// The system gives no answer in the limit it was given: every ask says so.
    pub fn silent(&self) {
        self.silent.set(true);
    }

    async fn held(&self) -> Result<(), crate::seams::Waited> {
        let gate = self.gate.borrow().clone();
        if let Some(gate) = gate {
            gate.wait().await;
        }
        if self.silent.get() {
            return Err(crate::seams::Waited(std::time::Duration::from_secs(5)));
        }
        Ok(())
    }
}

/// Each window's environment names its participant.
pub struct FakePaneEnv {
    pub(crate) recorder: Recorder,
    /// The window's environment says its home is the project's folder (`HOME`), as a window
    /// opened on the home folder has it: none of the recorded traces has it.
    pub home_is_the_project: std::cell::Cell<bool>,
}

impl PaneEnv for FakePaneEnv {
    fn env(&self, participant: &ParticipantView, project: &ProjectView) -> Vec<(String, String)> {
        let mut env = vec![(
            "CONSENSFLOW_PARTICIPANT".to_owned(),
            participant.handle.clone(),
        )];
        // Not among the recorded: the traces are Node's, which knew no such variable.
        if self.home_is_the_project.get() {
            env.push(("HOME".to_owned(), project.directory.clone()));
        }
        self.recorder.called(
            "paneEnv",
            None,
            json!([{ "handle": participant.handle }]),
            json!({ "CONSENSFLOW_PARTICIPANT": participant.handle }),
        );
        env
    }
}

/// A role text per role: `instructions for <role>`.
pub struct FakeRoles {
    pub(crate) recorder: Recorder,
    /// What a test adds to every text to say the roles were rewritten (a release
    /// of ConsensFlow that changed them): nothing, as no trace of Node's has any.
    pub rewritten: RefCell<String>,
    /// Whether a chief's text says how many members its staff has, as the real text's table
    /// of them makes it differ from a staff to another: not, as no trace of Node's has.
    pub with_staff: Cell<bool>,
    /// Whether a chief's text says which roles it is given the lines of, as the real text's
    /// differ by them: not, as no trace of Node's has any.
    pub with_held: Cell<bool>,
    /// Whether a coordinator's text names each lead with what it leads, as the real texts do:
    /// not, as no trace of Node's has a lead.
    pub with_scopes: Cell<bool>,
    /// How a command starts in every window: the word `cf`, unless a test gives the
    /// windows a path.
    pub cf: RefCell<CfWord>,
}

impl Roles for FakeRoles {
    fn cf(&self, _participant: &ParticipantView) -> CfWord {
        self.cf.borrow().clone()
    }

    /// A chief's text with the section of its project's specs where it is given
    /// them (what the call writes down is what Node's was asked: nothing of
    /// specs, which no trace of Node's has).
    fn instructions(
        &self,
        participant: &ParticipantView,
        project: &ProjectView,
        held: &[&str],
        specs: Option<&ProjectSpecs<'_>>,
    ) -> Result<String, String> {
        let mut text = format!(
            "instructions for {}{}",
            participant.role,
            self.rewritten.borrow()
        );
        if participant.role == "chief" && project.own_hands {
            text.push_str(" own hands");
        }
        self.recorder.called(
            "roles",
            None,
            json!([{ "handle": participant.handle, "role": participant.role }]),
            json!(text),
        );
        if self.with_staff.get() && participant.role == "chief" {
            text += &format!(" staff {}", crate::roles::staff_of(project).len());
        }
        if self.with_held.get() && participant.role == "chief" {
            text += &format!(" holding {}", held.join(" "));
        }
        if self.with_scopes.get() && participant.seat().coordinates() {
            for lead in project.participants.iter().filter(|p| p.left_at.is_none()) {
                if let Some(view) = &lead.lead {
                    text += &format!("\n@{} leads: {}", lead.handle, view.scope);
                }
            }
        }
        if let Some(specs) = specs {
            text += &format!(
                " with specs: {} in {} at {}",
                specs.variant.as_str(),
                specs.folder,
                specs.skill
            );
        }
        Ok(text)
    }
}

/// What the app says: of specs for every project, as a test sets it. A call of it is no
/// call Node's roster had, so none is written down.
pub struct FakeAppSettings {
    pub app_specs: RefCell<AppSpecs>,
    /// How often a launch asked what the human says of specs for every project: a launch
    /// that no setting of the app could change asks nothing.
    pub app_specs_asked: Cell<usize>,
}

impl AppSettings for FakeAppSettings {
    fn app_specs(&self) -> AppSpecs {
        self.app_specs_asked.set(self.app_specs_asked.get() + 1);
        self.app_specs.borrow().clone()
    }
}

/// The trace: every line kept, in order.
pub struct FakeTrace {
    pub(crate) recorder: Recorder,
    pub lines: RefCell<Vec<TraceLine>>,
    /// It forgets a deleted project's lines, as the event file in the home
    /// does; without, it has no `forget`, as the Node tests' own trace.
    pub forgets: Cell<bool>,
    /// Why it cannot forget, where a test says the file cannot be rewritten.
    pub forget_fails: RefCell<Option<String>>,
    /// The projects it forgot, in order.
    pub forgotten: RefCell<Vec<i64>>,
}

impl Trace for FakeTrace {
    fn line(&self, line: TraceLine) {
        let written = serde_json::to_value(&line).unwrap_or(Value::Null);
        self.recorder
            .called("trace", None, json!([written]), Value::Null);
        self.lines.borrow_mut().push(line);
    }

    fn forget(&self, project: i64, notice: TraceLine) -> Work<'_, Result<(), String>> {
        let done = (|| {
            if !self.forgets.get() {
                return Ok(());
            }
            if let Some(cause) = self.forget_fails.borrow().clone() {
                return Err(cause);
            }
            self.recorder
                .called("trace", Some("forget"), json!([project]), Value::Null);
            self.forgotten.borrow_mut().push(project);
            self.lines.borrow_mut().retain(
                |line| !matches!(&line.what, Traced::Window { project: of, .. } if *of == Some(project)),
            );
            Ok(())
        })();
        // The line that says it was deleted is written once the job is awaited.
        Box::pin(async move {
            self.line(notice);
            done
        })
    }
}

/// The log: what failed apart from any pass, which no test may leave, and the
/// lines a window that did not come up wrote.
pub struct FakeLog {
    pub(crate) recorder: Recorder,
    pub failures: RefCell<Vec<String>>,
    /// The lines of `warn`, in order.
    pub warnings: RefCell<Vec<String>>,
    /// The lines of `info`, in order.
    pub infos: RefCell<Vec<String>>,
}

impl Log for FakeLog {
    fn error(&self, message: &str, cause: &str) {
        self.recorder
            .called("log", Some("error"), json!([message, cause]), Value::Null);
        self.failures.borrow_mut().push(cause.to_owned());
    }

    // No call of a trace: Node's dispatcher said nothing of the kind, so no recorded trace moves.
    fn info(&self, message: &str) {
        self.infos.borrow_mut().push(message.to_owned());
    }

    fn warn(&self, message: &str) {
        self.recorder
            .called("log", Some("warn"), json!([message]), Value::Null);
        self.warnings.borrow_mut().push(message.to_owned());
    }
}

/// The launch files: each launch forgotten, kept in order.
pub struct FakeLaunchFiles {
    pub(crate) recorder: Recorder,
    pub forgotten: RefCell<Vec<String>>,
}

impl LaunchFiles for FakeLaunchFiles {
    fn forget(&self, launch: &LaunchId) {
        self.recorder.called(
            "launchFiles",
            Some("forget"),
            json!([launch.as_str()]),
            Value::Null,
        );
        self.forgotten.borrow_mut().push(launch.as_str().to_owned());
    }
}

/// The launch ids a test draws: the n-th `00000000-0000-4000-8000-00000000000n`,
/// as the Node recorder hands them out.
#[derive(Default)]
pub struct CountingLaunchIds {
    drawn: Cell<u64>,
    /// Why the system gives no id, where a test says it does not.
    pub fails: RefCell<Option<String>>,
}

impl LaunchIds for CountingLaunchIds {
    fn draw(&self) -> Result<LaunchId, String> {
        if let Some(cause) = self.fails.borrow().clone() {
            return Err(cause);
        }
        self.drawn.set(self.drawn.get() + 1);
        let id = format!("00000000-0000-4000-8000-{:012}", self.drawn.get());
        Ok(LaunchId::new(&id).unwrap_or_else(|| panic!("{id} is a launch id")))
    }
}
