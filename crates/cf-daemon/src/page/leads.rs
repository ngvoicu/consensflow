//! A project's leads as the page makes and changes them (leads step 13a; contracts section 2's
//! page operations): `lead.add` takes its harness, model and effort as Switch chief takes a
//! chief's ([`chief_asked`]), with what it leads and its own hands, and the engine launches its
//! window with it; `lead.change` changes what it leads and its own hands under its open
//! window; `lead.switch` runs it on another harness, model or effort with its hand-over, now or
//! after its turn, asked first where things stand (steps 11d and 14);
//! `lead.reopen` opens its window again; `copies.because` says, before one is made, why
//! its features could have no branch and folder of their own; `coordinator.leaving` and
//! `coordinator.remove` read and do a coordinator's removal, its handover (step 10c). Each names
//! the lead or the coordinator by its participant's id.

use cf_engine::SwitchWhen;
use cf_ledger::{Handover, NewChief, NewLead, ParticipantView};
use serde_json::{json, Value};

use super::body::{one, Body, Fields, Said};
use super::chief::chief_asked;
use super::Page;

/// `ownHands` where the body gives it: on (true) or off (false), never anything else.
fn own_hands_given(body: Body<'_>) -> Result<Option<bool>, Said> {
    body.get("ownHands")
        .map(|given| cf_ledger::parse_own_hands(Some(given)).map_err(Said::from))
        .transpose()
}

/// What a lead leads, as the body gives it: words, or nothing the ledger takes. A scope that is
/// no string (left out, null, a number, an object) is handed on as no words, which the ledger
/// refuses as a blank one (`blank-scope`), where coercing it would make a lead leading "null".
fn scope_words(given: Option<&Value>) -> &str {
    given.and_then(Value::as_str).unwrap_or_default()
}

/// A lead as the page asks for one, in Add lead and in each row of New project's `leads`:
/// `{ harness, model, effort?, read?, scope, ownHands }`. Its pick is checked as a chief's is,
/// on a harness installed here ([`chief_asked`]), and held as the listing it was picked from
/// gives it; `ownHands` is true or false, never left out; a blank scope and a fourth lead are the
/// ledger's to refuse. One reading, so the two ways a lead is made are checked alike.
pub(super) async fn lead_asked(page: &Page, row: Body<'_>) -> Result<NewLead, Said> {
    let picked = chief_asked(page, row, true).await?;
    Ok(NewLead {
        harness: picked.harness,
        model: Some(picked.model),
        effort: picked.effort,
        model_name: picked.model_name,
        scope: scope_words(row.get("scope")).to_owned(),
        own_hands: cf_ledger::parse_own_hands(row.get("ownHands"))?,
    })
}

/// `lead.add`: `{ project, harness, model, effort?, read?, scope, ownHands }`. A pick is checked
/// as a chief's is, in its words; a blank scope and a fourth lead are the ledger's to refuse.
pub(super) async fn add(page: &Page, body: Body<'_>) -> Result<Fields, Said> {
    let project = body.whole("project")?;
    let lead = lead_asked(page, body).await?;
    one("lead", page.engine.add_lead(project, lead).await?)
}

/// `chief.add`: `{ project, harness, model, effort?, read?, ownHands? }`, to a project its leads
/// coordinate (leads step 23b). The pick is checked as Add lead checks one; `ownHands`, where it
/// is given, is true or false and is the chief's mode from its first launch; left out, the
/// project's stays as it is. The engine launches its window in an open project; a closed one's
/// Resume does. A project with a chief is the ledger's to refuse.
pub(super) async fn add_chief(page: &Page, body: Body<'_>) -> Result<Fields, Said> {
    let project = body.whole("project")?;
    let own_hands = own_hands_given(body)?;
    let picked = chief_asked(page, body, true).await?;
    let chief = NewChief {
        harness: picked.harness,
        model: Some(picked.model),
        effort: picked.effort,
        model_name: picked.model_name,
    };
    one(
        "chief",
        page.engine.add_chief(project, chief, own_hands).await?,
    )
}

/// The lead a request names, by its participant's id: `lead.change`'s and `lead.switch`'s.
fn lead_named(body: Body<'_>) -> Result<i64, Said> {
    let lead = body.whole("lead")?;
    Ok(lead)
}

