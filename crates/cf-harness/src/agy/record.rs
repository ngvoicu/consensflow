//! agy's record of a conversation: `transcript_full.jsonl`, in the conversation's brain folder
//! (`~/.gemini/antigravity-cli/brain/<conversation>/.system_generated/logs/`), one JSON line a
//! step, and the events of ConsensFlow's hooks (`Stop`) that agy's own end of a turn is read from.
//! Read from agy 1.5.13 on gpt-oss-120b-medium (T-1861; `tests/fixtures/agy/live`):
//!
//! - `USER_INPUT` (`source: USER_EXPLICIT`): the user's message, its words inside
//!   `<USER_REQUEST>…</USER_REQUEST>`, followed by metadata (the local time, a note of a setting
//!   changed) that is no one's words ([`Role::User`], the request alone);
//! - `PLANNER_RESPONSE` (`source: MODEL`): the model's step: `content` is its words
//!   ([`Role::Assistant`]) and `tool_calls` the calls it makes, each `{name, args}`;
//! - `GENERIC` (`source: MODEL`): a tool's result, which the model answers next;
//! - `ERROR_MESSAGE` (`source: SYSTEM`): `error` holds agy's words. An Escape writes
//!   `The stream was interrupted. Please continue the task you were working on.`: the turn is
//!   over and stopped, no failure. Any other error (one of agy's own retries, a refusal) is a turn still
//!   at work: only agy's Stop with the error as the turn's last step fails it, in its words (and a
//!   cut stream's last failed model step with no notice after it, with no Stop).
//!
//! **Only agy's own word decides a turn** (T-1906; the screen decides nothing):
//!
//! - **A turn begins** with a user's message. The *opening exchange* of conversations made before
//!   3.0.7-alpha.25, the constant prompt earlier builds opened every window on
//!   ([`OPENING_OF_EARLIER_BUILDS`]) and agy's reply to it, is no task's turn: the record holds
//!   none of its items, so its reply is never a result and never proves a delivery. A window
//!   opens on no prompt now (T-2606).
//! - **A turn ends** only on agy's Stop hook for the message that began it, or on an interruption
//!   Escape step the record itself writes. A later turn's own Stop (a person's line typed while
//!   the turn was at work; agy runs one turn at a time) ends it with no result. A model step with words and no call, a thinking
//!   step, a progress sentence or a tool step never ends it. Stops are matched to turns by the
//!   words of the message (`lastUserInput`): the n-th turn of one message is over once n Stops
//!   named it.
//! - **The result** is the turn's last assistant message: a step that makes a call is a tool
//!   item, and the words beside it are progress, held in no item; a step said again is one step,
//!   as it was said last, and one that says no words any more has none. A finished step with no
//!   words that answers a tool's result is a message all the same: the turn ended with none.
//! - **The hooks on disk speak only for the turns they saw begin** (T-2585): a resumed
//!   conversation's earlier launches took their Stops with their folders. A resumed launch writes
//!   down where it began, the first line of its events file (a mark, [`super::install::Resumed`]:
//!   one more than the largest step its transcript held); a turn whose message is before the
//!   largest mark of the conversation on disk is history: over, with no answer complete, never
//!   ended with no result, never counted when Stops are matched to turns (T-2606). Where no launch
//!   on disk marked the conversation, every invocation event carries `initialNumSteps`, one more
//!   than the step of the message it answers, and history is before the smallest of them, less
//!   one.
//!
//! **Not seen** (no run could make it): a refusal for quota, and what a step looks like while it
//! streams: a quota refusal is read as any other error, a failure with agy's words and no quota.
//! A Stop that never comes leaves the turn in flight.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cf_base::env::Env;
use cf_base::home::config_root;
use serde_json::{json, Value};

use crate::contract::delivery_of;
use crate::shared::paths::home;
use crate::shared::record::cache::Look;
use crate::shared::record::calls::LastCall;
use crate::shared::record::followed::{Answer, Followed, Parser, TranscriptReader};
use crate::shared::record::jsonl::Stop;
use crate::shared::record::reading::{null_record, Item, Record, Role, SentAfterTask, Settlement};

/// What ConsensFlow opened an agy window on before 3.0.7-alpha.25: conversations made then
/// hold it for life, and no item of it is read.
const OPENING_OF_EARLIER_BUILDS: &str =
    "This window was opened by ConsensFlow. Reply with exactly the word: ready";

