//! A coordinator's window at the edges of its own timing (the second review of step 22, T-2604):
//! a hand-over held while the chief is out, a reopen asked while a window comes up or is read,
//! and an old window's exit that settles after a replacement opened.

use cf_engine::testing::Context;
use cf_engine::SwitchWhen;
use cf_ledger::{ProjectView, SpecsChange};

use super::{add_lead, chief_id, open, opened, passes, staffed, state_of};
use crate::chiefs::{handoffs_of, to, to_human, with_codex};
use crate::fixtures::soon;

/// The handle and participant id of the chief (`who` "chief") or of the project's one lead.
fn seat(
    context: &Context,
    project: &ProjectView,
    lead: &(i64, String),
    who: &str,
) -> (String, i64) {
    if who == "chief" {
        ("chief".to_owned(), chief_id(context, project.id))
    } else {
        (lead.1.clone(), lead.0)
    }
}

/// The person's reopen of the chief's or the lead's window.
fn reopen(context: &Context, project: i64, lead: i64, who: &str) {
    if who == "chief" {
        context.reopen_chief(project).unwrap();
    } else {
        context.reopen_lead(project, lead).unwrap();
    }
}

/// How many notes told the human that `handle`'s window could not start.
fn failed_starts(context: &Context, project: i64, handle: &str) -> usize {
    let name = if handle == "chief" {
        "The chief".to_owned()
    } else {
        format!("@{handle}")
    };
    to_human(context, project)
        .iter()
        .filter(|body| body.starts_with(&format!("{name} could not start")))
        .count()
}

/// A Codex chief beside a lead, switched in, whose first window went before showing its
/// hand-over: the project stays open with the hand-over queued. An older note waits for it.
fn switched_and_gone(context: &Context) -> (ProjectView, i64, i64, i64) {
    let project = context.with_staff(&["zeus"]);
    context.pass().unwrap();
    context.adapter.answer("chief", "Hello");
    context.pass().unwrap();
    add_lead(context, project.id, "claude-code", "docs");
    let older = context.note(project.id, "human", "chief", "Review the earlier question.");
    context
        .switch_chief(project.id, to("codex", "astraeus"), SwitchWhen::Now, false)
        .unwrap();
    context.codex.with("chief", |agent| agent.items.clear());
    let handoff = handoffs_of(context, project.id).remove(0);
    context.exit("chief");
    passes(context);
    assert_eq!(state_of(context, project.id), "open");
    assert_eq!(context.message(handoff.id).state, "queued");
    let chief = chief_id(context, project.id);
    (project, chief, older.id, handoff.id)
}

/// Passes until either of `older` and `handoff` leaves the queue: the hand-over is the one.
fn hand_over_goes_first(context: &Context, older: i64, handoff: i64, case: &str) {
    for _ in 0..50 {
        context.advance(1000);
        context.pass().unwrap();
        let (first, second) = (context.message(handoff).state, context.message(older).state);
        if first != "queued" || second != "queued" {
            assert_ne!(
                first, "queued",
                "{case}: m-{older} is {second} before the hand-over"
            );
            return;
        }
    }
    panic!("{case}: the hand-over never went");
}

