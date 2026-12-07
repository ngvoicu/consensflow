//! What ConsensFlow keeps of an agy launch whose folder goes (m-22656, T-2624): the lines of its
//! hooks' events that say where its turns began and ended, in `integrations/agy-kept/<launch>.jsonl`,
//! where no close and no start's sweep reaches.
//!
//! agy's transcript has no end of a turn of its own: only its Stop hook says one ended, in the
//! launch's `events.jsonl`, and that file goes with the launch's folder, at its window's close
//! and at every start. A conversation's record read when its window opens again (a Resume, a
//! chief's reopening) had none of its Stops, and read a turn that ended as one the close cut.
//! So the removal keeps, for each launch, its `Resumed` mark and its `Stop`, `PreInvocation` and
//! `PostInvocation` events, each cut to what the reader reads of it (no tool's words, no
//! message's body past its first line) and under its line's number in the events file, so that a
//! Stop's identity (`<launch>:<line>`) is the one it had. The reader reads them beside the
//! launches' own ([`super::record`]).
//!
//! A kept file goes once a later launch of its conversation wrote its mark ([`forget_marked`]):
//! the mark makes every turn before it history. And at a start, where agy keeps no transcript of
//! any conversation it names any more ([`forget_gone`]). A launch with no such line keeps no file.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use cf_base::env::Env;
use cf_base::file::{is_missing, write_file, FileError};
use cf_base::home::config_root;
use serde_json::{json, Map, Value};

use super::record::{agy_home, kept_key, transcript_in, RESUMED};
use crate::contract::LaunchId;
use crate::shared::record::find::entries;

/// The folder under `integrations` an agy launch's turns are kept in: beside agy's own, which
/// holds launches' folders and nothing else.
pub(crate) const FOLDER: &str = "agy-kept";

/// What a kept file is named by: its launch's id and this.
const KIND: &str = ".jsonl";

/// The events whose lines are kept: those that say where a turn began and ended.
const KEPT_EVENTS: [&str; 3] = ["Stop", "PreInvocation", "PostInvocation"];

/// What of a kept event's payload the reader reads.
const KEPT_FIELDS: [&str; 7] = [
    "conversationId",
    "rootConversationId",
    "transcriptPath",
    "hookEventName",
    "initialNumSteps",
    "fullyIdle",
    "continuationActive",
];

/// The kept-files folder of the ConsensFlow folder `home`.
pub(crate) fn folder_in(home: &Path) -> PathBuf {
    home.join("integrations").join(FOLDER)
}

/// The kept-files folder of the ConsensFlow folder `env` names, where it names one.
fn folder_of(env: &Env) -> Option<PathBuf> {
    config_root(env).map(|root| folder_in(Path::new(&root)))
}

/// Keeps what the launch folder `launch`, named `name`, says of its turns, in `kept`: written
/// whole (a start that stops halfway leaves no file half written), owner-only, never through a
/// link. A launch with no such line keeps nothing, and a file kept of it before goes.
pub(crate) fn keep(launch: &Path, name: &str, kept: &Path) -> io::Result<()> {
    let file = kept.join(format!("{name}{KIND}"));
    let events = match fs::read_to_string(launch.join("events.jsonl")) {
        Ok(events) => events,
        Err(error) if is_missing(&error) => String::new(),
        Err(error) => return Err(error),
    };
    let lines: Vec<String> = events
        .lines()
        .enumerate()
        .filter_map(|(number, line)| kept_line(number, line))
        .collect();
    if lines.is_empty() {
        return remove_file(&file);
    }
    make_kept_folder(kept)?;
    let failed = |failed: FileError| io::Error::other(failed.to_string());
    let partial = kept.join(format!("{name}{KIND}.partial"));
    let mut said = lines.join("\n");
    said.push('\n');
    write_file(&partial, said.as_bytes(), 0o600).map_err(failed)?;
    fs::rename(&partial, &file)
}

/// The kept form of line `number` of an events file, where it is one to keep: a `Resumed` mark as
/// it is, or a turn's event with its payload cut to the reader's fields and the message that
/// began the turn as its key.
fn kept_line(number: usize, line: &str) -> Option<String> {
    let event = serde_json::from_str::<Value>(line).ok()?;
    let name = event.get("event").and_then(Value::as_str)?;
    if name == RESUMED {
        let resumed = event.get("resumed")?;
        return Some(json!({"line": number, "event": RESUMED, "resumed": resumed}).to_string());
    }
    let payload = event.get("payload")?.as_object()?;
    let hook = payload
        .get("hookEventName")
        .and_then(Value::as_str)
        .unwrap_or(name);
    if !KEPT_EVENTS.contains(&hook) {
        return None;
    }
    let mut kept = Map::new();
    for field in KEPT_FIELDS {
        if let Some(value) = payload.get(field) {
            kept.insert(field.to_owned(), value.clone());
        }
    }
    if let Some(input) = payload.get("lastUserInput").and_then(Value::as_str) {
        kept.insert(KEY.to_owned(), kept_key(input));
    }
    Some(json!({"line": number, "event": name, "payload": kept}).to_string())
}