/// One more than the largest step the transcript of `session` holds; none where it cannot be
/// read. Asks the disk: a launch asks it off the engine's thread.
pub(crate) fn steps_kept(env: &Env, session: &str) -> Option<u64> {
    let text = std::fs::read_to_string(transcript(session, env).ok()??).ok()?;
    text.lines()
        .enumerate()
        .filter_map(|(index, line)| {
            let step = serde_json::from_str::<Value>(line).ok()?;
            step.is_object().then(|| {
                step.get("step_index")
                    .and_then(Value::as_u64)
                    .unwrap_or(index as u64)
            })
        })
        .max()
        .map(|largest| largest + 1)
}

/// Whether agy kept a transcript of conversation `session` ([`transcript`]). One that holds
/// white space alone is none: a window resumed on it would have no step to mark where it began
/// (T-2617, T-2628).
pub(crate) fn transcript_kept(env: &Env, session: &str) -> Result<bool, String> {
    let Some(file) = transcript(session, env)? else {
        return Ok(false);
    };
    let Ok(mut file) = std::fs::File::open(file) else {
        return Ok(false);
    };
    let mut chunk = [0_u8; 8192];
    loop {
        match std::io::Read::read(&mut file, &mut chunk) {
            Ok(0) | Err(_) => return Ok(false),
            Ok(read) => {
                if chunk[..read].iter().any(|byte| !byte.is_ascii_whitespace()) {
                    return Ok(true);
                }
            }
        }
    }
}

/// The words an Escape leaves as an error step.
const INTERRUPTED: &str = "The stream was interrupted";

/// Where agy keeps conversation `session`'s transcript under `home` ([`transcript_at`] looks at
/// it part by part).
#[cfg(test)]
pub(crate) fn transcript_in(home: &Path, session: &str) -> PathBuf {
    home.join(".gemini/antigravity-cli/brain")
        .join(session)
        .join(".system_generated/logs/transcript_full.jsonl")
}

/// The home agy keeps its folders in, as agy finds it: on Windows its profile (`USERPROFILE`
/// alone, `HOME` is ignored there: seen on zeewin2, T-2523), elsewhere `HOME` (T-2524, 5: the
/// kit's guard looks at one root and the fallback must read the same).
pub(crate) fn agy_home(env: &Env) -> Result<String, String> {
    if env.on_windows() {
        if let Some(profile) = env.os("USERPROFILE") {
            return Ok(profile.to_string_lossy().into_owned());
        }
    }
    home(env)
}

/// The transcript of `session`, where agy keeps it under the home `env` names and nowhere else
/// ([`transcript_at`]): a window runs on the daemon's own home (the adapter launches agy with
/// the daemon's environment, and the kit gives the daemon the home it keeps for agy), so a path a
/// hook names is never opened (T-2628, 7 and 8). One that cannot be looked at is an error.
fn transcript(session: &str, env: &Env) -> Result<Option<PathBuf>, String> {
    match transcript_at(Path::new(&agy_home(env)?), session) {
        TranscriptAt::Kept(file) => Ok(Some(file)),
        TranscriptAt::Gone | TranscriptAt::Refused => Ok(None),
        TranscriptAt::Unknown(error) => Err(error),
    }
}

/// What agy's folder of the home holds of a conversation's transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TranscriptAt {
    /// A file, reached through no link from `.gemini` down.
    Kept(PathBuf),
    /// None there: a part of the way is not found.
    Gone,
    /// None to read, though not known gone: a part of the way is a link or not what it should
    /// be, or the conversation's id is no single plain name. Nothing is opened through it, and
    /// nothing kept of the conversation goes for it.
    Refused,
    /// A part of the way could not be looked at (no permission, a failing disk): nothing is known.
    Unknown(String),
}

/// The transcript of conversation `session` under `home`
/// (`.gemini/antigravity-cli/brain/<session>/.system_generated/logs/transcript_full.jsonl`), each
/// part looked at as it is, never through a link.
pub(crate) fn transcript_at(home: &Path, session: &str) -> TranscriptAt {
    let plain = !session.is_empty()
        && session != "."
        && session != ".."
        && !session.contains(['/', '\\', '\0', ':']);
    if !plain {
        return TranscriptAt::Refused;
    }
    let parts = [
        ".gemini",
        "antigravity-cli",
        "brain",
        session,
        ".system_generated",
        "logs",
        "transcript_full.jsonl",
    ];
    let mut at = home.to_path_buf();
    for (place, part) in parts.iter().enumerate() {
        at.push(part);
        let last = place == parts.len() - 1;
        match std::fs::symlink_metadata(&at) {
            Ok(found) => {
                let kind = found.file_type();
                let fits = if last { kind.is_file() } else { kind.is_dir() };
                if !fits {
                    return TranscriptAt::Refused;
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return TranscriptAt::Gone
            }
            Err(error) => return TranscriptAt::Unknown(format!("{}: {error}", at.display())),
        }
    }
    TranscriptAt::Kept(at)
}

/// Where a resumed launch began, as its events file's first line says (`install::resumed_line`):
/// the conversation, one more than the largest step its transcript held, and when the mark was
/// written (none in marks of earlier builds); and the launch whose events file holds it, still
/// there or kept.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Mark {
    conversation: String,
    steps: u64,
    at: u64,
    launch: String,
    live: bool,
}

