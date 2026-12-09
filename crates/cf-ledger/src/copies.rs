//! A copy: a line of work's folder and branch (the copy-per-task design, D1a, and the leads'
//! features built on it). The ledger holds the rows; the engine makes the folders. Here are
//! the rules of who works where: which copy a new session's window opens in, which copy's
//! work a task's accept brings in, and which tasks a task in a copy may need.
//!
//! Nothing a person or a window can do switches copies on or makes a feature yet, so with no
//! such row every task works in the project's folder, as before.

pub(crate) mod accept;
pub(crate) mod changes;
pub(crate) mod land;
pub(crate) mod remove;

pub(crate) use accept::{
    accept_brought, begin_accept, end_accept, held_by_an_accept, require_no_bring_in,
    require_not_accepting, require_not_held, stopped, tell_stopped,
};
pub use accept::{AcceptPlan, Bring, Brought, Seen};
pub use changes::ChangesBasis;
pub use land::{ApprovedLanding, Landed, LandingAttempt, LandingPlan, Look, ToLook, LANDING};
pub use remove::{Freed, Kept, RemovePlan, RemovedCopy, StoppedRemove, KEPT_PAGE};

use rusqlite::{params, OptionalExtension};

use crate::model::{self, LedgerError, MAX_BODY};
use crate::roles::{self, Role};
use crate::store::Store;
use crate::views::{ParticipantRow, TaskRow};

/// A copy's row: a line of work's folder and branch.
#[derive(Debug, Clone, PartialEq)]
pub struct CopyRow {
    pub id: i64,
    pub project_id: i64,
    /// The number of the task it was made for.
    pub task_number: i64,
    /// The copy whose branch it starts from.
    pub from_copy_id: Option<i64>,
    /// The copy whose branch an accept brings it into; none: the project's folder.
    pub into_copy_id: Option<i64>,
    /// A commit or a branch; none: the commit the project has checked out.
    pub start_from: Option<String>,
    pub brings_in: bool,
    pub folder: Option<String>,
    pub branch: Option<String>,
    pub base: Option<String>,
    pub named_at: Option<String>,
    pub made_at: Option<String>,
    /// What the making that stands carried in.
    pub carried: Vec<Carried>,
    /// Every path any making carried in.
    pub carried_ever: Vec<String>,
    pub removed_at: Option<String>,
    pub created_at: String,
    /// What is being done to it now: `accept`, `remove` or `land`; none: nothing.
    pub busy: Option<String>,
    /// The task whose accept marked it.
    pub busy_task: Option<i64>,
}

/// A copy's names, chosen once.
#[derive(Debug, Clone, PartialEq)]
pub struct Named {
    pub folder: String,
    pub branch: String,
    pub base: String,
}

/// A path carried into a copy: a file with its hash, or a folder git ignores, which has none.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Carried {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

fn json<T: serde::de::DeserializeOwned>(
    row: &rusqlite::Row<'_>,
    column: &str,
) -> rusqlite::Result<T> {
    let text: String = row.get(column)?;
    serde_json::from_str(&text).map_err(|cause| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(cause))
    })
}

fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<CopyRow> {
    Ok(CopyRow {
        id: row.get("id")?,
        project_id: row.get("project_id")?,
        task_number: row.get("task_number")?,
        from_copy_id: row.get("from_copy_id")?,
        into_copy_id: row.get("into_copy_id")?,
        start_from: row.get("start_from")?,
        brings_in: row.get::<_, i64>("brings_in")? == 1,
        folder: row.get("folder")?,
        branch: row.get("branch")?,
        base: row.get("base")?,
        named_at: row.get("named_at")?,
        made_at: row.get("made_at")?,
        carried: json(row, "carried")?,
        carried_ever: json(row, "carried_ever")?,
        removed_at: row.get("removed_at")?,
        created_at: row.get("created_at")?,
        busy: row.get("busy")?,
        busy_task: row.get("busy_task")?,
    })
}

pub(crate) fn copy(store: &Store, id: i64) -> Result<CopyRow, LedgerError> {
    store
        .db
        .query_row("SELECT * FROM copy WHERE id = ?", [id], read)
        .optional()?
        .ok_or_else(|| LedgerError::refused_with("unknown-copy", format!("no copy {id}"), 404))
}

