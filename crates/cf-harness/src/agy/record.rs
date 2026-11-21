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
//!   over and stopped, no failure. Any other error fails the turn in its own words.
//!
//! **Only agy's own word decides a turn** (T-1906; the screen decides nothing):
//!
//! - **A turn begins** with a user's message. The window's *opening exchange*, the constant
//!   prompt it is opened on (`-i`, [`AGY_OPENING`]) and agy's reply to it, is no task's turn: the
//!   record holds none of its items, so its reply is never a result and never proves a delivery.
//! - **A turn ends** only on agy's Stop hook for the message that began it, or on an interruption
//!   or error step the record itself writes. A model step with words and no call, a thinking
//!   step, a progress sentence or a tool step never ends it. Stops are matched to turns by the
//!   words of the message (`lastUserInput`): the n-th turn of one message is over once n Stops
//!   named it.
//! - **The result** is the turn's last assistant message: a step that makes a call is a tool
//!   item, and the words beside it are progress, held in no item; a step said again is one step,
//!   as it was said last, and one that says no words any more has none.
//!
//! **Not seen** (no run could make it): a refusal for quota, and what a step looks like while it
//! streams: a quota refusal is read as any other error, a failure with agy's words and no quota.
//! A Stop that never comes leaves the turn in flight.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cf_base::env::Env;
use cf_base::home::config_root;
use serde_json::Value;

use crate::contract::delivery_of;
use crate::shared::paths::home;
use crate::shared::record::cache::Look;
use crate::shared::record::calls::LastCall;
use crate::shared::record::followed::{Answer, Followed, Parser, TranscriptReader};
use crate::shared::record::jsonl::Stop;
use crate::shared::record::reading::{null_record, Item, Record, Role, Settlement};
use crate::shared::window_args::AGY_OPENING;

/// The words an Escape leaves as an error step.
const INTERRUPTED: &str = "The stream was interrupted";

/// Where agy keeps conversation `session`'s transcript under `home`.
pub(crate) fn transcript_in(home: &Path, session: &str) -> PathBuf {
    home.join(".gemini/antigravity-cli/brain")
        .join(session)
        .join(".system_generated/logs/transcript_full.jsonl")
}

/// The transcript of `session`: where a hook of one of ConsensFlow's launches said it is
/// (`transcriptPath` of an event naming the conversation, in the launch's events file under
/// `integrations/agy`), else where agy keeps it under the home `env` names. The hook's word comes
/// first because the home a window runs on need not be the one the daemon reads (the kit's runs).
fn transcript(session: &str, env: &Env) -> Result<Option<PathBuf>, String> {
    if let Some(said) = said_by_hooks(session, env) {
        return Ok(Some(said));
    }
    let file = transcript_in(Path::new(&home(env)?), session);
    Ok(file.is_file().then_some(file))
}

/// The events of every launch of ConsensFlow's agy windows, each as the payload it carries: the
/// hooks write one JSON line an event, in each launch's folder under `integrations/agy`.
fn hook_payloads(env: &Env) -> Vec<(String, Value)> {
    let Some(config) = config_root(env) else {
        return Vec::new();
    };
    let launches = Path::new(&config).join("integrations").join("agy");
    let Ok(launches) = std::fs::read_dir(launches) else {
        return Vec::new();
    };
    let mut payloads = Vec::new();
    for launch in launches.flatten() {
        let Ok(events) = std::fs::read_to_string(launch.path().join("events.jsonl")) else {
            continue;
        };
        for line in events.lines() {
            let Ok(event) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            let name = event
                .get("event")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            if let Some(payload) = event.get("payload") {
                payloads.push((name, payload.clone()));
            }
        }
    }
    payloads
}

/// The transcript a launch's events name for `session`, where it is a file.
fn said_by_hooks(session: &str, env: &Env) -> Option<PathBuf> {
    hook_payloads(env).into_iter().find_map(|(_, payload)| {
        let named = payload.get("conversationId").and_then(Value::as_str)?;
        let path = payload.get("transcriptPath").and_then(Value::as_str)?;
        (named == session && Path::new(path).is_file()).then(|| PathBuf::from(path))
    })
}

/// How a turn is told by its message: ConsensFlow's own header line (the message id it puts in
/// the first line of what it pastes), else the first line's words, white space as one space. Never
/// the whole text: a long paste agy trims, wraps, re-ends with CRLF or truncates still matches by
/// its first line (T-1906, round 2).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Key {
    Header(i64),
    Words(String),
}

fn key_of(text: &str) -> Key {
    match delivery_of(text) {
        Some(message) => Key::Header(message),
        None => Key::Words(
            text.lines()
                .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
                .find(|line| !line.is_empty())
                .unwrap_or_default(),
        ),
    }
}

impl Key {
    /// Whether two keys name one message: the same header id, or first lines one of which begins
    /// the other (a truncated copy).
    fn same(&self, other: &Key) -> bool {
        match (self, other) {
            (Key::Header(a), Key::Header(b)) => a == b,
            (Key::Words(a), Key::Words(b)) => {
                !a.is_empty()
                    && !b.is_empty()
                    && (a.starts_with(b.as_str()) || b.starts_with(a.as_str()))
            }
            _ => false,
        }
    }
}