/// The field of a kept payload that holds the key of the message that began its turn, in place
/// of the message's words (`lastUserInput`).
pub(crate) const KEY: &str = "keptKey";

/// The kept folder, made owner-only where it is not; refused where something else is there, a
/// link included.
fn make_kept_folder(kept: &Path) -> io::Result<()> {
    match fs::symlink_metadata(kept) {
        Ok(found) if found.is_dir() => Ok(()),
        Ok(_) => Err(io::Error::other(format!(
            "{} is not a folder of ConsensFlow's",
            kept.display()
        ))),
        Err(error) if is_missing(&error) => {
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
            #[cfg(not(unix))]
            let _ = &mut builder;
            builder.create(kept)
        }
        Err(error) => Err(error),
    }
}

fn remove_file(file: &Path) -> io::Result<()> {
    match fs::remove_file(file) {
        Err(error) if !is_missing(&error) => Err(error),
        _ => Ok(()),
    }
}

/// One kept launch: its id, and its lines, each with its number in the launch's events file.
pub(crate) struct KeptLaunch {
    pub(crate) launch: String,
    pub(crate) lines: Vec<(usize, Value)>,
}

/// Every launch kept under the ConsensFlow folder `env` names, but those in `live` (launches
/// whose own events file is still there, which says it all). A file whose name is no launch's,
/// or a line torn or not written so, is passed over.
pub(crate) fn read(env: &Env, live: &BTreeSet<String>) -> Vec<KeptLaunch> {
    let Some(kept) = folder_of(env) else {
        return Vec::new();
    };
    kept_files(&kept)
        .into_iter()
        .filter(|(launch, _)| !live.contains(launch))
        .filter_map(|(launch, file)| {
            let text = fs::read_to_string(file).ok()?;
            let lines = text
                .lines()
                .filter_map(|line| {
                    let value = serde_json::from_str::<Value>(line).ok()?;
                    let number = usize::try_from(value.get("line")?.as_u64()?).ok()?;
                    Some((number, value))
                })
                .collect();
            Some(KeptLaunch { launch, lines })
        })
        .collect()
}

/// The kept files in `kept`, by their launch's id: a file not named by one is none, nor one that
/// is not a file (a link included).
fn kept_files(kept: &Path) -> Vec<(String, PathBuf)> {
    let Ok(found) = entries(kept) else {
        return Vec::new();
    };
    found
        .into_iter()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let launch = name.strip_suffix(KIND)?;
            LaunchId::new(launch)?;
            Some((launch.to_owned(), entry.path()))
        })
        .collect()
}

/// The conversations a kept file's `lines` name, each with the transcripts its events said it
/// is in.
fn named(lines: &[(usize, Value)]) -> Vec<(String, Vec<String>)> {
    let mut conversations: Vec<(String, Vec<String>)> = Vec::new();
    let mut name = |conversation: &str, transcript: Option<&str>| {
        let at = match conversations.iter().position(|(c, _)| c == conversation) {
            Some(at) => at,
            None => {
                conversations.push((conversation.to_owned(), Vec::new()));
                conversations.len() - 1
            }
        };
        if let Some(transcript) = transcript {
            conversations[at].1.push(transcript.to_owned());
        }
    };
    for (_, line) in lines {
        if let Some(conversation) = line
            .get("resumed")
            .and_then(|resumed| resumed.get("conversation"))
            .and_then(Value::as_str)
        {
            name(conversation, None);
        }
        let Some(payload) = line.get("payload") else {
            continue;
        };
        let transcript = payload.get("transcriptPath").and_then(Value::as_str);
        for field in ["conversationId", "rootConversationId"] {
            if let Some(conversation) = payload
                .get(field)
                .and_then(Value::as_str)
                .filter(|c| !c.is_empty())
            {
                name(
                    conversation,
                    transcript.filter(|_| field == "conversationId"),
                );
            }
        }
    }
    conversations
}

/// A later launch of `conversation` wrote its mark: every kept launch that names it alone goes,
/// its turns history now. One that names another conversation too stays for that one.
pub(crate) fn forget_marked(env: &Env, conversation: &str) {
    for launch in read(env, &BTreeSet::new()) {
        let named = named(&launch.lines);
        if !named.is_empty() && named.iter().all(|(c, _)| c == conversation) {
            forget(env, &launch.launch);
        }
    }
}

/// At a start: every kept launch none of whose conversations agy keeps a transcript of any more
/// goes (where its events said it is, or where agy keeps it under the home `env` names), and so
/// does one that names none.
pub fn forget_gone(env: &Env) {
    let home = agy_home(env).ok();
    for launch in read(env, &BTreeSet::new()) {
        let kept = named(&launch.lines).iter().any(|(conversation, said)| {
            said.iter().any(|path| Path::new(path).is_file())
                || home
                    .as_ref()
                    .is_some_and(|home| transcript_in(Path::new(home), conversation).is_file())
        });
        if !kept {
            forget(env, &launch.launch);
        }
    }
}

fn forget(env: &Env, launch: &str) {
    if let Some(kept) = folder_of(env) {
        let _ = remove_file(&kept.join(format!("{launch}{KIND}")));
    }
}

#[cfg(test)]
mod tests;
