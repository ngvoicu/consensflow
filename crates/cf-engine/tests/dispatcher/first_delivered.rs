//! A launch's first message that its window is delivered once it is up (T-432): a
//! Claude Code, Pi or Codex window opens with nothing on its command line, which
//! every process on the machine reads, and the step hands the message over by the
//! window's own `deliver` once the window is past any question of trusting its
//! folder, has drawn and is at rest. None of these tests is held to a Node
//! recording: Node's adapters put the message on the command line.

use std::cell::Cell;
use std::rc::Rc;

use cf_engine::delivery_text::marker_of;
use cf_engine::testing::{Context, Made, TRUST_PROMPT, TRUST_QUESTION};
use cf_engine::{SwitchWhen, CHANGED_AS_HANDED_OVER};
use cf_harness::contract::{FirstMessage, Held, InputBox, Readiness};
use cf_harness::records::{End, Monitor, Notice, Pending, Role, Source};
use cf_proto::trace::{Traced, WindowEvent};
use serde_json::json;

use crate::chiefs::{handoffs_of, to};
use crate::stale_box::{human_sends_pictures, pasted};
use crate::withheld_enter::{clears, enter_again_with, note, times_handed};

const SEAM: &str = "adapter:claude-code";

/// The Enter a paste is sent with.
const ENTER: u8 = 13;

/// A context whose windows are delivered their first message once up.
fn delivered() -> Context {
    let context = Context::new();
    context.adapter.first.set(FirstMessage::Delivered);
    context
}

/// A project with zeus on its staff, and the brief of T-1 given to zeus.
fn briefed(context: &Context) -> (i64, i64) {
    let project = context.with_staff(&["zeus"]).id;
    let brief = context
        .give(project, "zeus", "Parser")
        .message
        .expect("its brief")
        .id;
    (project, brief)
}

/// Passes of the dispatcher, each settled.
fn passes(context: &Context, count: usize) {
    for _ in 0..count {
        context.pass().unwrap();
        context.settle();
    }
}

/// What the trace says held `message`, in order.
fn held(context: &Context, message: i64) -> Vec<String> {
    context
        .trace
        .lines
        .borrow()
        .iter()
        .filter_map(|line| match &line.what {
            Traced::Window {
                event:
                    WindowEvent::DeliveryHeld {
                        message: held,
                        reason,
                        ..
                    },
                ..
            } if *held == message => Some(reason.clone()),
            _ => None,
        })
        .collect()
}

/// The Enters pressed into panes, by themselves.
fn enters(context: &Context) -> usize {
    context
        .host
        .inputs()
        .iter()
        .filter(|body| body["bytes"] == json!([ENTER]))
        .count()
}

#[test]
fn a_window_delivered_its_first_message_opens_with_none_and_is_handed_its_brief_once_up() {
    let context = delivered();
    let (_, brief) = briefed(&context);
    passes(&context, 3);
    let prepared = context.adapter.prepared();
    assert!(prepared.len() >= 2, "the chief's window and zeus's");
    assert!(
        prepared.iter().all(|launch| launch["message"].is_null()),
        "no launch is given its message: {prepared:?}"
    );
    assert_eq!(times_handed(&context, SEAM, brief), 1, "handed once");
    assert_eq!(context.message(brief).state, "delivered");
    context.close();
}

/// The last look before a first message asks no record: a new window has none (T-2292; the first
/// build of the last look held it for "its record cannot be read", and the live matrix's stale
/// transcript case, a task sent back to a reopened window, was never handed its brief).
#[test]
fn a_first_message_goes_to_a_window_whose_record_cannot_be_read_yet() {
    let context = delivered();
    let (_, brief) = briefed(&context);
    context.pass().unwrap();
    context.settle();
    context.adapter.unread("zeus", true);
    passes(&context, 3);
    assert_eq!(times_handed(&context, SEAM, brief), 1, "handed once");
    context.close();
}

#[test]
fn a_first_message_handed_over_once_up_keeps_the_conversation_it_was_pasted_into() {
    // 3.0.6-alpha.3's integration B (T-664): devin-arrival keeps the conversation a paste
    // went into (`paste_into`, migration 0023) while the paste is on its way, for a start
    // that finds it so, and a launch's first message handed over once its window is up is
    // such a paste. Its record never shows it here, so it stays on its way.
    let context = delivered();
    let (project, brief) = briefed(&context);
    context.pass().unwrap();
    context.settle();
    context.adapter.with("zeus", |agent| agent.arrive = false);
    passes(&context, 2);
    assert_eq!(times_handed(&context, SEAM, brief), 1, "handed once");
    assert_eq!(context.message(brief).state, "delivering", "on its way");
    let zeus = context.id(project, "zeus");
    let ledger = context.ledger.borrow();
    let shown = ledger
        .current_conversation(zeus)
        .unwrap()
        .and_then(|conversation| conversation.native_session);
    assert!(shown.is_some(), "zeus's window shows a conversation");
    assert_eq!(ledger.pasted_into(brief).unwrap(), shown);
    drop(ledger);
    context.close();
}

#[test]
fn a_first_message_waits_while_its_window_is_not_ready_says_so_once_and_goes_in_once_it_is() {
    let context = delivered();
    let ready = Rc::new(Cell::new(false));
    let asked = Rc::clone(&ready);
    *context.adapter.ready.borrow_mut() = Some(Rc::new(move || {
        Ok(if asked.get() {
            Readiness::Ready
        } else {
            Readiness::Held(Held::Because("the broker names no thread yet".to_owned()))
        })
    }));
    let (_, brief) = briefed(&context);
    passes(&context, 4);
    assert_eq!(
        times_handed(&context, SEAM, brief),
        0,
        "nothing while not ready"
    );
    assert_eq!(context.message(brief).state, "delivering");
    let said = held(&context, brief);
    assert_eq!(said.len(), 1, "said once, not every pass: {said:?}");
    assert!(
        said[0].contains("not ready for its first message")
            && said[0].contains("the broker names no thread yet"),
        "{said:?}"
    );
    ready.set(true);
    passes(&context, 2);
    assert_eq!(times_handed(&context, SEAM, brief), 1);
    assert_eq!(context.message(brief).state, "delivered");
    context.close();
}

#[test]
fn a_first_message_waits_while_its_window_has_not_drawn_its_screen() {
    let context = delivered();
    // The host says the window has printed and not held still yet.
    context.host.set_snapshot(json!({ "screenQuietMs": null }));
    let (_, brief) = briefed(&context);
    passes(&context, 4);
    assert_eq!(
        times_handed(&context, SEAM, brief),
        0,
        "nothing while it draws"
    );
    context.host.set_snapshot(json!({ "screenQuietMs": 5000 }));
    passes(&context, 2);
    assert_eq!(times_handed(&context, SEAM, brief), 1, "handed once drawn");
    context.close();
}

#[test]
fn a_first_message_its_window_refused_is_handed_again_at_the_next_step() {
    let context = delivered();
    let (_, brief) = briefed(&context);
    context.pass().unwrap();
    context.settle();
    // Zeus's window is prepared: it refuses what it is handed, for now.
    context.adapter.with("zeus", |agent| agent.admit = false);
    passes(&context, 2);
    assert!(times_handed(&context, SEAM, brief) >= 1, "it was tried");
    assert_eq!(context.message(brief).state, "delivering", "owed still");
    let said = held(&context, brief);
    assert!(
        said.iter()
            .any(|reason| reason.contains("refused its first message")),
        "{said:?}"
    );
    let tried = times_handed(&context, SEAM, brief);
    context.adapter.with("zeus", |agent| agent.admit = true);
    passes(&context, 2);
    assert_eq!(times_handed(&context, SEAM, brief), tried + 1);
    assert_eq!(context.message(brief).state, "delivered");
    context.close();
}

