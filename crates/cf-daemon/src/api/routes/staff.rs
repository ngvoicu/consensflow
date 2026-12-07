//! `GET /api/staff`: the members of the staff, each with its roles and tier (an image
//! designer has none, a design task having none), the harness
//! it runs on and the name the page gives that harness, the model as its harness takes it
//! and as its harness's list names it (its id), its effort, and whether its name holds
//! the model and the effort already. A member is a participant who is neither the chief nor the human, runs
//! on a harness, and is not a session of one (it belongs to no member). Where the project has a
//! lead, the coordinators too: the chief and the leads, each lead with what it leads whole.

use serde_json::{json, Value};

use super::{Answer, Caller, Context, Failure, Request};

pub(super) async fn handle(
    context: &Context,
    caller: &Caller,
    _request: Request,
) -> Result<Answer, Failure> {
    let said = |field: Option<&str>| field.map_or(Value::Null, Value::from);
    let now = cf_base::time::parse(&context.ledger.borrow_mut().now());
    let board = context.ledger.borrow().board(caller.project.id)?;
    let mut backup_tasks = std::collections::BTreeMap::<i64, Vec<i64>>::new();
    for lane in board.lanes {
        let owner = lane.participant.member_id.unwrap_or(lane.participant.id);
        if caller
            .project
            .participants
            .iter()
            .any(|member| member.id == owner && member.backup_of.is_some())
        {
            let tasks = backup_tasks.entry(owner).or_default();
            tasks.extend(
                lane.tasks
                    .into_iter()
                    .filter(|task| {
                        matches!(
                            task.state.as_str(),
                            "queued" | "working" | "waiting" | "paused"
                        )
                    })
                    .map(|task| task.number),
            );
        }
    }
    for tasks in backup_tasks.values_mut() {
        tasks.sort_unstable();
        tasks.dedup();
    }
    let members: Vec<Value> = caller
        .project
        .participants
        .iter()
        .filter(|member| {
            member.seat().is_member() && member.harness.is_some() && member.member_id.is_none()
        })
        .map(|member| -> Result<Value, Failure> {
            let mut row = json!({
                "handle": member.handle,
                "role": member.role,
                "roles": member.roles,
                // A member whose roles have no tier is said to have none (an image designer:
                // a design task has none).
                "tier": if cf_ledger::roles::takes_no_tier(&member.roles) {
                    None
                } else {
                    member.tier.as_deref()
                },
                "harness": member.harness,
                "harnessName": cf_ledger::handles::harness_label(member.harness.as_deref()),
                "model": said(member.model.as_deref()),
                "nameApart": member.name_apart,
                "modelName": if member.needs_edit {
                    cf_ledger::handles::NEEDS_AN_EDIT.to_owned()
                } else {
                    cf_ledger::handles::model_shown(
                        member.model_name.as_deref(),
                        member.model.as_deref(),
                        member.harness.as_deref(),
                    )
                },
                "effort": said(member.effort.as_deref()),
            });
            if let Some(owner) = member.backup_of.and_then(|id| {
                caller
                    .project
                    .participants
                    .iter()
                    .find(|other| other.id == id)
            }) {
                row["backupOf"] = json!(owner.handle);
            }
            if let Some(tasks) = backup_tasks
                .get(&member.id)
                .filter(|tasks| !tasks.is_empty())
            {
                row["backupTasks"] = json!(tasks);
            }
            if let Some(since) = &member.vacation_since {
                row["vacationSince"] = json!(since);
            }
            if let Some(until) = member.out_until.as_deref().filter(|until| {
                matches!((cf_base::time::parse(until), now), (Some(end), Some(now)) if end > now)
            }) {
                let ledger = context.ledger.borrow();
                let kind = if until == "9999-12-31T23:59:59.999Z" {
                    cf_ledger::HoldKind::Moved
                } else if until.starts_with("9999-") {
                    cf_ledger::HoldKind::Account
                } else {
                    ledger.hold_kind(member.id)?.unwrap_or(cf_ledger::HoldKind::Quota)
                };
                row["outUntil"] = json!(until);
                row["outKind"] = json!(kind);
                if kind == cf_ledger::HoldKind::Account {
                    if let Some(form) = ledger.hold_form(member.id)? {
                        row["outForm"] = json!(form);
                    }
                }
            }
            Ok(row)
        })
        .collect::<Result<_, _>>()?;
    // The slots, in the registry's order: each role at each tier with the members that hold it
    // (a backup holds none; an image designer's one slot has no tier). Several holders are a
    // slot the update left over its one.
    let slots: Vec<Value> = cf_ledger::roles::slots()
        .into_iter()
        .map(|slot| {
            let holders: Vec<&str> = caller
                .project
                .participants
                .iter()
                .filter(|member| {
                    member.seat().is_member()
                        && member.harness.is_some()
                        && member.member_id.is_none()
                        && member.backup_of.is_none()
                        && member.roles.iter().any(|role| role == slot.role.id)
                        && slot
                            .tier
                            .is_none_or(|tier| member.tier.as_deref() == Some(tier))
                })
                .map(|member| member.handle.as_str())
                .collect();
            json!({ "role": slot.role.id, "tier": slot.tier, "holders": holders })
        })
        .collect();
    let mut answer = json!({ "members": members, "slots": slots });
    // The coordinators, only where the project has a lead (leads step 11c): the chief and each
    // lead with what it runs on and its own hands, and what each lead leads whole (a role text
    // carries the first 300 characters and sends here for the rest).
    let present = || {
        caller
            .project
            .participants
            .iter()
            .filter(|p| p.left_at.is_none())
    };
    let leads: Vec<Value> = present()
        .filter_map(|p| {
            p.lead.as_ref().map(|lead| {
                let mut row = coordinator(p, lead.own_hands);
                row["scope"] = json!(lead.scope);
                row
            })
        })
        .collect();
    let chief = present().find(|p| p.seat().is_chief());
    if !leads.is_empty() {
        if let Some(chief) = chief {
            answer["chief"] = coordinator(chief, caller.project.own_hands);
        }
        answer["leads"] = json!(leads);
    }
    // The project's own-hands switch is its chief's: with no chief nothing reads it.
    if caller.project.own_hands && chief.is_some() {
        answer["ownHands"] = json!(true);
    }
    Ok(Answer::ok(answer))
}

/// A coordinator as `cf staff` says it: its handle, the harness, model and effort it runs on,
/// and whether it works with its own hands.
fn coordinator(participant: &cf_ledger::ParticipantView, own_hands: bool) -> Value {
    json!({
        "handle": participant.handle,
        "harness": participant.harness,
        "harnessName": cf_ledger::handles::harness_label(participant.harness.as_deref()),
        "model": participant.model,
        // One that needs an edit runs on no model, never on its harness's default.
        "modelName": if participant.needs_edit {
            cf_ledger::handles::NEEDS_AN_EDIT.to_owned()
        } else {
            cf_ledger::handles::model_shown(
                participant.model_name.as_deref(),
                participant.model.as_deref(),
                participant.harness.as_deref(),
            )
        },
        "effort": participant.effort,
        "ownHands": own_hands,
    })
}

#[cfg(test)]
mod tests;
