//! A project's leads as the page makes and changes them (leads step 13a; contracts section 2's
//! page operations): `lead.add` takes its harness, model and effort as Switch chief takes a
//! chief's ([`chief_asked`]), with what it leads and its own hands, and the engine launches its
//! window with it; `lead.change` changes what it leads and its own hands under its open
//! window; `lead.switch` runs it afresh on another harness, model or effort (step 11d);
//! `lead.reopen` opens its window again; `copies.because` says, before one is made, why
//! its features could have no branch and folder of their own. Each names the lead by its
//! participant's id.

use cf_ledger::{NewChief, NewLead, ParticipantView};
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
const SWITCH_FIELDS: [&str; 5] = ["project", "harness", "model", "effort", "read"];

/// Whether `field` is one `lead.switch` reads: a field of its pick or project, or the one
/// [`lead_named`] reads the lead from (asked of it, so the field's name is said in one place).
fn switch_reads(field: &str) -> bool {
    SWITCH_FIELDS.contains(&field)
        || lead_named(Body::new(&serde_json::json!({ field: 1 }))).is_ok()
}

/// `lead.switch`: `{ project, lead, harness, model, effort?, read? }`. The pick is checked as
/// Switch chief and Add lead check one ([`chief_asked`]), in their words, before the engine
/// touches the lead's window; the engine refuses an id that is no lead (`no-lead`), a removed
/// lead (`lead-removed`) and a window that would not close (`window-kept`). The lead as it runs
/// now is the answer, with what it leads and its own hands.
pub(super) async fn switch(page: &Page, body: Body<'_>) -> Result<Fields, Said> {
    if let Some(field) = body
        .json()
        .as_object()
        .and_then(|fields| fields.keys().find(|field| !switch_reads(field)))
    {
        return Err(Said(format!(
            "lead.switch takes project, lead, harness, model, effort and read, not {field}"
        )));
    }
    let project = body.whole("project")?;
    let lead = lead_named(body)?;
    let picked = chief_asked(page, body, true).await?;
    answered(page.engine.switch_lead(project, lead, picked).await?)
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