/// The mark `event` is, where it is one. It has no payload: no reader of the hooks' word takes
/// it for agy's.
fn mark_of(event: &Value, launch: &str, live: bool) -> Option<Mark> {
    if event.get("event").and_then(Value::as_str) != Some(RESUMED) {
        return None;
    }
    let resumed = event.get("resumed")?;
    Some(Mark {
        conversation: resumed.get("conversation")?.as_str()?.to_owned(),
        steps: resumed.get("steps")?.as_u64()?,
        at: resumed.get("at").and_then(Value::as_u64).unwrap_or(0),
        launch: launch.to_owned(),
        live,
    })
}

/// When the latest mark of `conversation` on disk, still there or kept, says it was written;
/// none where no launch marked it.
pub(crate) fn latest_mark_at(env: &Env, conversation: &str) -> Option<u64> {
    let (_, marks) = launch_events(env);
    marks
        .iter()
        .filter(|mark| mark.conversation == conversation)
        .map(|mark| mark.at)
        .max()
}

/// The name of a resumed launch's mark in its events file.
pub(crate) const RESUMED: &str = "Resumed";

/// The events of every launch's events file under `integrations/agy`, and of every launch whose
/// folder went, as they were kept ([`super::kept`]): the hooks' payloads and the marks of resumed
/// launches. A launch's events are told by its id and their line in its events file, kept or not;
/// each line is read on its own, and one torn or not JSON is passed over alone.
fn launch_events(env: &Env) -> (Vec<(String, Value, String)>, Vec<Mark>) {
    let Some(config) = config_root(env) else {
        return (Vec::new(), Vec::new());
    };
    let mut payloads = Vec::new();
    let mut marks = Vec::new();
    let mut take = |launch: &str, number: usize, event: &Value, live: bool| {
        if let Some(mark) = mark_of(event, launch, live) {
            marks.push(mark);
            return;
        }
        let name = event
            .get("event")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        if let Some(payload) = event.get("payload") {
            payloads.push((name, payload.clone(), format!("{launch}:{number}")));
        }
    };
    let mut live = BTreeSet::new();
    let launches = Path::new(&config).join("integrations").join("agy");
    for launch in std::fs::read_dir(launches).into_iter().flatten().flatten() {
        let Ok(events) = std::fs::read(launch.path().join("events.jsonl")) else {
            continue;
        };
        let launch_name = launch.file_name().to_string_lossy().into_owned();
        for (number, line) in super::kept::physical_lines(&events) {
            if let Ok(event) = serde_json::from_str::<Value>(line) {
                take(&launch_name, number, &event, true);
            }
        }
        live.insert(launch_name);
    }
    for kept in super::kept::read(env, &live) {
        for (number, event) in &kept.lines {
            take(&kept.launch, *number, event, false);
        }
    }
    (payloads, marks)
}

/// How a turn is told by its message: ConsensFlow's own header (the message id in the first line
/// of what it pastes, `[ConsensFlow m-12 · T-3 · …]`: the id, a space and a separator mark, which
/// is the header's own and which a Windows console carries as other ASCII), else the first line's
/// words, white space as one space. Never the whole text: a long paste agy trims, wraps or
/// re-ends with CRLF still matches by its first line. A line that merely begins
/// `[ConsensFlow m-12` and goes on in other words is no header: it is told by its words, and so
/// is no board message's turn nor its Stop (T-1929, 4).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Key {
    Header(i64),
    Words(String),
    /// What a kept Stop holds of a line's words ([`kept_key`]): the SHA-256 of them and how many
    /// characters they were, never the words.
    Digest {
        digest: String,
        chars: usize,
    },
}

fn key_of(text: &str) -> Key {
    let board = delivery_of(text).filter(|message| {
        text.find(HEADER_START).is_some_and(|at| {
            text[at + HEADER_START.len()..]
                .strip_prefix(&format!("{message} "))
                .and_then(|after| after.chars().next())
                .is_some_and(|separator| !separator.is_alphanumeric() && !separator.is_whitespace())
        })
    });
    match board {
        Some(message) => Key::Header(message),
        None => Key::Words(
            text.lines()
                .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
                .find(|line| !line.is_empty())
                .unwrap_or_default(),
        ),
    }
}

