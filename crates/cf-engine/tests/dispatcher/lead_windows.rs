//! A lead's window (the leads design, sections 5 and 6; step 8 of the build): a conversation
//! that lasts as the chief's does, without the project's fate. Its words are never a result,
//! its exit closes nothing else, it opens again when a message is due to it, no message due to
//! it launches it while it is out of quota, and the Resume opens the chief, then each lead by id.

use cf_engine::testing::{Context, Made};
use cf_engine::SwitchWhen;
use cf_harness::contract::{FirstMessage, Held, Readiness};
use cf_harness::records::{Level, Quota, Role};
use cf_ledger::{NewLead, NewTask, ProjectView};
use serde_json::Value;

use crate::chiefs::{handoffs_of, to, to_human, with_codex};
use crate::fixtures::{exhausted, low, now, soon};

const WORDS: &str = "I looked at the report; the totals are off by one line.";

/// A lead of the project, made as the ledger alone makes one until the page's step.
fn add_lead(context: &Context, project: i64, harness: &str, scope: &str) -> (i64, String) {
    let lead = context
        .ledger
        .borrow_mut()
        .add_lead(
            project,
            &NewLead {
                harness: harness.to_owned(),
                model: Some("claude-opus-5".to_owned()),
                effort: None,
                model_name: None,
                scope: scope.to_owned(),
                own_hands: false,
            },
        )
        .expect("a lead");
    (lead.id, lead.handle)
}

/// A project with a worker, its chief open and at rest, and `leads` leads not yet open.
fn staffed(context: &Context, leads: usize) -> (ProjectView, Vec<(i64, String)>) {
    let project = context.with_staff(&["zeus"]);
    context.pass().unwrap();
    let made = (0..leads)
        .map(|at| add_lead(context, project.id, "claude-code", &format!("area {at}")))
        .collect();
    (project, made)
}

fn passes(context: &Context) {
    for _ in 0..6 {
        context.pass().unwrap();
    }
}

/// The human's note opens the lead's window, which answers it and rests.
fn opened(context: &Context, project: i64, lead: &str) {
    context.note(project, "human", lead, "Look at the report.");
    passes(context);
    context.adapter.answer(lead, "Read.");
    passes(context);
}

/// A task the chief gave the lead by name (`cf task add --lead`'s ledger shape, step 11b).
fn feature(context: &Context, project: i64, lead: &str, body: &str) -> i64 {
    context
        .create_task(
            project,
            NewTask {
                from: "chief".to_owned(),
                to: Some(lead.to_owned()),
                body: body.to_owned(),
                ..NewTask::default()
            },
        )
        .task
        .number
}

/// The lead's features, given and received, its window at rest on them.
fn features(context: &Context, project: i64, lead: &str, bodies: &[&str]) -> Vec<i64> {
    let numbers: Vec<i64> = bodies
        .iter()
        .map(|body| {
            let number = feature(context, project, lead, body);
            passes(context);
            context.adapter.answer(lead, "On it.");
            passes(context);
            number
        })
        .collect();
    for number in &numbers {
        assert_eq!(context.task(project, *number).task.state, "working");
    }
    numbers
}

/// No result of any of `numbers`, and each still working.
fn no_result(context: &Context, project: i64, numbers: &[i64], when: &str) {
    for number in numbers {
        let thread = context.task(project, *number);
        assert_eq!(thread.task.state, "working", "T-{number} {when}");
        let results = thread
            .messages
            .iter()
            .filter(|message| message.kind == "result")
            .count();
        assert_eq!(results, 0, "T-{number} {when}");
    }
}

fn open(context: &Context, participant: i64) -> bool {
    context.dispatcher.pane(participant).is_some()
}

/// The launches prepared for `handle`.
fn launches(context: &Context, handle: &str) -> Vec<Value> {
    context
        .adapter
        .prepared()
        .into_iter()
        .filter(|launch| launch["participant"]["handle"] == handle)
        .collect()
}

/// The handles of the launches prepared since `from`, in the order they were asked.
fn launched_since(context: &Context, from: usize) -> Vec<String> {
    context.adapter.prepared()[from..]
        .iter()
        .map(|launch| launch["participant"]["handle"].as_str().unwrap().to_owned())
        .collect()
}

fn state_of(context: &Context, project: i64) -> String {
    context.project(project).state
}

fn told_of(context: &Context, project: i64, handle: &str) -> Vec<String> {
    to_human(context, project)
        .into_iter()
        .filter(|body| body.contains(&format!("@{handle}")))
        .collect()
}

#[test]
fn a_lead_s_first_launch_is_given_its_own_message_and_never_the_chief_s_hand_over() {
    let context = with_codex();
    let (project, _) = staffed(&context, 0);
    context.adapter.answer("chief", "The week is planned.");
    context.pass().unwrap();
    // A switched chief leaves an ended conversation, which a hand-over is written from.
    context
        .switch_chief(project.id, to("codex", "astraeus"), SwitchWhen::Now, false)
        .unwrap();
    passes(&context);
    context.codex.answer("chief", "Taken over.");
    passes(&context);
    let before = handoffs_of(&context, project.id).len();
    assert_eq!(before, 1, "the switch wrote one");
    let (_, lead) = add_lead(&context, project.id, "claude-code", "reports");
    context.note(project.id, "human", &lead, "Look at the report.");
    passes(&context);
    let launched = launches(&context, &lead);
    assert_eq!(launched.len(), 1);
    let message = launched[0]["message"].as_str().unwrap();
    assert!(message.contains("Look at the report."), "{message}");
    assert!(!message.contains("You are the chief now"), "{message}");
    assert_eq!(handoffs_of(&context, project.id).len(), before);
    context.close();
}

#[test]
fn a_lead_with_features_at_work_ends_twenty_turns_and_no_result_is_queued() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 1);
    let lead = leads[0].1.clone();
    let numbers = features(&context, project.id, &lead, &["Reports", "Exports"]);
    for turn in 0..20 {
        context.adapter.answer(&lead, &format!("{WORDS} ({turn})"));
        passes(&context);
    }
    no_result(&context, project.id, &numbers, "after twenty turns");
    context.close();
}

#[test]
fn a_lead_that_said_words_and_whose_window_exits_by_itself_gives_no_result() {
    for count in [1, 2] {
        let context = Context::new();
        let (project, leads) = staffed(&context, 1);
        let lead = leads[0].1.clone();
        let bodies: &[&str] = if count == 1 {
            &["Reports"]
        } else {
            &["Reports", "Exports"]
        };
        let numbers = features(&context, project.id, &lead, bodies);
        // The words are on its record, settled, and no pass saw them: the exit is first.
        context.adapter.answer(&lead, WORDS);
        context.exit(&lead);
        passes(&context);
        no_result(&context, project.id, &numbers, "after the exit");
        context.close();
    }
}

#[test]
fn a_lead_s_words_are_no_result_at_a_look_for_its_quota() {
    for quota in ["near", "refused"] {
        let context = Context::new();
        let (project, leads) = staffed(&context, 1);
        let lead = leads[0].1.clone();
        let numbers = features(&context, project.id, &lead, &["Reports"]);
        context.adapter.answer(&lead, WORDS);
        if quota == "near" {
            context.adapter.quota(&lead, Some(low(100)));
        } else {
            context
                .adapter
                .quota(&lead, Some(exhausted(None, Some(&soon(&context, 1)))));
        }
        passes(&context);
        no_result(&context, project.id, &numbers, quota);
        context.exit(&lead);
        passes(&context);
        no_result(&context, project.id, &numbers, quota);
        context.close();
    }
}