/// A chief out of quota beside a lead opens at a reopen or a Resume with its hand-over held; once
/// it is back, the hand-over goes before an older note, after the replacement of its role where
/// that changed.
#[test]
fn a_hand_over_held_while_the_chief_is_out_goes_before_older_notes_once_it_is_back() {
    for resume in [false, true] {
        for role_changed in [false, true] {
            let case = format!("resume {resume}, role changed {role_changed}");
            let context = with_codex();
            context.codex.keeps_first_instructions.set(role_changed);
            let (project, chief, older, handoff) = switched_and_gone(&context);
            context
                .ledger
                .borrow_mut()
                .mark_out(chief, &soon(&context, 1), "out of quota")
                .unwrap();
            if role_changed {
                let specs = SpecsChange {
                    on: Some(true),
                    ..Default::default()
                };
                context
                    .ledger
                    .borrow_mut()
                    .set_specs(project.id, &specs)
                    .unwrap();
            }
            let launched = context.codex.prepared().len();
            if resume {
                context.close_project(project.id).unwrap();
                context.resume_project(project.id).unwrap();
            } else {
                context.reopen_chief(project.id).unwrap();
            }
            passes(&context);
            assert!(open(&context, chief), "{case}");
            assert!(
                context.codex.prepared()[launched]["message"].is_null(),
                "{case}"
            );
            assert_eq!(context.message(handoff).state, "queued", "{case}");
            assert_eq!(context.message(older).state, "queued", "{case}");
            context.back_from_quota(project.id, "chief").unwrap();
            if role_changed {
                let role = *context
                    .ledger
                    .borrow()
                    .role_notes_to(chief)
                    .unwrap()
                    .last()
                    .expect("a replacement of the role");
                for _ in 0..15 {
                    context.advance(1000);
                    context.pass().unwrap();
                    assert_eq!(
                        context.message(handoff).state,
                        "queued",
                        "{case}: role first"
                    );
                    assert_eq!(context.message(older).state, "queued", "{case}: role first");
                    if context.message(role).state == "delivered" {
                        break;
                    }
                }
                assert_eq!(context.message(role).state, "delivered", "{case}");
                context.codex.answer("chief", "I have the new role.");
            }
            hand_over_goes_first(&context, older, handoff, &case);
            context.close();
        }
    }
}

/// A chief marked out of quota while its launch looks up the conversation it goes on with is
/// given no hand-over: the mark is read after the lookup, not before.
#[test]
fn a_chief_marked_out_while_its_conversation_is_looked_up_is_given_no_hand_over() {
    for resume in [false, true] {
        let context = with_codex();
        let (project, chief, _, handoff) = switched_and_gone(&context);
        let looking = context.codex.resumable_holds.hold(|_| true);
        let launched = context.codex.prepared().len();
        if resume {
            context.close_project(project.id).unwrap();
            context.resume_project(project.id).unwrap();
        } else {
            context.reopen_chief(project.id).unwrap();
        }
        context.settle();
        assert!(!open(&context, chief), "resume {resume}: the lookup waits");
        context
            .ledger
            .borrow_mut()
            .mark_out(chief, &soon(&context, 1), "out of quota")
            .unwrap();
        looking.open();
        context.settle();
        assert!(open(&context, chief), "resume {resume}");
        assert_eq!(context.message(handoff).state, "queued", "resume {resume}");
        let launch = &context.codex.prepared()[launched];
        assert!(launch["message"].is_null(), "resume {resume}: {launch}");
        context.close();
    }
}

/// A second reopen that comes once the host made the window, before it is seen up, keeps the
/// first one's promise: a window that goes at once is told as a failed start and tried again.
/// So does one that comes before the host answered.
#[test]
fn a_second_reopen_before_the_window_is_seen_up_keeps_its_retry() {
    for who in ["chief", "lead"] {
        for before_the_host in [false, true] {
            let case = format!("{who}, before the host {before_the_host}");
            let context = Context::new();
            let (project, leads) = staffed(&context, 1);
            opened(&context, project.id, &leads[0].1);
            let (handle, id) = seat(&context, &project, &leads[0], who);
            context.exit(&handle);
            passes(&context);
            assert!(!open(&context, id), "{case}");
            let host = before_the_host.then(|| context.host.open_holds.hold(|_| true));
            reopen(&context, project.id, leads[0].0, who);
            context.settle();
            assert_eq!(open(&context, id), !before_the_host, "{case}");
            reopen(&context, project.id, leads[0].0, who);
            if let Some(host) = host {
                host.open();
                context.settle();
            }
            assert!(open(&context, id), "{case}");
            let failed = failed_starts(&context, project.id, &handle);
            context.exit(&handle);
            context.advance(20_000);
            passes(&context);
            assert_eq!(
                failed_starts(&context, project.id, &handle),
                failed + 1,
                "{case}"
            );
            assert!(open(&context, id), "{case}: tried again");
            context.close();
        }
    }
}