/// The messages agy's Stop hook ended for conversation `session`, each by its key
/// ([`key_of`]), in the order the hooks wrote them. A Stop that says agy goes on (a continuation,
/// or not fully idle) ends no turn.
fn stops(session: &str, env: &Env) -> Vec<Key> {
    hook_payloads(env)
        .into_iter()
        .filter(|(name, payload)| {
            let event = payload.get("hookEventName").and_then(Value::as_str);
            (name == "Stop" || event == Some("Stop"))
                && payload.get("conversationId").and_then(Value::as_str) == Some(session)
                && payload.get("continuationActive") != Some(&Value::Bool(true))
                && payload.get("fullyIdle") != Some(&Value::Bool(false))
        })
        .filter_map(|(_, payload)| {
            payload
                .get("lastUserInput")
                .and_then(Value::as_str)
                .map(key_of)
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
    /// The messages agy's Stop ended ([`stops`]).
    stops: Vec<Key>,
}

impl Log {
    fn new(session: &str, env: &Env) -> Self {
        Self {
            session: session.to_owned(),
            env: env.clone(),
            steps: BTreeMap::new(),
            stops: stops(session, env),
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
        let now = stops(&self.session, &self.env);
        if now == self.stops {
            return false;
        }
        self.stops = now;
        true
    }
}

impl Answer for Log {
    fn result(&self) -> Result<Record, String> {
        if self.steps.is_empty() {
            return Err("empty agy transcript".to_owned());
        }
        let opening = key_of(AGY_OPENING);
        let mut items: Vec<Item> = Vec::new();
        let mut last_call = None;
        // The turn the latest step left, by the message that began it: how it stands, and how
        // many turns of that message there have been.
        let mut turn = Turn::Idle;
        let mut key = Key::Words(String::new());
        let mut asked: Vec<Key> = Vec::new();
        let mut in_opening = false;
        for (place, said) in &self.steps {
            let id = format!("step-{place}");
            let mut item = |role: Role, words: &str, id: String, complete: bool| {
                items.push(Item {
                    id: Arc::from(id),
                    role,
                    text: Arc::from(words),
                    complete,
                    at: said.at.clone(),
                    commentary: false,
                    compaction: false,
                    synthetic: false,
                    detail: None,
                });
            };
            match &said.step {
                Step::User(words) => {
                    key = key_of(words);
                    asked.push(key.clone());
                    in_opening = key.same(&opening);
                    if !in_opening {
                        item(Role::User, words, id, said.done);
                    }
                    turn = Turn::Open;
                }
                Step::Model {
                    words,
                    calls,
                    call,
                    done,
                } => {
                    turn = Turn::Open;
                    if *calls > 0 {
                        last_call.clone_from(call);
                        // The call is a tool item: it cuts the words before it from the answer
                        // that follows its result. The words beside it are progress: no item.
                        if !in_opening {
                            item(Role::Tool, "", format!("{id}-call"), true);
                        }
                    } else if !words.trim().is_empty() {
                        if !in_opening {
                            item(Role::Assistant, words, id, *done);
                        }
                        if *done {
                            turn = Turn::Answered;
                        }
                    }
                }
                Step::Result(words) => {
                    if !in_opening {
                        item(Role::Tool, words, id, said.done);
                    }
                    turn = Turn::Open;
                }
                Step::Error(words) => {
                    turn = if words.contains(INTERRUPTED) {
                        Turn::Interrupted
                    } else {
                        Turn::Failed(words.clone())
                    };
                }
            }
        }
        // A turn ends on agy's own word: a Stop for the n-th message of its words, or the record's
        // own interruption or error.
        let ended = match turn {
            Turn::Idle => None,
            Turn::Interrupted | Turn::Failed(_) => Some(true),
            Turn::Open | Turn::Answered => {
                let said = self
                    .stops
                    .iter()
                    .filter(|stopped| stopped.same(&key))
                    .count();
                let turns = asked.iter().filter(|turn| turn.same(&key)).count();
                Some(said >= turns.max(1))
            }
        };
        // The result is the turn's last assistant message: an earlier one of the turn is progress,
        // and while the turn is not over by agy's word, no message of it is a finished answer.
        let over = matches!(ended, Some(true)) || in_opening;
        let mut last_user = 0;
        for (at, item) in items.iter().enumerate() {
            if item.role == Role::User {
                last_user = at + 1;
            }
        }
        let mut later_assistant = false;
        for (at, item) in items.iter_mut().enumerate().rev() {
            match item.role {
                Role::User => later_assistant = false,
                Role::Assistant => {
                    item.commentary = later_assistant;
                    later_assistant = true;
                    item.complete = item.complete && (over || at < last_user);
                }
                _ => {}
            }
        }
        // A Stop that no message of the record is tied to, in a turn still open: agy said a turn
        // ended and ConsensFlow cannot tell which. The turn stays in flight (nothing is guessed);
        // the engine tells the chief once (`Lines::unmatched_stops`).
        let unmatched = if ended == Some(false) {
            self.stops
                .iter()
                .filter(|stopped| !asked.iter().any(|turn| turn.same(stopped)))
                .count()
        } else {
            0
        };
        let mut record = Record::new();
        record.lines.unmatched_stops = unmatched;
        record.items = items;
        record.last_call = last_call;
        record.aborted = turn == Turn::Interrupted;
        if let Turn::Failed(words) = &turn {
            record.failed = true;
            record.failure = Some(words.clone());
        }
        record.in_flight = ended == Some(false);
        record.settlement = match ended {
            Some(true) => Settlement::Settled,
            Some(false) => Settlement::InFlight,
            None => Settlement::Unknown,
        };
        Ok(record)
    }
}

/// How the latest step left the turn.
#[derive(PartialEq)]
enum Turn {
    Idle,
    /// A message, a call, a result or thinking, with the model's answer still to come.
    Open,
    /// The model said its words with no call: agy's Stop is still to come.
    Answered,
    Interrupted,
    Failed(String),
}

#[cfg(test)]
mod tests;