/// A first message its harness refused for being at work (Pi's extension, D9; Calliope's
/// P3 on T-919) went nowhere: it is owed still, held, and pasted at a later ready look,
/// once.
#[test]
fn a_first_message_refused_for_being_busy_is_pasted_later_once() {
    let context = delivered();
    let busy = Rc::new(Cell::new(false));
    let refusing = Rc::clone(&busy);
    *context.adapter.deliver.borrow_mut() = Some(Rc::new(move |taking| {
        let admission = if refusing.get() {
            cf_harness::contract::Admission::Busy {
                reason: "Pi is at work".to_owned(),
            }
        } else {
            taking()
        };
        Box::pin(async move { Ok(admission) })
    }));
    let (_, brief) = briefed(&context);
    context.pass().unwrap();
    context.settle();
    busy.set(true);
    passes(&context, 3);
    assert!(times_handed(&context, SEAM, brief) >= 1, "it was tried");
    assert_eq!(context.message(brief).state, "delivering", "owed still");
    assert!(
        held(&context, brief)
            .iter()
            .any(|reason| reason.contains("refused its first message for being at work")),
        "{:?}",
        held(&context, brief)
    );
    let given = |context: &Context| {
        context
            .adapter
            .agent("zeus")
            .items
            .iter()
            .filter(|item| item.role == Role::User && item.text.contains(&marker_of(brief)))
            .count()
    };
    assert_eq!(given(&context), 0, "nothing went in");
    busy.set(false);
    passes(&context, 3);
    assert_eq!(given(&context), 1, "pasted once");
    assert_eq!(context.message(brief).state, "delivered");
    context.close();
}

/// A first message the host turned back at its gate (`look-again`: the look that licensed it
/// is no longer true; `unsent-text`: the human typed) went nowhere, though the ledger admitted
/// it: it is owed still, handed over to nobody (`handed_at` cleared), held for the host's
/// reason, and pasted once at a later ready look (m-22651: it fell into the hand-over's tail,
/// and waited in a record that could never show it).
fn a_first_message_the_host_turned_back(reason: &str) {
    let context = delivered();
    let turned = Rc::new(Cell::new(false));
    let turning = Rc::clone(&turned);
    let why = reason.to_owned();
    *context.adapter.deliver.borrow_mut() = Some(Rc::new(move |taking| {
        let admission = if turning.get() {
            cf_harness::contract::Admission::LookAgain {
                reason: why.clone(),
            }
        } else {
            taking()
        };
        Box::pin(async move { Ok(admission) })
    }));
    let (project, brief) = briefed(&context);
    context.pass().unwrap();
    context.settle();
    turned.set(true);
    passes(&context, 3);
    assert!(times_handed(&context, SEAM, brief) >= 1, "it was tried");
    assert_eq!(context.message(brief).state, "delivering", "owed still");
    assert!(
        context
            .ledger
            .borrow()
            .handed_unshown(project)
            .unwrap()
            .iter()
            .all(|(id, _)| *id != brief),
        "handed over to nobody"
    );
    let pasted_into = |context: &Context| {
        context
            .ledger
            .borrow()
            .sqlite()
            .query_row(
                "SELECT pasted_into FROM message WHERE id = ?",
                [brief],
                |row| row.get::<_, Option<i64>>(0),
            )
            .unwrap()
    };
    assert_eq!(pasted_into(&context), None, "pasted into no conversation");
    let said = held(&context, brief);
    assert!(
        said.iter().any(|held| held.contains("first message")
            && held.contains(CHANGED_AS_HANDED_OVER)
            && held.ends_with(reason)),
        "{said:?}"
    );
    let given = |context: &Context| {
        context
            .adapter
            .agent("zeus")
            .items
            .iter()
            .filter(|item| item.role == Role::User && item.text.contains(&marker_of(brief)))
            .count()
    };
    assert_eq!(given(&context), 0, "nothing went in");
    turned.set(false);
    passes(&context, 3);
    assert_eq!(given(&context), 1, "pasted once");
    assert_eq!(context.message(brief).state, "delivered");
    context.close();
}

/// An adapter that failed as it handed a first message over says nothing of what it wrote: the
/// message is held as refused, and its hand-over's marks are kept (T-2639: only a window's own
/// answer that nothing went in hands it to nobody).
#[test]
fn a_first_message_whose_adapter_failed_keeps_its_hand_overs_marks() {
    let context = delivered();
    let failing = Rc::new(Cell::new(false));
    let failed = Rc::clone(&failing);
    *context.adapter.deliver.borrow_mut() = Some(Rc::new(move |taking| {
        let answer = if failed.get() {
            Err("the adapter broke".to_owned())
        } else {
            Ok(taking())
        };
        Box::pin(async move { answer })
    }));
    let (project, brief) = briefed(&context);
    context.pass().unwrap();
    context.settle();
    failing.set(true);
    passes(&context, 3);
    assert_eq!(context.message(brief).state, "delivering", "owed still");
    assert!(
        context
            .ledger
            .borrow()
            .handed_unshown(project)
            .unwrap()
            .iter()
            .any(|(id, _)| *id == brief),
        "its marks are kept"
    );
    let said = held(&context, brief);
    assert!(
        said.iter().any(|held| held.ends_with(
            "its window refused its first message: the delivery failed: the adapter broke"
        )),
        "{said:?}"
    );
    context.close();
}

#[test]
fn a_first_message_the_host_turned_back_for_a_changed_box_is_pasted_later_once() {
    a_first_message_the_host_turned_back("box-changed");
}

#[test]
fn a_first_message_the_host_turned_back_for_unsent_text_is_pasted_later_once() {
    a_first_message_the_host_turned_back("the human has unsent text in the window");
}

#[test]
fn a_window_never_ready_for_its_first_message_in_the_launch_s_time_is_given_up_and_its_brief_fails()
{
    let context = delivered();
    *context.adapter.ready.borrow_mut() = Some(Rc::new(|| {
        Ok(Readiness::Held(Held::Because("starting".to_owned())))
    }));
    let (project, brief) = briefed(&context);
    passes(&context, 3);
    assert_eq!(context.message(brief).state, "delivering");
    let killed = context.host.killed().len();
    context.advance(120_001);
    passes(&context, 3);
    assert_eq!(times_handed(&context, SEAM, brief), 0, "never handed");
    assert_eq!(context.message(brief).state, "failed");
    assert_eq!(context.task(project, 1).task.state, "failed");
    assert!(
        context.host.killed().len() > killed,
        "its window was closed"
    );
    let chief = context.id(project, "chief");
    assert!(
        context.inbox(chief).iter().any(|message| message
            .body
            .contains("never ready for its first message: starting")),
        "the chief hears why, in its harness's words for what it waited on"
    );
    context.close();
}

#[test]
fn a_window_that_never_will_be_fit_for_its_first_message_is_given_up_at_once() {
    let context = delivered();
    let (project, brief) = briefed(&context);
    context.pass().unwrap();
    context.settle();
    *context.adapter.ready.borrow_mut() = Some(Rc::new(|| {
        Ok(Readiness::Unfit("it came up in its normal mode".to_owned()))
    }));
    passes(&context, 3);
    assert_eq!(times_handed(&context, SEAM, brief), 0);
    assert_eq!(context.message(brief).state, "failed");
    assert_eq!(context.task(project, 1).task.state, "failed");
    context.close();
}

#[test]
fn a_first_message_pasted_once_up_that_its_record_never_shows_is_pressed_enter_for_once_more() {
    let context = delivered();
    let (_, brief) = briefed(&context);
    context.pass().unwrap();
    context.settle();
    // Zeus's window takes the paste and its record never shows it: its Enter was lost.
    context.adapter.with("zeus", |agent| agent.arrive = false);
    context.host.set_snapshot(json!({ "screenQuietMs": 5000 }));
    passes(&context, 2);
    assert_eq!(times_handed(&context, SEAM, brief), 1);
    let before = enters(&context);
    passes(&context, 2);
    assert_eq!(enters(&context), before, "not before its time");
    context.advance(10_001);
    passes(&context, 2);
    assert_eq!(enters(&context), before + 1, "one Enter more");
    context.advance(10_001);
    passes(&context, 2);
    assert_eq!(enters(&context), before + 1, "and only one");
    assert_eq!(times_handed(&context, SEAM, brief), 1, "never pasted twice");
    context.close();
}