/// The key of the message `input` as a kept Stop holds it, in place of its words
/// ([`super::kept`]): its header's id, or the SHA-256 of its first line's words, whole, and how
/// many characters they are (T-2628, 5): no words of a person's line are kept.
pub(crate) fn kept_key(input: &str) -> Value {
    match key_of(input) {
        Key::Header(message) => json!({ "header": message }),
        Key::Words(words) => json!({
            "digest": words_digest(&words),
            "chars": words.chars().count(),
        }),
        Key::Digest { digest, chars } => json!({ "digest": digest, "chars": chars }),
    }
}

/// The SHA-256 of `words`, in hex.
fn words_digest(words: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(words.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The key of the message that began the turn an event's `payload` is of: its words, or the key
/// a kept event holds of them.
fn input_key(payload: &Value) -> Option<Key> {
    if let Some(input) = payload.get("lastUserInput").and_then(Value::as_str) {
        return Some(key_of(input));
    }
    let kept = payload.get(super::kept::KEY)?;
    if let Some(message) = kept.get("header").and_then(Value::as_i64) {
        return Some(Key::Header(message));
    }
    Some(Key::Digest {
        digest: kept.get("digest")?.as_str()?.to_owned(),
        chars: usize::try_from(kept.get("chars")?.as_u64()?).ok()?,
    })
}

/// The board message `text` is, by its header: the id its first line names, where that is
/// ConsensFlow's header ([`Key::Header`]).
pub(super) fn board_message(text: &str) -> Option<i64> {
    match key_of(text) {
        Key::Header(message) => Some(message),
        Key::Words(_) | Key::Digest { .. } => None,
    }
}

/// The header's marker, up to its id.
const HEADER_START: &str = "[ConsensFlow m-";

impl Key {
    /// Whether a Stop whose input is `stop` ended a turn that began with the message this key
    /// tells: the same header id, or a first line the Stop's copy is the beginning of (agy may
    /// cut a copy short, and never makes it longer).
    fn ended_by(&self, stop: &Key) -> bool {
        match (self, stop) {
            (Key::Header(a), Key::Header(b)) => a == b,
            (Key::Words(said), Key::Words(copy)) => !copy.is_empty() && said.starts_with(copy),
            // The same rule, the copy's words known by their digest: the line's first `chars`
            // characters are those words.
            (Key::Words(said), Key::Digest { digest, chars }) => {
                *chars > 0
                    && said.chars().count() >= *chars
                    && words_digest(&said.chars().take(*chars).collect::<String>()) == *digest
            }
            _ => false,
        }
    }

    /// Whether a Stop whose input is `stop` copies the whole of the first line this key tells,
    /// not only its beginning.
    fn is_whole(&self, stop: &Key) -> bool {
        match (self, stop) {
            (Key::Words(said), Key::Digest { chars, .. }) => {
                said.chars().count() == *chars && self.ended_by(stop)
            }
            _ => self == stop,
        }
    }
}

/// A Stop of agy's hook for a conversation: what began the turn it ended (none where its payload
/// says no input), and its own identity, the launch's folder and its line in the events file.
#[derive(Debug, Clone, PartialEq, Eq)]
struct StopSeen {
    key: Option<Key>,
    id: String,
}

/// What the hooks on disk say of conversation `session`: its Stops ([`stops`]) and the first
/// step they saw begin ([`seen_from`]).
fn hooks(session: &str, env: &Env) -> Hooks {
    let (payloads, marks) = launch_events(env);
    let marked = marked_from(&marks, session);
    let seen_from = match &marked {
        Some((steps, _)) => Some(*steps),
        None => seen_from(&payloads, session),
    };
    let mut stops = stops(payloads, session);
    // Where a mark decides, only the Stops of the launch that holds it speak: one an earlier
    // launch left on disk ended a turn of history, never one of this window's (T-2617).
    if let Some((_, owner)) = &marked {
        stops.retain(|stop| {
            stop.id
                .rsplit_once(':')
                .is_some_and(|(launch, _)| launch == *owner)
        });
    }
    Hooks { stops, seen_from }
}

/// The first step of conversation `session` the latest launch on disk began at: the largest
/// mark of it (T-2606), with the one launch that holds it. An earlier launch's turns are history,
/// though its folder is still on disk: a window speaks only for the turns that began in it. Of
/// marks at one step, a launch still on disk wins over a kept one, then the later written, then
/// the larger launch id: one launch alone speaks, never two together (T-2628, 6). None where no
/// launch marked it.
fn marked_from<'a>(marks: &'a [Mark], session: &str) -> Option<(u64, &'a str)> {
    marks
        .iter()
        .filter(|mark| mark.conversation == session)
        .max_by_key(|mark| (mark.steps, mark.live, mark.at, mark.launch.as_str()))
        .map(|mark| (mark.steps, mark.launch.as_str()))
}

/// What the hooks on disk say of one conversation.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Hooks {
    stops: Vec<StopSeen>,
    seen_from: Option<u64>,
}

