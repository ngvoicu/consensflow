//! Leads step 14 (`[LEAD-25]`): the chief's switch made general for any coordinator. A
//! coordinator's switch keeps what was on its way to its window while the window will not
//! close, its hand-over names a brief it may not read by number only, and the note that asks it
//! where things stand goes as any message goes, at a rest that lasted.

use cf_engine::handoff::{history_page_for, history_pages_for, may_read, Reader};
use cf_engine::testing::{Context, Made};
use cf_engine::{SwitchTo, SwitchWhen};
use cf_harness::records::Role;
use cf_ledger::{
    Handover, MessageView, NewLead, NewNote, NewTask, ParticipantView, LEAD_HANDOVER,
    LEAD_SWITCH_ASKED,
};
use cf_proto::cf_word::CfWord;
use serde_json::Value;

use crate::chiefs::{chief_of, handoffs_of, to, with_codex};

fn passes(context: &Context) {
    for _ in 0..6 {
        context.pass().unwrap();
    }
}

/// E1. Switch chief now while a message is on its way into the chief's window, and the window
/// will not close: the message stays on its way, the switch waits, and nothing was given back;
/// the window's own look settles it later, and the switch goes.
/// Red on main: the message was given back to the queue before the close, which then refused,
/// so the window kept what it may have had while the queue held it again.
#[test]
fn a_switch_whose_window_will_not_close_keeps_what_was_on_its_way() {
    let context = with_codex();
    let project = context.with_staff(&["zeus"]).id;
    let chief = context.id(project, "chief");
    passes(&context);
    context.adapter.with("chief", |agent| agent.arrive = false);
    let on_its_way = context.note(project, "zeus", "chief", "Three");
    context.pass().unwrap();
    assert_eq!(context.message(on_its_way.id).state, "delivering");
    let attempts = context.message(on_its_way.id).attempts;
    context.host.refuse_kills.set(true);
    let refused = context
        .switch_chief(project, to("codex", "astraeus"), SwitchWhen::Now, false)
        .expect_err("kept");
    assert_eq!(
        refused.to_string(),
        "the chief's window would not close: the switch waits, and is tried again after its turn"
    );
    let kept = context.message(on_its_way.id);
    assert_eq!(
        (kept.state.as_str(), kept.attempts),
        ("delivering", attempts),
        "still on its way, nothing given back"
    );
    assert!(
        context.dispatcher.pending_switch(chief).is_some(),
        "the switch waits"
    );
    // The window kept what was on its way: its own look settles it (here, given back as never
    // shown), and the switch goes after the turn. Nothing is left on its way to a window that
    // is gone.
    context.host.refuse_kills.set(false);
    context.adapter.answer("chief", "My turn ends.");
    passes(&context);
    // The paste that never showed in the record is looked at again in time.
    for _ in 0..10 {
        context.advance(60_000);
        passes(&context);
    }
    assert_eq!(
        chief_of(&context, project).harness.as_deref(),
        Some("codex")
    );
    let given_back = context
        .ledger
        .borrow()
        .sqlite()
        .query_row(
            "SELECT COUNT(*) FROM event WHERE kind = 'delivery.retried'
               AND json_extract(data, '$.message') = ?
               AND json_extract(data, '$.reason') = 'the harness record never showed it'",
            [on_its_way.id],
            |row| row.get::<_, i64>(0),
        )
        .unwrap();
    assert_eq!(
        given_back, 1,
        "its own look gave it back: it was still the window's to settle"
    );
    assert_ne!(context.message(on_its_way.id).state, "delivering");
    context.close();
}