/// A reopen of a window that is up while a pass reads it was answered by that window: when the
/// window goes before the pass ends, nothing launches after, and its lane stays closed.
#[test]
fn a_reopen_of_a_window_that_is_up_while_a_pass_reads_it_launches_nothing_after_it_goes() {
    for who in ["chief", "lead"] {
        let context = Context::new();
        let (project, leads) = staffed(&context, 1);
        opened(&context, project.id, &leads[0].1);
        let (handle, id) = seat(&context, &project, &leads[0], who);
        assert!(context.ledger.borrow().pending(id).unwrap().is_empty());
        let launched = super::launches(&context, &handle).len();
        let reading = context.adapter.observe_holds.hold(|_| true);
        let pass = context.begin_pass();
        context.settle();
        assert!(open(&context, id), "{who}");
        reopen(&context, project.id, leads[0].0, who);
        context.exit(&handle);
        assert!(!open(&context, id), "{who}");
        reading.open();
        context.finish(pass).unwrap();
        passes(&context);
        assert!(!open(&context, id), "{who}: stays closed");
        assert_eq!(super::launches(&context, &handle).len(), launched, "{who}");
        assert!(
            context.ledger.borrow().pending(id).unwrap().is_empty(),
            "{who}"
        );
        context.close();
    }
}

/// An old window's exit whose record shows, late, the message it was handed confirms that
/// message and credits nothing to the replacement opened meanwhile: the replacement that goes
/// before it is seen up is still told as a failed start. So it is where the record shows none.
#[test]
fn an_old_window_s_late_receipt_leaves_the_replacement_s_failed_start_told() {
    for who in ["chief", "lead"] {
        for receipt in [true, false] {
            let case = format!("{who}, receipt {receipt}");
            let context = Context::new();
            let (project, leads) = staffed(&context, 1);
            opened(&context, project.id, &leads[0].1);
            let (handle, id) = seat(&context, &project, &leads[0], who);
            context.exit(&handle);
            passes(&context);
            if receipt {
                context.adapter.resumes_records.set(true);
            } else {
                context.adapter.forgets_first_messages.set(true);
            }
            let message = context.note(project.id, "human", &handle, "And the exports.");
            context.pass().unwrap();
            assert!(open(&context, id), "{case}: opened for the message");
            let reading = context.adapter.record_holds.hold(|_| true);
            let exiting = context.begin_exit(&handle);
            context.settle();
            reopen(&context, project.id, leads[0].0, who);
            context.settle();
            let replacement = context.dispatcher.pane(id).expect("a replacement");
            reading.open();
            context.finish(exiting);
            let state = if receipt { "delivered" } else { "queued" };
            assert_eq!(context.message(message.id).state, state, "{case}");
            assert_eq!(context.dispatcher.pane(id), Some(replacement), "{case}");
            let failed = failed_starts(&context, project.id, &handle);
            context.exit(&handle);
            assert_eq!(
                failed_starts(&context, project.id, &handle),
                failed + 1,
                "{case}"
            );
            context.close();
        }
    }
}

/// A project deleted while a coordinator's exit settles: the exit settles nothing more, and the
/// log has no failure of it.
#[test]
fn a_project_deleted_while_a_coordinator_s_exit_settles_logs_no_failure() {
    for who in ["chief", "lead"] {
        let context = Context::new();
        let (project, leads) = staffed(&context, 1);
        opened(&context, project.id, &leads[0].1);
        let (handle, id) = seat(&context, &project, &leads[0], who);
        context.exit(&handle);
        passes(&context);
        context.adapter.forgets_first_messages.set(true);
        context.note(project.id, "human", &handle, "And the exports.");
        context.pass().unwrap();
        assert!(open(&context, id), "{who}");
        let reading = context.adapter.record_holds.hold(|_| true);
        let exiting = context.begin_exit(&handle);
        context.settle();
        context.close_project(project.id).unwrap();
        context.delete_project(project.id).unwrap();
        let failures = context.log.failures.borrow().clone();
        reading.open();
        context.finish(exiting);
        assert_eq!(*context.log.failures.borrow(), failures, "{who}");
        context.close();
    }
}