#[test]
fn cf_task_finish_on_a_feature_is_refused_in_the_words_it_has_today() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 1);
    let lead = leads[0].1.clone();
    let open_feature = {
        let number = feature(&context, project.id, &lead, "Reports");
        let refused = context
            .finish_task(project.id, number, "chief")
            .unwrap_err();
        (number, refused.to_string())
    };
    assert_eq!(
        open_feature.1,
        format!("cannot finish T-{}: it is queued", open_feature.0)
    );
    passes(&context);
    context.adapter.answer(&lead, "On it.");
    passes(&context);
    let refused = context
        .finish_task(project.id, open_feature.0, "chief")
        .unwrap_err();
    assert_eq!(
        refused.to_string(),
        format!(
            "cannot finish T-{}: no member's window works on it",
            open_feature.0
        )
    );
    context.close();
}

#[test]
fn a_lead_s_window_that_exits_by_itself_closes_nothing_else_and_the_human_is_told_once() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 2);
    let (first, second) = (leads[0].clone(), leads[1].clone());
    opened(&context, project.id, &first.1);
    opened(&context, project.id, &second.1);
    let number = context.give(project.id, "zeus", "Parser").task.number;
    passes(&context);
    context.adapter.busy(&second.1);
    let zeus = context.id(project.id, "chief");
    let before = context.dispatcher.pane(zeus);
    let worker = context.task(project.id, number).task.assignee.unwrap();
    let worker = context.id(project.id, &worker);
    context.exit(&first.1);
    passes(&context);
    assert_eq!(state_of(&context, project.id), "open");
    assert!(!open(&context, first.0));
    assert!(open(&context, second.0), "the sibling keeps its window");
    assert_eq!(context.dispatcher.pane(zeus), before);
    assert!(open(&context, worker), "the member goes on");
    assert_eq!(context.task(project.id, number).task.state, "working");
    let told = told_of(&context, project.id, &first.1);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].starts_with(&format!("@{}'s window closed.", first.1)),
        "{}",
        told[0]
    );
    passes(&context);
    assert_eq!(told_of(&context, project.id, &first.1).len(), 1);
    context.close();
}

#[test]
fn what_waits_for_a_lead_whose_window_closed_is_named_and_opens_it_once_on_its_conversation() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 1);
    let (id, lead) = leads[0].clone();
    opened(&context, project.id, &lead);
    context.adapter.busy(&lead);
    let waiting = context.note(project.id, "human", &lead, "And the exports.");
    passes(&context);
    context.exit(&lead);
    passes(&context);
    let told = told_of(&context, project.id, &lead);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].contains(&format!("m-{}", waiting.id)),
        "{}",
        told[0]
    );
    assert!(open(&context, id), "the message due to it opened it again");
    let launched = launches(&context, &lead);
    assert_eq!(launched.len(), 2, "once");
    assert!(
        launched[1]["resume"].is_string(),
        "on its conversation: {}",
        launched[1]
    );
    context.close();
}

#[test]
fn a_result_queued_after_a_lead_closed_opens_it_once_and_an_idle_closed_lead_stays_closed() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 1);
    let (id, lead) = leads[0].clone();
    opened(&context, project.id, &lead);
    context.exit(&lead);
    passes(&context);
    passes(&context);
    assert!(!open(&context, id), "nothing is due: nothing opens");
    assert_eq!(launches(&context, &lead).len(), 1);
    // A task of the lead's, whose result is then due to it.
    let number = context
        .create_task(
            project.id,
            NewTask {
                from: lead.clone(),
                to: Some("zeus".to_owned()),
                body: "Parser".to_owned(),
                ..NewTask::default()
            },
        )
        .task
        .number;
    passes(&context);
    context.adapter.answer("zeus", "Done, all green.");
    passes(&context);
    assert_eq!(context.task(project.id, number).task.state, "done");
    assert!(open(&context, id));
    assert_eq!(launches(&context, &lead).len(), 2, "once");
    context.close();
}

#[test]
fn nothing_is_launched_for_a_lead_that_is_closed_and_out_and_it_opens_when_back() {
    for first in [FirstMessage::Opened, FirstMessage::Delivered] {
        let context = Context::new();
        context.adapter.first.set(first);
        let (project, leads) = staffed(&context, 1);
        let (id, lead) = leads[0].clone();
        opened(&context, project.id, &lead);
        context.exit(&lead);
        passes(&context);
        let until = soon(&context, 1);
        context
            .ledger
            .borrow_mut()
            .mark_out(id, &until, "out of quota")
            .unwrap();
        let launched = launches(&context, &lead).len();
        let note = context.note(project.id, "human", &lead, "A result is in.");
        passes(&context);
        assert!(!open(&context, id), "{first:?}");
        assert_eq!(launches(&context, &lead).len(), launched, "{first:?}");
        assert_eq!(context.message(note.id).state, "queued", "{first:?}");
        context.advance(3_700_000);
        passes(&context);
        assert!(open(&context, id), "{first:?}: back, it opens");
        assert_eq!(launches(&context, &lead).len(), launched + 1, "{first:?}");
        context.close();
    }
}

#[test]
fn a_busy_model_s_refusal_of_a_lead_s_turn_holds_nothing_and_the_human_is_told() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 1);
    let (id, lead) = leads[0].clone();
    let numbers = features(&context, project.id, &lead, &["Reports"]);
    context.adapter.refuse(
        &lead,
        Quota::Busy {
            at: Some(now(&context)),
            because: "selected model is at capacity".to_owned(),
        },
    );
    passes(&context);
    assert_eq!(
        context
            .project(project.id)
            .participants
            .iter()
            .find(|p| p.id == id)
            .unwrap()
            .out_until,
        None
    );
    assert_eq!(context.task(project.id, numbers[0]).task.state, "working");
    let told = told_of(&context, project.id, &lead);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].starts_with(&format!("@{lead}'s turn failed:")),
        "{}",
        told[0]
    );
    context.close();
}

#[test]
fn a_lead_s_launch_that_never_came_up_is_tried_ever_more_slowly_and_a_closed_seat_is_not() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 1);
    let (id, lead) = leads[0].clone();
    context.host.refuse.set(true);
    context.note(project.id, "human", &lead, "Look at the report.");
    passes(&context);
    assert!(!open(&context, id));
    let told = told_of(&context, project.id, &lead);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].starts_with(&format!("@{lead} could not start:")),
        "{}",
        told[0]
    );
    let launched = launches(&context, &lead).len();
    context.host.refuse.set(false);
    passes(&context);
    assert_eq!(
        launches(&context, &lead).len(),
        launched,
        "not before the backoff"
    );
    context.advance(5_000);
    passes(&context);
    assert!(open(&context, id), "tried again");
    context.close();
}

#[test]
fn a_lead_s_window_that_went_before_it_came_up_is_tried_again_at_the_backoff() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 1);
    let (id, lead) = leads[0].clone();
    context.adapter.forgets_first_messages.set(true);
    let note = context.note(project.id, "human", &lead, "Look at the report.");
    context.pass().unwrap();
    assert!(open(&context, id));
    context.exit(&lead);
    context.adapter.forgets_first_messages.set(false);
    assert_eq!(state_of(&context, project.id), "open");
    let launched = launches(&context, &lead).len();
    passes(&context);
    assert_eq!(launches(&context, &lead).len(), launched, "not at once");
    assert_eq!(context.message(note.id).state, "queued", "it waits");
    let told = told_of(&context, project.id, &lead);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].starts_with(&format!("@{lead} could not start:")),
        "{}",
        told[0]
    );
    context.advance(5_000);
    passes(&context);
    assert_eq!(launches(&context, &lead).len(), launched + 1);
    context.close();
}

