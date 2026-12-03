//! The windows the kit saw open, each with the name of its job where the pane host said one
//! (`pane.open`'s `job`, Windows only): what a reading of Windows' table asks, with the right to
//! ask only, to prove a process is a window's ([`super::with_jobs`]). The rig records each window
//! as the host answers its open; a window whose answer named no job is recorded too, so that
//! nothing under it is proved, and the kit says so.

use std::sync::{Mutex, PoisonError};

use super::Identity;

/// How many windows are kept: the oldest are let go, and a window let go is asked of no more (a
/// reading proves nothing under it, loudly, rather than something wrong).
const KEPT: usize = 4096;

/// The windows the kit saw open, oldest first: the window's process and its job's name.
static WINDOWS: Mutex<Vec<(Identity, Option<String>)>> = Mutex::new(Vec::new());

/// The window whose process is `root` opened, with the job its open named (none where it named
/// none): a reading of Windows' table asks that job whether it holds each process.
pub fn saw_window(root: Identity, job: Option<&str>) {
    let mut windows = WINDOWS.lock().unwrap_or_else(PoisonError::into_inner);
    if windows.iter().any(|(seen, _)| *seen == root) {
        return;
    }
    if windows.len() >= KEPT {
        windows.remove(0);
    }
    windows.push((root, job.map(str::to_owned)));
}

/// The windows the kit saw open, newest first.
#[cfg(windows)]
pub(super) fn seen() -> Vec<(Identity, Option<String>)> {
    let windows = WINDOWS.lock().unwrap_or_else(PoisonError::into_inner);
    windows.iter().rev().cloned().collect()
}
