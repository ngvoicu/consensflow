//! What ConsensFlow keeps of an agy launch whose folder goes (m-22656, T-2624): the lines of its
//! hooks' events that say where its turns began and ended, in `integrations/agy-kept/<launch>.jsonl`,
//! where no close and no start's sweep reaches.
//!
//! agy's transcript has no end of a turn of its own: only its Stop hook says one ended, in the
//! launch's `events.jsonl`, and that file goes with the launch's folder, at its window's close
//! and at every start. A conversation's record read when its window opens again (a Resume, a
//! chief's reopening) had none of its Stops, and read a turn that ended as one the close cut.
//! So the removal keeps, for each launch, what the reader reads of its lines and nothing more
//! (T-2628, 8), each under its line's number in the events file, so that a Stop's identity
//! (`<launch>:<line>`) is the one it had:
//!
//! - a `Resumed` mark: its conversation, its step, and when it was written;
//! - a `PreInvocation` or `PostInvocation`: its conversation and its step count;
//! - a `Stop` that ends a turn: its conversation and the key of the message that began the turn,
//!   a board message's id or the SHA-256 of a person's line ([`super::record::kept_key`]), never
//!   the words.
//!
//! The reader reads them beside the launches' own ([`super::record`]). A kept file goes once a
//! later launch of its conversation wrote its mark ([`forget_marked`]): the mark makes every turn
//! before it history. And at a start, where agy's folder of the home is known to hold no
//! transcript of any conversation it names any more ([`forget_gone`]).
//!
//! Every operation on the folder first looks at `integrations` and `agy-kept` as they are: a link
//! or anything but a folder there is refused, never gone through (T-2628, 1). A file is written
//! under a name of its own, made new and owner-only, then put in place. Lines are read one by one
//! from the bytes: one torn or not UTF-8 is passed over alone (T-2628, 3).

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use cf_base::env::Env;
use cf_base::file::is_missing;
use cf_base::home::config_root;
use serde_json::{json, Map, Value};

use super::record::{agy_home, kept_key, transcript_at, TranscriptAt, RESUMED};
use crate::contract::LaunchId;
use crate::shared::record::find::entries;

/// The folder under `integrations` an agy launch's turns are kept in: beside agy's own, which
/// holds launches' folders and nothing else.
pub(crate) const FOLDER: &str = "agy-kept";

/// What a kept file is named by: its launch's id and this.
const KIND: &str = ".jsonl";

/// What a file being written ends in, until it is put in place.
const PARTIAL: &str = ".partial";

/// The field of a kept Stop that holds the key of the message that began its turn, in place of
/// the message's words (`lastUserInput`).
pub(crate) const KEY: &str = "keptKey";

/// The lines of `bytes`, each with its number (from 0) as the file has it: split at each line
/// feed, a carriage return before it taken off, and each read as UTF-8 on its own. A line that is
/// not is passed over, and no other with it.
pub(crate) fn physical_lines(bytes: &[u8]) -> impl Iterator<Item = (usize, &str)> {
    bytes
        .split(|byte| *byte == b'\n')
        .enumerate()
        .filter_map(|(number, line)| {
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            std::str::from_utf8(line).ok().map(|text| (number, text))
        })
}

/// What a path is, looked at as it is: a folder, something else (a link included), or nothing.
enum Found {
    Folder,
    Other,
    Nothing,
}

fn found(path: &Path) -> io::Result<Found> {
    match fs::symlink_metadata(path) {
        Ok(found) if found.file_type().is_dir() => Ok(Found::Folder),
        Ok(_) => Ok(Found::Other),
        Err(error) if is_missing(&error) => Ok(Found::Nothing),
        Err(error) => Err(error),
    }
}

fn refused(path: &Path) -> io::Error {
    io::Error::other(format!(
        "{} is not a folder of ConsensFlow's (a link, or not a folder)",
        path.display()
    ))
}

