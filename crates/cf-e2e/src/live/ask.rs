//! The harness code of the product, asked what a live test needs of it. A live
//! test starts the real harnesses itself, in windows of the pane host, and
//! needs what the daemon needs to open one the way the app does and to read what
//! comes of it: this crate depends on no crate of the product, so it asks the
//! test binary `harness-ask` (`cf_harness::tooling` says what each question
//! asks and answers), a program of its own, built the first time one is asked
//! ([`crate::cf::harness_ask`]). What it needs of the engine's texts (the note a
//! window the human's Resume brings back is given) it asks `engine-ask`
//! (`cf_engine::testing::ask`) the same way ([`crate::cf::engine_ask`]).
//!
//! A question is one JSON object on its input; its answer is the last line of
//! its output, `{"answered": value}`, or `{"threw": message}` for a question it
//! could not answer, which is an error here that says why.

mod launch;
mod readiness;

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Map, Value};

use crate::process::Run;
use crate::{cf, Error, Result};

pub use launch::{
    devin_config, devin_hooks, devin_launch, devin_ready, devin_took, pi_launch, DevinLaunch,
    DevinReady, DevinTook, PiLaunch,
};
pub use readiness::{devin_readiness, devin_readiness_then, DevinReadiness};

/// Builds the test binary if it is not built yet, which the first question would
/// do, minutes into a run: a live test asks this first, before it spends anything,
/// so that a build that cannot be made fails the run there and not in the middle of
/// a window's turn.
pub fn prepare() -> Result {
    cf::harness_ask()?;
    cf::engine_ask().map(|_| ())
}

/// One question to the test binary, and what it answered.
pub fn question(body: &Value) -> Result<Value> {
    record_question(body, || ask(cf::harness_ask()?, "harness-ask", body))
}

fn record_question(body: &Value, ask: impl FnOnce() -> Result<Value>) -> Result<Value> {
    if matches!(body["op"].as_str(), Some("records" | "newest_session")) {
        let refused = || {
            Error::Daemon(
                "harness records are outside the run's own roots or have no home".to_owned(),
            )
        };
        let kind = body["kind"].as_str().ok_or_else(refused)?;
        let harness = super::machine::Harness::ALL
            .into_iter()
            .find(|harness| harness.kind() == kind)
            .ok_or_else(refused)?;
        let object = body["env"].as_object().ok_or_else(refused)?;
        let env: Vec<(String, String)> = object
            .iter()
            .map(|(key, value)| Ok((key.clone(), value.as_str().ok_or_else(refused)?.to_owned())))
            .collect::<Result<_>>()?;
        if !super::window::record_homes_safe(harness, &env) {
            return Err(refused());
        }
    }
    ask()
}

/// One question to `engine-ask`, and what it answered.
pub fn engine_question(body: &Value) -> Result<Value> {
    ask(cf::engine_ask()?, "engine-ask", body)
}

/// One question to the test binary `program`, called `name`, and what it answered.
fn ask(program: &Path, name: &str, body: &Value) -> Result<Value> {
    let mut body = body.clone();
    let muse = matches!(body["op"].as_str(), Some("muse_models" | "muse_usage"))
        || (body["op"] == "models" && body["kind"] == "muse");
    let launch = if muse {
        Some(muse_ask_launch(program, &mut body)?)
    } else {
        None
    };
    let executable = launch
        .as_ref()
        .map_or(program, |launch| launch.program.as_path());
    let prefix = launch
        .as_ref()
        .map_or(&[][..], |launch| launch.prefix.as_slice());
    // The helper starts programs on the environment its question carries: that environment
    // leaves the kit here, and is sealed as a window's is, made whole first.
    question_sealed(&mut body)?;
    let run = Run::new(executable).args(prefix).input(format!("{body}\n"));
    let run = match pi_question(&body) {
        Some(asked) => pi_helper(run, &body, asked, &|env| {
            super::own_pi::found_by_the_product(env)
        })?,
        None => run,
    };
    let ran = run.run()?;
    kept_if_a_pi_question_failed(&body, &ran, answered(name, ran.code, &ran.stdout))
}

/// `answer`, the helper's to `body` that ran as `ran`: a failed question to the run's Pi keeps what
/// the helper said, masked, in the run's report folder (K4 section 6); its words are never printed.
fn kept_if_a_pi_question_failed(
    body: &Value,
    ran: &crate::process::Ran,
    answer: Result<Value>,
) -> Result<Value> {
    if pi_question(body).is_none() {
        return answer;
    }
    answer.map_err(|failed| {
        super::pi_kept::keep(
            "question",
            &[(
                "helper",
                &super::pi_kept::ended(ran.code, &ran.stdout, &ran.stderr),
            )],
        );
        // The error is a window case's to print, and the helper's words are in it.
        Error::Daemon(super::pi_kept::masked(&failed.to_string()))
    })
}