/// The first step of conversation `session` that the hooks on disk saw begin: the smallest
/// `initialNumSteps` of its `PreInvocation` and `PostInvocation` events, less one (the step of
/// the user's message the invocation answers). A child agent's events (another conversation,
/// or one whose root is another) say nothing of it. None where no event carries a count: every
/// turn is then read (T-2585).
fn seen_from(payloads: &[(String, Value, String)], session: &str) -> Option<u64> {
    payloads
        .iter()
        .filter(|(name, payload, _)| {
            let event = payload
                .get("hookEventName")
                .and_then(Value::as_str)
                .unwrap_or(name);
            let root = payload
                .get("rootConversationId")
                .and_then(Value::as_str)
                .filter(|root| !root.is_empty());
            matches!(event, "PreInvocation" | "PostInvocation")
                && payload.get("conversationId").and_then(Value::as_str) == Some(session)
                && root.is_none_or(|root| root == session)
        })
        .filter_map(|(_, payload, _)| payload.get("initialNumSteps").and_then(Value::as_u64))
        .min()
        .map(|steps| steps.saturating_sub(1))
}

/// The Stops agy's hook wrote for conversation `session` that end a turn, in the order the hooks
/// wrote them. A Stop that says agy goes on (a continuation, or not fully idle) ends none.
fn stops(payloads: Vec<(String, Value, String)>, session: &str) -> Vec<StopSeen> {
    payloads
        .into_iter()
        .filter(|(name, payload, _)| {
            let event = payload.get("hookEventName").and_then(Value::as_str);
            (name == "Stop" || event == Some("Stop"))
                && payload.get("conversationId").and_then(Value::as_str) == Some(session)
                && payload.get("continuationActive") != Some(&Value::Bool(true))
                && payload.get("fullyIdle") != Some(&Value::Bool(false))
        })
        .map(|(_, payload, id)| StopSeen {
            key: input_key(&payload),
            id,
        })
        .collect()
}

/// The reader of conversation `session`.
pub fn reader(session: &str, env: &Env) -> Box<dyn Look + Send> {
    let locating = session.to_owned();
    let located = env.clone();
    let (named, hooked) = (session.to_owned(), env.clone());
    Box::new(TranscriptReader::new(
        Followed::new(
            Box::new(move || transcript(&locating, &located)),
            Box::new(move |_: &Path| Log::new(&named, &hooked)),
        ),
        format!("agy transcript for {session}"),
    ))
}

/// What a step of the transcript says, as it was said last.
enum Step {
    /// A message of the user's: its request.
    User(String),
    /// A step of the model's: its words, how many calls it makes (the last of them), and whether
    /// it is done.
    Model {
        words: String,
        calls: usize,
        call: Option<Arc<LastCall>>,
        done: bool,
        /// What agy says failed the step (`status: ERROR`), where it did.
        failed: Option<String>,
    },
    /// A tool's result.
    Result(String),
    /// An error step: agy's words.
    Error(String),
}

/// A step and when the transcript says it was written.
struct Said {
    step: Step,
    done: bool,
    at: Option<Value>,
}

struct Log {
    session: String,
    env: Env,
    /// The steps by their place in the transcript, each as it was said last.
    steps: BTreeMap<u64, Said>,
    /// The messages agy's Stop ended ([`stops`]), and the first step the hooks saw begin.
    hooks: Hooks,
}

impl Log {
    fn new(session: &str, env: &Env) -> Self {
        Self {
            session: session.to_owned(),
            env: env.clone(),
            steps: BTreeMap::new(),
            hooks: hooks(session, env),
        }
    }
}

/// The words of a user's message: what is inside `<USER_REQUEST>`, else the whole content.
fn request(content: &str) -> &str {
    let inner = content
        .split_once("<USER_REQUEST>")
        .map_or(content, |(_, rest)| rest);
    inner
        .split_once("</USER_REQUEST>")
        .map_or(inner, |(words, _)| words)
        .trim()
}

