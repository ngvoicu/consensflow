//! A lead: a second coordinator of the chief's staff (design `leads`, contracts section 1).
//!
//! This is the ledger's side only. A lead's participant row has `role = 'lead'`, no roles, no
//! tier, no member and no backup; `lead` holds what it leads and whether it works with its own
//! hands. [`add_lead`] and [`change_lead`] are reached by the page's `lead.add` (through the
//! engine, which launches the lead's window) and `lead.change`, and by no route or command.

use cf_proto::ledger::ParticipantView;
use rusqlite::{params, OptionalExtension};
use serde_json::json;

use crate::model::{self, LedgerError};
use crate::staff::{add_participant, NewParticipant};
use crate::store::Store;
use crate::views::participant_view;

/// How many leads a project has at once.
pub const MOST_LEADS: i64 = 3;

/// A lead to add: the harness, model and effort it runs on, as a chief's are, what it leads and
/// whether it works with its own hands.
#[derive(Debug, Clone, PartialEq)]
pub struct NewLead {
    pub harness: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// What its harness's list calls the model; held with the model only.
    pub model_name: Option<String>,
    pub scope: String,
    pub own_hands: bool,
}

/// The lowest `lead-N` (N from 1) that was never any participant's handle in the project,
/// present or departed, and is none of the names a participant went by before its own.
fn next_handle(store: &Store, project: i64) -> Result<String, LedgerError> {
    for n in 1.. {
        let handle = format!("lead-{n}");
        let used: bool = store.db.query_row(
            "SELECT EXISTS (
               SELECT 1 FROM participant p
               WHERE p.project_id = ?1
                 AND (p.handle = ?2
                      OR EXISTS (SELECT 1 FROM json_each(p.former_handles) f WHERE f.value = ?2)))",
            params![project, handle],
            |row| row.get(0),
        )?;
        if !used {
            return Ok(handle);
        }
    }
    unreachable!("a project has fewer handles than numbers")
}

/// The handle a removed chief gives `@chief` back for: `chief-N`, N from 1 the lowest that no
/// participant of the project has or had as a handle. *Why:* the lifetime `UNIQUE (project_id,
/// handle)` is what makes every handle name one participant; with it kept, nothing of the old
/// chief answers to `chief`, so a chief added after it reads none of its mail.
pub(crate) fn retired_chief_handle(
    db: &rusqlite::Connection,
    project: i64,
) -> rusqlite::Result<String> {
    for n in 1.. {
        let handle = format!("chief-{n}");
        let used: bool = db.query_row(
            "SELECT EXISTS (
               SELECT 1 FROM participant p
               WHERE p.project_id = ?1
                 AND (p.handle = ?2
                      OR EXISTS (SELECT 1 FROM json_each(p.former_handles) f WHERE f.value = ?2)))",
            params![project, handle],
            |row| row.get(0),
        )?;
        if !used {
            return Ok(handle);
        }
    }
    unreachable!("a project has fewer handles than numbers")
}

impl NewLead {
    /// A lead as a New project's request gives one (`leads: [{ harness, model, effort?,
    /// modelName?, scope, ownHands }]`), read as `lead.add` reads its body: a scope that is no
    /// string is no words, which [`NewLead::check`] refuses `blank-scope`; `ownHands` is true or
    /// false, never left out.
    pub fn from_json(value: &serde_json::Value) -> Result<Self, LedgerError> {
        use serde_json::Value;
        let harness = model::parse_harness(value.get("harness"))?;
        let model = match value.get("model") {
            None | Some(Value::Null) => None,
            given => Some(model::parse_model_id(given)?),
        };
        Ok(Self {
            harness: harness.to_owned(),
            model,
            effort: model::parse_effort(value.get("effort"))?,
            model_name: model::parse_model_name(value.get("modelName"))?,
            scope: value
                .get("scope")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            own_hands: crate::projects::parse_own_hands(value.get("ownHands"))?,
        })
    }

    /// Checks the lead as `add_lead` does before its write: its harness, its model as a chief's
    /// is held (`create_project`, `switch_chief`), its model's name and what it leads. The
    /// harness and the scope, trimmed.
    pub(crate) fn check(&self) -> Result<(&'static str, &str), LedgerError> {
        let harness = model::require_harness(&self.harness)?;
        if let Some(model) = &self.model {
            model::require_model_id(model)?;
        }
        model::parse_model_name(self.model_name.as_ref().map(|name| json!(name)).as_ref())?;
        Ok((harness, scope_of(&self.scope)?))
    }
}

/// The refusal of a fourth lead.
pub(crate) fn too_many_leads() -> LedgerError {
    LedgerError::refused_with(
        "too-many-leads",
        format!("a project has at most {MOST_LEADS} leads: remove one first"),
        409,
    )
}

/// Adds a lead to a project: its handle is chosen in the write that checks the limit.
pub(crate) fn add_lead(
    store: &mut Store,
    project: i64,
    lead: &NewLead,
) -> Result<ParticipantView, LedgerError> {
    let (harness, scope) = lead.check()?;
    store.write(|store| {
        store.project_row(project)?;
        let present: i64 = store.db.query_row(
            "SELECT COUNT(*) FROM participant WHERE project_id = ? AND role = 'lead' AND left_at IS NULL",
            [project],
            |row| row.get(0),
        )?;
        if present >= MOST_LEADS {
            return Err(too_many_leads());
        }
        let added = insert_lead(store, project, lead, harness, scope)?;
        log_lead(store, project, &added.handle, harness, scope, lead.own_hands)?;
        participant_view(&store.participant_row(added.id)?)
    })
}