/// [`pi_helper`] of `run` for the question `body`, for a test of the helper's two environments:
/// the lookup it is given is the kit's own first `pi` on the path, the product's being a program
/// only the rig's builds give.
#[cfg(all(test, unix))]
pub(crate) fn pi_helper_for(run: Run, body: &Value) -> Result<Run> {
    pi_helper(run, body, "pi", &|env| {
        let path = env
            .iter()
            .find(|(name, _)| name == "PATH")
            .map(|(_, value)| value.clone())
            .unwrap_or_default();
        Ok(crate::process::first_on_path("pi", &path, ".EXE"))
    })
}

/// The questions that start nothing and need no program: what the adapter declares of a kind
/// (how its window reads a paste, what empties its box, the key that stops its turn), every
/// question that reads a screen or a snapshot it is given (folder trust, the input box, what an
/// unsent look licenses), and `found`, the lookup itself.
const STARTS_NOTHING: [&str; 7] = [
    "silent_paste",
    "input",
    "interrupt",
    "trust",
    "input_box",
    "unsent",
    "found",
];

/// Whether `body` is a question whose answer starts Pi or names its program (a model read, a
/// window's launch): its kind is Pi's, or it is Pi's launch.
fn pi_question(body: &Value) -> Option<&'static str> {
    let starts_nothing = body["op"]
        .as_str()
        .is_some_and(|op| STARTS_NOTHING.contains(&op));
    (!starts_nothing && (body["kind"] == "pi" || body["op"] == "pi_launch")).then_some("pi")
}