/// E9. Approval on: a lead's own step, its brief held for the lead, is inherited by the chief
/// when the lead is removed; then the chief is switched. The hand-over names the step by number
/// only: no word of a brief the chief may not read. Red on main: its title was in the hand-over.
#[test]
fn a_hand_over_names_an_inherited_held_brief_by_number_only() {
    let context = with_codex();
    let project = context.with_staff(&["zeus"]).id;
    passes(&context);
    context
        .ledger
        .borrow_mut()
        .set_gate(project, true)
        .expect("approval on");
    let lead = context
        .add_lead(
            project,
            cf_ledger::NewLead {
                harness: "claude-code".to_owned(),
                model: Some("claude-opus-5".to_owned()),
                effort: None,
                model_name: None,
                scope: "the reports".to_owned(),
                own_hands: false,
            },
        )
        .unwrap();
    passes(&context);
    let step = context
        .ledger
        .borrow_mut()
        .create_task(
            project,
            &NewTask {
                from: "lead-1".into(),
                to: Some("lead-1".into()),
                body: "Zanzibar parser plan\n\nThe secret words.".into(),
                ..NewTask::default()
            },
        )
        .unwrap()
        .task
        .number;
    context
        .remove_coordinator(
            project,
            lead.id,
            Handover {
                features: Default::default(),
                rest: Some("chief".into()),
            },
        )
        .expect("removed");
    passes(&context);
    assert!(
        !context
            .ledger
            .borrow()
            .sees_brief(project, step, "chief")
            .unwrap(),
        "held from the chief"
    );
    context.adapter.answer("chief", "Hello");
    passes(&context);
    context
        .switch_chief(project, to("codex", "astraeus"), SwitchWhen::Now, false)
        .unwrap();
    let handoff = handoffs_of(&context, project)
        .into_iter()
        .next()
        .expect("a hand-over");
    assert!(
        handoff.body.contains(&format!("- T-{step} is yours,")),
        "{}",
        handoff.body
    );
    assert!(!handoff.body.contains("Zanzibar"), "{}", handoff.body);
    context.close();
}

const SETTLE: i64 = 3_000;

/// E10. With a settle, the note that asks the chief where things stand goes as any message
/// goes: only once the window has read at rest for the settle, and a new last item starts the
/// settle again. Red on main: it was pasted at the first look at rest, with no look that the
/// rest had lasted.
#[test]
fn the_note_that_asks_where_things_stand_waits_for_the_settle() {
    let context = Context::made(Made {
        settle_ms: SETTLE,
        codex: true,
        ..Made::default()
    });
    let project = context.with_staff(&["zeus"]).id;
    context.pass().unwrap();
    context.adapter.with("chief", |agent| agent.settled = true);
    context.pass().unwrap();
    context.advance(SETTLE);
    passes(&context);
    // A turn of its own has just ended: its rest begins now.
    context.adapter.answer("chief", "Done for now.");
    context.pass().unwrap();
    let asked_before = asked(&context);
    context
        .switch_chief(project, to("codex", "astraeus"), SwitchWhen::Turn, true)
        .unwrap();
    context.pass().unwrap();
    assert_eq!(asked(&context), asked_before, "its rest has not lasted");
    context.advance(SETTLE - 1_000);
    context.adapter.answer("chief", "Something of its own.");
    context.pass().unwrap();
    context.advance(SETTLE - 1_000);
    context.pass().unwrap();
    assert_eq!(asked(&context), asked_before, "a new last item: not yet");
    context.advance(1_000);
    context.pass().unwrap();
    assert_eq!(asked(&context), asked_before + 1, "pasted once rested");
    context.close();
}

/// How many notes that ask where things stand the chief's window was pasted.
fn asked(context: &Context) -> usize {
    context
        .adapter
        .agent("chief")
        .items
        .iter()
        .filter(|item| item.role == Role::User && item.text.contains("once you answer"))
        .count()
}

fn a_lead() -> NewLead {
    NewLead {
        harness: "claude-code".to_owned(),
        model: Some("claude-opus-5".to_owned()),
        effort: None,
        model_name: None,
        scope: "the reports".to_owned(),
        own_hands: false,
    }
}

/// A project with a chief, the member zeus and lead-1 on Claude Code, every window up.
fn with_a_lead() -> (Context, i64, ParticipantView) {
    let context = with_codex();
    let project = context.with_staff(&["zeus"]).id;
    passes(&context);
    let lead = context.add_lead(project, a_lead()).unwrap();
    passes(&context);
    assert!(context.dispatcher.pane(lead.id).is_some(), "the lead is up");
    (context, project, lead)
}

fn lead_now(context: &Context, project: i64) -> ParticipantView {
    context
        .project(project)
        .participants
        .into_iter()
        .find(|p| p.handle == "lead-1")
        .expect("lead-1")
}

