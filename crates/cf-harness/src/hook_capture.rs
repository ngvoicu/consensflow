//! `cf hook capture <file> <event>`: what each of a launch's hooks runs, where a harness's hooks
//! are given no more than a record to write (agy's, T-1861). A harness sends the hook the
//! event's payload on its input; this writes it down, one line of JSON a call, in the launch's
//! events file, which is the window's record (the harness's record reader), and says nothing: agy reads a
//! hook's output, and a failing hook would stop its harness (`cf hook` exits 0 whatever happens).
//!
//! Before the line, the hook makes agy's working folder again where it went with an earlier
//! launch ([`mend`], T-2585, T-2606): a person's line or a board message first fires an event
//! (`SessionStart` or `PreInvocation`), and agy waits for its hooks before it calls the model, so
//! the folder is there before any command of the turn runs.

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use serde_json::{json, Value};

use crate::contract::LaunchId;

/// How much of a payload is kept: a hook is not a transcript.
const MOST_BYTES: u64 = 4 * 1024 * 1024;

/// The line the hook writes for `event` and its `payload` (parsed where it is JSON, kept as text
/// where it is not).
pub(crate) fn line(event: &str, payload: &str) -> String {
    let payload = serde_json::from_str::<Value>(payload.trim())
        .unwrap_or_else(|_| Value::String(payload.to_owned()));
    json!({ "event": event, "payload": payload }).to_string()
}

/// Writes down the event the hook was called for. Nothing is said back; a file that cannot be
/// written is no failure of the hook.
pub fn event_hook(
    input: &mut dyn Read,
    file: Option<&Path>,
    event: Option<&str>,
) -> Option<String> {
    let (file, event) = (file?, event?);
    let mut payload = String::new();
    input.take(MOST_BYTES).read_to_string(&mut payload).ok();
    // Only into its launch's own folder as it is, and never through a link: a hook that runs
    // late, after its window closed and its folder went, writes and makes nothing (T-2617), and
    // a folder or an events file that is a link is no launch's (T-2628, 9).
    if !own_launch_folder(file) {
        return None;
    }
    mend(file, &payload);
    let written = OpenOptions::new().create(true).append(true).open(file);
    if let Ok(mut written) = written {
        // One write for the whole line, so that two hooks at once never interleave.
        let _ = written.write_all(format!("{}\n", line(event, &payload)).as_bytes());
    }
    None
}

/// agy's working folder made again where it went with an earlier launch (T-2585), for an event
/// whose payload has a `cwd`, before the line is written. The launches' folder is the events
/// file's own grandparent (`<config root>/integrations/agy/<launch>/events.jsonl`), so the hook
/// asks no environment. Never the hook's own launch's folder: that one is there while its window
/// is, and one made again between a close and this would be a launch forgotten made again
/// (T-2628, 9).
fn mend(file: &Path, payload: &str) {
    let Ok(payload) = serde_json::from_str::<Value>(payload.trim()) else {
        return;
    };
    let Some(cwd) = payload.get("cwd").and_then(Value::as_str) else {
        return;
    };
    let Some(launches) = file.parent().and_then(Path::parent) else {
        return;
    };
    let own = file
        .parent()
        .and_then(Path::file_name)
        .map(|own| own.to_string_lossy().into_owned());
    mend_working_folder(launches, Path::new(cwd), cfg!(windows), own.as_deref());
}

/// Whether `file`, an events file, is in a launch's folder that is a folder and no link, and is
/// itself no link nor anything but a file where it is there.
fn own_launch_folder(file: &Path) -> bool {
    let folder = file
        .parent()
        .is_some_and(|folder| fs::symlink_metadata(folder).is_ok_and(|found| found.is_dir()));
    let events = match fs::symlink_metadata(file) {
        Ok(found) => found.file_type().is_file(),
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    };
    folder && events
}

/// The name of a launch's own folder that agy works in (`integrations/agy/<launch>/role`).
const ROLE_FOLDER: &str = "role";

/// The last two parts of the agy launches' folder.
const LAUNCHES: [&str; 2] = ["integrations", "agy"];

/// One part of a path as it is compared: on Windows, whose file names do not tell case, in
/// lower case.
fn part(component: Component<'_>, windows: bool) -> String {
    let text = component.as_os_str().to_string_lossy();
    if windows {
        text.to_lowercase()
    } else {
        text.into_owned()
    }
}

/// The launch `cwd` is the role folder of, where it is, part by part, exactly
/// `<launches>/<a launch id>/role`, `launches` spelled as given or by its real path.
fn launch_of_role(launches: &Path, cwd: &Path, windows: bool) -> Option<LaunchId> {
    let parts: Vec<Component<'_>> = cwd.components().collect();
    let spellings = [
        Some(launches.to_path_buf()),
        fs::canonicalize(launches).ok(),
    ];
    spellings.into_iter().flatten().find_map(|base| {
        let base: Vec<Component<'_>> = base.components().collect();
        if parts.len() != base.len() + 2
            || !base
                .iter()
                .zip(&parts)
                .all(|(a, b)| part(*a, windows) == part(*b, windows))
        {
            return None;
        }
        let (Component::Normal(launch), Component::Normal(role)) =
            (parts[base.len()], parts[base.len() + 1])
        else {
            return None;
        };
        let role_named = if windows {
            role.to_string_lossy().eq_ignore_ascii_case(ROLE_FOLDER)
        } else {
            role == ROLE_FOLDER
        };
        role_named
            .then(|| LaunchId::new(launch.to_str()?))
            .flatten()
    })
}

/// Whether `launches` is a folder named `integrations/agy`, the agy launches' folder of
/// ConsensFlow's home.
fn named_launches(launches: &Path, windows: bool) -> bool {
    let parts: Vec<Component<'_>> = launches.components().collect();
    parts.len() > LAUNCHES.len()
        && parts[parts.len() - LAUNCHES.len()..]
            .iter()
            .zip(LAUNCHES)
            .all(|(found, named)| part(*found, windows) == named)
}

/// Makes one folder, owner-only, where nothing is: never a level above it, and never through a
/// link. Whether the folder is there now.
fn make_one(folder: &Path) -> bool {
    match fs::symlink_metadata(folder) {
        Ok(found) => return found.is_dir(),
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return false,
        Err(_) => {}
    }
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    #[cfg(not(unix))]
    let _ = &mut builder;
    builder.create(folder).is_ok()
}

/// A resumed conversation keeps for life the working folder it was made in, which is the role
/// folder of the launch that made it (agy sorts its folders and works in the first), and that
/// folder goes with its window: where `cwd` is, part by part, a launch's role folder under the
/// agy launches' folder `launches` and it is gone, it is made again, empty and owner-only, so
/// that agy's commands run. No other path is ever made: the launches' folder is never made, the
/// launch's own only where it is gone, and nothing through a link (T-2585).
fn mend_working_folder(
    launches: &Path,
    cwd: &Path,
    windows: bool,
    own: Option<&str>,
) -> Option<PathBuf> {
    if !named_launches(launches, windows) {
        return None;
    }
    let launch = launch_of_role(launches, cwd, windows)?;
    if own.is_some_and(|own| own.eq_ignore_ascii_case(launch.as_str())) {
        return None;
    }
    if !launches.is_dir() {
        return None;
    }
    let folder = launches.join(launch.as_str());
    let role = folder.join(ROLE_FOLDER);
    if fs::symlink_metadata(&role).is_ok() {
        return None;
    }
    (make_one(&folder) && make_one(&role)).then_some(role)
}

#[cfg(test)]
mod tests;