/// The kept folder of the ConsensFlow folder `home`, where `integrations` and it are folders of
/// their own, never links: none where it is not there (made, owner-only, where `make` says);
/// refused where something else is.
fn kept_folder(home: &Path, make: bool) -> io::Result<Option<PathBuf>> {
    let integrations = home.join("integrations");
    match found(&integrations)? {
        Found::Folder => {}
        Found::Other => return Err(refused(&integrations)),
        Found::Nothing => return Ok(None),
    }
    let kept = integrations.join(FOLDER);
    match found(&kept)? {
        Found::Folder => return Ok(Some(kept)),
        Found::Other => return Err(refused(&kept)),
        Found::Nothing if !make => return Ok(None),
        Found::Nothing => {}
    }
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    #[cfg(not(unix))]
    let _ = &mut builder;
    match builder.create(&kept) {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err(error),
        _ => {}
    }
    match found(&kept)? {
        Found::Folder => Ok(Some(kept)),
        _ => Err(refused(&kept)),
    }
}

/// The kept folder of the ConsensFlow folder `env` names, where it is there and is one.
fn kept_folder_of(env: &Env) -> Option<PathBuf> {
    let root = config_root(env)?;
    kept_folder(Path::new(&root), false).ok().flatten()
}

/// Keeps what the launch folder `launch`, named `name`, says of its turns, in the kept folder of
/// the ConsensFlow folder `home`. A launch folder with no events file says nothing (forgotten
/// twice, or only the working folder its hook made again): what was kept of it stays. One whose
/// events hold no line to keep keeps no file, and a file kept of it before goes.
pub(crate) fn keep(launch: &Path, name: &str, home: &Path) -> io::Result<()> {
    if LaunchId::new(name).is_none() {
        return Err(io::Error::other(format!("{name} is no launch's id")));
    }
    let events = match fs::read(launch.join("events.jsonl")) {
        Ok(events) => events,
        Err(error) if is_missing(&error) => return Ok(()),
        Err(error) => return Err(error),
    };
    let lines: Vec<String> = physical_lines(&events)
        .filter_map(|(number, line)| kept_line(number, line))
        .collect();
    let file_name = format!("{name}{KIND}");
    if lines.is_empty() {
        return match kept_folder(home, false)? {
            Some(kept) => remove_file(&kept.join(file_name)),
            None => Ok(()),
        };
    }
    let kept = kept_folder(home, true)?.ok_or_else(|| refused(&home.join("integrations")))?;
    let mut said = lines.join("\n");
    said.push('\n');
    put_in_place(&kept, &file_name, said.as_bytes())
}

/// How many files this process began to write: with its id, a name no other write has.
static WRITES: AtomicU64 = AtomicU64::new(0);

/// Writes `bytes` as `name` in the folder `kept`: under a name of its own, made new and
/// owner-only as it is made, then put in place, never where a link or anything but a file is.
/// What it wrote goes where it is not put in place.
fn put_in_place(kept: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let partial = kept.join(format!(
        "{name}.{}.{}{PARTIAL}",
        std::process::id(),
        WRITES.fetch_add(1, Ordering::Relaxed)
    ));
    put_in_place_through(&kept.join(name), &partial, bytes)
}

/// [`put_in_place`] as `file`, written first as `partial`.
fn put_in_place_through(file: &Path, partial: &Path, bytes: &[u8]) -> io::Result<()> {
    let not_a_file = |file: &Path| -> io::Result<()> {
        match fs::symlink_metadata(file) {
            Ok(found) if !found.file_type().is_file() => Err(refused(file)),
            Err(error) if !is_missing(&error) => Err(error),
            _ => Ok(()),
        }
    };
    not_a_file(file)?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    // Made new here, or not at all: a file that was there under the name is never this write's,
    // and stays.
    let mut opened = options.open(partial)?;
    let written = (|| {
        opened.write_all(bytes)?;
        opened.sync_all()?;
        drop(opened);
        not_a_file(file)?;
        fs::rename(partial, file)
    })();
    if written.is_err() {
        let _ = fs::remove_file(partial);
    }
    written
}

