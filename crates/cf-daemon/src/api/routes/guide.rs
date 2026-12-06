//! `GET /api/guide`: a coordinator's guide, using its own role and working mode. The chief's
//! board guide is made from the same `chief.md` as its ordinary role.

use serde_json::json;

use super::{Answer, Caller, Context, Failure, Request};

pub(super) async fn handle(
    context: &Context,
    caller: &Caller,
    _request: Request,
) -> Result<Answer, Failure> {
    if !caller.participant.seat().coordinates() {
        return Err(Failure::refuse(
            403,
            "not-the-chief",
            "the board's guide is the chief's to read",
        ));
    }
    let cf = (context.cf)(&caller.participant);
    let staff = cf_engine::roles::staff_of(&caller.project);
    if let Some(lead) = &caller.participant.lead {
        let hands = cf_ledger::works_with_own_hands(&caller.project, &caller.participant);
        let others = cf_engine::roles::leads_beside(&caller.project, &caller.participant);
        let has_chief = caller
            .project
            .participants
            .iter()
            .any(|p| p.left_at.is_none() && p.seat().is_chief());
        let text = cf_engine::roles::lead_instructions_for(
            &staff,
            &cf_engine::roles::held_roles(&staff),
            &cf,
            &lead.scope,
            &others,
            hands,
            has_chief,
        )
        .map_err(|failed| Failure::Internal(failed.to_string()))?;
        let rules = caller.project.staff_rules.as_deref().filter(|_| !hands);
        let text = cf_engine::roles::with_staff_rules(text, &caller.participant.role, rules);
        return Ok(Answer::ok(json!({ "text": text })));
    }
    let text = if caller.project.own_hands {
        let folder = (context.specs_folder)(&caller.project, &caller.participant);
        cf_engine::roles::guide_instructions(&staff, &cf, folder.as_deref(), None)
    } else {
        let specs = (context.ordinary_specs)(&caller.project, &caller.participant)?;
        cf_engine::roles::ordinary_guide_instructions(&staff, &cf, specs.as_deref(), None)
    }
    // The active leads, then the project's rules for the staff, last as in its role.
    .and_then(|text| cf_engine::roles::with_chief_leads(text, &caller.project, &cf))
    .map_err(|failed| Failure::Internal(failed.to_string()))?;
    let rules = caller.project.staff_rules.as_deref();
    let text = cf_engine::roles::with_staff_rules(text, &caller.participant.role, rules);
    Ok(Answer::ok(json!({ "text": text })))
}

#[cfg(test)]
mod tests;