/// Every launch prepared for `handle`, on either harness's fake.
fn launches(context: &Context, handle: &str) -> Vec<Value> {
    let mut all: Vec<Value> = context.adapter.prepared();
    all.extend(context.codex.prepared());
    all.into_iter()
        .filter(|launch| launch["participant"]["handle"] == handle)
        .collect()
}

fn events(context: &Context, kind: &str) -> i64 {
    context
        .ledger
        .borrow()
        .sqlite()
        .query_row("SELECT COUNT(*) FROM event WHERE kind = ?", [kind], |row| {
            row.get(0)
        })
        .unwrap()
}

/// The notes asking `handle` where things stand that were pasted into its window.
fn asked_lead(context: &Context, handle: &str) -> usize {
    context
        .adapter
        .agent(handle)
        .items
        .iter()
        .filter(|item| item.role == Role::User && item.text.contains(LEAD_SWITCH_ASKED))
        .count()
}

fn sol() -> SwitchTo {
    to("codex", "astraeus")
}

/// E3. A lead switched after its turn: the switch waits while it works, and nothing moves;
/// once its turn ends it goes.
#[test]
fn a_lead_switched_after_its_turn_waits_for_it() {
    let (context, project, lead) = with_a_lead();
    context.adapter.busy("lead-1");
    context.pass().unwrap();
    let answer = context
        .switch_lead_when(project, lead.id, sol(), SwitchWhen::Turn, false)
        .unwrap();
    assert_eq!(
        answer.harness.as_deref(),
        Some("claude-code"),
        "as it runs while it waits"
    );
    passes(&context);
    assert!(
        context.dispatcher.pending_switch(lead.id).is_some(),
        "it waits"
    );
    assert_eq!(
        lead_now(&context, project).harness.as_deref(),
        Some("claude-code")
    );
    assert_eq!(context.host.killed().len(), 0);
    context
        .adapter
        .answer("lead-1", "Done with the reports for now.");
    passes(&context);
    assert_eq!(
        lead_now(&context, project).harness.as_deref(),
        Some("codex")
    );
    assert!(context.dispatcher.pending_switch(lead.id).is_none());
    assert_eq!(events(&context, "lead.switched"), 1);
    context.close();
}

/// E4. A lead asked first where things stand: the note is pasted at rest, the switch waits for
/// its answer, then goes; nobody else is asked.
#[test]
fn a_lead_asked_where_things_stand_switches_once_it_answers() {
    let (context, project, lead) = with_a_lead();
    context
        .switch_lead_when(project, lead.id, sol(), SwitchWhen::Now, true)
        .unwrap();
    passes(&context);
    assert_eq!(asked_lead(&context, "lead-1"), 1, "asked once");
    assert_eq!(asked(&context), 0, "the chief is asked nothing");
    assert_eq!(
        lead_now(&context, project).harness.as_deref(),
        Some("claude-code")
    );
    context
        .adapter
        .answer("lead-1", "Where things stand: the reports are half done.");
    passes(&context);
    assert_eq!(
        lead_now(&context, project).harness.as_deref(),
        Some("codex")
    );
    let fresh = launches(&context, "lead-1").last().cloned().unwrap();
    let message = fresh["message"].as_str().unwrap();
    assert!(message.contains(LEAD_HANDOVER), "{message}");
    assert_eq!(
        chief_of(&context, project).harness.as_deref(),
        Some("claude-code")
    );
    context.close();
}