/// A lead as an operation answers it, under its one key.
fn answered(changed: ParticipantView) -> Result<Fields, Said> {
    one("lead", changed)
}

/// `lead.change`: `{ project, lead, scope?, ownHands? }`, at least one of the two.
pub(super) async fn change(page: &Page, body: Body<'_>) -> Result<Fields, Said> {
    let project = body.whole("project")?;
    let lead = lead_named(body)?;
    let scope = body.get("scope").map(|given| scope_words(Some(given)));
    let own_hands = own_hands_given(body)?;
    let changed = page
        .ledger
        .borrow_mut()
        .change_lead(project, lead, scope, own_hands)?;
    answered(changed)
}

/// What `lead.switch` takes beside the field that names its lead ([`lead_named`]); any other
/// field is refused, so a page that sends what this build does not read is told so rather than
/// ignored.
const SWITCH_FIELDS: [&str; 7] = [
    "project", "harness", "model", "effort", "read", "when", "note",
];

/// Whether `field` is one `lead.switch` reads: a field of its pick or project, or the one
/// [`lead_named`] reads the lead from (asked of it, so the field's name is said in one place).
fn switch_reads(field: &str) -> bool {
    SWITCH_FIELDS.contains(&field)
        || lead_named(Body::new(&serde_json::json!({ field: 1 }))).is_ok()
}

/// `lead.switch`: `{ project, lead, harness, model, effort?, read?, when?, note? }`. `when` is
/// `now` (the default, as 11d's page sent none) or `turn`, which lets a lead at work finish its
/// turn; `note`, false unless given, first asks it where things stand. The pick is checked as
/// Switch chief and Add lead check one ([`chief_asked`]), in their words, before the engine
/// touches the lead's window; the engine refuses an id that is no lead (`no-lead`), a removed
/// lead (`lead-removed`) and a window that would not close now (`window-kept`). The lead as it
/// runs now is the answer, with what it leads and its own hands: as it was while its switch
/// waits.
pub(super) async fn switch(page: &Page, body: Body<'_>) -> Result<Fields, Said> {
    if let Some(field) = body
        .json()
        .as_object()
        .and_then(|fields| fields.keys().find(|field| !switch_reads(field)))
    {
        return Err(Said(format!(
            "lead.switch takes project, lead, harness, model, effort, read, when and note, not {field}"
        )));
    }
    let when = match body.get("when") {
        None => SwitchWhen::Now,
        Some(Value::String(when)) if when == "now" => SwitchWhen::Now,
        Some(Value::String(when)) if when == "turn" => SwitchWhen::Turn,
        Some(_) => return Err(Said::from("when is now or turn")),
    };
    let note = match body.get("note") {
        None => false,
        Some(Value::Bool(note)) => *note,
        Some(_) => return Err(Said::from("note is true or false")),
    };
    let project = body.whole("project")?;
    let lead = lead_named(body)?;
    let picked = chief_asked(page, body, true).await?;
    answered(
        page.engine
            .switch_lead(project, lead, picked, when, note)
            .await?,
    )
}

/// `lead.reopen`: `{ project, lead }`; its lane says the rest.
pub(super) async fn reopen(page: &Page, body: Body<'_>) -> Result<Fields, Said> {
    page.engine
        .reopen_lead(body.whole("project")?, body.whole("lead")?)
        .await?;
    Ok(Fields::new())
}

/// `chief.reopen`: `{ project }`; refused `no-chief` with no chief and `no-lead` where the
/// project has no lead (its Resume opens the chief).
pub(super) async fn reopen_chief(page: &Page, body: Body<'_>) -> Result<Fields, Said> {
    page.engine.reopen_chief(body.whole("project")?).await?;
    Ok(Fields::new())
}

/// `copies.because`: `{ project }`, answered `{ noCopyBecause }` where the project's features
/// can have no copy, as the feature's record would say it, and `{}` where they can.
pub(super) async fn copies_because(page: &Page, body: Body<'_>) -> Result<Fields, Said> {
    let because = page.engine.copies_because(body.whole("project")?).await?;
    let mut fields = Fields::new();
    if let Some(because) = because {
        fields.insert("noCopyBecause".to_owned(), json!(because));
    }
    Ok(fields)
}

