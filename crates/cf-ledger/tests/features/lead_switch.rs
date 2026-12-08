//! A lead's edit of its harness, model or effort (leads step 11d, `[LEAD-22]`, and its hand-over
//! since leads step 14; the ledger's `switch_coordinator` and `lead_handover`, the page's
//! `lead.switch`): one write keeps its participant, ends its conversation and runs it on the
//! pick, and one hand-over of ConsensFlow's own names where its work is, never held by approval
//! and never naming a brief held for another. A refusal and a pick it already runs on write
//! nothing; a switch takes back an older build's fresh-start note it never read.

use cf_ledger::{
    ChiefSwitch, Handover, MessageView, NewNote, NewQuestion, NewTask, ParticipantView, CHIEF_CUT,
    LEAD_AFRESH, LEAD_HANDOVER,
};

use super::accept::make;
use super::fixture::{refused, world, world_gated, World, LEAD, OTHER};
use super::removal::every_row;

fn to(harness: &str, model: &str, effort: Option<&str>) -> ChiefSwitch {
    ChiefSwitch {
        harness: harness.into(),
        model: model.into(),
        effort: effort.map(str::to_owned),
        model_name: None,
        cut: false,
    }
}

/// A lead's switch as the engine writes it: the switch, then, where it moved anything, the
/// hand-over, opened as the engine opens it.
struct LeadSwitched {
    lead: ParticipantView,
    note: Option<MessageView>,
}

fn switch(w: &mut World, lead: &str, pick: &ChiefSwitch) -> LeadSwitched {
    let id = w.id(lead);
    let before = switched_events(w).len();
    let view = w
        .ledger
        .switch_coordinator(w.project, id, pick)
        .expect("switched");
    let now = view
        .participants
        .into_iter()
        .find(|p| p.id == id)
        .expect("the lead");
    let note = (switched_events(w).len() > before).then(|| {
        w.ledger
            .lead_handover(
                w.project,
                id,
                &format!("{LEAD_HANDOVER} {} ({}).", pick.harness, pick.model),
            )
            .expect("its hand-over")
    });
    LeadSwitched { lead: now, note }
}