/// A first message pasted once up that its record never shows keeps the look that licensed it:
/// the one look made later says whether the box changed since (T-2591).
#[test]
fn a_first_messages_late_look_knows_the_box_it_was_pasted_into() {
    let context = delivered();
    let (_, brief) = briefed(&context);
    *context.host.paste_report.borrow_mut() = Some(json!({
        "bytes": 603, "enter": "cap", "waitedMs": 2003, "pendingMs": 0,
        "printedWhileWritten": 0, "printed": 0, "firstPrintMs": null, "quietMs": 2003,
        "boxChanged": null, "read": 1000
    }));
    context.pass().unwrap();
    context.settle();
    context.adapter.with("zeus", |agent| {
        agent.arrive = false;
        agent.sent_once = true;
    });
    passes(&context, 2);
    assert_eq!(times_handed(&context, SEAM, brief), 1);
    context.advance(70_000);
    passes(&context, 3);
    let unseen: Vec<_> = context
        .trace
        .lines
        .borrow()
        .iter()
        .filter_map(|line| match &line.what {
            Traced::Window {
                event:
                    WindowEvent::Unseen {
                        message,
                        box_changed,
                        ..
                    },
                ..
            } => Some((*message, *box_changed)),
            _ => None,
        })
        .collect();
    assert_eq!(unseen.len(), 1, "{unseen:?}");
    assert_eq!(
        unseen[0].1,
        Some(false),
        "the look that licensed it was kept"
    );
    context.close();
}

#[test]
fn a_first_message_whose_project_closes_while_its_window_takes_it_is_given_back_and_goes_in_once_after_the_resume(
) {
    let context = delivered();
    // The Close cannot close the windows: the hand-over is what keeps the message out.
    context.host.refuse_kills.set(true);
    let (project, brief) = briefed(&context);
    let marker = marker_of(brief);
    let taking = context.adapter.deliver_holds.hold(move |args| {
        args[0]["text"]
            .as_str()
            .is_some_and(|text| text.contains(&marker))
    });
    context.pass().unwrap();
    context.settle();
    context.pass().unwrap();
    context.settle();
    // The Close waits for the hand-over under way; the hand-over is turned away.
    let closing = context.begin_close_project(project);
    context.settle();
    taking.open();
    // It could not close the windows, as the host refused: the project is closed all the same.
    let refused = context.finish(closing).unwrap_err();
    assert!(
        format!("{refused:?}").contains("window-kept"),
        "{refused:?}"
    );
    context.settle();
    assert_eq!(
        context
            .adapter
            .agent("zeus")
            .items
            .iter()
            .filter(|item| item.text.contains(&marker_of(brief)))
            .count(),
        0,
        "nothing went in"
    );
    assert_eq!(context.message(brief).state, "queued", "back in its queue");
    context.host.refuse_kills.set(false);
    context.resume_project(project).unwrap();
    passes(&context, 4);
    assert_eq!(context.message(brief).state, "delivered");
    assert_eq!(
        context
            .adapter
            .agent("zeus")
            .items
            .iter()
            .filter(|item| item.text.contains(&marker_of(brief)))
            .count(),
        1,
        "it went in once"
    );
    context.close();
}

#[test]
fn a_first_message_whose_project_closes_before_any_hand_over_is_given_back_and_goes_in_once_after_the_resume(
) {
    // Calliope's review of T-432 (T-520) and the tester's T-534, bug 2: a Close in the
    // first seconds of a Claude window's start failed its task, and Resume brought
    // nothing back. Zeus's window is up and not ready yet, so no hand-over is tried
    // before the Close.
    let context = delivered();
    let ready = Rc::new(Cell::new(false));
    let asked = Rc::clone(&ready);
    *context.adapter.ready.borrow_mut() = Some(Rc::new(move || {
        Ok(if asked.get() {
            Readiness::Ready
        } else {
            Readiness::Held(Held::Because("starting".to_owned()))
        })
    }));
    let (project, brief) = briefed(&context);
    passes(&context, 3);
    assert_eq!(context.message(brief).state, "delivering");
    assert_eq!(times_handed(&context, SEAM, brief), 0, "nothing tried yet");
    context.close_project(project).unwrap();
    context.settle();
    assert_eq!(context.message(brief).state, "queued", "back in its queue");
    assert_ne!(context.task(project, 1).task.state, "failed");
    let chief = context.id(project, "chief");
    assert!(
        !context
            .inbox(chief)
            .iter()
            .any(|message| message.body.contains("failed")),
        "nobody hears it failed: {:?}",
        context.inbox(chief)
    );
    ready.set(true);
    context.resume_project(project).unwrap();
    passes(&context, 4);
    assert_eq!(context.message(brief).state, "delivered");
    assert_eq!(times_handed(&context, SEAM, brief), 1, "handed once");
    assert_eq!(context.task(project, 1).task.state, "working");
    context.close();
}

#[test]
fn a_first_message_held_for_what_the_human_typed_does_not_spend_the_launch_s_time() {
    // Calliope's review of T-432 (T-520): the human's unsent words held the brief while
    // the launch's time ran, and the task failed for a window never ready.
    let context = delivered();
    let typed = Rc::new(Cell::new(true));
    let asked = Rc::clone(&typed);
    *context.adapter.ready.borrow_mut() = Some(Rc::new(move || {
        Ok(if asked.get() {
            Readiness::Held(Held::Unsent)
        } else {
            Readiness::Ready
        })
    }));
    let (project, brief) = briefed(&context);
    passes(&context, 3);
    // Twice the launch's time, a step every ten seconds.
    for _ in 0..24 {
        context.advance(10_000);
        passes(&context, 1);
    }
    assert_eq!(context.message(brief).state, "delivering", "owed still");
    assert_ne!(context.task(project, 1).task.state, "failed");
    typed.set(false);
    passes(&context, 2);
    assert_eq!(times_handed(&context, SEAM, brief), 1);
    assert_eq!(context.message(brief).state, "delivered");
    context.close();
}

#[test]
fn a_window_that_ends_by_itself_before_its_first_message_is_handed_over_fails_its_brief() {
    // Its project open, the window went on its own (a harness that dies as it starts):
    // the brief is no message the human's Close held back, and is not given back to be
    // launched again and again.
    let context = delivered();
    *context.adapter.ready.borrow_mut() = Some(Rc::new(|| {
        Ok(Readiness::Held(Held::Because("starting".to_owned())))
    }));
    let (project, brief) = briefed(&context);
    passes(&context, 3);
    assert_eq!(context.message(brief).state, "delivering");
    context.exit("zeus");
    passes(&context, 3);
    assert_eq!(times_handed(&context, SEAM, brief), 0);
    assert_eq!(context.message(brief).state, "failed");
    assert_eq!(context.task(project, 1).task.state, "failed");
    context.close();
}

#[test]
fn a_monitor_of_the_turn_a_first_message_began_is_left_the_rest_before_the_hand_over() {
    // Calliope's review of T-432 (T-520), as turn-end's own case for a paste (Calliope on
    // 136a7158): the rest taken as the window is first seen at rest comes before the
    // first message handed over, and so before every monitor of the turn it begins.
    let context = delivered();
    context.host.exits_showing(Some(0), None, None);
    let (project, brief) = briefed(&context);
    passes(&context, 3);
    assert_eq!(context.message(brief).state, "delivered");
    let rested = context.background.rests();
    assert!(rested >= 1, "a rest before the hand-over");
    context.background.commands_run(Some(0));
    context.adapter.answer_leaving_monitors(
        "zeus",
        "The watch ran out",
        Pending {
            jobs: 1,
            noticed: 1,
            ..Pending::default()
        },
        vec![Monitor {
            id: "ticks".into(),
            description: "ticks".into(),
            source: Source::Command,
            called: Some(1_792_623_750_287),
            notice: Some(Notice {
                end: End::Expired,
                at: Some("2026-10-21T23:03:10.329Z".into()),
            }),
        }],
    );
    passes(&context, 2);
    assert_eq!(context.task(project, 1).task.state, "done");
    assert_eq!(
        context.background.looked_since(),
        [Some(u64::try_from(rested - 1).unwrap())]
    );
    context.close();
}

/// The results of T-1 the ledger holds.
fn results(context: &Context, project: i64) -> Vec<String> {
    context
        .task(project, 1)
        .messages
        .into_iter()
        .filter(|message| message.kind == "result")
        .map(|message| message.body)
        .collect()
}

