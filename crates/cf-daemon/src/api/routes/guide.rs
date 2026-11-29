//! `GET /api/guide`: the board's guide, which only a chief reads: the chief's text for the
//! board made from the same `chief.md` as its ordinary role, with the staff as it is now and
//! the project's rules for its staff. A chief that does the work with its own hands is given a
//! short text and reads this when it first needs the board (`cf guide`).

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
    // A lead's guide is not written yet, and no lead's window is shown the chief's.
    if !caller.participant.seat().is_chief() {
        return Err(Failure::refuse(
            403,
            "lead-has-no-guide",
            "a lead has no guide yet: your instructions hold your commands",
        ));
    }
    let cf = (context.cf)(&caller.participant);
    let staff = cf_engine::roles::staff_of(&caller.project);
    let text = if caller.project.own_hands {
        let folder = (context.specs_folder)(&caller.project, &caller.participant);
        cf_engine::roles::guide_instructions(
            &staff,
            &cf,
            folder.as_deref(),
            caller.project.staff_rules.as_deref(),
        )
    } else {
        let specs = (context.ordinary_specs)(&caller.project, &caller.participant)?;
        cf_engine::roles::ordinary_guide_instructions(
            &staff,
            &cf,
            specs.as_deref(),
            caller.project.staff_rules.as_deref(),
        )
    }
    .map_err(|failed| Failure::Internal(failed.to_string()))?;
    Ok(Answer::ok(json!({ "text": text })))
}

#[cfg(test)]
mod tests;
