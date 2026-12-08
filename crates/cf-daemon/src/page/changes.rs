//! `changes.list` and `changes.file` (leads step 24b; the step's contract, sections 1.5 and
//! 1.6): what a task's or a feature's copy changed, a page of files at a time, and one file's
//! diff a part at a time. They read git in one copy, take no turn and write nothing, so they
//! wake no dispatcher. Every outcome the page acts on (binary, too large, cut, files left out)
//! is a field of the answer; a refusal is words.

use serde_json::Value;

use super::body::{merged, Body, Fields, Said};
use super::Page;

/// How a path the page did not send as one is refused, in the engine's words for a bad one.
const NOT_A_PATH: &str = "path is a file's path inside the copy, as a page of changes named it";

/// `changes.list`: `{ project, task, after?, whole? }`, answered `{ against, files, next?, total,
/// carriedHidden?, unlisted?, countsUnread? }`.
pub(super) async fn list(page: &Page, body: Body<'_>) -> Result<Fields, Said> {
    let project = body.whole("project")?;
    let task = body.whole("task")?;
    let after = match body.get("after") {
        None | Some(Value::Null) => None,
        Some(Value::String(after)) => Some(after.clone()),
        Some(other) => {
            return Err(Said(format!(
                "after is the last path of the page before, not {other}"
            )))
        }
    };
    let changed = page
        .engine
        .changes_list(project, task, after, whole(body))
        .await?;
    merged(changed)
}

/// `changes.file`: `{ project, task, path, from?, whole? }`, answered `{ against, stamp, text?,
/// from, next?, cut?, binary?, tooLarge? }`.
pub(super) async fn file(page: &Page, body: Body<'_>) -> Result<Fields, Said> {
    let project = body.whole("project")?;
    let task = body.whole("task")?;
    let Some(Value::String(path)) = body.get("path") else {
        return Err(Said::from(NOT_A_PATH));
    };
    let from = match body.get("from") {
        None | Some(Value::Null) => 0,
        Some(from) => from
            .as_u64()
            .ok_or_else(|| Said::from("from is a character of the diff, a whole number"))?,
    };
    let part = page
        .engine
        .changes_file(project, task, path.clone(), from, whole(body))
        .await?;
    merged(part)
}

/// Whether the page asked a feature's whole change: `true` alone says so.
fn whole(body: Body<'_>) -> bool {
    body.get("whole") == Some(&Value::Bool(true))
}