#[test]
fn a_window_the_resume_reopens_yields_no_result_before_its_continuation_is_in_nor_to_finish() {
    // The sweep of T-523 with every window delivered its first message (Calliope's P3-4
    // on T-432, T-520): the Resume's words to go on are the first message of the window
    // it opens again on the conversation, handed over once that window is up. Read at
    // rest before then, its record ended on the answer written before the Close, after
    // the brief, the latest message delivered: the step and Finish took that answer for
    // the result (T-405's L10, which the words on the command line had kept away).
    let context = delivered();
    context.adapter.resumes_records.set(true);
    let (project, _brief) = briefed(&context);
    passes(&context, 3);
    assert_eq!(context.task(project, 1).task.state, "working");
    let half = context
        .adapter
        .item(Role::Assistant, "The lexer is half done");
    context.adapter.with("zeus", |agent| {
        agent.items.push(half);
        agent.settled = false;
    });
    context.close_project(project).unwrap();
    // The window the Resume opens again is up and at rest, not ready for its words yet.
    let ready = Rc::new(Cell::new(false));
    let asked = Rc::clone(&ready);
    *context.adapter.ready.borrow_mut() = Some(Rc::new(move || {
        Ok(if asked.get() {
            Readiness::Ready
        } else {
            Readiness::Held(Held::Because("starting".to_owned()))
        })
    }));
    context.resume_project(project).unwrap();
    context.adapter.with("zeus", |agent| agent.settled = true);
    passes(&context, 3);
    assert_eq!(context.task(project, 1).task.state, "working");
    assert_eq!(
        results(&context, project),
        Vec::<String>::new(),
        "no result yet"
    );
    let refused = context.finish_task(project, 1, "chief").unwrap_err();
    assert!(refused.to_string().contains("first message"), "{refused}");

    ready.set(true);
    passes(&context, 3);
    assert_eq!(
        results(&context, project),
        Vec::<String>::new(),
        "nor once it is in"
    );
    context.adapter.answer("zeus", "The lexer is done");
    passes(&context, 3);
    assert_eq!(context.task(project, 1).task.state, "done");
    assert_eq!(results(&context, project), ["The lexer is done"]);
    context.close();
}

#[test]
fn a_first_message_handed_over_whose_project_closes_before_its_record_shows_it_is_given_back_and_goes_in_once_after_the_resume(
) {
    // The sweep of T-523 (Calliope's P3-4 on T-432, T-520): the Close came a moment after
    // the brief was pasted, before the window's record had it, and the brief failed its
    // task, as a launch's brief on the command line did before its record showed it
    // (T-534, bug 2). Nothing of it reached the conversation the Resume goes on with.
    let context = delivered();
    let (project, brief) = briefed(&context);
    context.pass().unwrap();
    context.settle();
    // Zeus's window takes the paste, and its record has not shown it yet.
    context.adapter.with("zeus", |agent| agent.arrive = false);
    passes(&context, 1);
    assert_eq!(times_handed(&context, SEAM, brief), 1);
    assert_eq!(context.message(brief).state, "delivering");
    context.close_project(project).unwrap();
    context.settle();
    assert_eq!(context.message(brief).state, "queued", "back in its queue");
    assert_ne!(context.task(project, 1).task.state, "failed");
    context.adapter.with("zeus", |agent| agent.arrive = true);
    context.resume_project(project).unwrap();
    passes(&context, 4);
    assert_eq!(context.message(brief).state, "delivered");
    assert_eq!(
        times_handed(&context, SEAM, brief),
        2,
        "once more, after the Resume"
    );
    assert_eq!(context.task(project, 1).task.state, "working");
    context.close();
}

/// The note the human is given about a chief's window that shows no prompt.
const NO_PROMPT: &str =
    "The chief's window has shown no prompt for 2 minutes; its handoff is waiting. Look at its terminal.";

/// A project whose Claude chief has spoken, switched to another Claude chief whose
/// window may ask whether to trust its folder and shows `screen`: its handoff.
fn switched_to_a_chief_showing(context: &Context, screen: &str) -> (i64, i64) {
    let project = context.with_staff(&["zeus"]).id;
    passes(context, 1);
    context.adapter.answer("chief", "Hello");
    passes(context, 1);
    context.adapter.asks_to_trust("/work/app", true);
    context
        .host
        .set_snapshot(json!({ "screenQuietMs": 5000, "tail": [screen] }));
    context
        .switch_chief(project, to("claude-code", "apollo"), SwitchWhen::Now, false)
        .unwrap();
    context.settle();
    let handoff = handoffs_of(context, project).remove(0).id;
    (project, handoff)
}

/// The notes the human was given that say a chief's window shows no prompt.
fn no_prompt_notes(context: &Context, project: i64) -> usize {
    let human = context.id(project, "human");
    context
        .inbox(human)
        .iter()
        .filter(|message| message.body.contains("shown no prompt"))
        .count()
}

/// `seconds` of the engine's time, a step every ten seconds, and a look at the window's
/// screen at each (the trust watch's sleep, which only the test ends).
fn wait(context: &Context, seconds: i64) {
    for _ in 0..seconds / 10 {
        context.advance(10_000);
        context.timers.fire_next();
        context.settle();
        passes(context, 1);
    }
}

#[test]
fn a_chief_whose_window_shows_no_prompt_for_two_minutes_has_the_human_told_once_and_its_handoff_waits(
) {
    // T-629: since a window owed its first message is watched until its prompt (T-523),
    // a chief's launch, which is never given up, waits for good on a prompt its reader
    // does not know. It is not given up and nothing is pasted blind: the human hears once.
    let context = delivered();
    let (project, handoff) = switched_to_a_chief_showing(&context, "Claude Code is starting");
    wait(&context, 110);
    assert_eq!(
        no_prompt_notes(&context, project),
        0,
        "not before 2 minutes"
    );
    wait(&context, 20);
    assert_eq!(
        no_prompt_notes(&context, project),
        1,
        "told after 2 minutes"
    );
    let human = context.id(project, "human");
    assert!(
        context
            .inbox(human)
            .iter()
            .any(|message| message.body == NO_PROMPT),
        "{:?}",
        context.inbox(human)
    );
    wait(&context, 300);
    assert_eq!(no_prompt_notes(&context, project), 1, "and once");
    assert_eq!(
        times_handed(&context, SEAM, handoff),
        0,
        "nothing pasted blind"
    );
    assert_eq!(context.message(handoff).state, "delivering", "it waits");
    // Its prompt comes: the handoff goes in.
    context
        .host
        .set_snapshot(json!({ "screenQuietMs": 5000, "tail": [TRUST_PROMPT] }));
    wait(&context, 10);
    passes(&context, 2);
    assert_eq!(times_handed(&context, SEAM, handoff), 1);
    assert_eq!(no_prompt_notes(&context, project), 1);
    context.close();
}

#[test]
fn a_chief_whose_window_shows_its_prompt_within_two_minutes_has_the_human_told_nothing() {
    let context = delivered();
    let (project, handoff) = switched_to_a_chief_showing(&context, "Claude Code is starting");
    wait(&context, 60);
    context
        .host
        .set_snapshot(json!({ "screenQuietMs": 5000, "tail": [TRUST_PROMPT] }));
    wait(&context, 240);
    assert_eq!(times_handed(&context, SEAM, handoff), 1, "handed once up");
    assert_eq!(no_prompt_notes(&context, project), 0);
    context.close();
}

/// The reason of the last activity the trace told of `handle`'s window.
fn last_activity(context: &Context, handle: &str) -> Option<String> {
    context
        .trace
        .lines
        .borrow()
        .iter()
        .rev()
        .find_map(|line| match &line.what {
            Traced::Window {
                participant: Some(participant),
                event: WindowEvent::Activity { reason, .. },
                ..
            } if participant == handle => Some(reason.clone()),
            _ => None,
        })
        .flatten()
}

/// A worker's window that may ask whether to trust its folder, showing `screen`: the
/// brief of T-1 given to zeus.
fn briefed_showing(context: &Context, screen: &str) -> (i64, i64) {
    context.adapter.asks_to_trust("/work/app", true);
    context
        .host
        .set_snapshot(json!({ "screenQuietMs": 5000, "tail": [screen] }));
    briefed(context)
}