/// The lead's notes of ConsensFlow's own that hand its work over.
fn handovers(w: &World, lead: &str) -> Vec<(i64, String)> {
    let id = w.id(lead);
    let mut statement = w
        .ledger
        .sqlite()
        .prepare(
            "SELECT id, state FROM message WHERE recipient_id = ? AND sender_id IS NULL
               AND kind = 'note' AND body LIKE 'The person switched you to%' ORDER BY id",
        )
        .unwrap();
    statement
        .query_map([id], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn switched_events(w: &World) -> Vec<serde_json::Value> {
    let mut statement = w
        .ledger
        .sqlite()
        .prepare("SELECT data FROM event WHERE kind = 'lead.switched' ORDER BY id")
        .unwrap();
    statement
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|data| serde_json::from_str(&data.unwrap()).unwrap())
        .collect()
}

fn note_of(switched: &LeadSwitched) -> &MessageView {
    switched.note.as_ref().expect("a note")
}

/// A lead with a feature in its own folder, a task under it at work, one under none, its own
/// step, a member's question, and a result to decide, in a project that holds every agent's
/// message for approval: the switch keeps its participant and every row of its work, ends its
/// conversation, runs it on the pick, and queues one note that names each, ungated, from no one,
/// on no task, with one `lead.switched` event.
#[test]
fn a_switch_keeps_the_lead_and_its_work_ends_its_conversation_and_queues_one_note() {
    let mut w = world_gated(true);
    let lead = w.id(LEAD);
    let f = w.open(LEAD).number;
    let copy = w.feature_copy(f).expect("its copy");
    make(&mut w, copy, &format!("cf/T-{f}"));
    let under = w.under(LEAD, "worker", Some(f)).expect("under").task.number;
    let loose = w.under(LEAD, "reviewer", None).expect("loose").task.number;
    let step = w
        .create(NewTask {
            from: LEAD.into(),
            to: Some(LEAD.into()),
            body: "Write the release notes".into(),
            ..NewTask::default()
        })
        .expect("an own step")
        .task
        .number;
    let decide = w.under(LEAD, "tester", None).expect("a test").task.number;
    let session = w.assign(decide);
    for message in w
        .thread(decide)
        .messages
        .iter()
        .filter(|m| m.state == "gated")
    {
        w.ledger.approve_message(message.id, "human").unwrap();
    }
    w.arrives(decide);
    w.done(decide, &session, "It passes").expect("done");
    let asked = w
        .ledger
        .ask(
            w.project,
            &NewQuestion {
                from: Some(session.clone()),
                to: LEAD.into(),
                body: Some("Which port?".into()),
                ..NewQuestion::default()
            },
        )
        .expect("asked");
    if asked.state == "gated" {
        w.ledger.approve_message(asked.id, "human").unwrap();
    }
    let conversation = w
        .ledger
        .start_conversation(lead, "claude-code")
        .expect("its conversation");
    let tasks_before = w.count("SELECT COUNT(*) FROM task");
    let switched = switch(&mut w, LEAD, &to("codex", "gpt-6.1-sol", Some("high")));

    assert_eq!(
        (switched.lead.id, switched.lead.handle.as_str()),
        (lead, LEAD),
        "the same participant"
    );
    assert_eq!(
        (
            switched.lead.harness.as_deref(),
            switched.lead.model.as_deref(),
            switched.lead.effort.as_deref()
        ),
        (Some("codex"), Some("gpt-6.1-sol"), Some("high"))
    );
    assert_eq!(
        switched.lead.lead.as_ref().map(|l| l.scope.as_str()),
        Some("the site"),
        "what it leads stays"
    );
    assert!(
        w.ledger.current_conversation(lead).unwrap().is_none(),
        "its conversation ended"
    );
    let ended: Option<String> = w
        .ledger
        .sqlite()
        .query_row(
            "SELECT ended_at FROM conversation WHERE id = ?",
            [conversation.id],
            |row| row.get(0),
        )
        .unwrap();
    assert!(ended.is_some());
    assert_eq!(w.count("SELECT COUNT(*) FROM task"), tasks_before);
    assert_eq!(
        w.thread(f).task.assignee.as_deref(),
        Some(LEAD),
        "its feature"
    );
    assert_eq!(
        w.thread(step).task.assignee.as_deref(),
        Some(LEAD),
        "its step"
    );

    let note = note_of(&switched);
    assert_eq!(
        (
            note.state.as_str(),
            note.kind.as_str(),
            note.sender.as_deref(),
            note.task_number
        ),
        ("queued", "note", None, None),
        "ungated, from ConsensFlow, on no task"
    );
    assert_eq!(note.recipient_id, lead);
    assert!(note.body.starts_with(LEAD_HANDOVER), "{}", note.body);
    let body = &note.body;
    for said in [
        "codex (gpt-6.1-sol)",
        "\n\nWhere your work is:\n",
        &format!("Your features: T-{f} "),
        &format!("branch cf/T-{f}"),
        &format!("T-{under} "),
        &format!("T-{loose} "),
        &format!("Your own steps: queued: T-{step} Write the release notes"),
        &format!("m-{}", asked.id),
        &format!(
            "Results that wait for your decision (cf task get, then accept or reopen): T-{decide} "
        ),
    ] {
        assert!(body.contains(said), "{said:?} in {body}");
    }
    assert!(!body.contains("Which port"), "no question's words: {body}");
    assert!(
        body.ends_with(
            "\n\nThen tell the person, in one line, that you have taken over and what you see as next."
        ),
        "{body}"
    );
    assert_eq!(handovers(&w, LEAD).len(), 1, "one note");

    let events = switched_events(&w);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["participant"], lead);
    assert_eq!(events[0]["handle"], LEAD);
    assert_eq!(events[0]["from"]["harness"], "claude-code");
    assert_eq!(events[0]["to"]["harness"], "codex");
    assert_eq!(events[0]["to"]["model"], "gpt-6.1-sol");
    assert_eq!(events[0]["to"]["effort"], "high");
    assert_eq!(events[0]["cut"], false);
    assert!(
        events[0].get("note").is_none(),
        "the hand-over is its own message"
    );
    let from: (Option<String>, Option<String>) = w
        .ledger
        .sqlite()
        .query_row(
            "SELECT switched_from_harness, switched_from_model FROM participant WHERE id = ?",
            [lead],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        from,
        (Some("claude-code".to_owned()), None),
        "what it was switched from"
    );
}

