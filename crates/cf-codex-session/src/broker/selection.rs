//! Which thread a window shows, and whether a delivery may go to it: the
//! broker's state, changed only by what passes through it and by what the
//! daemon asks. It does no I/O, so each transition is a function call.
//!
//! The TUI starts, resumes or forks the thread it shows with a request, and
//! Codex's answer to that request names the thread. A request that may switch
//! the main thread is remembered by its id; its answer applies only when it is
//! the latest switch and its connection still owns the window. The server
//! numbers the requests it sends the TUI on its own, so only a response (a
//! message with no `method`) ever answers a request of the TUI's.
//!
//! A main start is also where the window's role goes in: the broker gives it the
//! window's developer instructions (`developerInstructions`, which replace what Codex's
//! own configuration says for that thread's session, and so already hold that), so the
//! role is on no command line. A resume or a main fork is given them too, but only of a
//! thread Codex itself says is top-level ([`super::lineage`]): the TUI names its threads
//! no other way, a sub-agent's resume when the user selects one has the shape of the
//! window's own (codex-rs 0.167.0 `attach_live_thread_for_selection`), and a sub-agent's
//! thread given the role takes it at its next compaction and acts on the board as the
//! member (T-1402, T-1412). So [`Selection::tui_said`] names the thread whose lineage
//! decides, and the pair asks Codex before it lets the request go. A thread's turns read
//! the developer message it began with, and a resumed or forked one keeps it: the
//! instructions a resume names are written into no turn (probed on Codex 0.162.1 and
//! 0.164.0, a resume with other instructions answered by the first; codex-rs 0.167.0
//! renders them only into a thread's full context, which a resumed thread's rollout
//! already holds). They are what a compaction rebuilds that message from: Codex rebuilds
//! a compacted history from the session's own instructions
//! (`build_compaction_replacement_history`), so a resumed window given none loses its
//! role at its thread's next compaction, its own or Codex's (T-1388, Codex 0.167.0). A
//! sub-agent Codex spawns starts in the server, never through here: Codex 0.164.0 gives
//! it the developer instructions of the thread that spawned it, as it did when they were
//! configuration.
//!
//! A start is the window's own when it is durable (`ephemeral` false, or not
//! said, which is the server's own default) and the user's (`threadSource`
//! "user"); one that is ephemeral, or of another source, is a side thread. A
//! start that is neither (no source, or an `ephemeral` that is no yes or no) is
//! one the broker cannot tell: it goes as it came, with no role, and the window
//! says so once to whoever reads its notes ([`Selection::unclassified`]), so that a
//! Codex whose TUI changed how it starts a thread does not leave a window on its
//! own instructions unseen.
//!
//! ConsensFlow's own variables (`CONSENSFLOW_URL`, `_TOKEN` and the rest, and the
//! window's mark `CF_PANE_PROCESS_OWNER`, which only macOS sets) go to
//! every thread the TUI starts, resumes or forks, in its `config`
//! (`shell_environment_policy.set.<NAME>`), so that a user policy of
//! `inherit = "core"` keeps them for the thread's commands: they are on no
//! command line (the token is a secret). Probed on Codex 0.164.0 with
//! `thread/shellCommand`: such a thread's commands have them, on a start and on a
//! resume. Codex sets them after the user's `exclude` and before the user's
//! `include_only` (`protocol/src/shell_environment.rs`, 0.171.0), so a policy whose
//! `include_only` leaves their names out drops them.

use std::collections::HashMap;

use cf_base::js;
use cf_base::json::js_order;
use cf_proto::codex::Refusal;
use serde_json::{Map, Value};

/// One TUI connection, as the broker names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ClientId(pub(crate) u64);

/// The id a request carries: any JSON value, or none.
type RequestId = Option<Value>;

