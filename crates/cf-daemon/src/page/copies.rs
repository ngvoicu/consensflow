//! A project's kept copies, as the page reads and removes them in Project settings (leads step
//! 24a, `[LEAD-38]`; copy-per-task's CPT-08 and CPT-11): `copies.list` reads the ledger alone,
//! with no git; `copy.look` asks git of one copy; `copy.remove` removes one, unforced; and
//! `project.build_folders` names the folders freed in a cancelled task's copy. A refusal reaches
//! the page as words only, so every outcome it acts on is a field of an answer. None of these is
//! an agent's: no route and no `cf` command reaches them.

use serde_json::Value;

use super::body::{merged, one, Body, Fields, Said};
use super::Page;

/// `copies.list`: `{ project, after? }`, answered `{ copies, next?, total }`: the project's copies
/// that have a folder named and are not removed, oldest first, 200 a page, `after` the last id of
/// the page before. Read only, and no git.
pub(super) async fn list(page: &Page, body: Body<'_>) -> Result<Fields, Said> {
    let project = body.whole("project")?;
    let after = match body.get("after") {
        None | Some(Value::Null) => None,
        Some(_) => Some(body.whole("after")?),
    };
    let page = page.ledger.borrow().kept_copies(project, after)?;
    merged(page)
}

/// `copy.look`: `{ project, copy }`, answered `{ look }`: what git says of the copy now, and
/// every refusal its Remove would give. Read only: it wakes no dispatcher.
pub(super) async fn look(page: &Page, body: Body<'_>) -> Result<Fields, Said> {
    let project = body.whole("project")?;
    let copy = body.whole("copy")?;
    let look = page.engine.copy_look(project, copy).await?;
    one("look", look)
}

/// `copy.remove`: `{ project, copy }`, answered `{ copy, gone?, left? }`, the copy with
/// `removedAt` set. There is no force: a body that holds a `force` field, whatever its value, is
/// refused before anything is read.
pub(super) async fn remove(page: &Page, body: Body<'_>) -> Result<Fields, Said> {
    if body.get("force").is_some() {
        return Err(Said::from(
            "copy.remove takes no force: ConsensFlow removes a copy only where git does unforced",
        ));
    }
    let project = body.whole("project")?;
    let copy = body.whole("copy")?;
    let removed = page.engine.copy_remove(project, copy).await?;
    merged(removed)
}

/// `project.build_folders`: `{ project, folders }`, answered `{ project }`: the folders, a list of
/// strings, each a folder inside the project, `[]` none. Refused whole, with nothing written.
pub(super) async fn build_folders(page: &Page, body: Body<'_>) -> Result<Fields, Said> {
    let folders = folders_given(body.get("folders"))?;
    let project = page
        .ledger
        .borrow_mut()
        .set_build_folders(body.whole("project")?, &folders)?;
    one("project", project)
}

/// `folders` as the page sent it: a list of strings, never anything else.
fn folders_given(given: Option<&Value>) -> Result<Vec<String>, Said> {
    let words = || Said::from("folders is a list of the build folders' paths, each a string");
    given
        .and_then(Value::as_array)
        .ok_or_else(words)?
        .iter()
        .map(|entry| entry.as_str().map(str::to_owned).ok_or_else(words))
        .collect()
}
