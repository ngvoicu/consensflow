//! A feature: a task with an owner, a coordinator, and a branch of its own (the leads'
//! features design). The ledger's half of what a coordinator's commands do with one: it is
//! opened by its owner or handed by the chief, a task under it is its owner's to add, a
//! decision is noted on its thread, and its owner finishes it with one result to its
//! overseer. A feature is no coordinator's own step, though its owner may be its requester.

use cf_proto::ledger::{MessageView, TaskView};
use cf_proto::seat::Seat;
use rusqlite::{params, OptionalExtension};
use serde_json::json;

use crate::model::{self, title_of, LedgerError, MAX_BODY};
use crate::queue::{queue, send, Queued, Sent};
use crate::store::Store;
use crate::tasks::{require_task_state, task_by_id};
use crate::views::{ParticipantRow, TaskRow};

/// A feature to open: who owns it and who asked for it (itself, where the person asked for it
/// in its terminal; the chief, where it was handed one), what it is, and why the project can
/// have no copy, where it can have none.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NewFeature {
    pub owner: String,
    pub requester: String,
    pub title: Option<String>,
    pub brief: String,
    pub no_copy_because: Option<String>,
}

/// A check of a commit, with the evidence task where another member checked it.
#[derive(Debug, Clone)]
pub struct NewCheck {
    pub head: String,
    pub passed: bool,
    pub words: String,
    pub by_task: Option<i64>,
    pub recorded_by: String,
}