/// A lead's participant and its `lead` row, inside the caller's write, under the lowest free
/// `lead-N`: what [`add_lead`] and a new project's leads make. The lead's event is the caller's.
pub(crate) fn insert_lead(
    store: &mut Store,
    project: i64,
    lead: &NewLead,
    harness: &'static str,
    scope: &str,
) -> Result<ParticipantView, LedgerError> {
    let handle = next_handle(store, project)?;
    let added = add_participant(
        store,
        project,
        NewParticipant {
            handle: &handle,
            role: Some("lead"),
            roles: &[],
            harness: Some(harness),
            model: lead.model.as_deref(),
            effort: lead.effort.as_deref(),
            // A name goes with a model: none for the harness's own default.
            model_name: lead.model.as_ref().and(lead.model_name.as_deref()),
            designer: false,
            tier: None,
            backup_of: None,
        },
    )?;
    store.db.execute(
        "INSERT INTO lead (participant_id, scope, own_hands) VALUES (?, ?, ?)",
        params![added.id, scope, i64::from(lead.own_hands)],
    )?;
    Ok(added)
}

/// The `lead.added` event of a lead made in this write.
pub(crate) fn log_lead(
    store: &mut Store,
    project: i64,
    handle: &str,
    harness: &str,
    scope: &str,
    own_hands: bool,
) -> Result<(), LedgerError> {
    store.log(
        project,
        "lead.added",
        json!({
            "handle": handle,
            "harness": harness,
            "scope": scope,
            "ownHands": own_hands,
        }),
    )
}

/// Lead `lead` of `project`, still in it: its handle, what it leads and its own hands. An id
/// that is no lead of the project is refused `no-lead`, a lead that was removed `lead-removed`,
/// in the contracts' words (section 2).
pub(crate) fn present_lead(
    store: &Store,
    project: i64,
    lead: i64,
) -> Result<(String, String, bool), LedgerError> {
    let found: Option<(String, Option<String>, String, bool)> = store
        .db
        .query_row(
            "SELECT p.handle, p.left_at, l.scope, l.own_hands FROM participant p
             JOIN lead l ON l.participant_id = p.id
             WHERE p.id = ? AND p.project_id = ? AND p.role = 'lead'",
            params![lead, project],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get::<_, i64>(3)? == 1,
                ))
            },
        )
        .optional()?;
    let Some((handle, left_at, scope, own_hands)) = found else {
        return Err(LedgerError::refused_with(
            "no-lead",
            format!("no lead {lead} in this project"),
            404,
        ));
    };
    if left_at.is_some() {
        return Err(LedgerError::refused_with(
            "lead-removed",
            format!("@{handle} was removed"),
            409,
        ));
    }
    Ok((handle, scope, own_hands))
}

/// Checks what a lead leads, as a new one's and a change's are: trimmed and not blank.
fn scope_of(scope: &str) -> Result<&str, LedgerError> {
    let scope = scope.trim();
    if scope.is_empty() {
        return Err(LedgerError::refused(
            "blank-scope",
            "a lead needs its scope: what it leads",
        ));
    }
    Ok(scope)
}

/// Changes what lead `lead` of `project` leads, its own-hands switch, or both, in one write with
/// one `lead.changed` event that names what changed; a change to what it already is writes
/// nothing. A removed lead is refused `lead-removed`, an id that is no lead of the project
/// `no-lead`.
pub(crate) fn change_lead(
    store: &mut Store,
    project: i64,
    lead: i64,
    scope: Option<&str>,
    own_hands: Option<bool>,
) -> Result<ParticipantView, LedgerError> {
    if scope.is_none() && own_hands.is_none() {
        return Err(LedgerError::refused(
            "nothing-to-change",
            "say what the lead leads or whether it works with its own hands",
        ));
    }
    let scope = scope.map(scope_of).transpose()?;
    store.write(|store| {
        store.project_row(project)?;
        let (handle, was_scope, was_own_hands) = present_lead(store, project, lead)?;
        let mut said = serde_json::Map::new();
        said.insert("handle".to_owned(), json!(handle));
        if let Some(scope) = scope.filter(|scope| *scope != was_scope) {
            store.db.execute(
                "UPDATE lead SET scope = ? WHERE participant_id = ?",
                params![scope, lead],
            )?;
            said.insert("scope".to_owned(), json!(scope));
        }
        if let Some(own_hands) = own_hands.filter(|own_hands| *own_hands != was_own_hands) {
            store.db.execute(
                "UPDATE lead SET own_hands = ? WHERE participant_id = ?",
                params![i64::from(own_hands), lead],
            )?;
            said.insert("ownHands".to_owned(), json!(own_hands));
        }
        if said.len() > 1 {
            store.log(project, "lead.changed", serde_json::Value::Object(said))?;
        }
        participant_view(&store.participant_row(lead)?)
    })
}