/// The helper of a Pi question, bound to the run's Pi (K4 section 2): the question's own final
/// environment finds no `pi` but the run's launcher, and so does the helper's own, built apart
/// from it, and the helper runs in the run's Pi ground. Both are judged before the helper starts.
/// `found` is where each environment's `pi` is looked up: the product's own, for every question
/// the kit asks.
fn pi_helper(
    run: Run,
    body: &Value,
    _asked: &'static str,
    found: super::own_pi::Lookup<'_, String, String>,
) -> Result<Run> {
    use super::pi_said::{PathWhy, PiSaid, Starter};
    let question: Vec<(String, String)> = body["env"]
        .as_object()
        .map(|env| {
            env.iter()
                .filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default();
    let path = question
        .iter()
        .find(|(name, _)| name == "PATH")
        .map(|(_, value)| value.clone())
        .unwrap_or_default();
    let first = crate::process::first_on_path("pi", &path, ".COM;.EXE;.BAT;.CMD");
    let own = first
        .as_deref()
        .and_then(super::own_pi::registered)
        .ok_or(PiSaid::Path {
            at: Starter::Question,
            why: PathWhy::NotFirst,
        })?;
    super::own_pi::path_holds(&question, Some(&own), None, Starter::Question)?;
    super::own_pi::found_holds(&question, &own, Starter::Question, found)?;
    let ground = own.ground()?;
    let root = own.root().path();
    let run = run
        .cwd(ground.path())
        .var("PATH", own.search_path())
        .var("HOME", root.join("home"));
    let helper: Vec<(String, String)> = run
        .environment()?
        .into_iter()
        .map(|(name, value)| {
            (
                name.to_string_lossy().into_owned(),
                value.to_string_lossy().into_owned(),
            )
        })
        .collect();
    super::own_pi::path_holds(&helper, Some(&own), None, Starter::Helper)?;
    super::own_pi::found_holds(&helper, &own, Starter::Helper, found)?;
    Ok(run)
}

/// Seals the environment a question carries (`env`), which `harness-ask` starts the harness's
/// programs on (T-2000 finding 1, a helper's question): every home it does not name is given
/// below the home it names, or below a scratch home of the run's; then the seal holds, or the
/// question is not asked. A variable given null is one the caller removed, and the kit's own
/// variables are none of a harness's.
pub fn question_sealed(body: &mut Value) -> Result {
    let Some(object) = body.get("env").and_then(Value::as_object) else {
        return Ok(());
    };
    let windows = cfg!(windows);
    let mut env: Vec<(std::ffi::OsString, std::ffi::OsString)> = Vec::new();
    for (name, value) in object {
        if name
            .to_ascii_uppercase()
            .starts_with(crate::door::spawn::KIT_PREFIX)
        {
            continue;
        }
        match value {
            Value::Null => {}
            Value::String(text) => env.push((name.into(), text.into())),
            other => {
                return Err(Error::Daemon(format!(
                    "the question's variable {name} is no text: {other}"
                )))
            }
        }
    }
    // What the machine is, as every start of the kit is given it (the search path, the system's
    // variables, the temporary folders, the language): under what the caller named. The helper
    // starts the harness's program on this environment alone, so a caller no longer builds it.
    // The kit's own process's environment, of which the machine's variables alone are kept.
    #[allow(clippy::disallowed_methods)]
    let held = std::env::vars_os();
    for (name, value) in crate::process::machine_vars(held) {
        if !env.iter().any(|(held, _)| {
            held.to_string_lossy()
                .eq_ignore_ascii_case(&name.to_string_lossy())
        }) {
            env.push((name, value));
        }
    }
    let named_home = ["HOME", "USERPROFILE"].into_iter().find_map(|wanted| {
        env.iter()
            .find(|(name, _)| name.to_string_lossy().eq_ignore_ascii_case(wanted))
            .map(|(_, value)| PathBuf::from(value))
            .filter(|home| home.is_absolute() && crate::door::is_made_or_below(home))
    });
    let base = match named_home {
        Some(home) => home,
        None => crate::process::scratch_home()?,
    };
    let missing = crate::door::spawn::missing_homes(&env, &base);
    env.extend(missing);
    // The helper starts the installed harness's program to read what it holds (a model list, a
    // version, a record): whichever it is, none of them may update or install anything itself
    // on the way (T-2086 N5: Pi's `PI_OFFLINE` and Claude Code's `DISABLE_AUTOUPDATER` were not
    // there). The switches of every harness are given, over what the caller said.
    for harness in ["agy", "claude", "codex", "devin", "muse", "pi"] {
        for (name, value) in crate::door::spawn::update_switches(harness) {
            env.retain(|(held, _)| !held.to_string_lossy().eq_ignore_ascii_case(name));
            env.push(((*name).into(), (*value).into()));
        }
    }
    let refused = |why: &str| {
        Error::LiveApp(format!(
            "the question {} is not asked: {why}",
            body["op"].as_str().unwrap_or("?")
        ))
    };
    let sealed = crate::door::sealed(env, &[], windows).map_err(|why| refused(&why))?;
    if pi_question(body).is_some() {
        if let Some(why) = crate::door::spawn::refused_for_pi(sealed.iter().map(|(name, _)| name)) {
            return Err(refused(why));
        }
    }
    body["env"] = Value::Object(
        sealed
            .into_iter()
            .map(|(name, value)| {
                (
                    name.to_string_lossy().into_owned(),
                    json!(value.to_string_lossy()),
                )
            })
            .collect(),
    );
    Ok(())
}

/// Model and usage reads also start Muse; keep those processes on the run's
/// folders and behind the same boundary as a window.
fn muse_ask_launch(program: &Path, body: &mut Value) -> Result<crate::muse::IsolatedCommand> {
    let env = body["env"]
        .as_object_mut()
        .ok_or_else(|| Error::Daemon("Muse's read has no run-owned environment".to_owned()))?;
    let mut roots = Vec::new();
    for name in [
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_CACHE_HOME",
        "XDG_STATE_HOME",
    ] {
        if let Some(path) = env.get(name).and_then(Value::as_str) {
            let path = PathBuf::from(path);
            if !path.is_absolute() || !crate::door::is_made_or_below(&path) {
                return Err(Error::Daemon(format!("Muse's {name} is not run-owned")));
            }
            roots.push(path);
        }
    }
    let config = env
        .get("XDG_CONFIG_HOME")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .filter(|path| roots.contains(path))
        .ok_or_else(|| Error::Daemon("Muse's config is not run-owned".to_owned()))?;
    if !env
        .get("XDG_DATA_HOME")
        .and_then(Value::as_str)
        .is_some_and(|path| roots.contains(&PathBuf::from(path)))
    {
        return Err(Error::Daemon("Muse's data is not run-owned".to_owned()));
    }
    let runtime = config.join("muse-runtime");
    crate::door::make_dir_private(&runtime)?;
    env.insert("HOME".to_owned(), json!(config));
    env.insert("USERPROFILE".to_owned(), json!(config));
    env.insert("APPDATA".to_owned(), json!(config.join("AppData/Roaming")));
    env.insert(
        "LOCALAPPDATA".to_owned(),
        json!(config.join("AppData/Local")),
    );
    env.insert("CFFIXED_USER_HOME".to_owned(), json!(config));
    env.insert("XDG_RUNTIME_DIR".to_owned(), json!(runtime));

    #[cfg(target_os = "macos")]
    let readable = muse_readable(env, crate::muse::installed)?;
    #[cfg(not(target_os = "macos"))]
    let readable = Vec::new();
    crate::muse::isolated_command(program, &roots, &readable)
}

#[cfg(target_os = "macos")]
fn muse_readable(
    env: &mut Map<String, Value>,
    fallback: impl FnOnce() -> std::result::Result<crate::muse::Installed, String>,
) -> Result<Vec<PathBuf>> {
    let path = env
        .get("PATH")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let selected = super::machine::find_muse_install(&path);
    let install = match &selected {
        Some(_) => crate::muse::installed_on(&path, None).map_err(Error::Daemon)?,
        None => fallback().map_err(Error::Daemon)?,
    };
    let bin = install
        .binary
        .parent()
        .ok_or_else(|| Error::Daemon("Muse has no installation folder".to_owned()))?;
    let launcher = if let Some(selected) = selected {
        selected
    } else {
        let paths = std::iter::once(bin.to_path_buf()).chain(std::env::split_paths(&path));
        let path = std::env::join_paths(paths)
            .map_err(|error| Error::Daemon(format!("Muse's PATH: {error}")))?;
        env.insert("PATH".to_owned(), json!(path.to_string_lossy()));
        bin.join("muse")
    };
    Ok(vec![
        install.binary.clone(),
        launcher,
        bin.join(".muse-version"),
    ])
}

/// What a run of the test binary `name` answered: the last line it printed, which
/// is `{"answered": value}` or `{"threw": message}`.
fn answered(name: &str, code: Option<i32>, stdout: &str) -> Result<Value> {
    let last: Value = stdout
        .trim_end()
        .lines()
        .next_back()
        .and_then(|line| serde_json::from_str(line).ok())
        .ok_or_else(|| {
            Error::Daemon(format!(
                "{name} ended with {} and said {stdout:?}",
                code.map_or_else(|| "a signal".to_owned(), |code| code.to_string())
            ))
        })?;
    match (last.get("threw"), last.get("answered")) {
        (Some(threw), _) => Err(Error::Daemon(format!(
            "{name} could not answer: {}",
            super::text(threw)
        ))),
        (None, Some(answered)) => Ok(answered.clone()),
        (None, None) => Err(Error::Daemon(format!(
            "{name}'s last line is neither an answer nor a failure: {last}"
        ))),
    }
}

/// The window a text is for: the `cf` of the daemon that opened it and its harness's name,
/// from which the engine says how a command starts in it, as the daemon does (the `cf` by its
/// whole path, as the harness's shell takes it).
#[derive(Debug, Clone, Copy)]
pub struct For<'a> {
    pub cf: &'a Path,
    pub harness: &'a str,
}

impl<'a> For<'a> {
    /// The window of `harness` (`devin`) of a daemon whose `cf` is at `cf`.
    pub fn new(cf: &'a Path, harness: &'a str) -> Self {
        Self { cf, harness }
    }

    /// What a question carries of it.
    fn said(self) -> (String, &'a str) {
        (self.cf.to_string_lossy().replace('\\', "/"), self.harness)
    }
}

/// The note the engine gives a window the human's Resume brings back when its turn
/// was cut, as the window is given it, the message `message`: a member's about its
/// `tasks`, the chief's where there are none.
pub fn cut_note(message: i64, tasks: &[i64], window: For<'_>) -> Result<String> {
    let (cf, harness) = window.said();
    let answer = engine_question(&json!({
        "op": "cut_note", "message": message, "tasks": tasks, "cf": cf, "harness": harness,
    }))?;
    answer
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| Error::Daemon(format!("engine-ask's note is no text: {answer}")))
}