/// A check is independent only if its checker neither owns nor wrote under the feature.
fn is_independent(
    store: &Store,
    feature: &TaskRow,
    checker: &ParticipantRow,
) -> Result<bool, LedgerError> {
    let checker_id = checker.member_id.unwrap_or(checker.id);
    let owner = store.participant_of(feature.assignee_id)?;
    if owner.member_id.unwrap_or(owner.id) == checker_id {
        return Ok(false);
    }
    let roles = store
        .db
        .prepare(
            "SELECT coalesce(work.pool, p.role) FROM task work JOIN participant p ON p.project_id = work.project_id AND
              (p.id = work.assignee_id OR EXISTS (SELECT 1 FROM message m WHERE m.task_id = work.id AND m.kind = 'task' AND m.recipient_id = p.id))
         WHERE work.feature_id = ? AND coalesce(p.member_id, p.id) = ?",
        )?
        .query_map(params![feature.id, checker_id], |row| {
            row.get::<_, Option<String>>(0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(!roles
        .iter()
        .flatten()
        .any(|role| crate::roles::find(role).is_some_and(|role| role.own_copy)))
}

fn checkable(
    store: &Store,
    project: i64,
    number: i64,
    check: &NewCheck,
) -> Result<(TaskRow, ParticipantRow, ParticipantRow, Option<i64>), LedgerError> {
    model::require_text(&check.words, "body", MAX_BODY)?;
    let task = store.task_row(project, number)?;
    if !is_feature(store, task.id)? {
        return Err(LedgerError::refused_with(
            "not-a-feature",
            format!("T-{number} is no feature (cf task list shows them)"),
            409,
        ));
    }
    crate::tasks::require_task_state(&task, &["working", "done", "accepted", "failed"], "check")?;
    let recorder = store.participant_by_handle(project, &check.recorded_by)?;
    if recorder.seat() != Seat::Human && !recorder.seat().coordinates() {
        return Err(LedgerError::refused_with(
            "not-a-coordinator",
            format!(
                "@{} is a {}: a coordinator records a check",
                recorder.handle, recorder.role
            ),
            403,
        ));
    }
    model::require_active(&recorder)?;
    let (checker, evidence) = if let Some(n) = check.by_task {
        let candidate = store.db.query_row(
            "SELECT t.id, t.assignee_id FROM task t JOIN participant p ON p.id = t.assignee_id WHERE t.project_id = ? AND t.number = ? AND coalesce(t.pool, p.role) IN ('reviewer', 'tester') AND t.state IN ('done', 'accepted') AND t.deleted_at IS NULL",
            params![project, n], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
        ).optional()?;
        let (id, assignee) = candidate.ok_or_else(|| {
            LedgerError::refused_with(
                "not-a-check",
                format!("T-{n} is no finished review or test"),
                409,
            )
        })?;
        (store.participant_row(assignee)?, Some(id))
    } else {
        (store.participant_row(recorder.id)?, None)
    };
    Ok((task, recorder, checker, evidence))
}

pub(crate) fn feature_to_check(
    store: &Store,
    project: i64,
    number: i64,
    check: &NewCheck,
) -> Result<TaskView, LedgerError> {
    let (task, _, _, _) = checkable(store, project, number, check)?;
    task_by_id(store, task.id)
}

pub(crate) fn check_feature(
    store: &mut Store,
    project: i64,
    number: i64,
    check: &NewCheck,
) -> Result<TaskView, LedgerError> {
    store.write(|store| {
        let (task, recorder, checker, evidence) = checkable(store, project, number, check)?;
        let independent = is_independent(store, &task, &checker)?;
        let checker_name = match checker.member_id { Some(id) => store.participant_row(id)?.handle, None => checker.handle.clone() };
        let result = if check.passed { "passed" } else { "failed" };
        let at = store.at();
        store.db.execute(
            "INSERT INTO feature_check (feature_id, head, result, by_id, evidence_task_id, words, recorded_by_id, at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            params![task.id, check.head, result, checker.id, evidence, check.words, recorder.id, at],
        )?;
        let check_id = store.db.last_insert_rowid();
        let mut event = json!({"task": number, "head": check.head, "result": result, "by": checker_name,
            "recordedBy": recorder.handle, "independent": independent});
        if let Some(evidence) = check.by_task { event["evidenceTask"] = json!(evidence); }
        store.log(project, "feature.checked", event)?;
        if !check.passed {
            let overseer = overseer_of(store, &task)?;
            let owner = owner_of(store, &task)?;
            let words = format!("Check of T-{number} at {} failed: {}", check.head, check.words);
            if recorder.seat() == Seat::Human || recorder.id == overseer.id {
                let moved = crate::tasks::reopen_feature(store, &task, &recorder, &words)?;
                if let Some(message) = moved.message { link_check_message(store, check_id, message.id)?; }
            } else {
                for (index, recipient) in [owner.id, overseer.id].into_iter().enumerate() {
                    if recipient == recorder.id || (index == 1 && overseer.id == owner.id) { continue; }
                    let message = queue(store, project, &Queued { to: recipient, from: Some(recorder.id), kind: "note", task_id: Some(task.id), body: &words, ..Queued::default() })?;
                    link_check_message(store, check_id, message)?;
                }
            }
        }
        task_by_id(store, task.id)
    })
}

fn link_check_message(store: &Store, check: i64, message: i64) -> Result<(), LedgerError> {
    store.db.execute(
        "INSERT INTO feature_check_delivery (check_id, message_id) VALUES (?, ?)",
        params![check, message],
    )?;
    Ok(())
}

/// Withhold checks still at the gate except from their recorder and recipients whose copy passed.
pub(crate) fn visible_checks(
    store: &Store,
    feature: &mut TaskView,
    viewer: &ParticipantRow,
) -> Result<(), LedgerError> {
    if viewer.seat() == Seat::Human {
        return Ok(());
    }
    let Some(detail) = feature.feature.as_mut() else {
        return Ok(());
    };
    let hidden = store.db.prepare(
        "SELECT EXISTS (SELECT 1 FROM feature_check_delivery d JOIN message m ON m.id = d.message_id WHERE d.check_id = c.id AND m.state = 'gated') AND c.recorded_by_id != ? AND NOT EXISTS (SELECT 1 FROM feature_check_delivery own JOIN message om ON om.id = own.message_id WHERE own.check_id = c.id AND om.recipient_id = ? AND om.state != 'gated') FROM feature_check c WHERE c.feature_id = ? ORDER BY c.id"
    )?.query_map(params![viewer.id, viewer.id, feature.id], |row| row.get::<_, bool>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let mut at = 0;
    detail.checked.retain(|_| {
        let keep = !hidden.get(at).copied().unwrap_or(true);
        at += 1;
        keep
    });
    Ok(())
}

/// The states a feature may still be added to: not one that is over for good.
const GOING: [&str; 7] = [
    "open", "queued", "working", "waiting", "paused", "done", "failed",
];

/// What every opening asks of its request, before anything is written: a brief, a title that
/// says something, and an owner that is a coordinator of the project, opening its own. The
/// owner and the title the feature is written with.
pub(crate) fn require_openable(
    store: &Store,
    project: i64,
    feature: &NewFeature,
) -> Result<(ParticipantRow, String), LedgerError> {
    model::require_text(&feature.brief, "body", MAX_BODY)?;
    let title = match &feature.title {
        Some(title) => model::checked_title(title)?,
        None => title_of(&feature.brief),
    };
    let owner = store.participant_by_handle(project, &feature.owner)?;
    if !owner.seat().coordinates() || feature.requester != feature.owner {
        return Err(LedgerError::refused_with(
            "not-a-coordinator",
            format!(
                "@{} is a {}: a coordinator opens a feature of its own",
                owner.handle, owner.role
            ),
            403,
        ));
    }
    model::require_active(&owner)?;
    Ok((owner, title))
}

/// A feature its owner opens, at work from the moment it is written: nobody is sent its
/// brief, the person asked for it in the owner's own terminal.
pub(crate) fn open_feature(
    store: &mut Store,
    project: i64,
    feature: &NewFeature,
) -> Result<TaskView, LedgerError> {
    store.write(|store| {
        let (owner, title) = require_openable(store, project, feature)?;
        let number: i64 = store.db.query_row(
            "SELECT COALESCE(MAX(number), 0) + 1 AS next FROM task WHERE project_id = ?",
            [project],
            |row| row.get("next"),
        )?;
        let at = store.at();
        store.db.execute(
            "INSERT INTO task (project_id, number, title, body, requester_id, assignee_id, state,
                               created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, 'working', ?, ?)",
            params![
                project,
                number,
                title,
                feature.brief,
                owner.id,
                owner.id,
                at,
                at
            ],
        )?;
        let id = store.db.last_insert_rowid();
        write_row(
            store,
            project,
            id,
            number,
            feature.no_copy_because.as_deref(),
        )?;
        store.log(
            project,
            "feature.opened",
            json!({ "task": number, "owner": owner.handle }),
        )?;
        task_by_id(store, id)
    })
}

/// The row beside task `id`, and its copy's where the project can have one (named by nothing
/// until the engine makes it).
pub(crate) fn write_row(
    store: &mut Store,
    project: i64,
    id: i64,
    number: i64,
    no_copy_because: Option<&str>,
) -> Result<(), LedgerError> {
    let copy = match no_copy_because {
        Some(_) => None,
        None => {
            let at = store.at();
            store.db.execute(
                "INSERT INTO copy (project_id, task_number, created_at) VALUES (?, ?, ?)",
                params![project, number, at],
            )?;
            Some(store.db.last_insert_rowid())
        }
    };
    store.db.execute(
        "INSERT INTO feature (task_id, copy_id, no_copy_because) VALUES (?, ?, ?)",
        params![id, copy, no_copy_because],
    )?;
    Ok(())
}

/// The lead the chief hands a feature to: `name` must be a lead still in the project, and
/// only the chief hands one.
pub(crate) fn handed_to(
    store: &Store,
    project: i64,
    requester: &ParticipantRow,
    name: &str,
) -> Result<ParticipantRow, LedgerError> {
    if !requester.seat().is_chief() {
        return Err(LedgerError::refused_with(
            "not-the-chief",
            "only the chief hands a lead a feature",
            403,
        ));
    }
    let lead = store
        .db
        .query_row(
            "SELECT id FROM participant WHERE project_id = ? AND handle = ? AND left_at IS NULL",
            params![project, name],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .map(|id| store.participant_row(id))
        .transpose()?
        .filter(|row| row.seat() == Seat::Lead);
    lead.ok_or_else(|| {
        LedgerError::refused_with(
            "unknown-lead",
            format!("no lead @{name} in this project (cf staff lists them)"),
            404,
        )
    })
}

/// The copy of feature `number` that is not made yet, and its owner's handle; none for any
/// other task, a feature with no branch, and one whose copy is made.
pub(crate) fn unmade_copy(
    store: &Store,
    project: i64,
    number: i64,
) -> Result<Option<(i64, String)>, LedgerError> {
    Ok(store
        .db
        .query_row(
            "SELECT c.id, p.handle FROM task t
               JOIN feature f ON f.task_id = t.id
               JOIN copy c ON c.id = f.copy_id
               JOIN participant p ON p.id = t.assignee_id
              WHERE t.project_id = ? AND t.number = ? AND c.made_at IS NULL",
            params![project, number],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

/// The paths the standing making of feature `number`'s copy carried into it.
pub(crate) fn carried(
    store: &Store,
    project: i64,
    number: i64,
) -> Result<Vec<String>, LedgerError> {
    let copy: Option<i64> = store
        .db
        .query_row(
            "SELECT f.copy_id FROM feature f JOIN task t ON t.id = f.task_id
              WHERE t.project_id = ? AND t.number = ?",
            params![project, number],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    Ok(match copy {
        Some(copy) => crate::copies::copy(store, copy)?
            .carried
            .into_iter()
            .map(|file| file.path)
            .collect(),
        None => Vec::new(),
    })
}

/// The SQL of whether the feature `feature` (a task's id) is a handed one whose copy is not
/// made yet and may still be: what a task under it waits for, named or not.
pub(crate) const AWAITS_ITS_COPY: &str = "EXISTS (SELECT 1 FROM task u
           JOIN feature wf ON wf.task_id = u.id JOIN copy wc ON wc.id = wf.copy_id
          WHERE u.id = ?1 AND wc.made_at IS NULL AND u.requester_id IS NOT u.assignee_id
            AND u.state IN ('open', 'queued', 'paused'))";

/// Whether a task under feature `feature` waits for the feature's copy to be made.
pub(crate) fn awaits_its_copy(store: &Store, feature: Option<i64>) -> Result<bool, LedgerError> {
    let Some(feature) = feature else {
        return Ok(false);
    };
    Ok(store
        .db
        .query_row(&format!("SELECT {AWAITS_ITS_COPY}"), [feature], |row| {
            row.get(0)
        })?)
}

/// Whether task `id` is a feature.
pub(crate) fn is_feature(store: &Store, id: i64) -> Result<bool, LedgerError> {
    Ok(store
        .db
        .prepare("SELECT 1 FROM feature WHERE task_id = ?")?
        .exists([id])?)
}

/// The handle of a feature's owner, its assignee.
pub(crate) fn owner_of(store: &Store, feature: &TaskRow) -> Result<ParticipantRow, LedgerError> {
    store.participant_of(feature.assignee_id)
}

/// Refuses `by` unless it owns the feature `task`; `may` says what only the owner may do.
pub(crate) fn require_owner(
    store: &Store,
    task: &TaskRow,
    by: &ParticipantRow,
    may: &str,
) -> Result<(), LedgerError> {
    if by.left_at.is_none() && task.assignee_id == Some(by.id) {
        return Ok(());
    }
    let owner = owner_of(store, task)?.handle;
    Err(LedgerError::refused_with(
        "not-your-feature",
        format!(
            "T-{} is @{owner}'s feature: only @{owner} may {may}",
            task.number
        ),
        403,
    ))
}

/// The feature named by `number`, which `by` owns and which still takes work.
pub(crate) fn feature_to_add_to(
    store: &Store,
    project: i64,
    number: i64,
    by: &ParticipantRow,
) -> Result<TaskRow, LedgerError> {
    let task = feature_row(store, project, number)?;
    require_takes_work(store, &task, by)?;
    Ok(task)
}

/// The one rule of a task's way under a feature (a new task, a follow-up, one sent back):
/// the feature is the author's, the person's own passing, and it still takes work.
pub(crate) fn require_takes_work(
    store: &Store,
    feature: &TaskRow,
    by: &ParticipantRow,
) -> Result<(), LedgerError> {
    if by.seat() != Seat::Human {
        require_owner(store, feature, by, "add to it")?;
    }
    require_task_state(feature, &GOING, "add work under")
}

/// Whether `by` owns the feature `task`: its decision withdraws no copy of the feature's
/// result that another is to read.
pub(crate) fn owner_decides(store: &Store, task: &TaskRow, by: &str) -> Result<bool, LedgerError> {
    Ok(is_feature(store, task.id)? && owner_of(store, task)?.handle == by)
}

/// Whether the decision of `by` on the feature `task` leaves the copy of its result that is
/// not theirs to decide: every decision but the overseer's own, which answers it.
pub(crate) fn keeps_the_overseers(
    store: &Store,
    task: &TaskRow,
    by: &str,
) -> Result<bool, LedgerError> {
    Ok(is_feature(store, task.id)? && overseer_of(store, task)?.handle != by)
}

/// Tells, once, each other who has a copy of the feature's result what its owner then
/// decided (`word`); nothing where `by` is not the owner, or nobody else has one.
pub(crate) fn tell_what_the_owner_decided(
    store: &mut Store,
    task: &TaskRow,
    by: &str,
    word: &str,
) -> Result<(), LedgerError> {
    if !owner_decides(store, task, by)? {
        return Ok(());
    }
    let ids: Vec<i64> = store
        .db
        .prepare(
            "SELECT DISTINCT m.recipient_id FROM message m
              WHERE m.task_id = ? AND m.kind = 'result' AND m.state != 'cancelled'
              ORDER BY m.recipient_id",
        )?
        .query_map([task.id], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    // Each by id: a reader that was removed is told nothing, whoever inherited from it is, once.
    let mut readers: Vec<ParticipantRow> = Vec::new();
    for id in ids {
        let reader = crate::actor::addressee(store, &store.participant_row(id)?)?;
        if reader.handle != by && !readers.iter().any(|r| r.id == reader.id) {
            readers.push(reader);
        }
    }
    let number = task.number;
    for reader in readers {
        send(
            store,
            task.project_id,
            &Sent {
                to: &reader.handle,
                to_id: Some(reader.id),
                task: Some(number),
                kind: "note",
                body: &format!("@{by} {word} T-{number}, whose result is yours to read."),
                ..Sent::default()
            },
        )?;
    }
    Ok(())
}

/// A failed feature accepted: it has no result, which is its owner's words alone. What
/// `author` checked is a note of theirs on the thread, to the owner (a note to oneself where
/// the author is the owner), and the overseer, where it is neither, hears that it was
/// accepted.
pub(crate) fn keep_what_was_checked(
    store: &mut Store,
    task: &TaskRow,
    author: &ParticipantRow,
    checked: &str,
) -> Result<(), LedgerError> {
    let owner = owner_of(store, task)?;
    let number = task.number;
    let by = &author.handle;
    queue(
        store,
        task.project_id,
        &Queued {
            to: owner.id,
            from: Some(author.id),
            kind: "note",
            task_id: Some(task.id),
            body: &format!("@{by} accepted T-{number}, which had failed. Checked: {checked}"),
            from_window: owner.id == author.id,
            ..Queued::default()
        },
    )?;
    let overseer = overseer_of(store, task)?;
    if overseer.id != author.id && overseer.id != owner.id {
        send(
            store,
            task.project_id,
            &Sent {
                to: &overseer.handle,
                task: Some(number),
                kind: "note",
                body: &format!(
                    "@{by} accepted T-{number}, which had failed: it has no result (cf task get T-{number})."
                ),
                ..Sent::default()
            },
        )?;
    }
    Ok(())
}

/// Whether the brief of the handed feature `task` never reached its owner past the person's
/// gate, or the project's Close: its title and words are its author's alone until it does.
pub(crate) fn brief_held(store: &Store, task: &TaskRow) -> Result<bool, LedgerError> {
    if !is_feature(store, task.id)? {
        return Ok(false);
    }
    // A feature its owner opened for itself has no brief, and nothing of it is held. One whose
    // handed brief a removal gave its owner as requester too (even its own author, back from a
    // lead) is held by the brief's rule, gate and Close alike.
    if task.assignee_id == Some(task.requester_id)
        && !store
            .db
            .prepare(
                "SELECT 1 FROM message WHERE task_id = ?1 AND kind = 'task' AND recipient_id = ?2
                   AND state != 'cancelled'",
            )?
            .exists(params![task.id, task.assignee_id])?
    {
        return Ok(false);
    }
    held_on_its_way(store, task, false)
}

/// Whether `task`'s brief is still its author's alone, a feature's ([`brief_held`]) or an
/// ordinary task's, by the same rule over the briefs of any window. Read before a step takes
/// the brief away.
pub(crate) fn any_brief_held(store: &Store, task: &TaskRow) -> Result<bool, LedgerError> {
    if is_feature(store, task.id)? {
        return brief_held(store, task);
    }
    held_on_its_way(store, task, true)
}

/// The rule of [`brief_held`] over `task`'s briefs to its assignee, or to any window: one at
/// the gate is held; one that reached a window (delivered, read, or on its way with its
/// hand-over let go, `handed_at`) is not; one queued, or on its way and not handed yet, passed
/// the gate but reached nothing, held only while the project is suspended; with none, nothing
/// has passed the gate.
fn held_on_its_way(store: &Store, task: &TaskRow, any_window: bool) -> Result<bool, LedgerError> {
    let states: Vec<String> = store
        .db
        .prepare(
            "SELECT CASE WHEN state = 'delivering' AND handed_at IS NULL THEN 'queued'
                         ELSE state END
             FROM message WHERE task_id = ?1 AND kind = 'task'
               AND (?3 OR recipient_id = ?2)",
        )?
        .query_map(params![task.id, task.assignee_id, any_window], |row| {
            row.get(0)
        })?
        .collect::<rusqlite::Result<_>>()?;
    if states.iter().any(|state| state == "gated") {
        return Ok(true);
    }
    let project = store.project_row(task.project_id)?;
    if states
        .iter()
        .any(|state| matches!(state.as_str(), "delivering" | "delivered" | "read"))
    {
        return Ok(false);
    }
    // Queued, it passed the gate; with no message yet, nothing has.
    let waits = states.iter().any(|state| state == "queued");
    Ok(project.state == "suspended" || (!waits && project.gate == 1))
}

/// Whether the owner of the feature `task` was ever given words about it in its window.
pub(crate) fn owner_was_given(store: &Store, task: &TaskRow) -> Result<bool, LedgerError> {
    Ok(store
        .db
        .prepare(
            "SELECT 1 FROM message WHERE task_id = ? AND recipient_id = ? AND kind = 'task'
              AND state IN ('delivered', 'read')",
        )?
        .exists(params![task.id, task.assignee_id])?)
}

/// Task `number` where it is a feature.
pub(crate) fn feature_row(
    store: &Store,
    project: i64,
    number: i64,
) -> Result<TaskRow, LedgerError> {
    let task = store.task_row(project, number)?;
    if !is_feature(store, task.id)? {
        return Err(LedgerError::refused_with(
            "not-a-feature",
            format!("T-{number} is no feature (cf task list shows them)"),
            409,
        ));
    }
    Ok(task)
}

/// A decision of the owner's, a line of the feature's thread: written read, delivered to
/// nobody, for whoever reads the task.
pub(crate) fn decide_on_feature(
    store: &mut Store,
    project: i64,
    number: i64,
    by: &str,
    words: &str,
) -> Result<MessageView, LedgerError> {
    model::require_text(words, "body", MAX_BODY)?;
    store.write(|store| {
        let task = feature_row(store, project, number)?;
        let owner = store.participant_by_handle(project, by)?;
        require_owner(store, &task, &owner, "add a decision to it")?;
        require_task_state(&task, &GOING, "add a decision to")?;
        let id = queue(
            store,
            project,
            &Queued {
                to: owner.id,
                from: Some(owner.id),
                kind: "note",
                task_id: Some(task.id),
                body: words,
                from_window: true,
                ..Queued::default()
            },
        )?;
        store.log(
            project,
            "feature.decided",
            json!({ "task": number, "by": owner.handle, "message": id }),
        )?;
        store.message(id)?.ok_or_else(|| {
            LedgerError::refused_with("unknown-message", format!("no message {id}"), 404)
        })
    })
}

/// Who oversees a feature now: the chief where the project has one and it is not the owner,
/// else the person. Read when asked, never stored.
pub(crate) fn overseer_of(store: &Store, feature: &TaskRow) -> Result<ParticipantRow, LedgerError> {
    let chief: Option<i64> = store
        .db
        .query_row(
            concat!(
                "SELECT id FROM participant WHERE project_id = ?1 AND left_at IS NULL
                   AND role = ",
                cf_proto::chief_role_sql!(),
                " AND id IS NOT ?2 ORDER BY id DESC LIMIT 1"
            ),
            params![feature.project_id, feature.assignee_id],
            |row| row.get(0),
        )
        .optional()?;
    match chief {
        Some(id) => store.participant_row(id),
        None => store.participant_by_handle(feature.project_id, "human"),
    }
}

/// What a feature changed, as git counted it (the engine's, which alone runs git): the files
/// and lines to its branch's head, and what they were counted against, in words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeatureChange {
    pub files: u64,
    pub added: u64,
    pub removed: u64,
    pub against: String,
}

/// What a feature's change is counted from: its copy's folder and branch, the commit it
/// began at, and what the project's branch was before its first landing, where it has landed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeBasis {
    pub folder: String,
    pub branch: String,
    pub base: String,
    pub before_first_landing: Option<String>,
}

/// [`ChangeBasis`] of feature `number`, where it has a copy that is made.
pub(crate) fn change_basis(
    store: &Store,
    project: i64,
    number: i64,
) -> Result<Option<ChangeBasis>, LedgerError> {
    Ok(store
        .db
        .query_row(
            "SELECT c.folder, c.branch, c.base,
                    (SELECT l.target_was FROM feature_landing l
                      WHERE l.feature_id = t.id ORDER BY l.id LIMIT 1) AS before
               FROM task t
               JOIN feature f ON f.task_id = t.id
               JOIN copy c ON c.id = f.copy_id
              WHERE t.project_id = ? AND t.number = ? AND c.made_at IS NOT NULL",
            params![project, number],
            |row| {
                Ok(ChangeBasis {
                    folder: row.get("folder")?,
                    branch: row.get("branch")?,
                    base: row.get("base")?,
                    before_first_landing: row.get("before")?,
                })
            },
        )
        .optional()?)
}

/// The feature's one result: what the board holds of it, then the owner's words, so that
/// every owner's result has the same shape.
pub(crate) fn result_body(
    store: &Store,
    feature: &TaskRow,
    words: &str,
    change: Option<&FeatureChange>,
) -> Result<String, LedgerError> {
    let owner = owner_of(store, feature)?.handle;
    let number = feature.number;
    let title: String =
        store
            .db
            .query_row("SELECT title FROM task WHERE id = ?", [feature.id], |row| {
                row.get(0)
            })?;
    Ok(format!(
        "@{owner}'s feature T-{number}: {title}\n\
         Asked: its brief and decisions are on the task (cf task get T-{number}).\n\
         Changed: {changed}\n\
         Tasks under it: {under}.\n\
         Landed: {landed}.\n\
         Checked: {checked}.\n\
         \n\
         {words}",
        changed = changed(store, feature, change)?,
        under = tasks_under(store, feature)?,
        landed = landed(store, feature)?,
        checked = checked(store, feature)?,
    ))
}

/// Where the feature's change is, and how much of it there is where git counted it.
fn changed(
    store: &Store,
    feature: &TaskRow,
    change: Option<&FeatureChange>,
) -> Result<String, LedgerError> {
    let (folder, branch, because): (Option<String>, Option<String>, Option<String>) =
        store.db.query_row(
            "SELECT c.folder, c.branch, f.no_copy_because FROM feature f
               LEFT JOIN copy c ON c.id = f.copy_id WHERE f.task_id = ?",
            [feature.id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
    Ok(match (because, folder, branch) {
        (Some(because), _, _) => format!("no branch: {because}."),
        (None, Some(folder), Some(branch)) => match change {
            Some(change) => format!(
                "on {branch} in {folder}: {files} {noun}, {added} lines added, {removed} removed, against {against}.",
                files = change.files,
                noun = if change.files == 1 { "file" } else { "files" },
                added = change.added,
                removed = change.removed,
                against = change.against,
            ),
            None => format!("on {branch} in {folder} (its files and lines: not read)."),
        },
        (None, _, _) => "not read (its branch and folder are not made yet).".to_owned(),
    })
}

/// The tasks under a feature by state, by number: no title of one, which may be held.
fn tasks_under(store: &Store, feature: &TaskRow) -> Result<String, LedgerError> {
    const ORDER: [&str; 9] = [
        "accepted",
        "done",
        "working",
        "waiting",
        "queued",
        "paused",
        "open",
        "failed",
        "cancelled",
    ];
    let under: Vec<(i64, String)> = store
        .db
        .prepare(
            "SELECT number, state FROM task WHERE feature_id = ? AND deleted_at IS NULL
             ORDER BY number",
        )?
        .query_map([feature.id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let said: Vec<String> = ORDER
        .iter()
        .filter_map(|state| {
            let numbers: Vec<String> = under
                .iter()
                .filter(|(_, now)| now == state)
                .map(|(number, _)| format!("T-{number}"))
                .collect();
            (!numbers.is_empty())
                .then(|| format!("{} {state} ({})", numbers.len(), numbers.join(", ")))
        })
        .collect();
    Ok(if said.is_empty() {
        "none".to_owned()
    } else {
        said.join(", ")
    })
}

/// The commit that landed last and its branch.
fn landed(store: &Store, feature: &TaskRow) -> Result<String, LedgerError> {
    Ok(store
        .db
        .query_row(
            "SELECT head, branch FROM feature_landing WHERE feature_id = ? ORDER BY id DESC LIMIT 1",
            [feature.id],
            |row| {
                Ok(format!(
                    "{} on {}",
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?
                ))
            },
        )
        .optional()?
        .unwrap_or_else(|| "not landed".to_owned()))
}

/// Each check's commit, result and checker, oldest first.
fn checked(store: &Store, feature: &TaskRow) -> Result<String, LedgerError> {
    let mut view = task_by_id(store, feature.id)?;
    let owner = owner_of(store, feature)?;
    visible_checks(store, &mut view, &owner)?;
    let Some(feature) = view.feature else {
        return Ok("not checked".to_owned());
    };
    let checks: Vec<String> = feature
        .checked
        .iter()
        .map(|check| {
            let qualification = if check.independent {
                ""
            } else if check.by == feature.owner {
                " (by its owner)"
            } else {
                " (by who wrote it)"
            };
            let evidence = check
                .task
                .as_ref()
                .map_or_else(String::new, |task| format!(" --by {task}"));
            format!(
                "{} {} by @{}{qualification}{evidence}",
                check.head, check.result, check.by
            )
        })
        .collect();
    Ok(if checks.is_empty() {
        "not checked".to_owned()
    } else {
        checks.join("; ")
    })
}