#[test]
fn a_lead_whose_model_is_gone_starts_on_the_default_and_the_note_names_it() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 1);
    let (id, lead) = leads[0].clone();
    *context.adapter.gone_words.borrow_mut() = Some("Unknown model".to_owned());
    *context.adapter.default.borrow_mut() = Ok(Some("claude-sonnet-5".to_owned()));
    context.adapter.forgets_first_messages.set(true);
    context.note(project.id, "human", &lead, "Look at the report.");
    context.pass().unwrap();
    context.adapter.forgets_first_messages.set(false);
    context.host.exits_showing(
        Some(1),
        None,
        Some(&["Error: Unknown model: 'claude-opus-5'"]),
    );
    context.exit(&lead);
    passes(&context);
    assert!(open(&context, id), "it opens again at once on the default");
    let told = told_of(&context, project.id, &lead);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].starts_with(&format!("@{lead}'s model, claude-opus-5,")),
        "{}",
        told[0]
    );
    assert!(
        told[0].ends_with(&format!("Edit @{lead} to pick another.")),
        "{}",
        told[0]
    );
    assert_eq!(state_of(&context, project.id), "open");
    context.close();
}

/// A task the person gave the chief, at work on it.
fn chief_holds(context: &Context, project: i64, body: &str) -> i64 {
    let number = context
        .create_task(
            project,
            NewTask {
                from: "human".to_owned(),
                to: Some("chief".to_owned()),
                body: body.to_owned(),
                ..NewTask::default()
            },
        )
        .task
        .number;
    passes(context);
    context.adapter.answer("chief", "On it.");
    passes(context);
    assert_eq!(context.task(project, number).task.state, "working");
    number
}

fn chief_id(context: &Context, project: i64) -> i64 {
    context.id(project, "chief")
}

fn results_of(context: &Context, project: i64, number: i64) -> usize {
    context
        .task(project, number)
        .messages
        .iter()
        .filter(|message| message.kind == "result")
        .count()
}

/// The ledger's removal as step 10c will make it, by hand: the lead leaves the project.
fn remove_by_hand(context: &Context, id: i64) {
    context
        .ledger
        .borrow()
        .sqlite()
        .execute(
            "UPDATE participant SET left_at = '2026-12-02T10:00:00.000Z' WHERE id = ?",
            [id],
        )
        .expect("removed by hand");
}

#[test]
fn the_close_still_suspends_a_project_with_leads_and_closes_every_window() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 2);
    for (_, lead) in &leads {
        opened(&context, project.id, lead);
    }
    let numbers = features(&context, project.id, &leads[0].1, &["Reports", "Exports"]);
    context.close_project(project.id).unwrap();
    assert_eq!(state_of(&context, project.id), "suspended");
    assert!(!open(&context, chief_id(&context, project.id)));
    for (id, lead) in &leads {
        assert!(!open(&context, *id), "@{lead}");
    }
    no_result(&context, project.id, &numbers, "after the close");
    context.close();
}

#[test]
fn the_chief_s_exit_with_a_lead_closes_its_lane_alone_and_what_it_said_is_no_result() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 1);
    let (lead_id, lead) = leads[0].clone();
    opened(&context, project.id, &lead);
    let held = chief_holds(&context, project.id, "Plan the week");
    let number = context.give(project.id, "zeus", "Parser").task.number;
    passes(&context);
    context.adapter.busy(&lead);
    let worker = context.task(project.id, number).task.assignee.unwrap();
    let worker = context.id(project.id, &worker);
    let lead_pane = context.dispatcher.pane(lead_id);
    let chief = chief_id(&context, project.id);
    // Its words are on its record, settled, and no pass saw them: the exit is first.
    context.adapter.answer("chief", "The plan is ready.");
    context.host.exits_showing(Some(0), None, Some(&["done"]));
    context.exit("chief");
    passes(&context);
    assert_eq!(state_of(&context, project.id), "open");
    assert!(!open(&context, chief), "only its own lane closed");
    assert_eq!(
        context.dispatcher.pane(lead_id),
        lead_pane,
        "the lead goes on"
    );
    assert!(open(&context, worker), "the member goes on");
    assert_eq!(context.task(project.id, number).task.state, "working");
    assert_eq!(context.task(project.id, held).task.state, "working");
    assert_eq!(
        results_of(&context, project.id, held),
        0,
        "no result of its words"
    );
    let told = told_of(&context, project.id, "chief");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].starts_with("@chief's window closed"), "{}", told[0]);
    assert!(
        told[0].contains("It opens again when a message is due to it."),
        "{}",
        told[0]
    );
    passes(&context);
    assert_eq!(told_of(&context, project.id, "chief").len(), 1, "once");
    // The worker's result is due to the chief: it opens once, on its conversation.
    assert_eq!(launches(&context, "chief").len(), 1);
    context.adapter.answer("zeus", "Done, all green.");
    passes(&context);
    assert_eq!(context.task(project.id, number).task.state, "done");
    assert!(open(&context, chief));
    let launched = launches(&context, "chief");
    assert_eq!(launched.len(), 2, "once");
    assert!(launched[1]["resume"].is_string(), "{}", launched[1]);
    assert_eq!(results_of(&context, project.id, held), 0);
    context.close();
}

#[test]
fn nothing_is_launched_for_a_chief_that_is_closed_and_out_beside_a_lead_and_it_opens_when_back() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 1);
    opened(&context, project.id, &leads[0].1);
    let chief = chief_id(&context, project.id);
    let number = context.give(project.id, "zeus", "Parser").task.number;
    passes(&context);
    context.exit("chief");
    passes(&context);
    let until = soon(&context, 1);
    context
        .ledger
        .borrow_mut()
        .mark_out(chief, &until, "out of quota")
        .unwrap();
    let launched = launches(&context, "chief").len();
    context.adapter.answer("zeus", "Done.");
    passes(&context);
    assert_eq!(context.task(project.id, number).task.state, "done");
    assert!(!open(&context, chief));
    assert_eq!(launches(&context, "chief").len(), launched);
    context.advance(3_700_000);
    passes(&context);
    assert!(open(&context, chief), "back, it opens");
    assert_eq!(launches(&context, "chief").len(), launched + 1);
    context.close();
}

#[test]
fn the_chief_s_exit_suspends_the_project_again_once_the_last_lead_is_removed() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 1);
    opened(&context, project.id, &leads[0].1);
    remove_by_hand(&context, leads[0].0);
    context.exit("chief");
    passes(&context);
    assert_eq!(state_of(&context, project.id), "suspended");
    context.close();
}

#[test]
fn the_chief_s_exit_beside_one_of_two_leads_removed_still_closes_its_lane_alone() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 2);
    remove_by_hand(&context, leads[0].0);
    context.exit("chief");
    passes(&context);
    assert_eq!(state_of(&context, project.id), "open");
    context.close();
}