#[test]
fn a_question_drawn_after_the_window_showed_its_prompt_holds_its_first_message_until_it_is_answered(
) {
    // T-681, the chief's rule: a first message waits until its window is at its prompt,
    // past every question its harness asks as it starts, whatever order they come in and
    // one that comes late. A question drawn after the watch let the window go (its
    // prompt seen) is never pasted into: its Enter would answer it.
    let context = delivered();
    // The window is not ready for a paste yet when the watch sees its prompt.
    let ready = Rc::new(Cell::new(false));
    let asked = Rc::clone(&ready);
    *context.adapter.ready.borrow_mut() = Some(Rc::new(move || {
        Ok(if asked.get() {
            Readiness::Ready
        } else {
            Readiness::Held(Held::Because("starting".to_owned()))
        })
    }));
    let (_project, brief) = briefed_showing(&context, TRUST_PROMPT);
    wait(&context, 30);
    assert_eq!(times_handed(&context, SEAM, brief), 0, "not ready yet");
    // A question is drawn, and then the window reads ready for a paste.
    context
        .host
        .set_snapshot(json!({ "screenQuietMs": 5000, "tail": [TRUST_QUESTION] }));
    ready.set(true);
    passes(&context, 2);
    assert_eq!(
        times_handed(&context, SEAM, brief),
        0,
        "nothing into the question"
    );
    assert_eq!(context.message(brief).state, "delivering", "it waits");
    assert_eq!(
        last_activity(&context, "zeus").as_deref(),
        Some("the window asks whether to trust its folder"),
        "the watch took the question up again"
    );
    // Answered, the window at its prompt: the brief goes in once.
    context
        .host
        .set_snapshot(json!({ "screenQuietMs": 5000, "tail": [TRUST_PROMPT] }));
    wait(&context, 20);
    assert_eq!(times_handed(&context, SEAM, brief), 1);
    assert_eq!(context.message(brief).state, "delivered");
    context.close();
}

#[test]
fn a_question_that_comes_after_half_a_minute_holds_a_workers_first_message_until_it_is_answered() {
    // The half-minute case of the rig (T-523's P3-1), on the engine's fake: a window owed
    // its first message is not let go at 30 s for having asked nothing.
    let context = delivered();
    let (project, brief) = briefed_showing(&context, "Claude Code is starting");
    // Past 30 s by more than a look of the watch, each step ending one sleep of its own.
    wait(&context, 90);
    assert_eq!(times_handed(&context, SEAM, brief), 0, "not let go at 30 s");
    context
        .host
        .set_snapshot(json!({ "screenQuietMs": 5000, "tail": [TRUST_QUESTION] }));
    wait(&context, 20);
    assert_eq!(
        times_handed(&context, SEAM, brief),
        0,
        "nothing into the question"
    );
    context
        .host
        .set_snapshot(json!({ "screenQuietMs": 5000, "tail": [TRUST_PROMPT] }));
    wait(&context, 20);
    assert_eq!(times_handed(&context, SEAM, brief), 1);
    assert_ne!(context.task(project, 1).task.state, "failed");
    context.close();
}

/// A brief that names a picture by its path on a line of its own.
const BRIEF_WITH_A_PICTURE: &str = "Parser\n/work/images/desk.png";

/// T-1, its brief naming a picture, given to zeus, whose window attaches the images a
/// paste names (as Claude Code does) and is handed the brief once up: zeus at work on it.
fn at_work_on_a_brief_with_a_picture(context: &Context) -> (i64, i64) {
    context.adapter.attaches_images.set(true);
    let project = context.with_staff(&["zeus"]).id;
    let brief = context
        .give(project, "zeus", BRIEF_WITH_A_PICTURE)
        .message
        .expect("its brief")
        .id;
    passes(context, 3);
    assert_eq!(context.message(brief).state, "delivered");
    assert_eq!(context.task(project, 1).task.state, "working");
    (project, brief)
}

#[test]
fn a_brief_handed_over_once_up_is_a_paste_whose_pictures_are_attached_and_its_answer_is_the_result()
{
    // T-681, the chief's rule: a pasted brief's image paths are attached like any paste's.
    // The window's record keeps the brief behind its placeholder, then the sources as the
    // harness's own item (Claude Code's companion record), which is no message of the
    // user's: the answer after them is the task's result.
    let context = delivered();
    let (project, brief) = at_work_on_a_brief_with_a_picture(&context);
    let items = context.adapter.agent("zeus").items;
    let at = items.len() - 2;
    assert!(
        items[at]
            .text
            .starts_with(&format!("[Image #1][ConsensFlow m-{brief} ")),
        "{:?}",
        items[at].text
    );
    assert!(!items[at].text.contains("desk.png"), "{:?}", items[at].text);
    assert_eq!(
        &*items[at + 1].text,
        "[Image: source: /work/images/desk.png]"
    );
    assert_eq!(
        (items[at].role, items[at + 1].role),
        (Role::User, Role::Custom)
    );
    assert_eq!(times_handed(&context, SEAM, brief), 1, "pasted once");
    context.adapter.answer("zeus", "Parser done");
    passes(&context, 3);
    let task = context.task(project, 1);
    assert_eq!(task.task.state, "done");
    let results: Vec<String> = task
        .messages
        .into_iter()
        .filter(|message| message.kind == "result")
        .map(|message| message.body)
        .collect();
    assert_eq!(results, ["Parser done"]);
    context.close();
}

#[test]
fn a_window_at_work_on_a_brief_whose_pictures_were_attached_is_interrupted_when_its_task_is_cancelled(
) {
    // A stop's look reads the last item of the user's: the companion is the harness's own,
    // so the turn is the brief's, and Escape is pressed into it before the window closes.
    let context = delivered();
    let (project, _brief) = at_work_on_a_brief_with_a_picture(&context);
    context.adapter.busy_until_interrupted("zeus");
    passes(&context, 1);
    let pane = context.host.last("zeus").unwrap().pane;
    let before = context.host.inputs().len();
    context
        .ledger
        .borrow_mut()
        .cancel_task(project, 1, "human")
        .unwrap();
    passes(&context, 1);
    let escapes = context.host.inputs()[before..]
        .iter()
        .filter(|body| body["bytes"] == json!([27]) && body["id"] == json!(pane.id))
        .count();
    assert!(escapes >= 1, "Escape pressed into its turn");
    assert!(
        context.host.killed().contains(&pane),
        "and its window closed"
    );
    context.close();
}

#[test]
fn a_brief_whose_pictures_were_attached_is_kept_when_its_window_takes_it_back_at_a_stop() {
    // Taken back: the turn the brief began is stopped before a word of its answer, and the
    // window has it in its input box again; the companion after it hides nothing of that.
    let context = delivered();
    let (project, brief) = at_work_on_a_brief_with_a_picture(&context);
    context.adapter.busy_until_taken_back("zeus");
    context.pause_task(project, 1);
    passes(&context, 2);
    let thread = context.task(project, 1);
    let kept: Vec<_> = thread
        .messages
        .iter()
        .filter(|message| message.id == brief && message.state == "queued")
        .collect();
    assert_eq!(kept.len(), 1, "{:?}", thread.messages);
    assert_eq!(
        kept[0].reason.as_deref(),
        Some("@zeus stopped before a word of its answer and took it back out of its conversation")
    );
    context.close();
}

/// zeus's fresh window on T-1, whose brief names a picture: the window went and its
/// harness kept nothing of the conversation, and the chief resumed the task with `words`.
/// A fresh window is given the brief it received ahead of its first message, in the one
/// paste (`launch_text`). The id of the words.
fn resumed_on_a_fresh_window(context: &Context, project: i64, words: &str) -> i64 {
    context.adapter.holds_nothing("zeus");
    context.exit("zeus");
    assert_eq!(context.task(project, 1).task.state, "paused");
    context.resume_task(project, 1, words);
    context
        .task(project, 1)
        .messages
        .last()
        .expect("the words")
        .id
}

/// What zeus's window recorded of the paste that holds `message`, the user's item.
fn recorded_paste(context: &Context, message: i64) -> String {
    context
        .adapter
        .agent("zeus")
        .items
        .iter()
        .find(|item| item.role == Role::User && item.text.contains(&marker_of(message)))
        .map(|item| item.text.to_string())
        .expect("the window recorded the paste")
}

/// Zeus's window records a paste as Claude Code 2.1.314 to 2.1.317 does (its paste handler,
/// read in the binary): the pictures out of it and its blank lines dropped, and the rest of
/// the words behind the placeholders, bare or, `wrapped`, as a long paste is.
fn records_as_claude_does(context: &Context, wrapped: bool) {
    context.adapter.drops_blanks.set(true);
    context.adapter.wraps_pastes.set(wrapped);
}

/// How the record of a paste begins that is the brief of message `brief` behind one
/// placeholder.
fn behind_a_placeholder(brief: i64, wrapped: bool) -> String {
    if wrapped {
        format!("[Image #1]\n\n<pasted_content id=\"b118\">\n[ConsensFlow m-{brief} ")
    } else {
        format!("[Image #1][ConsensFlow m-{brief} ")
    }
}

