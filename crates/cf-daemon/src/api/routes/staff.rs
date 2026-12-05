//! `GET /api/staff`: the members of the staff, each with its roles and tier (an image
//! designer has none, a design task having none), the harness
//! it runs on and the name the page gives that harness, the model as its harness takes it
//! and as its harness's list names it (its id), its effort, and whether its name holds
//! the model and the effort already. A member is a participant who is neither the chief nor the human, runs
//! on a harness, and is not a session of one (it belongs to no member).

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
    let leads: Vec<Value> = caller.project.participants.iter().filter(|p| p.left_at.is_none()).filter_map(|p| {
        p.lead.as_ref().map(|lead| json!({ "handle": p.handle, "scope": lead.scope, "ownHands": lead.own_hands }))
    }).collect();
    if !leads.is_empty() {
        answer["leads"] = json!(leads);
    }
    if caller.project.own_hands {
        answer["ownHands"] = json!(true);
    }
    Ok(Answer::ok(answer))
}

#[cfg(test)]
mod tests;
