//! The last look before a paste, on the route that skipped it (T-2690): what a launch put
//! ahead of its window's queue (the role note that replaces the window's role, and the message
//! it displaced) takes the fresh look every other delivery takes, and waits for the window's
//! rest as every message does; with no settle (the kit's) too. A message with no settle
//! otherwise goes as before: `CONSENSFLOW_SETTLE_MS=0` turns the pacing off. A window whose
//! harness says it is at work, or that begins a turn while the message is made ready, is
//! handed nothing, no attempt is spent, and the message goes at its next rest.

use std::rc::Rc;

use cf_engine::testing::{Context, FakeAdapter};
use cf_harness::contract::Readiness;
use cf_harness::records::Role;
use cf_ledger::{MessageView, ProjectView, SpecsChange};
use cf_proto::specs::Variant;
use serde_json::json;

use crate::chiefs::with_codex;

/// The words that tell a note that replaces a role from any other.
const REPLACES: &str = "Follow these instructions in place of the earlier ones";

/// A project whose chief is on Codex, specs off: zeus a worker.
fn open(context: &Context) -> i64 {
    let project: ProjectView = context
        .open_project(json!({
            "directory": "/work/app",
            "name": "app",
            "chief": { "harness": "codex", "model": "gpt-5.6-luna" },
            "staff": [{ "agent": "zeus", "harness": "claude-code", "roles": ["worker"], "tier": "standard" }],
        }))
        .unwrap()
        .expect("the project");
    project.id
}

/// The human turns specs on: the chief's role changes.
fn specs_on(context: &Context, project: i64) {
    context
        .ledger
        .borrow_mut()
        .set_specs(
            project,
            &SpecsChange {
                on: Some(true),
                folder: None,
                variant: Some(Variant::Core),
            },
        )
        .unwrap();
}

/// A Codex chief that keeps its first instructions, as the real one does; its project
/// closed, its specs turned on so that its role changed, and `words` waiting for it: on
/// Resume its window is told its new role first, and `words` follow.
fn resumed_with_a_changed_role(words: &str) -> (Context, i64, MessageView) {
    let context = with_codex();
    context.codex.keeps_first_instructions.set(true);
    let project = open(&context);
    context.close_project(project).unwrap();
    specs_on(&context, project);
    let waiting = context.note(project, "human", "chief", words);
    context.resume_project(project).unwrap();
    (context, project, waiting)
}

/// A Codex chief whose turn the human's Close cut, its role changed meanwhile: on Resume
/// its window is told its new role first, and the note that its turn was cut, the launch's
/// first message, is displaced behind it. A note of the human's waits behind both.
fn with_a_cut_turn_and_a_changed_role() -> (Context, i64, MessageView) {
    let context = with_codex();
    context.codex.keeps_first_instructions.set(true);
    let project = open(&context);
    context.note(project, "human", "chief", "Plan the work.");
    context.pass().unwrap();
    context.pass().unwrap();
    context.close_project(project).unwrap();
    specs_on(&context, project);
    let waiting = context.note(project, "human", "chief", "Any news?");
    context.resume_project(project).unwrap();
    (context, project, waiting)
}

/// The note that told the chief its turn was cut.
fn cut_note(context: &Context, project: i64) -> MessageView {
    let chief = context.id(project, "chief");
    let cut: Vec<MessageView> = context
        .inbox(chief)
        .into_iter()
        .filter(|message| message.body.contains("stopped in the middle of your turn"))
        .collect();
    assert_eq!(cut.len(), 1, "told its turn was cut, once");
    cut[0].clone()
}

/// The note that replaced the chief's role.
fn role_note(context: &Context, project: i64) -> MessageView {
    let chief = context.id(project, "chief");
    let notes: Vec<MessageView> = context
        .inbox(chief)
        .into_iter()
        .filter(|message| {
            message.sender.is_none() && message.kind == "note" && message.body.contains(REPLACES)
        })
        .collect();
    assert_eq!(notes.len(), 1, "one role note");
    notes[0].clone()
}

/// What the user said to `handle`'s window on `adapter`, in order.
fn said(adapter: &FakeAdapter, handle: &str) -> Vec<String> {
    adapter
        .agent(handle)
        .items
        .iter()
        .filter(|item| item.role == Role::User)
        .map(|item| item.text.to_string())
        .collect()
}