#[test]
fn the_resume_opens_the_chief_then_each_lead_by_id_then_the_members_at_work() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 3);
    // The second lead never opened; the first holds two features.
    opened(&context, project.id, &leads[0].1);
    opened(&context, project.id, &leads[2].1);
    let numbers = features(&context, project.id, &leads[0].1, &["Reports", "Exports"]);
    let number = context.give(project.id, "zeus", "Parser").task.number;
    passes(&context);
    context.close_project(project.id).unwrap();
    let from = context.adapter.prepared().len();
    context.resume_project(project.id).unwrap();
    passes(&context);
    let worker = context.task(project.id, number).task.assignee.unwrap();
    assert_eq!(
        launched_since(&context, from),
        [
            "chief".to_owned(),
            leads[0].1.clone(),
            leads[1].1.clone(),
            leads[2].1.clone(),
            worker
        ],
        "the chief, each lead by id (an idle one too), the member"
    );
    for (id, lead) in &leads {
        assert!(open(&context, *id), "@{lead}");
    }
    for feature in &numbers {
        assert_eq!(context.task(project.id, *feature).task.state, "working");
    }
    context.close();
}

#[test]
fn a_lead_whose_harness_hangs_at_the_resume_holds_no_sibling() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 2);
    for (_, lead) in &leads {
        opened(&context, project.id, lead);
    }
    context.close_project(project.id).unwrap();
    let hanging = leads[0].1.clone();
    let release = context
        .adapter
        .prepare_holds
        .hold(move |args| args[0]["participant"]["handle"] == hanging);
    context.resume_project(project.id).unwrap();
    passes(&context);
    assert!(!open(&context, leads[0].0), "its harness hangs");
    assert!(open(&context, leads[1].0), "the sibling is up");
    assert!(open(&context, context.id(project.id, "chief")));
    release.open();
    context.settle();
    assert!(open(&context, leads[0].0));
    context.close();
}

#[test]
fn a_lead_out_of_quota_is_opened_by_the_resume_with_no_first_message() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 1);
    let (id, lead) = leads[0].clone();
    opened(&context, project.id, &lead);
    context.adapter.busy(&lead);
    context.close_project(project.id).unwrap();
    let note = context.note(project.id, "human", &lead, "A result is in.");
    context
        .ledger
        .borrow_mut()
        .mark_out(id, &soon(&context, 1), "out of quota")
        .unwrap();
    let launched = launches(&context, &lead).len();
    context.resume_project(project.id).unwrap();
    passes(&context);
    assert!(open(&context, id), "the Resume opens it");
    let after = launches(&context, &lead);
    assert_eq!(after.len(), launched + 1);
    assert!(
        after.last().unwrap()["message"].is_null(),
        "{}",
        after.last().unwrap()
    );
    assert_eq!(context.message(note.id).state, "queued");
    context.close();
}

#[test]
fn a_turn_the_quit_cut_is_told_as_cut_to_a_lead_the_resume_brings_back() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 1);
    let (_, lead) = leads[0].clone();
    opened(&context, project.id, &lead);
    context.note(project.id, "human", &lead, "Long work.");
    passes(&context);
    context.adapter.busy(&lead);
    context.close_project(project.id).unwrap();
    context.adapter.turn_began_with(&lead, None, "Long work.");
    context.resume_project(project.id).unwrap();
    passes(&context);
    let launched = launches(&context, &lead);
    let message = launched.last().unwrap()["message"].as_str().unwrap();
    assert!(
        message.contains("ConsensFlow stopped in the middle of your turn"),
        "{message}"
    );
    context.close();
}

#[test]
fn a_conversation_the_lead_s_harness_holds_nothing_of_opens_afresh_with_no_hand_over() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 1);
    let (_, lead) = leads[0].clone();
    opened(&context, project.id, &lead);
    context.adapter.holds_nothing(&lead);
    context.close_project(project.id).unwrap();
    context.resume_project(project.id).unwrap();
    passes(&context);
    let launched = launches(&context, &lead);
    let last = launched.last().unwrap();
    assert!(last["resume"].is_null(), "{last}");
    assert!(last["message"].is_null(), "{last}");
    assert!(handoffs_of(&context, project.id).is_empty());
    context.close();
}

#[test]
fn the_person_s_reopen_of_a_lead_s_window_opens_it_and_gives_nothing_while_it_is_out() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 1);
    let (id, lead) = leads[0].clone();
    opened(&context, project.id, &lead);
    context.exit(&lead);
    passes(&context);
    context
        .ledger
        .borrow_mut()
        .mark_out(id, &soon(&context, 1), "out of quota")
        .unwrap();
    let note = context.note(project.id, "human", &lead, "A result is in.");
    context.reopen_lead(project.id, id).unwrap();
    passes(&context);
    assert!(open(&context, id));
    let launched = launches(&context, &lead);
    assert!(launched.last().unwrap()["message"].is_null());
    assert_eq!(context.message(note.id).state, "queued");
    context.close();
}

#[test]
fn a_switch_of_the_chief_leaves_the_leads_their_windows() {
    let context = with_codex();
    let (project, leads) = staffed(&context, 2);
    for (_, lead) in &leads {
        opened(&context, project.id, lead);
    }
    let before: Vec<_> = leads
        .iter()
        .map(|(id, _)| context.dispatcher.pane(*id))
        .collect();
    context
        .switch_chief(project.id, to("codex", "astraeus"), SwitchWhen::Now, false)
        .unwrap();
    passes(&context);
    for ((id, _), pane) in leads.iter().zip(before) {
        assert_eq!(context.dispatcher.pane(*id), pane);
    }
    context.close();
}

#[test]
fn a_lead_s_window_the_host_refuses_to_close_is_named_by_the_project_s_close() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 1);
    let (id, lead) = leads[0].clone();
    let numbers = features(&context, project.id, &lead, &["Reports"]);
    let pane = context.dispatcher.pane(id).unwrap();
    let gates = context.host.hold_kills(&pane, &[true]);
    let closing = context.begin_close_project(project.id);
    context.settle();
    gates[0].open();
    context.settle();
    let refused = closing.take().expect("the close ended").unwrap_err();
    assert_eq!(
        refused.to_string(),
        format!("@{lead}'s window would not close: resume the project and close it again")
    );
    assert_eq!(context.dispatcher.pane(id), Some(pane));
    no_result(&context, project.id, &numbers, "after a refused close");
    context.close();
}

#[test]
fn a_lead_whose_window_was_given_up_and_came_up_after_all_is_a_closed_seat_when_it_goes() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 1);
    let (id, lead) = leads[0].clone();
    // The first window never comes up and is given up: the lead opens again at the backoff.
    *context.adapter.started.borrow_mut() =
        Some(std::rc::Rc::new(|| Err("it never came up".to_owned())));
    context.note(project.id, "human", &lead, "Look at the report.");
    passes(&context);
    assert!(!open(&context, id));
    *context.adapter.started.borrow_mut() = None;
    context.advance(5_000);
    passes(&context);
    assert!(open(&context, id), "tried again");
    context.adapter.answer(&lead, "Read.");
    passes(&context);
    let launched = launches(&context, &lead).len();
    context.exit(&lead);
    context.advance(600_000);
    passes(&context);
    assert!(
        !open(&context, id),
        "a seat the person closed is not tried again"
    );
    assert_eq!(launches(&context, &lead).len(), launched);
    context.close();
}