/// A model alone and an effort alone each start the lead afresh, as a harness does.
#[test]
fn a_model_alone_and_an_effort_alone_each_switch() {
    let mut w = world();
    let first = switch(&mut w, LEAD, &to("claude-code", "claude-opus-5", None));
    assert!(
        first.note.is_some(),
        "a model: it ran on its harness's default"
    );
    let second = switch(
        &mut w,
        LEAD,
        &to("claude-code", "claude-opus-5", Some("max")),
    );
    assert!(second.note.is_some(), "an effort");
    assert_eq!(second.lead.effort.as_deref(), Some("max"));
    assert_eq!(second.lead.harness.as_deref(), Some("claude-code"));
    assert_eq!(switched_events(&w).len(), 2);
}

/// What the lead runs on already is no switch: nothing is written, its conversation goes on, and
/// no note waits. A lead whose model was gone or that needs an edit is switched all the same.
#[test]
fn a_pick_it_runs_on_writes_nothing_unless_its_row_needs_the_edit() {
    let mut w = world();
    let lead = w.id(LEAD);
    switch(&mut w, LEAD, &to("codex", "gpt-6.1-sol", Some("high")));
    w.ledger.start_conversation(lead, "codex").unwrap();
    let before = every_row(&w);
    let same = switch(&mut w, LEAD, &to("codex", "gpt-6.1-sol", Some("high")));
    assert!(same.note.is_none());
    assert_eq!(same.lead.model.as_deref(), Some("gpt-6.1-sol"));
    assert_eq!(every_row(&w), before, "nothing written");

    w.ledger
        .sqlite()
        .execute("UPDATE participant SET needs_edit = 1 WHERE id = ?", [lead])
        .unwrap();
    let edited = switch(&mut w, LEAD, &to("codex", "gpt-6.1-sol", Some("high")));
    assert!(
        edited.note.is_some(),
        "a row that needs the edit is switched"
    );
    assert!(!edited.lead.needs_edit);
}

/// Its quota marks were the old pick's account's: they clear with the switch.
#[test]
fn a_lead_out_of_quota_is_back_on_the_new_pick() {
    let mut w = world();
    let lead = w.id(LEAD);
    w.ledger
        .mark_out(lead, "2026-12-09T10:00:00.000Z", "out of quota")
        .unwrap();
    let switched = switch(&mut w, LEAD, &to("codex", "gpt-6.1-sol", None));
    assert!(switched.lead.out_until.is_none(), "{:?}", switched.lead);
}