/// E5. The chief and lead-1 both wait for their turns. The lead's ends first: only lead-1
/// moves, and the chief's switch still waits. Then the chief moves. Each gets its own hand-over,
/// and neither's reaches the other.
#[test]
fn two_coordinators_waiting_each_switch_at_their_own_turn_s_end() {
    let (context, project, lead) = with_a_lead();
    let chief = context.id(project, "chief");
    context.adapter.busy("chief");
    context.adapter.busy("lead-1");
    context.pass().unwrap();
    context
        .switch_chief(project, sol(), SwitchWhen::Turn, false)
        .unwrap();
    context
        .switch_lead_when(project, lead.id, sol(), SwitchWhen::Turn, false)
        .unwrap();
    passes(&context);
    context.adapter.answer("lead-1", "The lead's turn ends.");
    passes(&context);
    assert_eq!(
        lead_now(&context, project).harness.as_deref(),
        Some("codex")
    );
    assert_eq!(
        chief_of(&context, project).harness.as_deref(),
        Some("claude-code")
    );
    assert!(
        context.dispatcher.pending_switch(chief).is_some(),
        "the chief's still waits"
    );
    assert!(context.dispatcher.pending_switch(lead.id).is_none());
    context.adapter.answer("chief", "The chief's turn ends.");
    passes(&context);
    assert_eq!(
        chief_of(&context, project).harness.as_deref(),
        Some("codex")
    );
    let lead_first = launches(&context, "lead-1").last().cloned().unwrap();
    let lead_first = lead_first["message"].as_str().unwrap();
    assert!(lead_first.contains(LEAD_HANDOVER), "{lead_first}");
    assert!(
        !lead_first.contains("You are the chief now"),
        "{lead_first}"
    );
    assert!(
        !lead_first.contains("The chief's turn ends"),
        "{lead_first}"
    );
    let chiefs = handoffs_of(&context, project);
    assert_eq!(chiefs.len(), 1, "the chief's own");
    assert!(
        !chiefs[0].body.contains(LEAD_HANDOVER),
        "{}",
        chiefs[0].body
    );
    assert!(
        !chiefs[0].body.contains("The lead's turn ends"),
        "{}",
        chiefs[0].body
    );
    let lead_mail = context.ledger.borrow().inbox(lead.id, 100).unwrap();
    assert!(
        lead_mail
            .iter()
            .all(|m| !m.body.starts_with("You are the chief now")),
        "the chief's hand-over is the chief's"
    );
    context.close();
}

/// E6. A lead's switch now whose window will not close is refused in 11d's words, writes nothing
/// and leaves the switch that waited for its turn as it was.
#[test]
fn a_lead_s_switch_refused_by_its_window_keeps_the_switch_that_waited() {
    let (context, project, lead) = with_a_lead();
    context.adapter.busy("lead-1");
    context.pass().unwrap();
    context
        .switch_lead_when(project, lead.id, sol(), SwitchWhen::Turn, false)
        .unwrap();
    passes(&context);
    let waiting = context.dispatcher.pending_switch(lead.id).expect("waits");
    context.host.refuse_kills.set(true);
    let refused = context
        .switch_lead(project, lead.id, to("claude-code", "claude-opus-5-5"))
        .expect_err("kept");
    assert_eq!(
        refused.to_string(),
        "@lead-1's window would not close: close it and switch it again"
    );
    context.host.refuse_kills.set(false);
    assert_eq!(context.dispatcher.pending_switch(lead.id), Some(waiting));
    assert_eq!(
        lead_now(&context, project).harness.as_deref(),
        Some("claude-code")
    );
    assert_eq!(events(&context, "lead.switched"), 0);
    context.close();
}

/// E7. A lead's switch after its turn whose close is refused at the turn's end waits again, and
/// goes after the next turn.
#[test]
fn a_lead_s_deferred_switch_refused_by_its_window_goes_after_the_next_turn() {
    let (context, project, lead) = with_a_lead();
    context.adapter.busy("lead-1");
    context.pass().unwrap();
    context
        .switch_lead_when(project, lead.id, sol(), SwitchWhen::Turn, false)
        .unwrap();
    context.host.refuse_kills.set(true);
    context.adapter.answer("lead-1", "First turn ends.");
    passes(&context);
    assert!(
        context.dispatcher.pending_switch(lead.id).is_some(),
        "waits again"
    );
    assert_eq!(
        lead_now(&context, project).harness.as_deref(),
        Some("claude-code")
    );
    context.host.refuse_kills.set(false);
    context.adapter.busy("lead-1");
    context.pass().unwrap();
    context.adapter.answer("lead-1", "Second turn ends.");
    passes(&context);
    assert_eq!(
        lead_now(&context, project).harness.as_deref(),
        Some("codex")
    );
    assert_eq!(events(&context, "lead.switched"), 1);
    context.close();
}