#[test]
fn try_again_now_brings_back_a_lead_that_is_closed_and_out_and_it_opens() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 1);
    let (id, lead) = leads[0].clone();
    opened(&context, project.id, &lead);
    context.exit(&lead);
    passes(&context);
    context
        .ledger
        .borrow_mut()
        .mark_out(id, &soon(&context, 5), "out of quota")
        .unwrap();
    context.note(project.id, "human", &lead, "A result is in.");
    passes(&context);
    assert!(!open(&context, id));
    context.back_from_quota(project.id, &lead).unwrap();
    passes(&context);
    assert!(open(&context, id));
    context.close();
}

#[test]
fn what_waits_for_a_lead_opened_out_of_quota_goes_in_once_it_is_back() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 1);
    let (id, lead) = leads[0].clone();
    opened(&context, project.id, &lead);
    context.close_project(project.id).unwrap();
    let note = context.note(project.id, "human", &lead, "A result is in.");
    context
        .ledger
        .borrow_mut()
        .mark_out(id, &soon(&context, 1), "out of quota")
        .unwrap();
    context.resume_project(project.id).unwrap();
    passes(&context);
    assert_eq!(context.message(note.id).state, "queued");
    context.advance(3_700_000);
    passes(&context);
    assert_ne!(context.message(note.id).state, "queued");
    assert_eq!(
        launches(&context, &lead).len(),
        2,
        "its window waited for it"
    );
    context.close();
}

#[test]
fn a_lead_whose_record_cannot_show_a_cut_is_told_of_none() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 1);
    let (_, lead) = leads[0].clone();
    opened(&context, project.id, &lead);
    context.adapter.busy(&lead);
    context.close_project(project.id).unwrap();
    context.adapter.cannot_tell_a_cut(&lead);
    context.resume_project(project.id).unwrap();
    passes(&context);
    let launched = launches(&context, &lead);
    assert!(
        launched.last().unwrap()["message"].is_null(),
        "{}",
        launched.last().unwrap()
    );
    context.close();
}

#[test]
fn a_restart_and_a_resume_leave_a_lead_s_features_at_work() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 1);
    let (id, lead) = leads[0].clone();
    let numbers = features(&context, project.id, &lead, &["Reports", "Exports"]);
    let engine = context.make();
    engine.settle_after_restart().unwrap();
    context
        .ledger
        .borrow_mut()
        .set_project_state(project.id, "suspended")
        .unwrap();
    engine.resume_project(project.id).unwrap();
    context.settle();
    assert!(engine.pane(id).is_some());
    no_result(&context, project.id, &numbers, "after a restart");
    context.close();
}

/// `seconds` of the engine's time, a step every ten seconds, a look at each window's screen at
/// each (the trust watch's sleep, which only the test ends).
fn wait(context: &Context, seconds: i64) {
    for _ in 0..seconds / 10 {
        context.advance(10_000);
        context.timers.fire_next();
        context.settle();
        context.pass().unwrap();
    }
}

#[test]
fn a_lead_s_window_that_shows_no_prompt_is_told_by_its_name() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 1);
    let (_, lead) = leads[0].clone();
    context.adapter.first.set(FirstMessage::Delivered);
    context.adapter.asks_to_trust("/work/app", true);
    context
        .host
        .set_snapshot(serde_json::json!({ "screenQuietMs": 5000, "tail": ["Something else"] }));
    context.note(project.id, "human", &lead, "Look at the report.");
    context.pass().unwrap();
    wait(&context, 150);
    let told = told_of(&context, project.id, &lead);
    assert_eq!(
        told,
        [format!(
            "@{lead}'s window has shown no prompt for 2 minutes; the message for it is waiting. Look at its terminal."
        )]
    );
    // The trust watch sleeps between its looks: its window gone, one more wake ends it.
    context.close_project(project.id).unwrap();
    context.timers.fire_next();
    context.settle();
    context.close();
}

#[test]
fn a_lead_read_at_work_at_its_prompt_sends_the_human_to_its_inbox() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 1);
    let (_, lead) = leads[0].clone();
    opened(&context, project.id, &lead);
    context.adapter.busy(&lead);
    context.adapter.with(&lead, |agent| agent.at_prompt = true);
    context.note(project.id, "human", &lead, "And the exports.");
    for _ in 0..12 {
        context.advance(60_000);
        context.pass().unwrap();
    }
    let told = to_human(&context, project.id);
    assert!(
        told.iter().any(|body| body.contains(&format!(
            "ConsensFlow may be misreading it, and @{lead}'s inbox on the board shows what waits"
        ))),
        "{told:?}"
    );
    context.close();
}

#[test]
fn a_close_while_a_message_is_on_its_way_to_a_lead_keeps_it_for_the_resume() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 1);
    let (id, lead) = leads[0].clone();
    context.adapter.forgets_first_messages.set(true);
    let note = context.note(project.id, "human", &lead, "Look at the report.");
    context.pass().unwrap();
    assert!(open(&context, id));
    context.close_project(project.id).unwrap();
    context.adapter.forgets_first_messages.set(false);
    assert!(!open(&context, id));
    let waiting = context.message(note.id);
    assert_eq!((waiting.state.as_str(), waiting.attempts), ("queued", 0));
    context.resume_project(project.id).unwrap();
    passes(&context);
    assert_eq!(context.message(note.id).state, "delivered");
    context.close();
}

#[test]
fn a_lead_whose_launch_fails_at_the_resume_is_asked_once_and_keeps_its_features_at_work() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 1);
    let (id, lead) = leads[0].clone();
    let numbers = features(&context, project.id, &lead, &["Reports", "Exports"]);
    context.close_project(project.id).unwrap();
    let asked = std::rc::Rc::new(std::cell::Cell::new(0));
    let (counted, handle) = (std::rc::Rc::clone(&asked), lead.clone());
    *context.adapter.prepare.borrow_mut() = Some(std::rc::Rc::new(move |launch: &Value| {
        if launch["participant"]["handle"] != handle {
            return Ok(());
        }
        counted.set(counted.get() + 1);
        Err("its harness would not prepare".to_owned())
    }));
    context.resume_project(project.id).unwrap();
    context.settle();
    assert_eq!(asked.get(), 1, "one launch, however many features");
    assert!(!open(&context, id));
    no_result(&context, project.id, &numbers, "after a failed launch");
    context.close();
}

const CUT: &str = "ConsensFlow stopped in the middle of your turn";
const NEWER: &str = "Stop that work; handle the new plan.";

/// What `handle`'s window was given, in the order its record took it.
fn given(context: &Context, handle: &str) -> Vec<String> {
    context
        .adapter
        .agent(handle)
        .items
        .iter()
        .filter(|item| item.role == Role::User)
        .map(|item| item.text.to_string())
        .collect()
}

/// Where the cut note and the newer words are among what the window was given.
fn places(context: &Context, handle: &str) -> (Option<usize>, Option<usize>) {
    let given = given(context, handle);
    let at = |words: &str| given.iter().position(|text| text.contains(words));
    (at(CUT), at(NEWER))
}

/// A lead whose turn the Close cut, with newer words waiting, resumed while it is out.
fn cut_and_out(context: &Context) -> (ProjectView, i64, String) {
    let (project, leads) = staffed(context, 1);
    let (id, lead) = leads[0].clone();
    opened(context, project.id, &lead);
    context.note(project.id, "human", &lead, "Long work.");
    passes(context);
    context.adapter.busy(&lead);
    context.close_project(project.id).unwrap();
    context.adapter.turn_began_with(&lead, None, "Long work.");
    context.note(project.id, "human", &lead, NEWER);
    context
        .ledger
        .borrow_mut()
        .mark_out(id, &soon(context, 1), "out of quota")
        .unwrap();
    (project, id, lead)
}