fn call(calls: &[Value]) -> Option<Arc<LastCall>> {
    let call = calls.last()?;
    let name = call.get("name").and_then(Value::as_str).unwrap_or_default();
    let mut last = LastCall {
        tool: name.to_owned(),
        command: None,
        target: None,
    };
    let args = call.get("args");
    let arg = |key: &str| args?.get(key)?.as_str().map(str::to_owned);
    last.command = arg("CommandLine");
    last.target = arg("AbsolutePath").or_else(|| arg("TargetFile"));
    Some(Arc::new(last))
}

impl Parser for Log {
    fn visit(&mut self, step: Value, index: usize) -> Result<(), Stop> {
        if !step.is_object() {
            return Err(Stop::Failed(null_record(index)));
        }
        let text = |key: &str| step.get(key).and_then(Value::as_str).unwrap_or_default();
        let done = text("status") == "DONE";
        let place = step
            .get("step_index")
            .and_then(Value::as_u64)
            .unwrap_or(index as u64);
        let kind = match text("type") {
            "USER_INPUT" => Step::User(request(text("content")).to_owned()),
            "PLANNER_RESPONSE" => {
                let calls = step
                    .get("tool_calls")
                    .and_then(Value::as_array)
                    .map_or(&[][..], Vec::as_slice);
                Step::Model {
                    words: text("content").to_owned(),
                    calls: calls.len(),
                    call: call(calls),
                    done,
                    failed: (text("status") == "ERROR" && !text("error").is_empty())
                        .then(|| text("error").to_owned()),
                }
            }
            "ERROR_MESSAGE" => Step::Error(
                if text("error").is_empty() {
                    text("content")
                } else {
                    text("error")
                }
                .to_owned(),
            ),
            // A tool's result: the model answers it next.
            _ => Step::Result(text("content").to_owned()),
        };
        // A step the transcript says again (as it goes on, then done) is the one step, as said
        // last.
        self.steps.insert(
            place,
            Said {
                step: kind,
                done,
                at: step.get("created_at").cloned(),
            },
        );
        Ok(())
    }

    /// A look is a new one where agy's hooks wrote a Stop since the last, though no step came.
    fn looked(&mut self, _now_ms: i64) -> bool {
        let now = hooks(&self.session, &self.env);
        if now == self.hooks {
            return false;
        }
        self.hooks = now;
        true
    }
}