#[test]
fn the_first_message_of_a_fresh_window_given_behind_a_brief_that_names_a_picture_is_confirmed_once()
{
    // T-812 (Calliope's P3-1 of T-803; T-681 made the brief a paste): Claude Code attaches
    // the picture the brief names by its path and leaves the line out of its record, with
    // every blank line, so the brief at the head of the record is no longer the text the
    // window was given. The message behind it is its paste all the same: confirmed at the
    // first look, not pasted again when the launch's time has gone, and its task not failed.
    for wrapped in [false, true] {
        let context = delivered();
        records_as_claude_does(&context, wrapped);
        let (project, brief) = at_work_on_a_brief_with_a_picture(&context);
        let words = resumed_on_a_fresh_window(&context, project, "Go on");
        passes(&context, 3);
        let recorded = recorded_paste(&context, words);
        assert!(
            recorded.starts_with(&behind_a_placeholder(brief, wrapped)),
            "the brief behind its placeholder (wrapped: {wrapped}): {recorded:?}"
        );
        assert!(
            !recorded.contains("desk.png"),
            "its line gone: {recorded:?}"
        );
        let words_of_it = recorded
            .split_once("<pasted_content id=\"b118\">")
            .map_or(recorded.as_str(), |(_, inner)| inner);
        assert!(
            !words_of_it.contains("\n\n"),
            "and no blank line in the words: {recorded:?}"
        );
        assert_eq!(times_handed(&context, SEAM, words), 1, "handed once");
        assert_eq!(
            context.message(words).state,
            "delivered",
            "and seen (wrapped: {wrapped})"
        );
        // Past the launch's time (180 s) nothing is given up, pasted again or failed.
        wait(&context, 200);
        assert_eq!(times_handed(&context, SEAM, words), 1, "pasted once");
        assert_eq!(context.message(words).state, "delivered");
        assert_ne!(context.task(project, 1).task.state, "failed");
        context.close();
    }
}

#[test]
fn a_reopening_given_a_fresh_window_behind_a_brief_that_names_a_picture_is_confirmed_once() {
    // The same for a reopening (T-812): T-1 was done and its window gone with its
    // conversation; the chief sends it back, and a fresh window is given the brief ahead of
    // the words.
    for wrapped in [false, true] {
        let context = delivered();
        records_as_claude_does(&context, wrapped);
        let (project, brief) = at_work_on_a_brief_with_a_picture(&context);
        context.adapter.answer("zeus", "Parser done");
        passes(&context, 3);
        assert_eq!(context.task(project, 1).task.state, "done");
        context.adapter.holds_nothing("zeus");
        context.exit("zeus");
        context
            .ledger
            .borrow_mut()
            .reopen_task(project, 1, "chief", "Handle empty input too")
            .unwrap();
        let words = context
            .task(project, 1)
            .messages
            .last()
            .expect("the words")
            .id;
        passes(&context, 3);
        let recorded = recorded_paste(&context, words);
        assert!(
            recorded.starts_with(&behind_a_placeholder(brief, wrapped)) && !recorded.contains("desk.png"),
            "the brief behind its placeholder, its picture's line gone (wrapped: {wrapped}): {recorded:?}"
        );
        assert_eq!(times_handed(&context, SEAM, words), 1, "handed once");
        assert_eq!(
            context.message(words).state,
            "delivered",
            "and seen (wrapped: {wrapped})"
        );
        wait(&context, 200);
        assert_eq!(times_handed(&context, SEAM, words), 1, "pasted once");
        assert_ne!(context.task(project, 1).task.state, "failed");
        context.close();
    }
}

#[test]
fn a_result_is_taken_from_a_fresh_window_whose_first_message_the_record_shows_by_its_text_behind_a_brief_with_a_picture(
) {
    // `delivered_at`'s fallback (T-810, with T-812): the item the receipt names is not in the
    // record read (a harness whose ids moved, a copy read again), so the first message is
    // found by its text, behind the brief the window was given first. The answer after it
    // is the task's result.
    for wrapped in [false, true] {
        let context = delivered();
        records_as_claude_does(&context, wrapped);
        let (project, _brief) = at_work_on_a_brief_with_a_picture(&context);
        let words = resumed_on_a_fresh_window(&context, project, "Go on");
        passes(&context, 3);
        assert_eq!(
            context.message(words).state,
            "delivered",
            "(wrapped: {wrapped})"
        );
        context.adapter.with("zeus", |agent| {
            let paste = agent
                .items
                .iter_mut()
                .find(|item| item.role == Role::User && item.text.contains(&marker_of(words)))
                .expect("the paste");
            paste.id = "moved".into();
        });
        context.adapter.answer("zeus", "Parser, finished");
        passes(&context, 3);
        let task = context.task(project, 1);
        assert_eq!(task.task.state, "done", "(wrapped: {wrapped})");
        let results: Vec<String> = task
            .messages
            .into_iter()
            .filter(|message| message.kind == "result")
            .map(|message| message.body)
            .collect();
        assert_eq!(results, ["Parser, finished"]);
        context.close();
    }
}

#[test]
fn a_first_message_of_a_fresh_window_the_human_sent_from_its_box_behind_the_brief_is_never_pasted_again(
) {
    // The stale withheld Enter (`stale_box.rs`) of a launch's first message: a fresh window's
    // paste is the brief and the message in one, so the item the human's Enter makes in the
    // record begins with the brief's header and not with the message's. The proof of a paste
    // the human sent from the box must know the brief too, or the box, emptied by the human,
    // is emptied again and the message pasted over (T-812's class, `deliveries`' stale check).
    let context = delivered();
    records_as_claude_does(&context, false);
    let (project, _brief) = at_work_on_a_brief_with_a_picture(&context);
    // The fresh window is held not ready until the test lets it go, so that it can first be
    // set to take a paste and record none.
    let ready = Rc::new(Cell::new(false));
    let asked = Rc::clone(&ready);
    *context.adapter.ready.borrow_mut() = Some(Rc::new(move || {
        Ok(if asked.get() {
            Readiness::Ready
        } else {
            Readiness::Held(Held::Because("starting".to_owned()))
        })
    }));
    // The chief's note to zeus waits for the resume and rides in the words that resume T-1.
    context.adapter.holds_nothing("zeus");
    context.exit("zeus");
    assert_eq!(context.task(project, 1).task.state, "paused");
    let withdrawn = note(&context, project, "zeus", "Use tabs");
    context.resume_task(project, 1, "Go on");
    let words = context
        .task(project, 1)
        .messages
        .last()
        .expect("the words")
        .id;
    passes(&context, 2);
    context.adapter.with("zeus", |agent| agent.arrive = false);
    ready.set(true);
    passes(&context, 2);
    assert_eq!(context.message(words).state, "delivering");
    assert_eq!(times_handed(&context, SEAM, words), 1, "handed once");
    // Ten seconds on, the Enter pressed once more looks at the screen, and the chief pauses
    // T-1 meanwhile: no key goes, and the paste stays in the box.
    let pane = context.host.last("zeus").expect("its window").pane.id;
    enter_again_with(&context, &pane, || context.pause_task(project, 1));
    assert_eq!(context.message(words).state, "queued", "taken back");
    assert_eq!(context.message(withdrawn.id).state, "cancelled");
    // The human presses Enter on what the box holds: the brief and the message, in one.
    let sent = pasted(&context, &pane, words);
    human_sends_pictures(&context, "zeus", &sent);
    context.pass().unwrap();
    // The chief resumes T-1: nothing is pressed into the emptied box, and the words the
    // human sent are not pasted again.
    context.adapter.with("zeus", |agent| agent.arrive = true);
    context.resume_task(project, 1, "Go on again");
    passes(&context, 4);
    assert_eq!(times_handed(&context, SEAM, words), 1, "pasted once");
    assert_eq!(context.message(words).state, "delivered", "and seen");
    assert_eq!(
        context.message(withdrawn.id).state,
        "delivered",
        "the note went in the paste the human sent"
    );
    assert_eq!(clears(&context), 0, "nothing pressed into an empty box");
    context.close();
}