/// Which of a screen's `lines` are ConsensFlow's, of the `messages` (as the board
/// gives them) of which those to `recipient`, the window's handle, were pasted into
/// it: the engine's own rule for what a failed turn's note leaves out (`engine-ask`'s
/// `ours`).
pub fn ours(
    lines: &[String],
    recipient: &str,
    messages: &[Value],
    window: For<'_>,
) -> Result<Vec<bool>> {
    let (cf, harness) = window.said();
    let answer = engine_question(&json!({
        "op": "ours", "lines": lines, "recipient": recipient, "messages": messages,
        "cf": cf, "harness": harness,
    }))?;
    answer
        .as_array()
        .map(|said| said.iter().map(|one| one == &Value::Bool(true)).collect())
        .ok_or_else(|| Error::Daemon(format!("engine-ask's answer is no list: {answer}")))
}

/// `env` as the object a question carries it as: each variable by its name,
/// the last of a name that is given twice.
pub fn env_object(env: &[(String, String)]) -> Value {
    Value::Object(
        env.iter()
            .map(|(name, value)| (name.clone(), json!(value)))
            .collect::<Map<String, Value>>(),
    )
}

/// One item of a harness's own record of a conversation: what the daemon reads
/// of a window by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    /// `user` or `assistant`.
    pub role: String,
    pub text: String,
    /// Whether the record says the item ended a turn.
    pub complete: bool,
}

impl Item {
    fn of(item: &Value) -> Self {
        Self {
            id: super::text(&item["id"]),
            role: item["role"].as_str().unwrap_or_default().to_owned(),
            text: item["text"].as_str().unwrap_or_default().to_owned(),
            complete: item["complete"] == true,
        }
    }
}

/// What the harness's own record of a conversation says, read whole as the
/// daemon reads it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Record {
    pub items: Vec<Item>,
    /// Whether the window's turn is over, as the daemon's dispatcher reads it.
    pub settled: bool,
    /// The record's word on the turn: `in-flight`, `settled` or `unknown` (a transcript
    /// that proves neither).
    pub settlement: String,
    /// What the record says of a turn that failed, and of a quota that ran out.
    pub failed: Value,
    pub quota: Value,
    /// What a settled turn left running that its harness wakes its agent for: whether
    /// it counts background agents or workflows, how many jobs it has heard no end of,
    /// and how many of an earlier process's it retired.
    pub agents_pending: bool,
    pub jobs_pending: u64,
    pub jobs_retired: u64,
    /// How many of the jobs are monitors whose notice of their end came.
    pub monitors_noticed: u64,
}

/// What the record of the conversation `session` of a harness of the kind
/// `kind` (`claude-code`, `devin`…) says, read in the places `env` names. None
/// where the harness has written nothing of it yet; an error where the record could not be
/// read, which is never taken for an empty one (T-1997 finding 7).
pub fn records(kind: &str, session: &str, env: &[(String, String)]) -> Result<Option<Record>> {
    let answer = question(&json!({
        "op": "records", "kind": kind, "session": session, "env": env_object(env),
    }))?;
    record_of(&answer)
}