/// The kept form of line `number` of an events file, where it is one to keep ([`self`]).
fn kept_line(number: usize, line: &str) -> Option<String> {
    let event = serde_json::from_str::<Value>(line).ok()?;
    let name = event.get("event").and_then(Value::as_str)?;
    if name == RESUMED {
        let resumed = event.get("resumed")?;
        let mut kept = Map::new();
        kept.insert(
            "conversation".to_owned(),
            json!(resumed.get("conversation")?.as_str()?),
        );
        kept.insert("steps".to_owned(), json!(resumed.get("steps")?.as_u64()?));
        if let Some(at) = resumed.get("at").and_then(Value::as_u64) {
            kept.insert("at".to_owned(), json!(at));
        }
        return Some(json!({"line": number, "event": RESUMED, "resumed": kept}).to_string());
    }
    let payload = event.get("payload")?;
    let hook = payload
        .get("hookEventName")
        .and_then(Value::as_str)
        .unwrap_or(name);
    let conversation = payload.get("conversationId")?.as_str()?;
    let kept = match hook {
        // A child agent's invocation (its root another conversation) is none of this
        // conversation's: kept without its root, it would read as one of its own and set where
        // its history ends ([`super::record`]'s `seen_from`).
        "PreInvocation" | "PostInvocation"
            if payload
                .get("rootConversationId")
                .and_then(Value::as_str)
                .is_some_and(|root| !root.is_empty() && root != conversation) =>
        {
            return None
        }
        "PreInvocation" | "PostInvocation" => json!({
            "conversationId": conversation,
            "initialNumSteps": payload.get("initialNumSteps")?.as_u64()?,
        }),
        "Stop" => {
            // A Stop that says agy goes on ends no turn: nothing of it is read.
            if payload.get("continuationActive") == Some(&Value::Bool(true))
                || payload.get("fullyIdle") == Some(&Value::Bool(false))
            {
                return None;
            }
            let mut kept = Map::new();
            kept.insert("conversationId".to_owned(), json!(conversation));
            if let Some(input) = payload.get("lastUserInput").and_then(Value::as_str) {
                kept.insert(KEY.to_owned(), kept_key(input));
            }
            Value::Object(kept)
        }
        _ => return None,
    };
    Some(json!({"line": number, "event": hook, "payload": kept}).to_string())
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
    let Some(kept) = kept_folder_of(env) else {
        return Vec::new();
    };
    kept_files(&kept)
        .into_iter()
        .filter(|(launch, _)| !live.contains(launch))
        .filter_map(|(launch, file)| {
            let bytes = fs::read(file).ok()?;
            let lines = physical_lines(&bytes)
                .filter_map(|(_, line)| {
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

/// The conversations a kept file's `lines` name.
fn named(lines: &[(usize, Value)]) -> BTreeSet<String> {
    lines
        .iter()
        .filter_map(|(_, line)| {
            line.get("resumed")
                .and_then(|resumed| resumed.get("conversation"))
                .or_else(|| line.get("payload")?.get("conversationId"))
                .and_then(Value::as_str)
                .filter(|conversation| !conversation.is_empty())
                .map(str::to_owned)
        })
        .collect()
}

/// A later launch of `conversation` wrote its mark: every kept launch that names it alone goes,
/// its turns history now. One that names another conversation too stays for that one.
pub(crate) fn forget_marked(env: &Env, conversation: &str) {
    for launch in read(env, &BTreeSet::new()) {
        let named = named(&launch.lines);
        if !named.is_empty() && named.iter().all(|c| c == conversation) {
            forget(env, &launch.launch);
        }
    }
}

/// At a start: what a save cut short left goes, and so does every kept launch whose
/// conversations agy's folder of the home `env` names is known to hold no transcript of any more
/// (a part of the way not found). One whose transcript could not be looked at (no permission, a
/// failing disk, a link or something else on the way, a name that is no plain one) stays, and so
/// does one that names no conversation, and every one where the home is not known.
pub fn forget_gone(env: &Env) {
    let Some(kept) = kept_folder_of(env) else {
        return;
    };
    for entry in entries(&kept).unwrap_or_default() {
        let partial = entry.file_name().to_string_lossy().ends_with(PARTIAL);
        if partial && entry.file_type().is_ok_and(|kind| kind.is_file()) {
            let _ = fs::remove_file(entry.path());
        }
    }
    let Ok(home) = agy_home(env) else {
        return;
    };
    for launch in read(env, &BTreeSet::new()) {
        // A file that names no conversation is known of none: it stays.
        let named = named(&launch.lines);
        let gone = !named.is_empty()
            && named.iter().all(|conversation| {
                transcript_at(Path::new(&home), conversation) == TranscriptAt::Gone
            });
        if gone {
            forget(env, &launch.launch);
        }
    }
}

fn forget(env: &Env, launch: &str) {
    if let Some(kept) = kept_folder_of(env) {
        let _ = remove_file(&kept.join(format!("{launch}{KIND}")));
    }
}

#[cfg(test)]
mod tests;