#[test]
fn a_first_message_that_names_a_picture_behind_a_brief_that_names_none_is_confirmed_once() {
    // The other way round (T-812): the picture is the message's, the brief names none. Claude
    // attaches it from the one paste and drops every blank line of it, the one between the
    // brief and the message too, so the brief at the head of the record is the brief less its
    // trailing blank line.
    for wrapped in [false, true] {
        let context = delivered();
        context.adapter.attaches_images.set(true);
        records_as_claude_does(&context, wrapped);
        let (project, brief) = briefed(&context);
        passes(&context, 3);
        assert_eq!(context.message(brief).state, "delivered");
        let words = resumed_on_a_fresh_window(&context, project, "Go on\n/work/images/desk.png");
        passes(&context, 3);
        let recorded = recorded_paste(&context, words);
        assert!(
            recorded.starts_with(&behind_a_placeholder(brief, wrapped)) && !recorded.contains("desk.png"),
            "the brief behind the placeholder of the message's picture (wrapped: {wrapped}): {recorded:?}"
        );
        assert_eq!(times_handed(&context, SEAM, words), 1, "handed once");
        assert_eq!(
            context.message(words).state,
            "delivered",
            "and seen (wrapped: {wrapped})"
        );
        wait(&context, 200);
        assert_eq!(times_handed(&context, SEAM, words), 1, "pasted once");
        assert_ne!(context.task(project, 1).task.state, "failed");
        context.close();
    }
}

/// The first words to a reopened window take the last look every delivery takes (T-2345, finding
/// 2): a worker that begins a turn of its own while it is made ready is handed nothing.
#[test]
fn a_reopened_workers_first_resume_words_wait_if_it_starts_a_turn_while_it_is_made_ready() {
    let context = Context::made(Made {
        settle_ms: 3_000,
        ..Made::default()
    });
    context.adapter.first.set(FirstMessage::Delivered);
    context.adapter.resumes_records.set(true);
    let (project, _) = briefed(&context);
    passes(&context, 3);
    assert_eq!(context.task(project, 1).task.state, "working");
    let half = context
        .adapter
        .item(Role::Assistant, "partial earlier answer");
    context.adapter.with("zeus", |a| {
        a.items.push(half);
        a.settled = false;
    });
    context.close_project(project).unwrap();

    *context.adapter.ready.borrow_mut() = Some(Rc::new(|| Ok(Readiness::Held(Held::Unsaid))));
    context.resume_project(project).unwrap();
    context.adapter.with("zeus", |a| a.settled = true);
    passes(&context, 3);
    let launch = context.adapter.agent("zeus").launch;
    let before = context.recorder.calls(SEAM, &["deliver"]).len();
    let has_begun = Rc::new(Cell::new(false));
    let flag = Rc::clone(&has_begun);
    let adapter = Rc::downgrade(&context.adapter);
    // Hold only this worker. Changing its state after the first rest observation
    // but before ready returns mirrors the busy status in the real-adapter probe.
    let worker_ready = context
        .adapter
        .ready_holds
        .hold(crate::work_in_flight::looks_at(launch.clone()));
    *context.adapter.ready.borrow_mut() = Some(Rc::new(move || {
        if flag.replace(false) {
            let adapter = adapter.upgrade().unwrap();
            let shell = adapter.item(Role::User, "<bash-input>echo hi</bash-input>");
            adapter.with("zeus", |a| a.items.push(shell));
            adapter.busy("zeus");
        }
        Ok(Readiness::Ready)
    }));
    context.pass().unwrap();
    context.settle();
    let in_ready = context
        .recorder
        .calls(SEAM, &["ready"])
        .into_iter()
        .filter(|(_, args)| args[0]["launch"]["launchId"] == launch.as_str())
        .count();
    assert!(in_ready > 0);
    assert!(context.adapter.agent("zeus").settled);
    has_begun.set(true);
    worker_ready.open();
    context.settle();
    let handed: Vec<String> = context
        .recorder
        .calls(SEAM, &["deliver"])
        .into_iter()
        .skip(before)
        .filter(|(_, args)| args[0]["launch"]["launchId"] == launch.as_str())
        .filter_map(|(_, args)| args[0]["text"].as_str().map(str::to_owned))
        .collect();
    assert!(!context.adapter.agent("zeus").settled);
    context.close();
    assert!(
        handed.is_empty(),
        "the first words of a Resume went into a window whose turn began after the first look: {handed:?}"
    );
}

/// The same worker, once its turn is over and it rests again: the words go in, once.
#[test]
fn a_reopened_workers_first_resume_words_go_once_when_its_own_turn_has_ended() {
    let context = Context::made(Made {
        settle_ms: 3_000,
        ..Made::default()
    });
    context.adapter.first.set(FirstMessage::Delivered);
    context.adapter.resumes_records.set(true);
    let (project, _) = briefed(&context);
    passes(&context, 3);
    let half = context
        .adapter
        .item(Role::Assistant, "partial earlier answer");
    context.adapter.with("zeus", |a| {
        a.items.push(half);
        a.settled = false;
    });
    context.close_project(project).unwrap();
    *context.adapter.ready.borrow_mut() = Some(Rc::new(|| Ok(Readiness::Held(Held::Unsaid))));
    context.resume_project(project).unwrap();
    context.adapter.with("zeus", |a| a.settled = true);
    passes(&context, 3);
    let launch = context.adapter.agent("zeus").launch;
    let before = context.recorder.calls(SEAM, &["deliver"]).len();
    let begins = Rc::new(Cell::new(true));
    let flag = Rc::clone(&begins);
    let adapter = Rc::downgrade(&context.adapter);
    let worker_ready = context
        .adapter
        .ready_holds
        .hold(crate::work_in_flight::looks_at(launch.clone()));
    *context.adapter.ready.borrow_mut() = Some(Rc::new(move || {
        if flag.replace(false) {
            let adapter = adapter.upgrade().unwrap();
            adapter.busy("zeus");
        }
        Ok(Readiness::Ready)
    }));
    context.pass().unwrap();
    context.settle();
    worker_ready.open();
    context.settle();
    let handed = |context: &Context| {
        context
            .recorder
            .calls(SEAM, &["deliver"])
            .into_iter()
            .skip(before)
            .filter(|(_, args)| args[0]["launch"]["launchId"] == launch.as_str())
            .count()
    };
    assert_eq!(handed(&context), 0, "its turn is under way");
    context.adapter.with("zeus", |a| a.settled = true);
    passes(&context, 6);
    assert_eq!(handed(&context), 1, "the words went in, once, at its rest");
    context.close();
}

/// A launch's first message where the harness's live word says the window is at work while its
/// record reads it at rest (Codex's broker missed a `turn/completed`, T-842's P2): the word is
/// asked again once the record has read the window at rest for a settle, as for every message
/// (`recheck_if_due`), and the message goes (T-2373, N8).
#[test]
fn a_first_message_held_by_a_stale_at_work_word_is_given_once_the_word_is_asked_again() {
    let context = Context::made(Made {
        settle_ms: 3_000,
        ..Made::default()
    });
    context.adapter.first.set(FirstMessage::Delivered);
    *context.adapter.ready.borrow_mut() = Some(Rc::new(|| Ok(Readiness::Held(Held::Unsaid))));
    let (_, brief) = briefed(&context);
    passes(&context, 3);
    context.adapter.with("zeus", |agent| {
        agent.at_work = true;
        agent.at_work_after_recheck = Some(false);
    });
    *context.adapter.ready.borrow_mut() = None;
    for _ in 0..12 {
        context.advance(5_000);
        passes(&context, 1);
    }
    assert!(
        context.adapter.agent("zeus").rechecked > 0,
        "the word was asked again"
    );
    assert_eq!(
        times_handed(&context, SEAM, brief),
        1,
        "and the brief went in, once"
    );
    context.close();
}