/// A fresh-start note an older build queued and the lead never read is taken back by a switch,
/// as the conversation it spoke of ended; one it read stays as it was. No fresh-start note is
/// written any more: the switch's own note is its hand-over.
#[test]
fn a_switch_takes_back_an_older_build_s_fresh_start_note_left_unread() {
    let mut w = world();
    let unread = w
        .ledger
        .note(
            w.project,
            &NewNote {
                from: None,
                to: LEAD.into(),
                body: format!("{LEAD_AFRESH} on codex (gpt-6.1-sol): …"),
                task: None,
            },
        )
        .unwrap();
    let read = w
        .ledger
        .note(
            w.project,
            &NewNote {
                from: None,
                to: LEAD.into(),
                body: format!("{LEAD_AFRESH} on pi (pi-model): …"),
                task: None,
            },
        )
        .unwrap();
    w.ledger.begin_delivery(read.id).unwrap();
    w.ledger.confirm_delivery(read.id, None).unwrap();
    let switched = switch(&mut w, LEAD, &to("pi", "pi-model", None));
    let state_and_reason = |id: i64| -> (String, Option<String>) {
        w.ledger
            .sqlite()
            .query_row(
                "SELECT state, reason FROM message WHERE id = ?",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap()
    };
    assert_eq!(
        state_and_reason(unread.id),
        (
            "cancelled".to_owned(),
            Some("the lead was switched again".to_owned())
        )
    );
    assert_eq!(state_and_reason(read.id).0, "delivered");
    assert!(note_of(&switched).body.contains("pi (pi-model)"));
    assert_eq!(
        w.count("SELECT COUNT(*) FROM message WHERE body LIKE 'The person started you afresh%'"),
        2,
        "none written"
    );
}

/// A task the lead inherited from a removed lead, whose brief is still held at the gate for its
/// author, is named by number only: no word of it reaches the switched lead's note.
#[test]
fn a_held_brief_it_inherited_is_named_by_number_only() {
    let mut w = world_gated(true);
    let secret = w
        .create(NewTask {
            from: OTHER.into(),
            pool: Some("reviewer".into()),
            tier: Some("standard".into()),
            body: "Zanzibar parser plan\n\nThe secret words.".into(),
            ..NewTask::default()
        })
        .unwrap()
        .task
        .number;
    w.assign(secret);
    let other = w.id(OTHER);
    w.ledger
        .remove_coordinator(
            w.project,
            other,
            &Handover {
                features: Default::default(),
                rest: Some(LEAD.into()),
            },
        )
        .expect("removed");
    assert!(
        !w.ledger.sees_brief(w.project, secret, LEAD).unwrap(),
        "held for its author"
    );
    let switched = switch(&mut w, LEAD, &to("codex", "gpt-6.1-sol", None));
    let body = &note_of(&switched).body;
    assert!(body.contains(&format!("T-{secret}")), "{body}");
    assert!(!body.contains("Zanzibar"), "{body}");
    assert!(!body.contains("secret"), "{body}");
    assert_eq!(note_of(&switched).state, "queued", "never held");
}

/// A lead with nothing open is told so.
#[test]
fn a_lead_with_nothing_open_is_told_so() {
    let mut w = world();
    let switched = switch(&mut w, LEAD, &to("codex", "gpt-6.1-sol", None));
    assert!(
        note_of(&switched)
            .body
            .contains("\n\nNothing is open for you on the board.\n\nThen tell the person"),
        "{}",
        note_of(&switched).body
    );
}

/// Many tasks each with a long title: every number is named, and the note keeps a message's
/// bound.
#[test]
fn a_big_note_names_every_task_within_the_bound() {
    let mut w = world();
    let mut numbers = Vec::new();
    for at in 0..60 {
        numbers.push(
            w.create(NewTask {
                from: LEAD.into(),
                pool: Some("reviewer".into()),
                tier: Some("standard".into()),
                body: format!("{at} {}", "word ".repeat(60)),
                ..NewTask::default()
            })
            .unwrap()
            .task
            .number,
        );
    }
    let switched = switch(&mut w, LEAD, &to("codex", "gpt-6.1-sol", None));
    let body = &note_of(&switched).body;
    for number in numbers {
        assert!(body.contains(&format!("T-{number} ")), "T-{number}: {body}");
    }
    assert!(body.encode_utf16().count() <= cf_ledger::model::MAX_BODY);
}

/// A member, an unknown id and a removed lead are refused, as is a pick the ledger does not
/// hold, and nothing is written.
#[test]
fn a_refused_switch_writes_nothing() {
    let mut w = world();
    let zeus = w.zeus;
    let other = w.id(OTHER);
    w.ledger
        .remove_coordinator(
            w.project,
            other,
            &Handover {
                features: Default::default(),
                rest: Some(LEAD.into()),
            },
        )
        .expect("removed");
    let lead = w.id(LEAD);
    let before = every_row(&w);
    let pick = to("codex", "gpt-6.1-sol", None);
    for (who, code, words) in [
        (
            zeus,
            "not-a-coordinator",
            format!(
                "participant {zeus} is no coordinator of project {}",
                w.project
            ),
        ),
        (
            9999,
            "not-a-coordinator",
            format!(
                "participant 9999 is no coordinator of project {}",
                w.project
            ),
        ),
        (other, "lead-removed", "@lead-2 was removed".to_owned()),
    ] {
        assert_eq!(
            refused(w.ledger.switch_coordinator(w.project, who, &pick)),
            (code.to_owned(), words)
        );
    }
    for bad in [to("nothing", "m", None), to("codex", "", None)] {
        assert!(w.ledger.switch_coordinator(w.project, lead, &bad).is_err());
    }
    assert!(w
        .ledger
        .switch_coordinator(w.project + 99, lead, &pick)
        .is_err());
    assert!(
        w.ledger.lead_handover(w.project, other, "x").is_err(),
        "no hand-over for a removed lead"
    );
    assert_eq!(every_row(&w), before);
}

/// A lead switched while its project is suspended, with an older note, an older question and a
/// note that its turn was cut already waiting: the cut note spoke of the conversation that ended
/// and is taken back, and once the project is open again the fresh-start note is given first,
/// before the older words. Red before: the oldest message headed the queue (T-2664).
#[test]
fn a_suspended_switch_s_note_is_given_first_and_a_cut_note_is_taken_back() {
    let mut w = world();
    let lead = w.id(LEAD);
    w.ledger.set_project_state(w.project, "suspended").unwrap();
    let older = w
        .ledger
        .note(
            w.project,
            &NewNote {
                from: Some("chief".into()),
                to: LEAD.into(),
                body: "An older note".into(),
                task: None,
            },
        )
        .unwrap();
    let question = w
        .ledger
        .ask(
            w.project,
            &NewQuestion {
                from: Some("chief".into()),
                to: LEAD.into(),
                body: Some("Which port?".into()),
                ..NewQuestion::default()
            },
        )
        .unwrap();
    let cut = w
        .ledger
        .note(
            w.project,
            &NewNote {
                from: None,
                to: LEAD.into(),
                body: format!("{CHIEF_CUT}. Go on."),
                task: None,
            },
        )
        .unwrap();
    let switched = switch(&mut w, LEAD, &to("codex", "gpt-6.1-sol", None));
    w.ledger.set_project_state(w.project, "open").unwrap();
    let head = w.ledger.next_delivery(lead).unwrap().expect("a head");
    assert_eq!(head.id, note_of(&switched).id, "the hand-over first");
    assert_eq!(
        w.ledger.message(cut.id).unwrap().unwrap().state,
        "cancelled",
        "the cut note goes"
    );
    assert_eq!(w.ledger.message(older.id).unwrap().unwrap().state, "queued");
    assert_eq!(
        w.ledger.message(question.id).unwrap().unwrap().state,
        "queued"
    );
}

/// A lead whose window last ran on another model than its own (the card's `ranOn`), switched back
/// to its own: that is a switch, not the pick it runs on. Its conversation ends, the model it ran
/// on is cleared, and the note waits. Red before: the pick was compared with its own model alone
/// and nothing moved, while the page said it started afresh (T-2664).
#[test]
fn a_lead_that_ran_on_another_model_switched_back_to_its_own_starts_afresh() {
    let mut w = world();
    let lead = w.id(LEAD);
    switch(&mut w, LEAD, &to("codex", "gpt-6.1-sol", None));
    let conversation = w.ledger.start_conversation(lead, "codex").unwrap();
    w.ledger
        .sqlite()
        .execute(
            "UPDATE participant SET launched_model = 'gpt-6-astra' WHERE id = ?",
            [lead],
        )
        .unwrap();
    let back = switch(&mut w, LEAD, &to("codex", "gpt-6.1-sol", None));
    assert!(back.note.is_some(), "a switch");
    assert_eq!(back.lead.launched_model, None);
    assert_eq!(back.lead.ran_on, None);
    assert!(w.ledger.current_conversation(lead).unwrap().is_none());
    let ended: Option<String> = w
        .ledger
        .sqlite()
        .query_row(
            "SELECT ended_at FROM conversation WHERE id = ?",
            [conversation.id],
            |row| row.get(0),
        )
        .unwrap();
    assert!(ended.is_some(), "its conversation ended");
    assert_eq!(switched_events(&w).len(), 2);

    // Its window running on its own model is the pick it runs on: nothing moves.
    w.ledger
        .sqlite()
        .execute(
            "UPDATE participant SET launched_model = 'gpt-6.1-sol' WHERE id = ?",
            [lead],
        )
        .unwrap();
    let same = switch(&mut w, LEAD, &to("codex", "gpt-6.1-sol", None));
    assert!(same.note.is_none(), "ran on its own model");
}

/// Its own step that is done waits for its decision: the note names it there, once, and not
/// among its own steps as well.
#[test]
fn a_done_own_step_is_named_once_among_the_results_to_decide() {
    let mut w = world();
    let step = w
        .create(NewTask {
            from: LEAD.into(),
            to: Some(LEAD.into()),
            body: "Write the release notes".into(),
            ..NewTask::default()
        })
        .expect("an own step")
        .task
        .number;
    // Done by its own hands: the row as a finished step leaves it.
    w.ledger
        .sqlite()
        .execute(
            "UPDATE task SET state = 'done' WHERE project_id = ? AND number = ?",
            [w.project, step],
        )
        .unwrap();
    let switched = switch(&mut w, LEAD, &to("codex", "gpt-6.1-sol", None));
    let body = &note_of(&switched).body;
    assert_eq!(body.matches(&format!("T-{step} ")).count(), 1, "{body}");
    assert!(
        body.contains(&format!(
            "Results that wait for your decision (cf task get, then accept or reopen): T-{step} "
        )),
        "{body}"
    );
    assert!(!body.contains("Your own steps"), "{body}");
}
