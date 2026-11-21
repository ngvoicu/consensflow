//! agy's record of a conversation: `transcript_full.jsonl`, in the conversation's brain folder
//! (`~/.gemini/antigravity-cli/brain/<conversation>/.system_generated/logs/`), one JSON line a
//! step. Read from agy 1.5.13 on gpt-oss-120b-medium (T-1861; `tests/fixtures/agy/live`):
//!
//! - `USER_INPUT` (`source: USER_EXPLICIT`): the user's message, its words inside
//!   `<USER_REQUEST>…</USER_REQUEST>`, followed by metadata (the local time, a note of a setting
//!   changed) that is no one's words ([`Role::User`], the request alone);
//! - `PLANNER_RESPONSE` (`source: MODEL`): the model's step: `content` is its words
//!   ([`Role::Assistant`]) and `tool_calls` the calls it makes, each `{name, args}`; a step with
//!   calls is not an answer, the turn goes on with their results;
//! - `GENERIC` (`source: MODEL`): a tool's result, which the model answers next;
//! - `ERROR_MESSAGE` (`source: SYSTEM`): `error` holds agy's words. An Escape writes
//!   `The stream was interrupted. Please continue the task you were working on.`: the turn is
//!   over and stopped, no failure. Any other error fails the turn in its own words.
//!
//! The latest step decides. A turn is in flight after a user's message, a model step that made
//! calls, or a result; settled after a model step with no call, or an error step. A step whose
//! `status` is not `DONE` is under way. **Not seen** (no run could make it): a refusal for
//! quota, and what a step looks like while it streams: a quota refusal is read as any other
//! error, a failure with agy's words and no quota.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use cf_base::env::Env;
use cf_base::home::config_root;
use serde_json::Value;

use crate::shared::paths::home;
use crate::shared::record::cache::Look;
use crate::shared::record::calls::LastCall;
use crate::shared::record::followed::{Answer, Followed, Parser, TranscriptReader};
use crate::shared::record::jsonl::Stop;
use crate::shared::record::reading::{null_record, Item, Record, Role, Settlement};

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

/// The transcript a launch's events name for `session`, where it is a file.
fn said_by_hooks(session: &str, env: &Env) -> Option<PathBuf> {
    let launches = Path::new(&config_root(env)?)
        .join("integrations")
        .join("agy");
    for launch in std::fs::read_dir(launches).ok()?.flatten() {
        let Ok(events) = std::fs::read_to_string(launch.path().join("events.jsonl")) else {
            continue;
        };
        for line in events.lines() {
            let Ok(event) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            let Some(payload) = event.get("payload") else {
                continue;
            };
            let named = payload.get("conversationId").and_then(Value::as_str);
            let path = payload.get("transcriptPath").and_then(Value::as_str);
            if let (Some(named), Some(path)) = (named, path) {
                if named == session && Path::new(path).is_file() {
                    return Some(PathBuf::from(path));
                }
            }
        }
    }
    None
}

/// The reader of conversation `session`.
pub fn reader(session: &str, env: &Env) -> Box<dyn Look + Send> {
    let locating = session.to_owned();
    let located = env.clone();
    Box::new(TranscriptReader::new(
        Followed::new(
            Box::new(move || transcript(&locating, &located)),
            Box::new(|_: &Path| Log::default()),
        ),
        format!("agy transcript for {session}"),
    ))
}

/// How the latest step left the turn.
#[derive(Default, PartialEq)]
enum Turn {
    #[default]
    Idle,
    /// A message, a call or a result with the model's answer still to come.
    Open,
    /// The model answered with no call.
    Answered,
    Interrupted,
    Failed(String),
}

#[derive(Default)]
struct Log {
    steps: usize,
    items: Vec<Item>,
    turn: Turn,
    last_call: Option<Arc<LastCall>>,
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
        self.steps += 1;
        let text = |key: &str| step.get(key).and_then(Value::as_str).unwrap_or_default();
        let done = text("status") == "DONE";
        let at = step.get("created_at").cloned();
        let id = format!(
            "step-{}",
            step.get("step_index")
                .and_then(Value::as_u64)
                .unwrap_or(index as u64)
        );
        // A step the transcript says again (as it goes on, then done) is the one item, as said last.
        let mut item = |role: Role, words: &str, id: &str, complete: bool| {
            let said = Item {
                id: Arc::from(id),
                role,
                text: Arc::from(words),
                complete,
                at: at.clone(),
                commentary: false,
                compaction: false,
                synthetic: false,
                detail: None,
            };
            match self.items.iter_mut().find(|item| item.id == said.id) {
                Some(again) => *again = said,
                None => self.items.push(said),
            }
        };
        match text("type") {
            "USER_INPUT" => {
                item(Role::User, request(text("content")), &id, done);
                self.turn = Turn::Open;
            }
            "PLANNER_RESPONSE" => {
                let calls = step
                    .get("tool_calls")
                    .and_then(Value::as_array)
                    .map_or(&[][..], Vec::as_slice);
                // Words are visible ones: a content of blanks is thinking, not words.
                let words = !text("content").trim().is_empty();
                if words {
                    // Beside a call they are progress, never a finished message: only an
                    // answer with no call after it is complete (the task's result is the last
                    // complete assistant message).
                    item(
                        Role::Assistant,
                        text("content"),
                        &id,
                        done && calls.is_empty(),
                    );
                }
                if calls.is_empty() {
                    // Thinking alone (no visible words, no call) is a step on the way.
                    self.turn = if done && words {
                        Turn::Answered
                    } else {
                        Turn::Open
                    };
                } else {
                    self.last_call = call(calls);
                    self.turn = Turn::Open;
                    // The call is a tool item: it cuts the words before it (a progress
                    // sentence) from the answer that follows its result.
                    item(Role::Tool, "", &format!("{id}-call"), true);
                }
            }
            "ERROR_MESSAGE" => {
                let said = if text("error").is_empty() {
                    text("content")
                } else {
                    text("error")
                };
                self.turn = if said.contains(INTERRUPTED) {
                    Turn::Interrupted
                } else {
                    Turn::Failed(said.to_owned())
                };
            }
            // A tool's result: the model answers it next.
            _ => {
                item(Role::Tool, text("content"), &id, done);
                self.turn = Turn::Open;
            }
        }
        Ok(())
    }
}

impl Answer for Log {
    fn result(&self) -> Result<Record, String> {
        if self.steps == 0 {
            return Err("empty agy transcript".to_owned());
        }
        let mut record = Record::new();
        record.items.clone_from(&self.items);
        record.last_call.clone_from(&self.last_call);
        record.in_flight = self.turn == Turn::Open;
        record.aborted = self.turn == Turn::Interrupted;
        if let Turn::Failed(words) = &self.turn {
            record.failed = true;
            record.failure = Some(words.clone());
        }
        record.settlement = if record.in_flight {
            Settlement::InFlight
        } else if self.turn == Turn::Idle {
            Settlement::Unknown
        } else {
            Settlement::Settled
        };
        Ok(record)
    }
}

#[cfg(test)]
mod tests;