/// The window takes what it was handed, the engine sees it arrive, and it answers.
fn through_a_turn(context: &Context) {
    context.pass().unwrap();
    context.pass().unwrap();
    context.codex.answer("chief", "Understood.");
}

/// The message a launch displaced behind its role note (here the note that tells the chief its
/// turn was cut) takes the window's rest and the last look before its paste, as every message
/// does: a window whose harness says it is at work as it is made ready is handed nothing, and
/// it goes at the window's next rest (issue "a displaced first message goes in without the rest
/// check").
#[test]
fn a_displaced_first_message_waits_while_its_harness_says_the_window_is_at_work() {
    let (context, project, _) = with_a_cut_turn_and_a_changed_role();
    let note = role_note(&context, project);
    let cut = cut_note(&context, project);
    // Codex's broker says the new thread is at work before its rollout shows a turn.
    context.codex.with("chief", |agent| agent.at_work = true);
    for _ in 0..3 {
        context.pass().unwrap();
    }
    assert_eq!(
        context.message(note.id).state,
        "queued",
        "the role note goes into no window its harness says is at work"
    );
    assert!(said(&context.codex, "chief").is_empty());
    context.codex.with("chief", |agent| agent.at_work = false);
    through_a_turn(&context);
    assert_eq!(context.message(note.id).state, "delivered");
    assert_eq!(context.message(cut.id).state, "queued");

    // The role note's turn is over in its record; as the displaced note is made ready,
    // Codex's broker says the thread is at work again.
    let codex = Rc::downgrade(&context.codex);
    let once = Rc::new(std::cell::Cell::new(true));
    let first = Rc::clone(&once);
    *context.codex.ready.borrow_mut() = Some(Rc::new(move || {
        if first.replace(false) {
            if let Some(codex) = codex.upgrade() {
                codex.with("chief", |agent| agent.at_work = true);
            }
        }
        Ok(Readiness::Ready)
    }));
    for _ in 0..3 {
        context.pass().unwrap();
    }
    assert!(
        !once.get(),
        "the window was made ready for the displaced note"
    );
    assert_eq!(
        context.message(cut.id).state,
        "queued",
        "nothing goes into a window its harness says is at work"
    );
    assert_eq!(context.message(cut.id).attempts, 0, "no attempt is spent");
    assert_eq!(said(&context.codex, "chief").len(), 1);

    context.codex.with("chief", |agent| agent.at_work = false);
    through_a_turn(&context);
    assert_eq!(context.message(cut.id).state, "delivered");
    let texts = said(&context.codex, "chief");
    assert_eq!(texts.len(), 2, "{texts:?}");
    assert!(
        texts[1].contains("stopped in the middle of your turn"),
        "{}",
        texts[1]
    );
    context.close();
}

/// The role note a launch puts first takes the last look before its paste: a window that began
/// a turn while it was made ready is handed nothing, and the note goes at its next rest.
#[test]
fn a_launch_prelude_takes_the_last_look_before_its_paste() {
    let (context, project, waiting) = resumed_with_a_changed_role("Any news?");
    let note = role_note(&context, project);
    let codex = Rc::downgrade(&context.codex);
    let once = Rc::new(std::cell::Cell::new(true));
    let first = Rc::clone(&once);
    *context.codex.ready.borrow_mut() = Some(Rc::new(move || {
        if first.replace(false) {
            if let Some(codex) = codex.upgrade() {
                codex.busy("chief");
            }
        }
        Ok(Readiness::Ready)
    }));
    context.pass().unwrap();
    assert!(!once.get(), "the window was made ready for the note");
    assert!(
        said(&context.codex, "chief").is_empty(),
        "the role note went into a window whose turn began as it was made ready"
    );
    assert_eq!(context.message(note.id).state, "queued");
    assert_eq!(context.message(note.id).attempts, 0, "no attempt is spent");

    context.codex.answer("chief", "A turn of its own.");
    through_a_turn(&context);
    assert_eq!(context.message(note.id).state, "delivered");
    through_a_turn(&context);
    assert_eq!(context.message(waiting.id).state, "delivered");
    let texts = said(&context.codex, "chief");
    assert_eq!(texts.len(), 2, "{texts:?}");
    assert!(texts[0].contains(REPLACES), "{}", texts[0]);
    context.close();
}