/// `coordinator.leaving`: `{ project, who }`, answered `{ features, tasks, ownSteps, questions,
/// toDecide, default }`: what removing coordinator `who` would hand over, for the handover's
/// dialog (leads step 10c). Read only: it wakes no dispatcher. Refused as the removal is
/// (`last-coordinator`, `lead-removed`, `not-a-coordinator`), and `no project <id>`.
pub(super) async fn leaving(page: &Page, body: Body<'_>) -> Result<Fields, Said> {
    let project = body.whole("project")?;
    let who = body.whole("who")?;
    let ledger = page.ledger.borrow();
    if ledger.project(project)?.is_none() {
        return Err(Said(format!("no project {project}")));
    }
    let leaving = ledger.leaving(project, who)?;
    let mut fields = Fields::new();
    fields.insert(
        "features".to_owned(),
        serde_json::to_value(&leaving.features)?,
    );
    fields.insert("tasks".to_owned(), json!(leaving.tasks));
    fields.insert("ownSteps".to_owned(), json!(leaving.own_steps));
    fields.insert("questions".to_owned(), json!(leaving.questions));
    fields.insert("toDecide".to_owned(), json!(leaving.to_decide));
    fields.insert("default".to_owned(), json!(leaving.default));
    Ok(fields)
}

/// `coordinator.remove`: `{ project, who, handover?: { features?: { "T-9": "lead-2" }, rest?:
/// "chief" } }`, answered `{ who }`, the coordinator as it left (leads step 10c). Its window
/// closes first; then one write hands each feature to the coordinator named for it and the rest
/// to the one named for the rest, a line left out to the default. Refused, with nothing written:
/// `last-coordinator`, `unknown-inheritor`, `not-its-feature`, `window-kept`, `handover-broken`,
/// `lead-removed`, `no project <id>`, and a handover that is not of that shape.
pub(super) async fn remove(page: &Page, body: Body<'_>) -> Result<Fields, Said> {
    let project = body.whole("project")?;
    let who = body.whole("who")?;
    let handover = handover_asked(body.get("handover"))?;
    let removed = page
        .engine
        .remove_coordinator(project, who, handover)
        .await?;
    one("who", removed.who)
}

/// The handover as the page names it: each feature by its task (`T-9`) to a coordinator's
/// handle, and the rest to one. Anything else is refused, in words that say what it takes.
fn handover_asked(given: Option<&Value>) -> Result<Handover, Said> {
    const SHAPE: &str = "handover is { features: { \"T-9\": \"lead-2\" }, rest: \"lead-1\" }, each part left out or given";
    let Some(given) = given else {
        return Ok(Handover::default());
    };
    let Some(fields) = given.as_object() else {
        return Err(Said(format!("{SHAPE}, not {given}")));
    };
    if let Some(other) = fields
        .keys()
        .find(|key| !["features", "rest"].contains(&key.as_str()))
    {
        return Err(Said(format!("{SHAPE}: {other} is no part of it")));
    }
    let mut handover = Handover::default();
    if let Some(rest) = fields.get("rest") {
        let Some(handle) = rest.as_str().filter(|handle| !handle.is_empty()) else {
            return Err(Said(format!(
                "{SHAPE}: rest names a coordinator, not {rest}"
            )));
        };
        handover.rest = Some(handle.to_owned());
    }
    if let Some(features) = fields.get("features") {
        let Some(lines) = features.as_object() else {
            return Err(Said(format!(
                "{SHAPE}: features is an object, not {features}"
            )));
        };
        for (task, heir) in lines {
            let number = task
                .strip_prefix("T-")
                .filter(|digits| {
                    !digits.is_empty()
                        && !digits.starts_with('0')
                        && digits.bytes().all(|byte| byte.is_ascii_digit())
                })
                .and_then(|digits| digits.parse::<i64>().ok())
                .ok_or_else(|| Said(format!("{SHAPE}: {task} is no task, as T-9 is")))?;
            let Some(handle) = heir.as_str().filter(|handle| !handle.is_empty()) else {
                return Err(Said(format!(
                    "{SHAPE}: {task} goes to a coordinator, not {heir}"
                )));
            };
            handover.features.push((number, handle.to_owned()));
        }
    }
    Ok(handover)
}