/// The record an answer to `records` holds, by the state the read came to (`read`): held, absent
/// (none), or failed (an error, as is an answer that says none of the three).
fn record_of(answer: &Value) -> Result<Option<Record>> {
    let reading = &answer["reading"];
    match answer["read"].as_str() {
        Some("held") => {}
        Some("absent") => return Ok(None),
        Some("failed") => {
            return Err(Error::Daemon(format!(
                "the harness's record could not be read: {}",
                reading["reason"].as_str().unwrap_or("no reason given")
            )))
        }
        _ => {
            let said = "harness-ask's answer to a record read says neither held, absent nor failed";
            return Err(Error::Daemon(format!("{said}: {answer}")));
        }
    }
    Ok(Some(Record {
        items: reading["items"]
            .as_array()
            .map(|items| items.iter().map(Item::of).collect())
            .unwrap_or_default(),
        settled: answer["settled"] == true,
        settlement: reading["settlement"]["state"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        failed: reading["failed"].clone(),
        quota: reading["quota"].clone(),
        agents_pending: reading["agentsPending"] == true,
        jobs_pending: reading["jobsPending"].as_u64().unwrap_or_default(),
        jobs_retired: reading["jobsRetired"].as_u64().unwrap_or_default(),
        monitors_noticed: reading["monitorsNoticed"].as_u64().unwrap_or_default(),
    }))
}

/// The harness's own window on a new conversation, as the app opens it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    /// The command's name (`claude`): find the program with
    /// [`super::machine::command`], or take the installed harness's. A launch the
    /// adapter prepared ([`devin_launch`]) names the program it found, whole.
    pub command: String,
    pub args: Vec<String>,
    /// The variables it is started with besides the window's, and the ones
    /// taken away from them.
    pub env: Vec<(String, String)>,
    pub drop_env: Vec<String>,
    /// The first message, for the harness that takes it in another way than as
    /// an argument (Devin).
    pub prompt: Option<String>,
}

/// The window of `agent` (`kind`, `model`, `effort`, `thinking`) on a new
/// conversation: `session` is the conversation's id where the harness takes one
/// (Claude, Pi), `seed` its first message where the window takes one. None for a
/// harness with no window of its own, and for one that needs an id when none is
/// given.
pub fn start(agent: &Value, session: Option<&str>, seed: Option<&str>) -> Result<Option<Start>> {
    let answer = question(&json!({
        "op": "start", "agent": agent, "session": session, "seed": seed,
    }))?;
    Ok(start_of(&answer))
}

/// The window of `agent` on the conversation `session`, which the harness
/// already keeps (`resume`, as the daemon opens a window on a conversation a quit
/// cut or a reopened task goes on in). None for a harness with no window of its
/// own.
pub fn resume(agent: &Value, session: &str) -> Result<Option<Start>> {
    let answer = question(&json!({
        "op": "start", "agent": agent, "session": session, "resume": true,
    }))?;
    Ok(start_of(&answer))
}

/// The window an answer to `start` holds.
fn start_of(answer: &Value) -> Option<Start> {
    let words = |list: &Value| -> Vec<String> {
        list.as_array()
            .map(|words| words.iter().map(super::text).collect())
            .unwrap_or_default()
    };
    Some(Start {
        command: answer["command"].as_str()?.to_owned(),
        args: words(&answer["args"]),
        env: answer["env"]
            .as_object()
            .map(|vars| {
                vars.iter()
                    .map(|(name, value)| (name.clone(), super::text(value)))
                    .collect()
            })
            .unwrap_or_default(),
        drop_env: words(&answer["dropEnv"]),
        prompt: answer["prompt"].as_str().map(str::to_owned),
    })
}

/// `text` as a window can take it: a carriage return before a newline goes, and
/// a control character is shown as its picture.
pub fn window_text(text: &str) -> Result<String> {
    Ok(super::text(&question(
        &json!({ "op": "window_text", "text": text }),
    )?))
}

/// `text` as Windows' console carries it to a window that reads key presses:
/// what the console would drop (a dash, an arrow, a currency sign) is spelled in
/// ASCII.
pub fn console_text(text: &str) -> Result<String> {
    Ok(super::text(&question(
        &json!({ "op": "console_text", "text": text }),
    )?))
}

/// The keys that interrupt a turn in a harness's window, as its adapter says
/// them to the daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Interrupt {
    /// Escape this many times in a row…
    pub presses: u32,
    /// …and, where this is not none, once more after that long: it closes the
    /// dialog the presses opened at a turn that had just ended (Devin's rewind).
    pub close_after: Option<Duration>,
}

/// The keys that interrupt a turn in the window of a harness of the kind `kind`.
pub fn interrupt(kind: &str) -> Result<Interrupt> {
    let answer = question(&json!({ "op": "interrupt", "kind": kind }))?;
    Ok(Interrupt {
        presses: answer["presses"]
            .as_u64()
            .and_then(|presses| u32::try_from(presses).ok())
            .unwrap_or(1),
        close_after: answer["closeAfterMs"].as_u64().map(Duration::from_millis),
    })
}

