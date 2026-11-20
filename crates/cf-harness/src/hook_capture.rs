//! `cf hook capture <file> <event>`: what each of a launch's hooks runs, where a harness's hooks
//! are given no more than a record to write (agy's, T-1861). A harness sends the hook the
//! event's payload on its input; this writes it down, one line of JSON a call, in the launch's
//! events file, which is the window's record (the harness's record reader), and says nothing: agy reads a
//! hook's output, and a failing hook would stop its harness (`cf hook` exits 0 whatever happens).

use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::path::Path;

use serde_json::{json, Value};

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
    let written = OpenOptions::new().create(true).append(true).open(file);
    if let Ok(mut written) = written {
        // One write for the whole line, so that two hooks at once never interleave.
        let _ = written.write_all(format!("{}\n", line(event, &payload)).as_bytes());
    }
    None
}

#[cfg(test)]
mod tests;