impl Answer for Log {
    fn result(&self) -> Result<Record, String> {
        if self.steps.is_empty() {
            return Err("empty agy transcript".to_owned());
        }
        let opening = key_of(OPENING_OF_EARLIER_BUILDS);
        let stops = &self.hooks.stops;
        // A turn whose message is before the first step the hooks on disk saw begin is history:
        // its Stops went with an earlier launch's folder (T-2585).
        let history = |place: u64| self.hooks.seen_from.is_some_and(|from| place < from);
        let mut items: Vec<Item> = Vec::new();
        // The turns of the record, each begun by a user's message.
        let mut turns: Vec<Turn> = Vec::new();
        for (place, said) in &self.steps {
            let id = format!("step-{place}");
            if let Step::User(words) = &said.step {
                let key = key_of(words);
                let past = history(*place);
                let in_opening = key == opening;
                let mut turn = Turn::begun(key, in_opening, items.len());
                turn.history = past;
                turns.push(turn);
                if !in_opening {
                    items.push(item(said, Role::User, words, id, said.done));
                }
                continue;
            }
            if turns.is_empty() {
                let mut turn = Turn::begun(Key::Words(String::new()), false, 0);
                turn.history = history(*place);
                turns.push(turn);
            }
            let Some(turn) = turns.last_mut() else {
                continue;
            };
            match &said.step {
                Step::User(_) => {}
                Step::Model {
                    words,
                    calls,
                    call,
                    done,
                    failed,
                } => {
                    turn.last_error.clone_from(failed);
                    if *calls > 0 {
                        turn.last_call.clone_from(call);
                        // The call is a tool item: it cuts the words before it from the answer
                        // that follows its result. The words beside it are progress: no item.
                        if !turn.opening {
                            items.push(item(said, Role::Tool, "", format!("{id}-call"), true));
                        }
                    } else if !turn.opening {
                        // Words are the model's answer. So is a finished step with none that
                        // answers a tool's result: agy ends a turn so (T-2495), and the engine
                        // says a turn with no words in its own.
                        let answers_a_result = *done
                            && failed.is_none()
                            && items.last().is_some_and(|last| last.role == Role::Tool);
                        if !words.trim().is_empty() || answers_a_result {
                            items.push(item(said, Role::Assistant, words, id, *done));
                        }
                    }
                }
                Step::Result(words) => {
                    turn.last_error = None;
                    if !turn.opening {
                        items.push(item(said, Role::Tool, words, id, said.done));
                    }
                }
                // An Escape's step is the turn's own end. Any other error step (one of agy's own
                // retries, `API error (attempt N)`, a refusal) is a turn still at work: only
                // agy's Stop after it, with it the turn's last step, fails the turn (N35).
                Step::Error(words) if words.contains(INTERRUPTED) => {
                    turn.cut = Some(Cut::Interrupted);
                }
                Step::Error(words) => turn.last_error = Some(words.clone()),
            }
        }
        // A failed model step is one of agy's own retries where a notice of it follows (agy
        // writes the step, then `API error (attempt N)`); the last step of the record, with no
        // notice after it, is agy's end: the turn fails in its words (T-1939).
        if let Some((
            _,
            Said {
                step:
                    Step::Model {
                        failed: Some(words),
                        ..
                    },
                ..
            },
        )) = self.steps.last_key_value()
        {
            if let Some(turn) = turns.last_mut() {
                turn.cut.get_or_insert(Cut::Failed(words.clone()));
            }
        }
        // Where each turn's items end: a turn's items are those from where it began to where the
        // next began.
        let ends: Vec<usize> = turns
            .iter()
            .skip(1)
            .map(|turn| turn.from)
            .chain([items.len()])
            .collect();
        let ended_by = ends_of(&turns, stops);
        for (at, turn) in turns.iter_mut().enumerate() {
            turn.settle(&items[turn.from..ends[at]], ended_by[at]);
        }
        // agy runs one turn at a time: a later turn that ended on its own Stop means the task's
        // turn, still not over, is (a person's line typed while it was at work). It ends with no
        // result, and the engine tells the chief (T-1989, 22).
        let mut ended_without_result = Vec::new();
        if let Some(task) = turns
            .iter()
            .rposition(|turn| matches!(turn.key, Key::Header(_)))
        {
            if !turns[task].ended() {
                if let Key::Header(message) = turns[task].key {
                    if turns[task + 1..].iter().any(|turn| turn.stopped) {
                        turns[task].abandoned = true;
                        ended_without_result.push(message);
                    }
                }
            }
        }
        // The turn of the task is the latest that began with a board message (by its header);
        // what comes after it in the record, a person's typing, is none of the task's and is
        // left out of what the engine reads, so that it can neither end the task's turn, give it
        // words to answer with, nor complete its progress (T-1929, 4 and 5).
        let task = turns
            .iter()
            .rposition(|turn| matches!(turn.key, Key::Header(_)));
        let last = turns.len() - 1;
        let focus = task.unwrap_or(last);
        let kept = ends[focus];
        // The result is the last assistant message of a turn that ended on its own Stop: nothing
        // of a turn stopped by Escape or by an error, nor of one not over, and progress before a
        // later step is never it.
        for (at, turn) in turns.iter().enumerate() {
            let own = &mut items[turn.from..ends[at]];
            let mut later_assistant = false;
            let last_item = own.len().checked_sub(1);
            for (place, item) in own.iter_mut().enumerate().rev() {
                if item.role == Role::Assistant {
                    item.commentary = later_assistant;
                    item.complete = item.complete && turn.stopped && Some(place) == last_item;
                    later_assistant = true;
                }
            }
        }
        // A Stop that no message of the record is tied to, or that names none: agy said a turn
        // ended and ConsensFlow cannot tell which. The turn stays in flight (nothing is
        // guessed); the engine tells the chief once for each (`Lines::unmatched_stops`).
        let over = turns[last].ended() && task.is_none_or(|task| turns[task].ended());
        let unmatched = if over {
            Vec::new()
        } else {
            stops
                .iter()
                .filter(|stop| {
                    stop.key
                        .as_ref()
                        .is_none_or(|key| !turns.iter().any(|turn| turn.key.ended_by(key)))
                })
                .map(|stop| stop.id.clone())
                .collect()
        };
        // What the window was given after the task's turn is left out, but that it was given is
        // kept: a send empties the input box, which is what the engine reads of it.
        let sent_after_task = items[kept..]
            .iter()
            .filter(|item| item.role == Role::User)
            .map(|item| SentAfterTask {
                id: Arc::clone(&item.id),
                text: Arc::clone(&item.text),
            })
            .collect();
        items.truncate(kept);
        let at = &turns[focus];
        let mut record = Record::new();
        record.lines.sent_after_task = sent_after_task;
        record.lines.unmatched_stops = unmatched;
        record.lines.ended_without_result = ended_without_result;
        record.items = items;
        record.last_call = turns[..=focus]
            .iter()
            .rev()
            .find_map(|turn| turn.last_call.clone());
        record.aborted = matches!(at.cut, Some(Cut::Interrupted));
        if let Some(Cut::Failed(words)) = &at.cut {
            record.failed = true;
            record.failure = Some(words.clone());
        }
        record.in_flight = !over;
        record.settlement = if over {
            Settlement::Settled
        } else {
            Settlement::InFlight
        };
        Ok(record)
    }
}