/// E12. A lead whose deferred switch's note asking where things stand is queued is removed: the
/// note is cancelled, not readdressed, and the chief inherits no switch.
#[test]
fn removing_a_lead_cancels_its_queued_ask_note_and_passes_no_switch_on() {
    let context = Context::made(Made {
        settle_ms: SETTLE,
        codex: true,
        ..Made::default()
    });
    let project = context.with_staff(&["zeus"]).id;
    passes(&context);
    let lead = context.add_lead(project, a_lead()).unwrap();
    passes(&context);
    context.adapter.answer("lead-1", "Ready.");
    context.pass().unwrap();
    context
        .switch_lead_when(project, lead.id, sol(), SwitchWhen::Turn, true)
        .unwrap();
    context.pass().unwrap();
    let note = queued_ask(&context, lead.id).expect("the ask note is queued");
    assert_eq!(asked_lead(&context, "lead-1"), 0, "not pasted yet");
    context
        .remove_coordinator(
            project,
            lead.id,
            Handover {
                features: Default::default(),
                rest: Some("chief".into()),
            },
        )
        .expect("removed");
    passes(&context);
    let after = context.message(note.id);
    assert_eq!(after.state, "cancelled");
    assert_eq!(after.recipient_id, lead.id, "not readdressed");
    let chief = context.id(project, "chief");
    assert!(context.dispatcher.pending_switch(chief).is_none());
    let to_chief = context.ledger.borrow().inbox(chief, 100).unwrap();
    assert!(
        to_chief
            .iter()
            .all(|m| !m.body.starts_with(LEAD_SWITCH_ASKED)),
        "none readdressed to the chief"
    );
    context.close();
}

fn queued_ask(context: &Context, lead: i64) -> Option<MessageView> {
    context
        .ledger
        .borrow()
        .inbox(lead, 100)
        .unwrap()
        .into_iter()
        .find(|m| m.body.starts_with(LEAD_SWITCH_ASKED))
}

/// E13. A header in a lead's earlier window naming mail between the chief and another lead: its
/// hand-over's page count is its `cf history`'s, and neither prints a word of that mail.
#[test]
fn a_lead_s_hand_over_counts_the_pages_its_history_reads() {
    let (context, project, lead) = with_a_lead();
    context.add_lead(project, a_lead()).unwrap();
    passes(&context);
    let other = context
        .ledger
        .borrow_mut()
        .note(
            project,
            &NewNote {
                from: Some("chief".to_owned()),
                to: "lead-2".to_owned(),
                body: format!("The Zanzibar keys. {}", "Padding words. ".repeat(400)),
                task: None,
            },
        )
        .unwrap();
    context.adapter.answer(
        "lead-1",
        &format!(
            "I saw [ConsensFlow m-{} · note from @chief] somewhere. {}",
            other.id,
            "My own long notes. ".repeat(40)
        ),
    );
    passes(&context);
    context.switch_lead(project, lead.id, sol()).unwrap();
    passes(&context);
    let first = launches(&context, "lead-1").last().cloned().unwrap();
    let first = first["message"].as_str().unwrap().to_owned();
    assert!(!first.contains("Zanzibar"), "{first}");
    let lead = lead_now(&context, project);
    let history = context
        .ledger
        .borrow()
        .coordinator_history(project, lead.id)
        .unwrap();
    let lookup = |id: i64| {
        Ok(context
            .ledger
            .borrow()
            .message(id)
            .unwrap()
            .filter(|found| may_read(found, &lead)))
    };
    let cf = CfWord::bare();
    let pages = history_pages_for(Reader::Lead, &history, &lookup, &cf).unwrap();
    let page = history_page_for(Reader::Lead, &history, &lookup, 1.0, None, false, &cf).unwrap();
    assert_eq!(page.pages, pages);
    let said = if pages == 1 {
        "cf history (1 page,".to_owned()
    } else {
        format!("cf history ({pages} pages,")
    };
    assert!(first.contains(&said), "{said}: {first}");
    assert!(!page.text.contains("Zanzibar"), "{}", page.text);
    context.close();
}