fn pending_notes(context: &Context, lead: i64) -> Vec<String> {
    context
        .ledger
        .borrow()
        .pending(lead)
        .unwrap()
        .into_iter()
        .map(|message| message.body)
        .collect()
}

#[test]
fn a_lead_back_from_quota_is_told_its_turn_was_cut_before_what_waited() {
    let context = Context::new();
    let (project, id, lead) = cut_and_out(&context);
    context.resume_project(project.id).unwrap();
    passes(&context);
    assert!(open(&context, id));
    assert_eq!(places(&context, &lead), (None, None), "out: given nothing");
    context.back_from_quota(project.id, &lead).unwrap();
    passes(&context);
    let (cut, newer) = places(&context, &lead);
    assert!(
        cut.is_some() && newer.is_none(),
        "{:?}",
        given(&context, &lead)
    );
    context.adapter.answer(&lead, "Going on.");
    passes(&context);
    let (cut, newer) = places(&context, &lead);
    assert!(cut < newer, "{:?}", given(&context, &lead));
    context.close();
}

#[test]
fn a_lead_whose_resume_failed_to_open_is_told_its_turn_was_cut_before_what_waited() {
    let context = Context::new();
    let (project, id, lead) = cut_and_out(&context);
    context.advance(3_700_000);
    let handle = lead.clone();
    *context.adapter.prepare.borrow_mut() = Some(std::rc::Rc::new(move |launch: &Value| {
        if launch["participant"]["handle"] == handle {
            return Err("its harness would not prepare".to_owned());
        }
        Ok(())
    }));
    context.resume_project(project.id).unwrap();
    context.settle();
    assert!(!open(&context, id));
    *context.adapter.prepare.borrow_mut() = None;
    context.advance(5_000);
    passes(&context);
    assert!(open(&context, id));
    let launched = launches(&context, &lead);
    let message = launched.last().unwrap()["message"].as_str().unwrap();
    assert!(message.contains(CUT), "{message}");
    context.close();
}

#[test]
fn the_person_s_newer_words_in_the_terminal_take_back_the_word_to_go_on() {
    let context = Context::new();
    // A resumed window's record holds its history, as every harness's does.
    context.adapter.resumes_records.set(true);
    let (project, id, lead) = cut_and_out(&context);
    context.resume_project(project.id).unwrap();
    passes(&context);
    assert!(pending_notes(&context, id)
        .iter()
        .any(|body| body.starts_with(CUT)));
    // The person types into the lead's terminal while it waits for its quota.
    context
        .adapter
        .begins_its_own_turn(&lead, "Drop it, do this instead.", &now(&context));
    context.pass().unwrap();
    context
        .adapter
        .ends_its_own_turn(&lead, "Done instead.", &now(&context));
    passes(&context);
    context.back_from_quota(project.id, &lead).ok();
    passes(&context);
    passes(&context);
    assert_eq!(
        places(&context, &lead).0,
        None,
        "{:?}",
        given(&context, &lead)
    );
    assert!(!pending_notes(&context, id)
        .iter()
        .any(|body| body.starts_with(CUT)));
    context.close();
}

/// A lead that opened, was closed by the person, and has nothing waiting.
fn closed_idle(context: &Context) -> (ProjectView, i64, String) {
    let (project, leads) = staffed(context, 1);
    let (id, lead) = leads[0].clone();
    opened(context, project.id, &lead);
    context.exit(&lead);
    passes(context);
    assert!(!open(context, id));
    assert!(context.ledger.borrow().pending(id).unwrap().is_empty());
    (project, id, lead)
}

fn could_not_start(context: &Context, project: i64, lead: &str) -> usize {
    told_of(context, project, lead)
        .iter()
        .filter(|body| body.contains("could not start"))
        .count()
}

#[test]
fn a_reopen_the_host_refused_is_tried_again_with_nothing_queued() {
    let context = Context::new();
    let (project, id, lead) = closed_idle(&context);
    context.host.refuse.set(true);
    context.reopen_lead(project.id, id).unwrap();
    context.settle();
    assert!(!open(&context, id));
    context.host.refuse.set(false);
    for _ in 0..60 {
        context.advance(10_000);
        context.pass().unwrap();
    }
    assert!(open(&context, id), "ConsensFlow said it tries again");
    assert_eq!(could_not_start(&context, project.id, &lead), 1);
    let launched = launches(&context, &lead).len();
    // Up, and closed by the person: a closed seat, tried no more.
    context.exit(&lead);
    context.advance(600_000);
    passes(&context);
    assert!(!open(&context, id));
    assert_eq!(launches(&context, &lead).len(), launched);
    context.close();
}

#[test]
fn a_reopen_that_keeps_failing_is_tried_ever_more_slowly_even_while_the_lead_is_out() {
    let context = Context::new();
    let (project, id, lead) = closed_idle(&context);
    context
        .ledger
        .borrow_mut()
        .mark_out(id, &soon(&context, 5), "out of quota")
        .unwrap();
    let handle = lead.clone();
    *context.adapter.prepare.borrow_mut() = Some(std::rc::Rc::new(move |launch: &Value| {
        if launch["participant"]["handle"] == handle {
            return Err("its harness would not prepare".to_owned());
        }
        Ok(())
    }));
    let before = launches(&context, &lead).len();
    context.reopen_lead(project.id, id).unwrap();
    context.settle();
    for _ in 0..60 {
        context.advance(1_000);
        context.pass().unwrap();
    }
    let tried = context.adapter.prepared().len();
    *context.adapter.prepare.borrow_mut() = None;
    context.advance(700_000);
    passes(&context);
    assert!(open(&context, id), "out or not, the person asked for it");
    assert_eq!(launches(&context, &lead).len(), before + 1, "{tried}");
    assert!(launches(&context, &lead).last().unwrap()["message"].is_null());
    assert_eq!(could_not_start(&context, project.id, &lead), 1);
    context.close();
}

#[test]
fn a_reopened_window_that_goes_before_it_is_seen_up_is_tried_again() {
    let context = Context::new();
    let (project, id, lead) = closed_idle(&context);
    context.reopen_lead(project.id, id).unwrap();
    context.settle();
    assert!(open(&context, id));
    context.exit(&lead);
    assert!(!open(&context, id));
    context.advance(5_000);
    passes(&context);
    assert!(open(&context, id));
    assert_eq!(could_not_start(&context, project.id, &lead), 1);
    context.close();
}

/// The notes the human was given since the first `after` of them.
fn heard_since(context: &Context, project: i64, after: &[String]) -> Vec<String> {
    to_human(context, project)
        .into_iter()
        .filter(|body| !after.contains(body))
        .collect()
}

#[test]
fn one_exit_of_a_lead_s_window_that_left_work_running_is_one_notice() {
    for came_up in [true, false] {
        let context = Context::new();
        let (project, leads) = staffed(&context, 1);
        let (_, lead) = leads[0].clone();
        if came_up {
            opened(&context, project.id, &lead);
        } else {
            context.adapter.forgets_first_messages.set(true);
            context.note(project.id, "human", &lead, "Look at the report.");
            context.pass().unwrap();
            context.adapter.forgets_first_messages.set(false);
        }
        let before = to_human(&context, project.id);
        context.host.exits_leaving(&["python3 serve.py"]);
        context.exit(&lead);
        context.pass().unwrap();
        let heard = heard_since(&context, project.id, &before);
        assert_eq!(heard.len(), 1, "came up {came_up}: {heard:?}");
        assert!(heard[0].contains("python3"), "{}", heard[0]);
        assert!(heard[0].contains(&format!("@{lead}")), "{}", heard[0]);
        context.close();
    }
}