/// The Stop each turn of `turns` ends on, where one does: each Stop ends one turn at most, and
/// the turns take them in order, the n-th turn of a message the n-th Stop that names it. A Stop
/// that copies a turn's first line whole goes to it before one it is only the beginning of
/// (agy may cut a copy short): a Stop of `fix foo` ends the turn of `fix foo`, never also a later
/// one of `fix foo bar`. A turn of history takes none.
fn ends_of(turns: &[Turn], stops: &[StopSeen]) -> Vec<bool> {
    let mut used = vec![false; stops.len()];
    let mut ended = vec![false; turns.len()];
    for whole in [true, false] {
        for (at, turn) in turns.iter().enumerate() {
            if turn.history || ended[at] {
                continue;
            }
            let found = stops.iter().enumerate().position(|(place, stop)| {
                !used[place]
                    && stop.key.as_ref().is_some_and(|key| {
                        if whole {
                            turn.key.is_whole(key)
                        } else {
                            turn.key.ended_by(key)
                        }
                    })
            });
            if let Some(place) = found {
                used[place] = true;
                ended[at] = true;
            }
        }
    }
    ended
}

fn item(said: &Said, role: Role, words: &str, id: String, complete: bool) -> Item {
    Item {
        id: Arc::from(id),
        role,
        text: Arc::from(words),
        complete,
        at: said.at.clone(),
        commentary: false,
        compaction: false,
        synthetic: false,
        detail: None,
    }
}

/// How agy's own record cut a turn.
#[derive(Clone, PartialEq)]
enum Cut {
    Interrupted,
    Failed(String),
}

/// One turn of the record: begun by a user's message, its items from `from` on, and how it
/// ended.
struct Turn {
    key: Key,
    /// The opening exchange of a conversation made before 3.0.7-alpha.25
    /// ([`OPENING_OF_EARLIER_BUILDS`] and agy's reply): no item of it is kept.
    opening: bool,
    from: usize,
    last_call: Option<Arc<LastCall>>,
    cut: Option<Cut>,
    /// What agy said in the error step the turn's last step is, where it is one.
    last_error: Option<String>,
    /// Ended on agy's own Stop, with the turn's words all written.
    stopped: bool,
    /// Over because a later turn ended on its own Stop (agy runs one turn at a time), with no
    /// result of its own.
    abandoned: bool,
    /// Begun before the first step the hooks on disk saw: over, with no answer complete, and
    /// tied to no Stop.
    history: bool,
}

impl Turn {
    fn begun(key: Key, opening: bool, from: usize) -> Self {
        Self {
            key,
            opening,
            from,
            last_call: None,
            cut: None,
            last_error: None,
            stopped: false,
            abandoned: false,
            history: false,
        }
    }

    /// Ended on agy's word, given the items it left and whether a Stop is its own ([`ends_of`]):
    /// its Stop, which comes after the last of its steps. A Stop that comes before the record's
    /// last step of the turn (a tool's result with no answer to it yet) ends it no more than the
    /// step does: the record is behind.
    fn settle(&mut self, items: &[Item], has_stop: bool) {
        if self.history {
            return;
        }
        // A tool's result with no answer to it yet is a record running behind; an error after it
        // is the turn's last step, and the Stop ends it.
        let behind =
            self.last_error.is_none() && items.last().is_some_and(|item| item.role == Role::Tool);
        let stopped = has_stop && !behind && self.cut.is_none();
        match &self.last_error {
            // Its Stop came with an error the last step: the turn failed in agy's words.
            Some(words) if stopped => self.cut = Some(Cut::Failed(words.clone())),
            _ => self.stopped = stopped,
        }
    }

    /// Whether agy's own word ended it: a Stop, or the record's interruption or error.
    fn ended(&self) -> bool {
        self.history || self.stopped || self.abandoned || self.cut.is_some()
    }
}

#[cfg(test)]
mod tests;