/// Whether two ids are one, as a JavaScript `Map` keyed by them found them:
/// numbers by their value (`1` and `1.0` are one), strings and the like by
/// theirs (`1` and `"1"` are two), and an object or a list never, being a
/// new one each time it is read.
fn same_id(one: &RequestId, other: &RequestId) -> bool {
    match (one, other) {
        (Some(Value::Number(one)), Some(Value::Number(other))) => one.as_f64() == other.as_f64(),
        (Some(Value::Object(_) | Value::Array(_)), _)
        | (_, Some(Value::Object(_) | Value::Array(_))) => false,
        _ => one == other,
    }
}

/// What a TUI's request that was not answered yet may change.
#[derive(Debug, Clone, PartialEq)]
enum Pending {
    /// It may switch the main thread. `prior` is what the window showed
    /// before, to go back to if Codex refuses.
    Switch {
        revision: u64,
        prior: Option<String>,
        prior_empty: bool,
        main_resume: bool,
        child: bool,
        restoring: Option<String>,
    },
    /// It names the permissions of the shown thread.
    PermissionChange,
}

/// The requests one TUI connection made and has no answer to yet.
#[derive(Debug, Default)]
pub(crate) struct Requests(Vec<(RequestId, Pending)>);

impl Requests {
    /// Remembers `pending` for `id`, in place of what that id had.
    fn insert(&mut self, id: RequestId, pending: Pending) {
        match self.0.iter_mut().find(|(known, _)| same_id(known, &id)) {
            Some(entry) => entry.1 = pending,
            None => self.0.push((id, pending)),
        }
    }

    /// The TUI may inspect a child with the same resume parameters as its main thread.
    /// Keep the request outstanding so the answer still ends this switch in order.
    pub(super) fn exclude_child(&mut self, id: Option<&Value>) {
        let id = id.cloned();
        if let Some((_, Pending::Switch { child, .. })) =
            self.0.iter_mut().find(|(known, _)| same_id(known, &id))
        {
            *child = true;
        }
    }

    fn take(&mut self, id: &RequestId) -> Option<Pending> {
        let at = self.0.iter().position(|(known, _)| same_id(known, id))?;
        Some(self.0.remove(at).1)
    }
}

/// A delivery that passed the broker's checks: the thread it goes to, and
/// what the window was when it was checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Admission {
    pub(crate) thread: String,
    revision: u64,
    /// Whether the thread was idle, so the message may start its turn.
    pub(crate) idle: bool,
}

/// The broker's state.
#[derive(Debug)]
pub(crate) struct Selection {
    /// The main thread the TUI shows.
    selected: Option<String>,
    /// Available only to the initial switch, and only for the launch's own thread.
    resume_on_open: Option<String>,
    /// Whether nothing was said in it yet.
    empty: bool,
    /// The TUI connection that chose the thread.
    owner: Option<ClientId>,
    /// Whether the window is moving to another thread: nothing is taken then.
    switching: bool,
    /// Counts every change of the window's thread.
    revision: u64,
    /// Whether each thread is idle, as Codex last said.
    idle: HashMap<String, bool>,
    /// Whether the window's first start is still to open in full-permission mode.
    fresh_bypass: bool,
    /// The developer instructions every main start of the window is given, and every
    /// resume and main fork of a thread Codex says is top-level: its role. None for a
    /// window given none.
    role: Option<String>,
    /// ConsensFlow's own variables and the window's mark, each name with its value, which every thread
    /// the TUI starts, resumes or forks is given for its commands.
    shell_env: Vec<(String, String)>,
    /// Whether the window has said that a start could not be told.
    told_unclassified: bool,
    closed: bool,
    /// Whether the broker's own connection to Codex is initialized.
    ready: bool,
}

impl Selection {
    pub(crate) fn new(
        fresh_bypass: bool,
        role: Option<String>,
        shell_env: Vec<(String, String)>,
    ) -> Self {
        Self {
            selected: None,
            resume_on_open: None,
            empty: false,
            owner: None,
            switching: false,
            revision: 0,
            idle: HashMap::new(),
            fresh_bypass,
            role,
            shell_env,
            told_unclassified: false,
            closed: false,
            ready: false,
        }
    }