#[test]
fn a_second_failed_start_still_tells_what_that_window_left_running() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 1);
    let (_, lead) = leads[0].clone();
    context.adapter.forgets_first_messages.set(true);
    context.note(project.id, "human", &lead, "Look at the report.");
    context.pass().unwrap();
    context.exit(&lead);
    context.advance(5_000);
    passes(&context);
    let before = to_human(&context, project.id);
    context.host.exits_leaving(&["python3 serve.py"]);
    context.exit(&lead);
    context.pass().unwrap();
    context.adapter.forgets_first_messages.set(false);
    let heard = heard_since(&context, project.id, &before);
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert!(heard[0].contains("python3"), "{}", heard[0]);
    context.close();
}

#[test]
fn a_lead_s_proven_answer_is_not_collected_at_a_count_at_its_limit() {
    let context = Context::new();
    let (project, leads) = staffed(&context, 1);
    let lead = leads[0].1.clone();
    let numbers = features(&context, project.id, &lead, &["Reports"]);
    context.adapter.answer(&lead, WORDS);
    context.adapter.quota(
        &lead,
        Some(Quota::Usage {
            level: Level::Exhausted,
            used_percent: Some(100.into()),
            resets_at: Some(soon(&context, 1)),
        }),
    );
    passes(&context);
    no_result(&context, project.id, &numbers, "at a count at its limit");
    context.close();
}

#[test]
fn the_role_note_typed_into_a_lead_s_window_takes_back_no_word_to_go_on() {
    let context = Context::new();
    context.adapter.resumes_records.set(true);
    let (project, id, lead) = cut_and_out(&context);
    context.resume_project(project.id).unwrap();
    passes(&context);
    // A paste of ConsensFlow's own is no newer word of anyone's.
    context.adapter.begins_its_own_turn(
        &lead,
        "[ConsensFlow m-99 · note from ConsensFlow]\nYour role now.",
        &now(&context),
    );
    context.pass().unwrap();
    context
        .adapter
        .ends_its_own_turn(&lead, "Noted.", &now(&context));
    passes(&context);
    assert!(pending_notes(&context, id)
        .iter()
        .any(|body| body.starts_with(CUT)));
    context.close();
}

#[test]
fn a_reopen_asked_before_a_close_ends_with_it() {
    let context = Context::new();
    let (project, id, lead) = closed_idle(&context);
    context.host.refuse.set(true);
    context.reopen_lead(project.id, id).unwrap();
    context.settle();
    context.host.refuse.set(false);
    context.close_project(project.id).unwrap();
    let handle = lead.clone();
    *context.adapter.prepare.borrow_mut() = Some(std::rc::Rc::new(move |launch: &Value| {
        if launch["participant"]["handle"] == handle {
            return Err("its harness would not prepare".to_owned());
        }
        Ok(())
    }));
    context.resume_project(project.id).unwrap();
    context.settle();
    *context.adapter.prepare.borrow_mut() = None;
    let launched = launches(&context, &lead).len();
    context.advance(700_000);
    passes(&context);
    // The Resume's own failure is tried again when something comes for it, as it says.
    assert!(!open(&context, id));
    assert_eq!(launches(&context, &lead).len(), launched);
    context.close();
}

/// The harnesses whose launch's first message is handed over once the window is up.
const POST_LAUNCH: [&str; 4] = ["claude-code", "codex", "pi", "muse"];

const TYPED: &str = "Drop that old work. The replacement task is final.";

/// A lead on `harness` whose turn the Close cut, resumed in good quota, its window's first
/// message (the word to go on) held for words the person has not sent. A note waits behind it.
fn cut_held_for_typing(harness: &str) -> (Context, ProjectView, i64, String) {
    let context = Context::made(Made {
        harnesses: vec!["claude-code", "codex", "pi", "muse"],
        ..Made::default()
    });
    context.adapter.resumes_records.set(true);
    let project = context.with_staff(&["zeus"]);
    context.pass().unwrap();
    let (id, lead) = add_lead(&context, project.id, harness, "reports");
    opened(&context, project.id, &lead);
    context.note(project.id, "human", &lead, "Long work.");
    passes(&context);
    context.adapter.busy(&lead);
    context.close_project(project.id).unwrap();
    context.adapter.turn_began_with(&lead, None, "Long work.");
    context.adapter.first.set(FirstMessage::Delivered);
    *context.adapter.ready.borrow_mut() =
        Some(std::rc::Rc::new(|| Ok(Readiness::Held(Held::Unsent))));
    context.resume_project(project.id).unwrap();
    passes(&context);
    context.note(project.id, "human", &lead, "A result is in.");
    passes(&context);
    assert!(open(&context, id), "{harness}");
    assert_eq!(places(&context, &lead).0, None, "{harness}: held");
    (context, project, id, lead)
}

fn cut_state(context: &Context, lead: i64) -> String {
    context
        .inbox(lead)
        .into_iter()
        .find(|message| message.body.starts_with(CUT))
        .expect("the word to go on")
        .state
}