pub(crate) fn copies(store: &Store, project: i64) -> Result<Vec<CopyRow>, LedgerError> {
    Ok(store
        .db
        .prepare("SELECT * FROM copy WHERE project_id = ? ORDER BY id")?
        .query_map([project], read)?
        .collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn copy_named(
    store: &mut Store,
    id: i64,
    named: &Named,
) -> Result<CopyRow, LedgerError> {
    for (text, what) in [
        (&named.folder, "folder"),
        (&named.branch, "branch"),
        (&named.base, "base"),
    ] {
        model::require_text(text, what, MAX_BODY)?;
    }
    store.write(|store| {
        if copy(store, id)?.named_at.is_some() {
            return Err(LedgerError::refused_with(
                "copy-already-named",
                format!("copy {id} is named: it keeps its folder, its branch and its base"),
                409,
            ));
        }
        let at = store.at();
        store.db.execute(
            "UPDATE copy SET folder = ?, branch = ?, base = ?, named_at = ? WHERE id = ?",
            params![named.folder, named.branch, named.base, at, id],
        )?;
        copy(store, id)
    })
}

pub(crate) fn copy_made(
    store: &mut Store,
    id: i64,
    carried: &[Carried],
) -> Result<CopyRow, LedgerError> {
    // A path is text that says something: the history below is added to for good.
    for file in carried {
        model::require_text(&file.path, "a carried path", MAX_BODY)?;
    }
    store.write(|store| {
        let before = copy(store, id)?;
        if before.named_at.is_none() {
            return Err(LedgerError::refused_with(
                "copy-not-named",
                format!("copy {id} has no names yet: it is named before it is made"),
                409,
            ));
        }
        let mut ever = before.carried_ever;
        for file in carried {
            if !ever.contains(&file.path) {
                ever.push(file.path.clone());
            }
        }
        let at = store.at();
        store.db.execute(
            "UPDATE copy SET made_at = ?, carried = ?, carried_ever = ?, removed_at = NULL
              WHERE id = ?",
            params![
                at,
                serde_json::to_string(carried)?,
                serde_json::to_string(&ever)?,
                id
            ],
        )?;
        // What waited for a feature's copy to be made goes now.
        crate::tasks::release_ready(store, before.project_id)?;
        copy(store, id)
    })
}

pub(crate) fn carried_paths(store: &Store, id: i64) -> Result<Vec<String>, LedgerError> {
    let mut paths: Vec<String> = Vec::new();
    // A copy starts from one made before it, so the chain ends.
    let mut next = Some(id);
    while let Some(id) = next {
        let copy = copy(store, id)?;
        for path in copy.carried_ever {
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
        next = copy.from_copy_id;
    }
    Ok(paths)
}

/// The copies of `project` whose folder git was asked to make: what a project's delete leaves
/// on disk, a removed one with `removedAt` set, for its branch stays (D11).
pub(crate) fn left_on_disk(
    store: &Store,
    project: i64,
) -> Result<Vec<cf_proto::ledger::CopyView>, LedgerError> {
    Ok(store
        .db
        .prepare(
            "SELECT task_number, folder, branch, base, made_at, removed_at FROM copy
              WHERE project_id = ? AND folder IS NOT NULL ORDER BY id",
        )?
        .query_map([project], |row| {
            Ok(cf_proto::ledger::CopyView {
                task: row.get(0)?,
                folder: row.get(1)?,
                branch: row.get(2)?,
                base: row.get(3)?,
                made_at: row.get(4)?,
                removed_at: row.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// The copy the window of `participant` works in; none: the project's folder.
pub(crate) fn participant_copy(
    store: &Store,
    participant: i64,
) -> Result<Option<i64>, LedgerError> {
    Ok(store
        .db
        .query_row(
            "SELECT copy_id FROM participant WHERE id = ?",
            [participant],
            |row| row.get(0),
        )
        .optional()?
        .flatten())
}

/// What the first delivery into a copy says of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyDelivery {
    pub folder: String,
    /// The branch the folder is on, as it was read for the delivery; none where it is on
    /// none (a detached HEAD).
    pub branch: Option<String>,
    /// The paths carried into it, as the making that stands carried them.
    pub carried: Vec<String>,
    /// The feature the recipient owns whose folder this is: it works there by its path, its
    /// window staying in the project's folder. None where its own window works in the copy.
    pub feature: Option<i64>,
    /// The branch the feature lands, where the folder is not on it.
    pub lands: Option<String>,
}

/// What a message says of the copy it is delivered into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopyWords {
    /// The first delivery into it: all of it.
    First(CopyDelivery),
    /// A later one into a feature's folder that is not on the feature's branch: that alone.
    Elsewhere { on: Option<String>, lands: String },
}

/// Where a message's recipient meets the copy it is told of.
struct Met {
    recipient: i64,
    task: i64,
    /// The feature's copy, where the recipient owns the task's feature.
    owned: Option<i64>,
    copy: i64,
}

/// The copy message `message`, a task's words, is delivered into: the feature's its
/// recipient owns, or the one its window works in.
fn met(store: &Store, message: i64) -> Result<Option<Met>, LedgerError> {
    let found: Option<(i64, i64, Option<i64>, Option<i64>)> = store
        .db
        .query_row(
            "SELECT m.recipient_id, m.task_id,
                    (SELECT f.copy_id FROM feature f JOIN task t ON t.id = f.task_id
                      WHERE f.task_id = m.task_id AND t.assignee_id = m.recipient_id),
                    (SELECT copy_id FROM participant WHERE id = m.recipient_id)
               FROM message m
              WHERE m.id = ? AND m.kind = 'task' AND m.task_id IS NOT NULL",
            [message],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    Ok(found.and_then(|(recipient, task, owned, window)| {
        owned.or(window).map(|copy| Met {
            recipient,
            task,
            owned,
            copy,
        })
    }))
}

/// The folder and branch of the feature's copy message `message` is delivered into, where
/// it is a feature's and is made.
pub(crate) fn feature_folder_of(
    store: &Store,
    message: i64,
) -> Result<Option<(String, String)>, LedgerError> {
    let Some(met) = met(store, message)? else {
        return Ok(None);
    };
    if feature_in(store, met.copy)?.is_none() {
        return Ok(None);
    }
    let row = self::copy(store, met.copy)?;
    Ok(match (row.folder, row.branch, row.made_at) {
        (Some(folder), Some(branch), Some(_)) => Some((folder, branch)),
        _ => None,
    })
}

/// The branch a feature's folder was last read to be on for message `message`.
fn read_branch(
    store: &Store,
    project: i64,
    message: i64,
) -> Result<Option<Option<String>>, LedgerError> {
    let data: Option<String> = store
        .db
        .query_row(
            "SELECT data FROM event WHERE project_id = ?1 AND kind = 'copy.branch'
                AND json_extract(data, '$.message') = ?2 ORDER BY id DESC LIMIT 1",
            [project, message],
            |row| row.get(0),
        )
        .optional()?;
    Ok(match data {
        Some(data) => Some(
            serde_json::from_str::<serde_json::Value>(&data)?
                .get("branch")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned),
        ),
        None => None,
    })
}

fn project_of(store: &Store, message: i64) -> Result<i64, LedgerError> {
    Ok(store.db.query_row(
        "SELECT project_id FROM message WHERE id = ?",
        [message],
        |row| row.get(0),
    )?)
}

/// Writes what the folder of the feature's copy message `message` goes into was read to be
/// on (`branch`, none for a detached HEAD), so that the words are the same however often
/// they are composed: nothing where that is what was written last.
pub(crate) fn note_branch(
    store: &mut Store,
    message: i64,
    branch: Option<&str>,
) -> Result<(), LedgerError> {
    store.write(|store| {
        let project = project_of(store, message)?;
        let read = read_branch(store, project, message)?;
        if read.as_ref().map(Option::as_deref) == Some(branch) {
            return Ok(());
        }
        store.log(
            project,
            "copy.branch",
            serde_json::json!({ "message": message, "branch": branch }),
        )
    })
}

/// What message `message` says of the copy it is delivered into: all of it where it is the
/// first such delivery (a task's words that are the first its recipient is given of a
/// feature it owns, or the first any task gives a window that works in a copy), and, of a
/// later one, only that a feature's folder is not on its branch. None for every other.
pub(crate) fn copy_words(store: &Store, message: i64) -> Result<Option<CopyWords>, LedgerError> {
    let Some(met) = met(store, message)? else {
        return Ok(None);
    };
    // Of an owned feature, its own earlier words; of a window's copy, any task's.
    let earlier: bool = store.db.query_row(
        "SELECT EXISTS (SELECT 1 FROM message
                         WHERE recipient_id = ?1 AND kind = 'task' AND id < ?2
                           AND state IN ('delivered', 'read') AND (?3 IS NULL OR task_id = ?3))",
        params![met.recipient, message, met.owned.map(|_| met.task)],
        |row| row.get(0),
    )?;
    let row = self::copy(store, met.copy)?;
    let (Some(folder), Some(own), true) = (row.folder, row.branch, row.made_at.is_some()) else {
        return Ok(None);
    };
    let on = read_branch(store, project_of(store, message)?, message)?
        .unwrap_or_else(|| Some(own.clone()));
    let lands = (on.as_deref() != Some(own.as_str()) && feature_in(store, met.copy)?.is_some())
        .then_some(own);
    if earlier {
        return Ok(lands.map(|lands| CopyWords::Elsewhere { on, lands }));
    }
    Ok(Some(CopyWords::First(CopyDelivery {
        folder,
        branch: on,
        carried: row.carried.into_iter().map(|file| file.path).collect(),
        feature: met.owned.map(|_| row.task_number),
        lands,
    })))
}

/// Whether task `number` is under a feature whose copy is not made.
pub(crate) fn under_an_unmade_feature(
    store: &Store,
    project: i64,
    number: i64,
) -> Result<bool, LedgerError> {
    Ok(store.db.query_row(
        "SELECT EXISTS (SELECT 1 FROM task t JOIN feature f ON f.task_id = t.feature_id
                          JOIN copy c ON c.id = f.copy_id
                         WHERE t.project_id = ? AND t.number = ? AND c.made_at IS NULL)",
        params![project, number],
        |row| row.get(0),
    )?)
}

/// Whether copy `id` is a feature's own, or starts from one, and that one is not made.
pub(crate) fn awaits_a_features_making(store: &Store, id: i64) -> Result<bool, LedgerError> {
    Ok(store.db.query_row(
        "SELECT EXISTS (SELECT 1 FROM copy c
           JOIN feature f ON f.copy_id = c.id OR f.copy_id = c.from_copy_id
           JOIN copy of_feature ON of_feature.id = f.copy_id
          WHERE c.id = ? AND of_feature.made_at IS NULL)",
        [id],
        |row| row.get(0),
    )?)
}

/// Whether the project has a feature, finished or not.
pub(crate) fn has_feature(store: &Store, project: i64) -> Result<bool, LedgerError> {
    Ok(store.db.query_row(
        "SELECT EXISTS (SELECT 1 FROM feature f JOIN task t ON t.id = f.task_id
                         WHERE t.project_id = ?)",
        [project],
        |row| row.get(0),
    )?)
}

/// What task `number`'s needs brought: for each need that brought anything, its number and
/// the commit its work is at (a feature's: what its last landing took).
pub(crate) fn need_heads(
    store: &Store,
    project: i64,
    number: i64,
) -> Result<Vec<(i64, String)>, LedgerError> {
    Ok(store
        .db
        .prepare(
            "SELECT d.number,
                    COALESCE((SELECT l.head FROM feature_landing l
                               WHERE l.feature_id = d.id ORDER BY l.id DESC LIMIT 1),
                             d.brought_head) AS head
               FROM task t
               JOIN task_need n ON n.task_id = t.id
               JOIN task d ON d.id = n.needs_id
              WHERE t.project_id = ? AND t.number = ? AND head IS NOT NULL
              ORDER BY d.number",
        )?
        .query_map([project, number], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Where a task's window would open, or where its work is.
enum Place {
    /// The project's folder.
    Folder,
    /// A copy that is there already.
    Existing(i64),
    /// A copy of its own, to be written.
    New(NewCopy),
}

/// What a new copy's row says of where it starts and where it is brought.
struct NewCopy {
    from: Option<i64>,
    start_from: Option<String>,
    into: Option<i64>,
}

/// A copy's row, as these rules read it.
struct Row {
    task_number: i64,
    from: Option<i64>,
    into: Option<i64>,
    start_from: Option<String>,
    branch: Option<String>,
    base: Option<String>,
    made: bool,
}

fn row(store: &Store, id: i64) -> Result<Row, LedgerError> {
    Ok(store.db.query_row(
        "SELECT task_number, from_copy_id, into_copy_id, start_from, branch, base, made_at
           FROM copy WHERE id = ?",
        [id],
        |row| {
            Ok(Row {
                task_number: row.get(0)?,
                from: row.get(1)?,
                into: row.get(2)?,
                start_from: row.get(3)?,
                branch: row.get(4)?,
                base: row.get(5)?,
                made: row.get::<_, Option<String>>(6)?.is_some(),
            })
        },
    )?)
}

/// The copy of the feature task `task`, where it is a feature; `Some(None)` for a feature
/// whose project can have none.
fn feature_copy(store: &Store, task: i64) -> Result<Option<Option<i64>>, LedgerError> {
    Ok(store
        .db
        .query_row(
            "SELECT copy_id FROM feature WHERE task_id = ?",
            [task],
            |row| row.get(0),
        )
        .optional()?)
}

/// The feature whose own copy `copy` is.
fn feature_in(store: &Store, copy: i64) -> Result<Option<i64>, LedgerError> {
    Ok(store
        .db
        .query_row(
            "SELECT task_id FROM feature WHERE copy_id = ?",
            [copy],
            |row| row.get(0),
        )
        .optional()?)
}

fn task_row(store: &Store, id: i64) -> Result<TaskRow, LedgerError> {
    Ok(store
        .db
        .query_row("SELECT * FROM task WHERE id = ?", [id], TaskRow::read)?)
}

/// The copy `--of` task `of` names: a feature's own, else the one its work is in, else the
/// one its window works in.
fn copy_of(store: &Store, of: i64) -> Result<Option<i64>, LedgerError> {
    if let Some(copy) = feature_copy(store, of)? {
        return Ok(copy);
    }
    let task = task_row(store, of)?;
    match (task.copy_id, task.assignee_id) {
        (Some(copy), _) => Ok(Some(copy)),
        (None, Some(window)) => Ok(store.participant_row(window)?.copy_id),
        (None, None) => Ok(None),
    }
}

/// Refuses `--of` task `number` where there is no copy of it to work in: one that gets a copy
/// once its window opens, and one that works in the project's folder. A feature, or a task
/// under a feature whose project can have none, is read where its work is.
pub(crate) fn require_of_has_copy(
    store: &Store,
    project: i64,
    number: i64,
) -> Result<(), LedgerError> {
    let task = store.task_row(project, number)?;
    if feature_copy(store, task.id)?.is_some() {
        return Ok(());
    }
    if let Some(feature) = task.feature_id {
        if feature_copy(store, feature)? == Some(None) {
            return Ok(());
        }
    }
    if copy_of(store, task.id)?.is_some() {
        return Ok(());
    }
    let coming = match (task.assignee_id, role_of(store, &task)?) {
        (None, Some(role)) => matches!(
            place(store, &task, role)?,
            Place::New(_) | Place::Existing(_)
        ),
        _ => false,
    };
    let words = if coming {
        format!("T-{number} has no copy yet: add this once its window is open, or leave --of out")
    } else {
        format!("T-{number} works in the project's folder and has no copy: leave --of out")
    };
    Err(LedgerError::refused_with("of-no-copy", words, 409))
}

/// Where the window of a new session for `task`, of `role`, opens (D1a decisions 7 and 8,
/// the features page's section 2).
fn place(store: &Store, task: &TaskRow, role: &Role) -> Result<Place, LedgerError> {
    // A writer given again, after a window had it with work of it in a copy: a copy of its
    // own from what that one holds, whatever the task says of `--of`. The old window may
    // still be writing.
    if let Some(before) = task.copy_id.filter(|_| role.own_copy) {
        return Ok(Place::New(given_again(store, before)?));
    }
    if let Some(of) = task.of_task {
        if let Some(copy) = copy_of(store, of)? {
            return Ok(Place::Existing(copy));
        }
    }
    let feature = match task.feature_id {
        Some(feature) => feature_copy(store, feature)?,
        None => None,
    };
    match feature {
        // A feature whose project can have no copy: everyone works in its folder.
        Some(None) => Ok(Place::Folder),
        Some(Some(feature)) => {
            if !role.own_copy || role.works_on_the_feature {
                return Ok(Place::Existing(feature));
            }
            Ok(Place::New(NewCopy {
                from: Some(feature),
                start_from: row(store, feature)?.branch,
                into: Some(feature),
            }))
        }
        None => {
            if !role.own_copy {
                return Ok(Place::Folder);
            }
            let switched: bool = store.db.query_row(
                "SELECT copies FROM project WHERE id = ?",
                [task.project_id],
                |row| row.get(0),
            )?;
            Ok(if switched && task.here == 0 {
                Place::New(NewCopy {
                    from: None,
                    start_from: None,
                    into: None,
                })
            } else {
                Place::Folder
            })
        }
    }
}

/// The copy that follows `before` for the same work: brought where that one was.
fn given_again(store: &Store, before: i64) -> Result<NewCopy, LedgerError> {
    let old = row(store, before)?;
    Ok(if old.made {
        NewCopy {
            from: Some(before),
            start_from: old.branch,
            into: old.into,
        }
    } else {
        // No window began in it: where it would have started.
        NewCopy {
            from: old.from,
            start_from: old.base.or(old.start_from),
            into: old.into,
        }
    })
}

/// The copy a new session for `task`, of the role it is for, works in, written where it is a
/// new one; none: the project's folder.
pub(crate) fn session_copy(
    store: &mut Store,
    project: i64,
    task: &TaskRow,
    role: &str,
) -> Result<Option<i64>, LedgerError> {
    let Some(role) = roles::find(role) else {
        return Ok(None);
    };
    Ok(match place(store, task, role)? {
        Place::Folder => None,
        Place::Existing(copy) => Some(copy),
        Place::New(copy) => {
            let at = store.at();
            store.db.execute(
                "INSERT INTO copy (project_id, task_number, from_copy_id, into_copy_id, start_from, created_at)
                 VALUES (?, ?, ?, ?, ?, ?)",
                params![project, task.number, copy.from, copy.into, copy.start_from, at],
            )?;
            Some(store.db.last_insert_rowid())
        }
    })
}

/// What a task of `window` names as the copy its accept has work to bring in: the window's
/// copy, but none for a role that takes none (a review reads, it brings nothing) and none for
/// a feature's own copy (an integrator's accept would land the feature).
pub(crate) fn work_of(store: &Store, window: &ParticipantRow) -> Result<Option<i64>, LedgerError> {
    let Some(copy) = window.copy_id else {
        return Ok(None);
    };
    if !roles::find(&window.role).is_some_and(|role| role.own_copy) {
        return Ok(None);
    }
    let a_features = feature_in(store, copy)?.is_some();
    Ok((!a_features).then_some(copy))
}

/// Refuses the new task `id` where it writes and its `--of` is outside its own feature (it
/// would be given another feature's folder, or a copy brought into another place than its work
/// is for), or is the feature's own folder and it is no integrator's (it would write there
/// with nothing to bring in, and be given the folder again).
pub(crate) fn require_of_in_feature(store: &Store, id: i64) -> Result<(), LedgerError> {
    let task = task_row(store, id)?;
    let Some(of) = task.of_task else {
        return Ok(());
    };
    let Some(role) = role_of(store, &task)?.filter(|role| role.own_copy) else {
        return Ok(());
    };
    let named = task_row(store, of)?;
    // A feature is its own: `--of` it is its folder.
    let under = feature_copy(store, named.id)?.map_or(named.feature_id, |_| Some(named.id));
    if under != task.feature_id {
        let (new, named) = (task.number, named.number);
        return Err(LedgerError::refused_with(
            "of-across-features",
            format!(
                "T-{new} and T-{named} are not under the same feature: a writing role works --of a task of its own feature only. Leave --of out, and name T-{named}'s head in the brief"
            ),
            409,
        ));
    }
    // The window opens in the copy `--of` resolves to, which may be another feature's though
    // the task named is under this one (a review that reads another's work): judged by whose
    // the copy is.
    // One with no window yet is judged by where its window would open.
    let resolved = match copy_of(store, named.id)? {
        Some(copy) => Some(copy),
        None => works_in(store, &named)?,
    };
    if let Some(copy) = resolved {
        if feature_of_copy(store, copy)? != task.feature_id {
            let (new, named) = (task.number, named.number);
            return Err(LedgerError::refused_with(
                "of-across-features",
                format!(
                    "T-{named} works in a copy of another feature than T-{new}'s: a writing role works --of a copy of its own feature only. Leave --of out, and name T-{named}'s head in the brief"
                ),
                409,
            ));
        }
    }
    // Only an integrator's task works in a feature's folder.
    if role.works_on_the_feature {
        return Ok(());
    }
    let folder = resolved;
    let Some(folder) = folder else {
        return Ok(());
    };
    if feature_in(store, folder)?.is_none() {
        return Ok(());
    }
    let (new, named) = (task.number, named.number);
    Err(LedgerError::refused_with(
        "of-feature-folder",
        format!(
            "T-{new} may not work --of T-{named}: that is the feature's own folder, where only an integrator's task works. Add the work under the feature without --of, for a copy of its own"
        ),
        409,
    ))
}

/// The feature `copy` belongs to: the one whose own it is, else the one it is brought into.
fn feature_of_copy(store: &Store, copy: i64) -> Result<Option<i64>, LedgerError> {
    if let Some(feature) = feature_in(store, copy)? {
        return Ok(Some(feature));
    }
    Ok(match row(store, copy)?.into {
        Some(into) => feature_in(store, into)?,
        None => None,
    })
}

/// The role of the work of `task`: its window's, else the one it asks for.
fn role_of(store: &Store, task: &TaskRow) -> Result<Option<&'static Role>, LedgerError> {
    Ok(match task.assignee_id {
        Some(window) => roles::find(&store.participant_row(window)?.role),
        None => task.pool.as_deref().and_then(roles::find),
    })
}

/// The copy that is there already and `task` will work in; none where it works in the
/// project's folder or gets a copy of its own yet to be made.
fn works_in(store: &Store, task: &TaskRow) -> Result<Option<i64>, LedgerError> {
    let Some(window) = task.assignee_id else {
        let Some(role) = role_of(store, task)? else {
            return Ok(None);
        };
        return Ok(match place(store, task, role)? {
            Place::Existing(copy) => Some(copy),
            Place::Folder | Place::New(_) => None,
        });
    };
    let Some(copy) = store.participant_row(window)?.copy_id else {
        return Ok(None);
    };
    // A copy made for this very task and not made yet holds nothing that would be missed: it
    // is made when the window opens, after what the task waits for.
    let held = row(store, copy)?;
    Ok((held.made || held.task_number != task.number).then_some(copy))
}

/// Where the work of `need` is, or will be; none where it leaves none to be brought in.
fn work_place(store: &Store, need: &TaskRow) -> Result<Option<Place>, LedgerError> {
    if let Some(copy) = feature_copy(store, need.id)? {
        return Ok(copy.map(Place::Existing));
    }
    let Some(role) = role_of(store, need)?.filter(|role| role.own_copy) else {
        return Ok(None);
    };
    Ok(match need.assignee_id {
        Some(window) => store.participant_row(window)?.copy_id.map(Place::Existing),
        None => Some(place(store, need, role)?),
    })
}

/// Refuses a need of `waiter` that a copy it will work in would not hold (D1a decision 9): a
/// copy that exists holds the project's branch as of its own last accept, and nothing of
/// another copy's work. Work that is brought into the very copy is held, and a feature's
/// copy, which a merge of the project's branch does move, is judged here only for the work of
/// its own feature.
pub(crate) fn require_need_in_reach(
    store: &Store,
    waiter: i64,
    need: i64,
) -> Result<(), LedgerError> {
    let waiter = task_row(store, waiter)?;
    let Some(held) = works_in(store, &waiter)? else {
        return Ok(());
    };
    let need = task_row(store, need)?;
    // A feature's folder takes what has landed when the project's branch is merged into it:
    // whether it holds work from outside the feature is judged when the window starts, by
    // what is in its base.
    if let Some(feature) = feature_in(store, held)? {
        let of_it = feature_copy(store, need.id)?.map_or(need.feature_id, |_| Some(need.id));
        if of_it != Some(feature) {
            return Ok(());
        }
    }
    let in_reach = match work_place(store, &need)? {
        None | Some(Place::Folder) => true,
        Some(Place::Existing(copy)) => copy == held || row(store, copy)?.into == Some(held),
        Some(Place::New(copy)) => copy.into == Some(held),
    };
    if in_reach {
        return Ok(());
    }
    let (waiting, needed) = (waiter.number, need.number);
    let of = row(store, held)?.task_number;
    Err(LedgerError::refused_with(
        "need-in-another-copy",
        format!(
            "T-{waiting} works in the copy of T-{of}, which would not hold T-{needed}'s work: add it as a new task that needs both, or name T-{needed}'s head in the brief"
        ),
        409,
    ))
}