    pub(super) fn resuming(mut self, resume: Option<String>) -> Self {
        self.resume_on_open = resume;
        self
    }

    /// The broker's connection to Codex is initialized.
    pub(crate) fn ready(&mut self) {
        self.ready = true;
    }

    /// The broker's connection to Codex is gone.
    pub(crate) fn lose_control(&mut self) {
        self.ready = false;
    }

    /// The broker is closed: it takes nothing more and shows no thread.
    pub(crate) fn close(&mut self) {
        self.closed = true;
        self.selected = None;
        self.ready = false;
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.closed
    }

    /// The thread the window shows; none while it switches.
    pub(crate) fn session_id(&self) -> Option<&str> {
        self.selected.as_deref().filter(|_| !self.switching)
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    /// Whether the shown thread has had nothing said in it.
    pub(crate) fn is_empty(&self) -> bool {
        !self.switching && self.empty
    }

    /// Whether the shown thread is idle, as Codex last said it (a turn's start or a
    /// delivery taken makes it at work, a turn's completion idle again): none while
    /// the window shows no thread, or Codex has said nothing of the one it shows.
    pub(crate) fn idle(&self) -> Option<bool> {
        self.session_id()
            .and_then(|thread| self.idle.get(thread).copied())
    }

    /// Learns `thread`'s status from what Codex answered a read of it (`thread/read`'s
    /// `thread`), where the window still shows it: busy or idle as Codex says.
    pub(crate) fn learn(&mut self, thread: &str, read: Option<&Value>) {
        if self.session_id() == Some(thread)
            && read.is_some_and(|read| read.get("status").is_some())
        {
            self.idle.insert(thread.to_string(), status_is_idle(read));
        }
    }

    /// Whether a delivery would be taken now. `control_open` is whether the
    /// broker's connection to Codex is open.
    pub(crate) fn available(&self, control_open: bool) -> bool {
        !self.closed && self.ready && control_open && !self.switching && self.selected.is_some()
    }

    /// Takes a delivery for `session` if the window shows that thread and
    /// the broker can reach Codex: the thread is then used, so its turn starts
    /// or queues. Done in one step, so nothing can switch the window between
    /// the check and the request that follows it.
    pub(crate) fn admit(
        &mut self,
        session: &str,
        control_open: bool,
    ) -> Result<Admission, Refusal> {
        if !self.available(control_open) {
            return Err(Refusal::NativeSessionUnavailable);
        }
        let Some(thread) = self.selected.clone().filter(|thread| thread == session) else {
            return Err(Refusal::NativeSessionChanged);
        };
        self.empty = false;
        let idle = self.idle.get(&thread) == Some(&true);
        if idle {
            self.idle.insert(thread.clone(), false);
        }
        Ok(Admission {
            thread,
            revision: self.revision,
            idle,
        })
    }

    /// Whether the window still shows what `admission` was checked against.
    pub(crate) fn is_current(&self, admission: &Admission) -> bool {
        self.revision == admission.revision
            && self.selected.as_deref() == Some(admission.thread.as_str())
    }

    /// What a TUI connection said to Codex. Remembers it if it may change the
    /// window's thread or permissions, and returns the message to send in its
    /// place: a start, resume or fork given ConsensFlow's variables for its
    /// commands, a main start given the window's role too, and opened in
    /// full-permission mode while the first start must be. A resume or main fork, in a
    /// window with a role, names the thread whose lineage decides whether it is given
    /// the role as well ([`Told::lineage`]).
    pub(crate) fn tui_said(
        &mut self,
        client: ClientId,
        requests: &mut Requests,
        message: &Value,
    ) -> Told {
        let method = message.get("method").and_then(Value::as_str);
        let none = Map::new();
        let params = message
            .get("params")
            .and_then(Value::as_object)
            .unwrap_or(&none);
        let user = params.get("threadSource").and_then(Value::as_str) == Some("user");
        // The TUI's own resume and fork name their workspace roots: a list, or
        // since Codex 0.159 null, so it is the field being there that counts.
        let roots = params.contains_key("runtimeWorkspaceRoots");
        let main_start = method == Some("thread/start") && start_kind(params) == Start::Main;
        let main_resume = method == Some("thread/resume") && roots;
        let main_fork = method == Some("thread/fork")
            && params.get("ephemeral") != Some(&Value::Bool(true))
            && user
            && roots;
        // A resume or fork has the role only of a thread Codex says is top-level: its shape
        // cannot tell, a sub-agent's resume has it too.
        let lineage = params
            .get("threadId")
            .and_then(Value::as_str)
            .filter(|_| self.role.is_some() && (main_resume || main_fork))
            .map(str::to_owned);
        let id = message.get("id").cloned();
        if main_start || main_resume || main_fork {
            // The window shows none while it switches; an error answer goes back to what it showed.
            let prior = if self.switching {
                None
            } else {
                self.selected.take()
            };
            let prior_empty = !self.switching && self.empty;
            self.owner = Some(client);
            self.empty = false;
            self.switching = true;
            self.revision += 1;
            requests.insert(
                id.clone(),
                Pending::Switch {
                    revision: self.revision,
                    prior,
                    prior_empty,
                    main_resume,
                    child: false,
                    restoring: self.resume_on_open.take().filter(|saved| {
                        main_resume
                            && params.get("threadId").and_then(Value::as_str)
                                == Some(saved.as_str())
                    }),
                },
            );
        }
        let bypass = main_start && self.fresh_bypass;
        let role = self.role.as_deref().filter(|_| main_start);
        let env = matches!(
            method,
            Some("thread/start" | "thread/resume" | "thread/fork")
        ) && !self.shell_env.is_empty();
        let rewritten = (bypass || role.is_some() || env).then(|| {
            rewritten_start(
                message,
                bypass,
                role,
                if env { &self.shell_env } else { &[] },
            )
        });
        let names_selected = self.selected.is_some()
            && params.get("threadId").and_then(Value::as_str) == self.selected.as_deref();
        if method == Some("thread/settings/update")
            && names_selected
            && ["approvalPolicy", "sandbox", "permissions"]
                .iter()
                .any(|key| params.contains_key(*key))
        {
            requests.insert(id, Pending::PermissionChange);
        }
        if matches!(method, Some("turn/start" | "thread/queue/add")) && names_selected {
            self.empty = false;
            if let Some(thread) = &self.selected {
                self.idle.insert(thread.clone(), false);
            }
        }
        Told { rewritten, lineage }
    }

    /// The window's role, if it has one.
    pub(crate) fn role(&self) -> Option<&str> {
        self.role.as_deref()
    }

    /// What Codex said to a TUI connection: the answer to a request it made,
    /// or a message of Codex's own.
    pub(crate) fn codex_said(
        &mut self,
        client: ClientId,
        requests: &mut Requests,
        message: &Value,
    ) {
        // Only a response answers a request of the TUI's: the server numbers
        // the requests it sends on its own, and one may carry the same id.
        let pending = if message.get("method").is_none() {
            requests.take(&message.get("id").cloned())
        } else {
            None
        };
        let failed = js::truthy(message.get("error"));
        match pending {
            Some(Pending::PermissionChange) if !failed => self.fresh_bypass = false,
            Some(Pending::Switch {
                revision,
                prior,
                prior_empty,
                main_resume,
                child,
                restoring,
            }) if self.owner == Some(client) && revision == self.revision => {
                // Even without a role, the resume reply can identify a child. A
                // failure to read metadata is not evidence that the thread is a child.
                let inspected = main_resume
                    && message.pointer("/result/thread").is_some_and(|thread| {
                        thread.get("parentThreadId").is_some_and(|id| !id.is_null())
                            || thread.pointer("/source/subAgent").is_some()
                            || thread
                                .get("threadSource")
                                .and_then(Value::as_str)
                                .is_some_and(|kind| kind.eq_ignore_ascii_case("subagent"))
                    });
                // An older board can already name a child. Resume exactly that
                // conversation once, without injecting a role. A later inspection
                // cannot displace the board's thread, even after a failed switch.
                let restored = restoring.is_some_and(|saved| {
                    message.pointer("/result/thread/id").and_then(Value::as_str)
                        == Some(saved.as_str())
                });
                self.switched(
                    message,
                    failed || (!restored && (child || inspected)),
                    prior,
                    prior_empty,
                    main_resume,
                );
            }
            _ => {}
        }
        self.observe(message);
    }

    /// What Codex said to the broker's own connection.
    pub(crate) fn control_said(&mut self, message: &Value) {
        self.observe(message);
    }

    /// The answer to the latest switch of the window's owner.
    fn switched(
        &mut self,
        message: &Value,
        failed: bool,
        prior: Option<String>,
        prior_empty: bool,
        main_resume: bool,
    ) {
        if failed {
            self.selected = prior;
            self.empty = prior_empty;
        } else {
            let result = message.get("result");
            let thread = result.and_then(|result| result.get("thread"));
            let candidate = thread
                .and_then(|thread| thread.get("id"))
                .and_then(Value::as_str)
                .filter(|id| is_thread_id(id))
                .filter(|_| !js::truthy(result.and_then(|result| result.get("readOnly"))));
            self.selected = candidate.map(str::to_string);
            let idle = status_is_idle(thread);
            self.empty = candidate.is_some()
                && thread
                    .and_then(|thread| thread.get("turns"))
                    .and_then(Value::as_array)
                    .is_some_and(Vec::is_empty)
                && idle;
            if let Some(selected) = &self.selected {
                if main_resume {
                    self.fresh_bypass = false;
                }
                self.idle.insert(selected.clone(), idle);
            }
        }
        self.switching = false;
    }

    /// Learns which threads are idle from what Codex says of them.
    fn observe(&mut self, message: &Value) {
        let method = message.get("method").and_then(Value::as_str);
        let params = message.get("params");
        let Some(thread) = params
            .and_then(|params| params.get("threadId"))
            .and_then(Value::as_str)
        else {
            return;
        };
        match method {
            Some("thread/status/changed") => {
                let status = params.and_then(|params| params.get("status"));
                let idle = status
                    .and_then(|status| status.get("type"))
                    .and_then(Value::as_str)
                    == Some("idle");
                self.idle.insert(thread.to_string(), idle);
            }
            Some("turn/started") => {
                self.idle.insert(thread.to_string(), false);
                if self.selected.as_deref() == Some(thread) {
                    self.empty = false;
                }
            }
            Some("turn/completed") => {
                self.idle.insert(thread.to_string(), true);
            }
            _ => {}
        }
    }

    /// A TUI connection ended: when it chose the thread, the window shows none.
    pub(crate) fn retire(&mut self, client: ClientId) {
        if self.owner == Some(client) {
            self.selected = None;
            self.empty = false;
            self.owner = None;
            self.switching = false;
            self.revision += 1;
        }
    }
}

/// A thread's `status.type` is `idle`.
fn status_is_idle(thread: Option<&Value>) -> bool {
    thread
        .and_then(|thread| thread.get("status"))
        .and_then(|status| status.get("type"))
        .and_then(Value::as_str)
        == Some("idle")
}

/// What kind of thread a TUI's `thread/start` with `params` begins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Start {
    /// The window's own: durable, and the user's.
    Main,
    /// A side thread: ephemeral, or of another source.
    Side,
    /// One the broker cannot tell, and why.
    Unclassified(&'static str),
}

/// What kind of thread a `thread/start` with `params` begins. An `ephemeral` not
/// said is false, as the server takes it.
pub(crate) fn start_kind(params: &Map<String, Value>) -> Start {
    let ephemeral = match params.get("ephemeral") {
        None | Some(Value::Null) => Some(false),
        Some(Value::Bool(ephemeral)) => Some(*ephemeral),
        Some(_) => None,
    };
    match (ephemeral, params.get("threadSource")) {
        (Some(true), _) => Start::Side,
        (None, _) => Start::Unclassified("its `ephemeral` is neither true nor false"),
        (Some(false), Some(Value::String(source))) if source == "user" => Start::Main,
        (Some(false), Some(Value::String(_))) => Start::Side,
        (Some(false), _) => Start::Unclassified("it names no `threadSource`"),
    }
}

impl Selection {
    /// Why the window's role was not given to `message`, a TUI's start the broker
    /// cannot tell for the window's own or a side thread: said once a window, and
    /// only where the window has a role to give. None for anything else.
    pub(crate) fn unclassified(&mut self, message: &Value) -> Option<&'static str> {
        if self.told_unclassified
            || self.role.is_none()
            || message.get("method").and_then(Value::as_str) != Some("thread/start")
        {
            return None;
        }
        let none = Map::new();
        let params = message
            .get("params")
            .and_then(Value::as_object)
            .unwrap_or(&none);
        let Start::Unclassified(why) = start_kind(params) else {
            return None;
        };
        self.told_unclassified = true;
        Some(why)
    }
}