/// How the windows of a harness of the kind `kind` read a paste on this machine, as the engine
/// declares it when it opens a window (`pane.open`'s `silentPaste`, from the adapter): none for a
/// harness that takes a paste and its Enter as they come. A window the kit opens itself is
/// opened with it, so that the pane host holds the Enter of a paste for it as it does the app's.
pub fn silent_paste(kind: &str) -> Result<Option<Value>> {
    let answer = question(&json!({ "op": "silent_paste", "kind": kind }))?;
    Ok(answer.is_object().then_some(answer))
}

/// The keys the app empties the input box of a window of the harness kind `kind`
/// with: none for a harness whose windows take what they are handed over a
/// channel of their own.
pub fn clearing(kind: &str) -> Result<Option<Vec<u8>>> {
    let answer = question(&json!({ "op": "input", "kind": kind }))?;
    Ok(answer["clear"].as_array().map(|keys| {
        keys.iter()
            .filter_map(|key| key.as_u64().and_then(|key| u8::try_from(key).ok()))
            .collect()
    }))
}

/// The settings file of a Claude window's launch (`launch`, a lowercase uuid),
/// written in the ConsensFlow folder `env` names, and the arguments that load it
/// (`--settings <file>`). `board_questions` has a member's question tool
/// answered from the board, by the hook that `cf` runs (a path: the daemon's own).
pub fn claude_settings(
    env: &[(String, String)],
    launch: &str,
    board_questions: bool,
    cf: &Path,
) -> Result<Vec<String>> {
    let answer = question(&json!({
        "op": "claude_settings", "env": env_object(env), "launch": launch,
        "boardQuestions": board_questions, "cf": cf.to_string_lossy().replace('\\', "/"),
    }))?;
    Ok(answer
        .as_array()
        .map(|words| words.iter().map(super::text).collect())
        .unwrap_or_default())
}

/// The command line a window opens on, for the program and arguments `argv` (the
/// program's absolute path first): the pane host starts a file with each argument
/// quoted the way programs read them, which `cmd.exe` does not, so an
/// npm-installed harness on Windows (a `.cmd` shim) opens as the shim's own node
/// and script; anywhere else it is `argv`. A script of any other shape cannot
/// open a window, and is the error that says so. `env` is the window's (the Node
/// a shim runs on is the one on its `PATH`).
pub fn program(argv: &[String], env: &[(String, String)]) -> Result<Vec<String>> {
    let answer = question(&json!({
        "op": "program", "argv": argv, "env": env_object(env),
    }))?;
    Ok(answer
        .as_array()
        .map(|words| words.iter().map(super::text).collect())
        .unwrap_or_default())
}

/// The newest top-level conversation a harness of the kind `kind` (`devin`,
/// `codex`: the ones that name theirs only in their own store) opened in
/// `workspace` at or after `since_ms` (milliseconds since the epoch), from its
/// store in the places `env` names. None while there is none: the folder is the
/// run's own, and a window of a run with no staff is its chief's, so the newest
/// one there is the window's.
pub fn newest_session(
    kind: &str,
    workspace: &Path,
    since_ms: i64,
    env: &[(String, String)],
) -> Result<Option<String>> {
    let answer = question(&json!({
        "op": "newest_session", "kind": kind, "workspace": workspace,
        "since": since_ms, "env": env_object(env),
    }))?;
    Ok(answer.as_str().map(str::to_owned))
}

/// Where a harness has a Specmint variant installed for its user, as its adapter
/// finds it (`Adapter::specmint`): the file of its `SKILL.md`, and whether the
/// harness has it there, or has none and ConsensFlow would write its own where
/// `skill` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecmintSkill {
    pub installed: bool,
    pub skill: String,
}

/// Where the harness of the kind `kind` has the Specmint variant `variant`
/// (`core`, `core-html`, `tdd`, `tdd-html`) installed for its user, in the places
/// `env` names (the machine's own, for a run of real harnesses), for a project that keeps
/// its specs in `folder`: an installed copy names `.specs`, so for any other folder the
/// answer is ConsensFlow's own copy (T-662).
pub fn specmint(
    kind: &str,
    variant: &str,
    folder: &str,
    env: &[(String, String)],
) -> Result<SpecmintSkill> {
    let answer = question(&json!({
        "op": "specmint", "kind": kind, "variant": variant, "folder": folder,
        "env": env_object(env),
    }))?;
    Ok(specmint_of(&answer))
}