/// Field fault (iym T-212/T-213, ConsensFlow T-2545, 2026-12-03): a first brief handed over once
/// its window is up (`admission_unknown = 0`), never taken by Claude Code so its input box reads
/// empty and its record holds no item. `licence_enter` rightly refuses to press Enter into an empty
/// box (where Claude may show a prompt suggestion), and `enter_again` clears `entered_again`:
/// before this fix, `watch_arrival` returned early on `enter_again` on every pass past 10 s and
/// never reached the launch limit, so the brief sat "delivering" for hours.
#[test]
fn a_first_message_pasted_into_an_empty_box_that_never_shows_gives_up_at_the_launch_limit() {
    let context = delivered();
    let (project, brief) = briefed(&context);
    context.pass().unwrap();
    context.settle();
    context.adapter.with("zeus", |agent| agent.arrive = false);
    context.host.set_snapshot(json!({ "screenQuietMs": 5000 }));
    context.host.shows_box(Some(InputBox::Empty));
    passes(&context, 2);
    assert_eq!(times_handed(&context, SEAM, brief), 1, "handed once");
    let message = context.message(brief);
    assert_eq!(message.state, "delivering");
    assert!(
        context
            .ledger
            .borrow()
            .handed_unshown(project)
            .unwrap()
            .iter()
            .any(|(id, _)| *id == brief),
        "handed_at recorded"
    );
    assert!(
        context.adapter.agent("zeus").items.is_empty(),
        "no transcript item"
    );
    let before = enters(&context);
    let killed = context.host.killed().len();
    // Past ENTER_AGAIN_MS (10 s) while within launch_ms: no Enter is pressed into an empty box.
    context.advance(10_001);
    passes(&context, 2);
    assert_eq!(enters(&context), before, "no Enter into an empty box");
    assert_eq!(context.message(brief).state, "delivering", "waits still");
    // Step through passes past launch_ms (120 s in test limits), as the live daemon does.
    for _ in 0..12 {
        context.advance(10_000);
        passes(&context, 1);
    }
    assert_eq!(enters(&context), before, "still no Enter into an empty box");
    assert_eq!(times_handed(&context, SEAM, brief), 1, "never pasted twice");
    assert!(
        context.host.killed().len() > killed,
        "its window was closed at the launch limit"
    );
    assert_eq!(context.message(brief).state, "failed");
    assert_eq!(context.task(project, 1).task.state, "failed");
    let chief = context.id(project, "chief");
    assert!(
        context.inbox(chief).iter().any(|note| note
            .body
            .contains("the window never showed its first message")),
        "the chief hears why: {:?}",
        context.inbox(chief)
    );
    context.close();
}

/// Every other reason `enter_again` does not press Enter on a launch's first paste (an unquiet
/// screen, or a pane host that does not answer in time — the `NO_ANSWER` path T-2545 logged hours
/// past its launch limit) must also reach the launch give-up instead of looping in `enter_again`
/// forever, on any pasted harness.
#[test]
fn a_first_message_whose_enter_again_never_fires_for_an_unquiet_or_unread_screen_still_gives_up_at_the_launch_limit(
) {
    for snapshot in [
        json!({ "screenQuietMs": 500 }),
        json!({ "ok": false, "error": "deadline" }),
    ] {
        let context = delivered();
        let (project, brief) = briefed(&context);
        context.pass().unwrap();
        context.settle();
        context.adapter.with("zeus", |agent| agent.arrive = false);
        context.host.set_snapshot(json!({ "screenQuietMs": 5000 }));
        passes(&context, 2);
        assert_eq!(times_handed(&context, SEAM, brief), 1);
        assert_eq!(context.message(brief).state, "delivering");
        // After the handover, every look for Enter-again fails or sees an unquiet screen.
        context.host.set_snapshot(snapshot.clone());
        let before = enters(&context);
        let killed = context.host.killed().len();
        for _ in 0..15 {
            context.advance(10_000);
            passes(&context, 1);
        }
        assert_eq!(enters(&context), before, "no Enter licensed: {snapshot}");
        assert!(
            context.host.killed().len() > killed,
            "window closed at launch limit: {snapshot}"
        );
        assert_eq!(context.message(brief).state, "failed", "{snapshot}");
        assert_eq!(context.task(project, 1).task.state, "failed", "{snapshot}");
        let chief = context.id(project, "chief");
        assert!(
            context.inbox(chief).iter().any(|note| note
                .body
                .contains("the window never showed its first message")),
            "{snapshot}: {:?}",
            context.inbox(chief)
        );
        context.close();
    }
}

/// A first message whose paste stays in the input box gets its one Enter again after 10 s: if the
/// window still never shows it, it gives up at the launch limit; if the window takes it (either
/// right away or on that Enter), it confirms and never gives up.
#[test]
fn a_first_message_held_in_the_box_gets_one_enter_again_and_gives_up_only_if_still_unshown() {
    // Still unshown after Enter again: Enter fires once at 10 s, then give-up at launch_ms.
    let context = delivered();
    let (project, brief) = briefed(&context);
    context.pass().unwrap();
    context.settle();
    context.adapter.with("zeus", |agent| agent.arrive = false);
    context.host.set_snapshot(json!({ "screenQuietMs": 5000 }));
    context.host.shows_box(Some(InputBox::Empty));
    passes(&context, 2);
    assert_eq!(times_handed(&context, SEAM, brief), 1);
    // The pasted brief stayed in the input box after its Enter was lost.
    context.host.shows_box(Some(InputBox::Holds));
    let before = enters(&context);
    let killed = context.host.killed().len();
    context.advance(10_001);
    passes(&context, 2);
    assert_eq!(enters(&context), before + 1, "one Enter again at 10 s");
    assert_eq!(context.message(brief).state, "delivering");
    context.advance(120_001);
    passes(&context, 2);
    assert_eq!(enters(&context), before + 1, "only one Enter again");
    assert!(
        context.host.killed().len() > killed,
        "window closed at launch limit"
    );
    assert_eq!(context.message(brief).state, "failed");
    assert_eq!(context.task(project, 1).task.state, "failed");
    let chief = context.id(project, "chief");
    assert!(context.inbox(chief).iter().any(|note| note
        .body
        .contains("the window never showed its first message")));
    context.close();

    // Taken after Enter again: confirmed and never given up past launch_ms.
    let context = delivered();
    let (project, brief) = briefed(&context);
    context.pass().unwrap();
    context.settle();
    context.adapter.with("zeus", |agent| agent.arrive = false);
    context.host.set_snapshot(json!({ "screenQuietMs": 5000 }));
    context.host.shows_box(Some(InputBox::Empty));
    passes(&context, 2);
    assert_eq!(times_handed(&context, SEAM, brief), 1);
    context.host.shows_box(Some(InputBox::Holds));
    let before = enters(&context);
    let killed = context.host.killed().len();
    context.advance(10_001);
    passes(&context, 2);
    assert_eq!(enters(&context), before + 1, "Enter again fires");
    let item = context
        .adapter
        .item(Role::User, &format!("{} Parser", marker_of(brief)));
    context.adapter.with("zeus", |agent| agent.items.push(item));
    passes(&context, 2);
    assert_eq!(context.message(brief).state, "delivered");
    context.advance(200_000);
    passes(&context, 2);
    assert_eq!(context.host.killed().len(), killed, "never closed");
    assert_eq!(context.message(brief).state, "delivered");
    assert_eq!(context.task(project, 1).task.state, "working");
    context.close();

    // Taken at once on first paste with an empty box: byte-equal, no extra Enter, never given up.
    let context = delivered();
    let (project, brief) = briefed(&context);
    context.host.set_snapshot(json!({ "screenQuietMs": 5000 }));
    context.host.shows_box(Some(InputBox::Empty));
    passes(&context, 3);
    let before = enters(&context);
    let killed = context.host.killed().len();
    assert_eq!(times_handed(&context, SEAM, brief), 1);
    assert_eq!(context.message(brief).state, "delivered");
    context.advance(200_000);
    passes(&context, 2);
    assert_eq!(enters(&context), before, "no extra Enter");
    assert_eq!(context.host.killed().len(), killed, "never closed");
    assert_eq!(context.task(project, 1).task.state, "working");
    context.close();
}

#[test]
fn a_first_briefs_uncertain_codex_handover_is_recorded_without_its_text() {
    use cf_harness::contract::Admission;
    let context = delivered();
    let (_, brief) = briefed(&context);
    context.pass().unwrap();
    context.settle();
    context.adapter.with("zeus", |agent| agent.arrive = false);
    *context.adapter.deliver.borrow_mut() = Some(Rc::new(|_| {
        Box::pin(async {
            Ok(Admission::Uncertain {
                reason: r#"codex-diagnostic:{"kind":"rpc-error","method":"thread/queue/add","code":-32600,"elapsedMs":7}"#.to_owned(),
                paste: None,
            })
        })
    }));
    passes(&context, 2);
    assert_eq!(context.message(brief).state, "delivering");
    let warnings = context.log.warnings.borrow().join("\n");
    assert!(
        warnings.contains("thread/queue/add rpc-error code=-32600"),
        "{warnings}"
    );
    assert!(!warnings.contains("Parser"));
    let trace = context
        .trace
        .lines
        .borrow()
        .iter()
        .map(|line| serde_json::to_string(line).unwrap())
        .filter(|line| line.contains("delivery.uncertain"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(trace.contains("delivery.uncertain"), "{trace}");
    assert!(trace.contains("thread/queue/add"), "{trace}");
    assert!(!trace.contains("Parser"));
    drop(warnings);
    context.close();
}