/// What to send Codex in place of a TUI's message, and what decides whether it is given
/// the window's role.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Told {
    /// The message rewritten (ConsensFlow's variables, a main start's role and
    /// permissions), or none to send it as it came.
    pub(crate) rewritten: Option<Value>,
    /// The thread a resume or main fork names, in a window with a role: it is given the
    /// role only if Codex says this thread is top-level, and every thread it was forked
    /// from too. None for everything else.
    pub(crate) lineage: Option<String>,
}

/// `message`, a resume or fork as it goes out, with the window's `role` as its developer
/// instructions in place of any it had.
pub(crate) fn with_role(message: &Value, role: &str) -> Value {
    rewritten_start(message, false, Some(role), &[])
}

/// The start, resume or fork `message` as it goes out: its params opening the
/// thread in full-permission mode where `bypass` says so, with `role` as its
/// developer instructions in place of any it had, and with `env`, ConsensFlow's
/// variables, set for its commands in its `config` over what that said of them;
/// keys in the order JavaScript wrote them.
fn rewritten_start(
    message: &Value,
    bypass: bool,
    role: Option<&str>,
    env: &[(String, String)],
) -> Value {
    let mut params = message
        .get("params")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if bypass {
        params.insert("approvalPolicy".into(), "never".into());
        params.insert("sandbox".into(), "danger-full-access".into());
        params.insert("permissions".into(), Value::Null);
    }
    if let Some(role) = role {
        params.insert("developerInstructions".into(), role.into());
    }
    if !env.is_empty() {
        let mut config = params
            .get("config")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for (name, value) in env {
            config.insert(
                format!("shell_environment_policy.set.{name}"),
                value.as_str().into(),
            );
        }
        params.insert("config".into(), Value::Object(config));
    }
    let mut message = message.clone();
    if let Some(object) = message.as_object_mut() {
        object.insert("params".into(), Value::Object(params));
    }
    js_order(message)
}

/// A thread id as Codex writes one: a hyphenated UUID of version 1 to 8 and
/// variant 8 to b, in any case.
pub(crate) fn is_thread_id(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(at, byte)| match at {
            8 | 13 | 18 | 23 => *byte == b'-',
            14 => matches!(byte, b'1'..=b'8'),
            19 => matches!(byte.to_ascii_lowercase(), b'8'..=b'9' | b'a'..=b'b'),
            _ => byte.is_ascii_hexdigit(),
        })
}

#[cfg(test)]
mod tests;