#[test]
fn newer_words_take_back_the_word_to_go_on_that_waits_to_be_pasted() {
    // Every harness is run before any is judged: each one's failure is named.
    let mut wrong = Vec::new();
    for harness in POST_LAUNCH {
        let (context, _, id, lead) = cut_held_for_typing(harness);
        assert_eq!(cut_state(&context, id), "delivering", "{harness}");
        context.advance(2000);
        context
            .adapter
            .begins_its_own_turn(&lead, TYPED, &now(&context));
        passes(&context);
        context.advance(2000);
        context.adapter.ends_its_own_turn(
            &lead,
            "I completed the replacement task.",
            &now(&context),
        );
        passes(&context);
        // The box clears.
        *context.adapter.ready.borrow_mut() = None;
        passes(&context);
        if places(&context, &lead).0.is_some() {
            wrong.push(format!("{harness}: told to go on after the newer words"));
        }
        let state = cut_state(&context, id);
        if state != "cancelled" {
            wrong.push(format!("{harness}: the word to go on is {state}"));
        }
        // What waited behind it goes in.
        let given = given(&context, &lead);
        if !given.iter().any(|text| text.contains("A result is in.")) {
            wrong.push(format!("{harness}: what waited behind it never went in"));
        }
        context.close();
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn the_word_to_go_on_held_for_typing_goes_in_once_the_box_clears_with_nothing_newer() {
    for harness in POST_LAUNCH {
        let (context, _, id, lead) = cut_held_for_typing(harness);
        *context.adapter.ready.borrow_mut() = None;
        passes(&context);
        assert!(places(&context, &lead).0.is_some(), "{harness}");
        assert_ne!(cut_state(&context, id), "cancelled", "{harness}");
        context.close();
    }
}

/// Passes with the pacing's settle gone by between them.
fn settled(context: &Context) {
    for _ in 0..4 {
        passes(context);
        context.advance(4000);
    }
}

/// The person sends their words in the middle of the very look that finds the window ready.
fn types_as_it_is_found_ready(context: &Context, lead: &str) {
    let adapter = std::rc::Rc::clone(&context.adapter);
    let at = now(context);
    let handle = lead.to_owned();
    let sent = std::cell::Cell::new(false);
    *context.adapter.ready.borrow_mut() = Some(std::rc::Rc::new(move || {
        if !sent.replace(true) {
            adapter.begins_its_own_turn(&handle, TYPED, &at);
            adapter.ends_its_own_turn(&handle, "Done instead.", &at);
        }
        Ok(Readiness::Ready)
    }));
}

#[test]
fn words_that_arrive_while_a_first_message_s_window_is_made_ready_keep_it_out() {
    let (context, _, id, lead) = cut_held_for_typing("claude-code");
    types_as_it_is_found_ready(&context, &lead);
    passes(&context);
    passes(&context);
    assert_eq!(
        places(&context, &lead).0,
        None,
        "{:?}",
        given(&context, &lead)
    );
    assert_eq!(cut_state(&context, id), "cancelled");
    context.close();
}

#[test]
fn words_that_arrive_while_an_open_window_is_made_ready_keep_the_queued_word_out() {
    // With the pacing's settle, as the product runs: its fresh look comes before the paste.
    let context = Context::made(Made {
        settle_ms: 3_000,
        ..Made::default()
    });
    context.adapter.resumes_records.set(true);
    let (project, leads) = staffed(&context, 1);
    let (id, lead) = leads[0].clone();
    context.note(project.id, "human", &lead, "Look at the report.");
    settled(&context);
    context.adapter.answer(&lead, "Read.");
    settled(&context);
    context.note(project.id, "human", &lead, "Long work.");
    settled(&context);
    context.adapter.busy(&lead);
    context.close_project(project.id).unwrap();
    context.adapter.turn_began_with(&lead, None, "Long work.");
    context
        .ledger
        .borrow_mut()
        .mark_out(id, &soon(&context, 1), "out of quota")
        .unwrap();
    context.resume_project(project.id).unwrap();
    settled(&context);
    *context.adapter.ready.borrow_mut() =
        Some(std::rc::Rc::new(|| Ok(Readiness::Held(Held::Unsent))));
    context.back_from_quota(project.id, &lead).unwrap();
    settled(&context);
    assert_eq!(places(&context, &lead).0, None);
    assert_eq!(cut_state(&context, id), "queued");
    types_as_it_is_found_ready(&context, &lead);
    settled(&context);
    assert_eq!(
        places(&context, &lead).0,
        None,
        "{:?}",
        given(&context, &lead)
    );
    assert_eq!(cut_state(&context, id), "cancelled");
    context.close();
}

/// A chief beside a lead that is out of quota is given no hand-over it was owed (a switch whose
/// first window went before showing it) at a reopen or a Resume: it stays queued until the
/// chief is back (review of T-2596).
#[test]
fn a_chief_out_of_quota_beside_a_lead_is_given_no_handoff_at_a_reopen_or_a_resume() {
    for resume in [false, true] {
        let context = with_codex();
        let project = context.with_staff(&["zeus"]);
        context.pass().unwrap();
        context.adapter.answer("chief", "Hello");
        context.pass().unwrap();
        add_lead(&context, project.id, "claude-code", "docs");
        context
            .switch_chief(project.id, to("codex", "astraeus"), SwitchWhen::Now, false)
            .unwrap();
        context.codex.with("chief", |agent| agent.items.clear());
        let handoff = handoffs_of(&context, project.id).remove(0);
        // The window goes before it shows the hand-over: the project stays open beside a lead.
        context.exit("chief");
        passes(&context);
        assert_eq!(state_of(&context, project.id), "open");
        assert_eq!(context.message(handoff.id).state, "queued");
        let chief = chief_id(&context, project.id);
        let until = soon(&context, 1);
        context
            .ledger
            .borrow_mut()
            .mark_out(chief, &until, "out of quota")
            .unwrap();
        let launched = context.codex.prepared().len();
        if resume {
            context.close_project(project.id).unwrap();
            context.resume_project(project.id).unwrap();
        } else {
            context.reopen_chief(project.id).unwrap();
        }
        passes(&context);
        assert!(
            open(&context, chief),
            "resume {resume}: the person's ask opens it"
        );
        assert_eq!(
            context.message(handoff.id).state,
            "queued",
            "resume {resume}: kept for when it is back"
        );
        let launch = &context.codex.prepared()[launched];
        assert!(launch["message"].is_null(), "resume {resume}: {launch}");
        context.close();
    }
}

/// A reopen of a window that is open leaves nothing asked: its exit with an empty queue does
/// not bring it back (review of T-2596).
#[test]
fn a_reopen_of_an_open_coordinator_is_not_kept_and_its_exit_with_nothing_queued_stays_closed() {
    for who in ["chief", "lead"] {
        let context = Context::new();
        let (project, leads) = staffed(&context, 1);
        let (lead_id, lead) = leads[0].clone();
        opened(&context, project.id, &lead);
        let handle = if who == "chief" {
            "chief".to_owned()
        } else {
            lead.clone()
        };
        let id = if who == "chief" {
            chief_id(&context, project.id)
        } else {
            lead_id
        };
        for _ in 0..2 {
            if who == "chief" {
                context.reopen_chief(project.id).unwrap();
            } else {
                context.reopen_lead(project.id, lead_id).unwrap();
            }
        }
        let launched = launches(&context, &handle).len();
        context.exit(&handle);
        passes(&context);
        passes(&context);
        assert!(!open(&context, id), "{who}");
        assert_eq!(
            launches(&context, &handle).len(),
            launched,
            "{who}: not relaunched"
        );
        context.close();
    }
}

/// An exit that comes while a launch's first message is on its way, and whose settling a
/// replacement launch overtakes, still tells the human once, and leaves the replacement alone.
#[test]
fn an_exit_overtaken_by_a_replacement_launch_still_tells_the_human_once() {
    for who in ["chief", "lead"] {
        let context = Context::new();
        let (project, leads) = staffed(&context, 1);
        let (lead_id, lead) = leads[0].clone();
        opened(&context, project.id, &lead);
        let handle = if who == "chief" {
            "chief".to_owned()
        } else {
            lead.clone()
        };
        let id = if who == "chief" {
            chief_id(&context, project.id)
        } else {
            lead_id
        };
        // The window closed by itself, and a message due to it opens it again with that message
        // on its way and not yet shown in its record.
        context.exit(&handle);
        passes(&context);
        let before = told_of(&context, project.id, &handle).len();
        context.adapter.forgets_first_messages.set(true);
        context.note(project.id, "human", &handle, "And the exports.");
        context.pass().unwrap();
        assert!(open(&context, id), "{who}: opened for the message");
        let reading = context.adapter.record_holds.hold(|_| true);
        let exiting = context.begin_exit(&handle);
        context.settle();
        // The replacement is asked for while the exit still settles.
        if who == "chief" {
            context.reopen_chief(project.id).unwrap();
        } else {
            context.reopen_lead(project.id, lead_id).unwrap();
        }
        reading.open();
        context.finish(exiting);
        passes(&context);
        let told = told_of(&context, project.id, &handle);
        assert_eq!(told.len(), before + 1, "{who}: {told:?}");
        assert!(open(&context, id), "{who}: the replacement stays");
        assert_eq!(state_of(&context, project.id), "open");
        context.close();
    }
}

mod timing;