/// The skill an answer to `specmint` holds.
fn specmint_of(answer: &Value) -> SpecmintSkill {
    SpecmintSkill {
        installed: answer["installed"] == true,
        skill: answer["skill"].as_str().unwrap_or_default().to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// T-2455 finding 14: a failed question to the run's Pi keeps what the helper said (its exit
    /// code, its answer and its error stream) masked in the run's report folder; a question of
    /// another harness keeps nothing.
    #[test]
    fn a_failed_pi_question_keeps_the_helpers_words_masked_and_another_harnesss_keeps_none() {
        const MARK: &str = "sk-T2459MARKabcdefghij0123";
        let reports = crate::door::made("t-").unwrap();
        // A value of the run's login with no shape a masker knows (T-2471 finding 1).
        const HELD: &str = "zq-ask-held-value-with-no-shape";
        crate::live::pi_kept::hold(HELD);
        let ran = crate::process::Ran {
            code: Some(1),
            stdout: format!("{{\"threw\":\"pi ended with 1; {HELD} password=\\\"two words\\\"; it said:\\nbearer {MARK}\"}}\n"),
            stderr: format!("Pi: refused {MARK}\n"),
            timed_out: false,
            held: false,
        };
        let asked = |kind: &str| {
            let body = json!({ "op": "models", "kind": kind, "env": {} });
            crate::live::pi_kept::keeping_in(reports.path(), || {
                kept_if_a_pi_question_failed(
                    &body,
                    &ran,
                    answered("harness-ask", ran.code, &ran.stdout),
                )
            })
        };
        assert!(asked("codex").is_err());
        assert!(crate::door::reads::read_dir(reports.path())
            .unwrap()
            .is_empty());
        // The error the question returns is a window case's to print, so it is masked too.
        let returned = asked("pi").unwrap_err().to_string();
        assert!(returned.contains("pi ended with 1"), "{returned}");
        for part in [HELD, "two words", "T2459MARK"] {
            assert!(!returned.contains(part), "{returned}");
        }
        let folders = crate::door::reads::read_dir(reports.path()).unwrap();
        assert_eq!(folders.len(), 1, "{folders:?}");
        let kept = std::fs::read_to_string(folders[0].join("question-helper.txt")).unwrap();
        assert!(
            kept.contains("exit code: 1") && kept.contains("Pi: refused"),
            "{kept}"
        );
        assert!(!kept.contains("T2459MARK"), "{kept}");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn t1778_muse_read_preserves_the_run_selected_install() {
        let root = crate::door::made("muse-list-install-").unwrap();
        let selected = root.path().join("selected");
        crate::door::make_dir(&selected).unwrap();
        crate::door::write_executable(selected.join("muse"), "#!/bin/sh\n").unwrap();
        crate::door::write(selected.join(".muse-version"), "fixture\n").unwrap();
        crate::door::write_executable(selected.join("muse-bin-fixture"), "#!/bin/sh\n").unwrap();
        let fallback = crate::muse::Installed {
            binary: root.path().join("other/muse-bin-other"),
            version: "other".to_owned(),
            stand_in: None,
        };
        let selected_path = selected.to_string_lossy().into_owned();
        let mut env = Map::from_iter([("PATH".to_owned(), json!(selected_path))]);
        let readable = muse_readable(&mut env, || Ok(fallback)).unwrap();
        assert_eq!(env["PATH"], json!(selected_path));
        assert!(readable.contains(&selected.join("muse-bin-fixture")));
        crate::door::write(selected.join(".muse-version"), "missing\n").unwrap();
        let error = muse_readable(&mut env, || Err("unexpected fallback".to_owned())).unwrap_err();
        assert!(error.to_string().contains("muse-bin-missing"), "{error}");
    }

    #[test]
    fn kit_round3_all_record_queries_refuse_foreign_homes() {
        let foreign = crate::standin_process::unowned_tempdir();
        for op in ["records", "newest_session"] {
            let name = if cfg!(windows) {
                "APPDATA"
            } else {
                "XDG_DATA_HOME"
            };
            let body = json!({"op":op, "kind":"devin", "env":{
                (name): foreign.path().display().to_string()
            }});
            let asked = std::cell::Cell::new(false);
            let result = record_question(&body, || {
                asked.set(true);
                Ok(Value::Null)
            });
            assert!(
                result.is_err() && !asked.get(),
                "{op} reached a foreign home"
            );
        }
    }

    #[test]
    fn a_specmint_answer_says_whether_the_harness_has_the_variant_and_where_its_skill_is() {
        let have = specmint_of(
            &json!({ "installed": true, "skill": "/h/.agents/skills/specmint-tdd/SKILL.md" }),
        );
        assert!(have.installed && have.skill.ends_with("specmint-tdd/SKILL.md"));
        let none =
            specmint_of(&json!({ "installed": false, "skill": "/cf/role/specmint-core/SKILL.md" }));
        assert!(!none.installed);
        // An answer that says nothing is a harness that has none.
        assert_eq!(
            specmint_of(&Value::Null),
            SpecmintSkill {
                installed: false,
                skill: String::new()
            }
        );
    }

    #[test]
    fn the_answer_is_the_last_line_the_binary_printed() {
        let said = "noise\n{\"answered\":{\"a\":1}}\n";
        assert_eq!(
            answered("harness-ask", Some(0), said).unwrap(),
            json!({ "a": 1 })
        );
        // Null is an answer too.
        assert_eq!(
            answered("harness-ask", Some(0), "{\"answered\":null}\n").unwrap(),
            Value::Null
        );
    }

    #[test]
    fn a_question_the_binary_could_not_answer_is_an_error_that_says_why() {
        let failed = answered(
            "harness-ask",
            Some(1),
            "{\"threw\":\"no harness runs as claude\"}\n",
        )
        .unwrap_err();
        assert_eq!(
            failed.to_string(),
            "harness-ask could not answer: no harness runs as claude"
        );
        // Each binary is named by its own name.
        let failed = answered("engine-ask", Some(1), "{\"threw\":\"no op\"}\n").unwrap_err();
        assert_eq!(failed.to_string(), "engine-ask could not answer: no op");
    }

    #[test]
    fn a_binary_that_said_no_answer_is_an_error_with_what_it_did_say() {
        for (code, said) in [
            (Some(101), "thread panicked\n"),
            (None, ""),
            (Some(0), "{}\n"),
        ] {
            let failed = answered("harness-ask", code, said).unwrap_err().to_string();
            assert!(failed.starts_with("harness-ask"), "{failed}");
        }
        let failed = answered("harness-ask", Some(101), "boom\n")
            .unwrap_err()
            .to_string();
        assert_eq!(failed, "harness-ask ended with 101 and said \"boom\\n\"");
        let failed = answered("harness-ask", None, "").unwrap_err().to_string();
        assert!(failed.contains("a signal"), "{failed}");
    }

    #[test]
    fn variables_go_by_name_and_the_last_of_a_name_is_the_one() {
        let env = [
            ("HOME".to_owned(), "/h".to_owned()),
            ("A".to_owned(), "1".to_owned()),
            ("HOME".to_owned(), "/other".to_owned()),
        ];
        assert_eq!(env_object(&env), json!({ "HOME": "/other", "A": "1" }));
        assert_eq!(env_object(&[]), json!({}));
    }

    #[test]
    fn a_record_is_its_items_whether_the_turn_is_settled_and_what_it_says_of_the_turn() {
        let answer = json!({
            "settled": true,
            "read": "held",
            "reading": {
                "items": [
                    { "id": "u1", "role": "user", "text": "Hello" },
                    { "id": "m1", "role": "assistant", "text": "Hi", "complete": true },
                ],
                "settlement": { "state": "settled" },
                "failed": null,
                "quota": null,
            },
        });
        let record = record_of(&answer).unwrap().unwrap();
        assert_eq!(
            record.items,
            [
                Item {
                    id: "u1".into(),
                    role: "user".into(),
                    text: "Hello".into(),
                    complete: false
                },
                Item {
                    id: "m1".into(),
                    role: "assistant".into(),
                    text: "Hi".into(),
                    complete: true
                },
            ]
        );
        assert!(record.settled);
        assert_eq!(record.settlement, "settled");
        // A conversation the harness kept no record of is none.
        let unknown = json!({ "settled": true, "read": "absent", "reading": { "unknown": true, "reason": "no file" } });
        assert_eq!(record_of(&unknown).unwrap(), None);
        // A turn that is still going is not settled.
        let going = json!({ "settled": false, "read": "held", "reading": { "items": [], "settlement": { "state": "in-flight" } } });
        let going = record_of(&going).unwrap().unwrap();
        assert!(!going.settled && going.items.is_empty());
        assert_eq!(going.settlement, "in-flight");
    }

    #[test]
    fn a_window_is_a_command_its_arguments_its_variables_and_a_first_message_if_it_takes_one() {
        let answer = json!({
            "command": "devin",
            "args": ["--model", "swe-2-medium"],
            "prompt": "Go on",
            "env": { "A": "1" },
            "dropEnv": ["ANTHROPIC_API_KEY"],
        });
        assert_eq!(
            start_of(&answer),
            Some(Start {
                command: "devin".into(),
                args: vec!["--model".into(), "swe-2-medium".into()],
                env: vec![("A".into(), "1".into())],
                drop_env: vec!["ANTHROPIC_API_KEY".into()],
                prompt: Some("Go on".into()),
            })
        );
        // A harness with no window of its own, and one that needed an id, have none.
        assert_eq!(start_of(&Value::Null), None);
        let bare = start_of(&json!({ "command": "codex" })).unwrap();
        assert!(bare.args.is_empty() && bare.env.is_empty() && bare.prompt.is_none());
    }

    /// T-1997 finding 7: a read that failed is an error, and never a record of no rows; an
    /// answer that says no state is one too.
    #[test]
    fn a_failed_read_is_an_error_and_never_rows() {
        let failed = json!({ "settled": true, "read": "failed", "reading": { "unknown": true, "reason": "unreadable: denied" } });
        let refused = record_of(&failed).unwrap_err().to_string();
        assert!(refused.contains("unreadable: denied"), "{refused}");
        // Devin's native reader, on a store whose schema it does not know: an error naming
        // SQLite's own words, never a record of no rows; a session the store has no row of yet
        // is absent (round 2).
        let devin = json!({ "settled": true, "read": "failed", "reading": { "unknown": true, "reason": "unreadable: no such column: id" } });
        let refused = record_of(&devin).unwrap_err().to_string();
        assert!(refused.contains("no such column: id"), "{refused}");
        let no_row = json!({ "settled": true, "read": "absent", "reading": { "unknown": true, "reason": "unreadable: missing Devin session" } });
        assert_eq!(record_of(&no_row).unwrap(), None);
        let unsaid = json!({ "settled": true, "reading": { "unknown": true, "reason": "x" } });
        assert!(record_of(&unsaid).is_err());
    }
}
