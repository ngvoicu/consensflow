//! Leads step 14 (`[LEAD-25]`): the chief's switch made general for any coordinator. What a
//! coordinator takes over is read by its own participant's id, a brief held from it is named
//! by number only, and a removal takes back the notes ConsensFlow wrote for the seat of the one
//! who left rather than handing them, in the second person, to who inherits.

use cf_ledger::{
    ChiefSwitch, Handover, NewChief, NewNote, NewTask, CHIEF_CUT, HANDOFF_TITLE, LEAD_AFRESH,
    LEAD_HANDOFF_TITLE, LEAD_HANDOVER, LEAD_SWITCH_ASKED, SWITCH_ASKED,
};
use serde_json::{json, Value};

use super::fixture::{refused, world, world_gated, World, LEAD, OTHER};

fn to(harness: &str, model: &str, cut: bool) -> ChiefSwitch {
    ChiefSwitch {
        harness: harness.into(),
        model: model.into(),
        effort: None,
        model_name: None,
        cut,
    }
}

/// The data of every event of `kind`, oldest first.
fn events(w: &World, kind: &str) -> Vec<Value> {
    w.ledger
        .events(w.project, 0, 1000)
        .unwrap()
        .into_iter()
        .filter(|event| event.kind == kind)
        .map(|event| event.data)
        .collect()
}

/// An ended conversation of `who` with one thing said in it.
fn conversation_of(w: &mut World, who: i64, said: &str) {
    let conversation = w.ledger.start_conversation(who, "claude-code").unwrap();
    w.ledger
        .copy_transcript(
            conversation.id,
            &[json!({ "id": "u1", "role": "user", "text": said, "complete": true })],
            0,
        )
        .unwrap();
    w.ledger.end_conversation(conversation.id).unwrap();
}

fn note_from_none(w: &mut World, to: &str, body: &str) -> i64 {
    w.ledger
        .note(
            w.project,
            &NewNote {
                from: None,
                to: to.into(),
                body: body.into(),
                task: None,
            },
        )
        .expect("a note")
        .id
}

fn state_and_recipient(w: &World, id: i64) -> (String, i64) {
    w.ledger
        .sqlite()
        .query_row(
            "SELECT state, recipient_id FROM message WHERE id = ?",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap()
}

fn remove(w: &mut World, who: &str, rest: &str) {
    let id = w.id(who);
    w.ledger
        .remove_coordinator(
            w.project,
            id,
            &Handover {
                features: Default::default(),
                rest: Some(rest.into()),
            },
        )
        .expect("removed");
}

/// L7. A removed coordinator's own seat notes, each of the seven openings ConsensFlow writes
/// for a seat (a hand-over, the old lead title, a lead's hand-over, the two asks, the fresh
/// start, the cut note), are cancelled, and none goes to the inheritor; an ordinary note of
/// ConsensFlow's own with no task is still readdressed to it. Red on main: each went to the
/// rest's inheritor, who read "You are the chief now" or "You are still @lead-2" of a seat not
/// its own.
#[test]
fn a_removal_cancels_the_seat_notes_of_the_one_who_left_and_readdresses_none() {
    let mut w = world();
    let inheritor = w.id(LEAD);
    let left = w.id(OTHER);
    let openings = [
        HANDOFF_TITLE,
        LEAD_HANDOFF_TITLE,
        LEAD_HANDOVER,
        SWITCH_ASKED,
        LEAD_SWITCH_ASKED,
        LEAD_AFRESH,
        CHIEF_CUT,
    ];
    let seat: Vec<i64> = openings
        .iter()
        .map(|opening| note_from_none(&mut w, OTHER, &format!("{opening} … the rest.")))
        .collect();
    let plain = note_from_none(&mut w, OTHER, "The pull of origin failed: look at it.");
    remove(&mut w, OTHER, LEAD);
    for (id, opening) in seat.iter().zip(openings) {
        assert_eq!(
            state_and_recipient(&w, *id),
            ("cancelled".to_owned(), left),
            "{opening}: cancelled, never readdressed"
        );
    }
    assert_eq!(
        state_and_recipient(&w, plain),
        ("queued".to_owned(), inheritor),
        "an ordinary note goes to who inherits"
    );
}

/// L6. A lead's own step whose brief is still held at the gate, inherited by the chief when
/// the lead is removed: the chief's open work names it with no title, as the chief may not read
/// that brief; the chief's own step keeps its title. Red on main: the title was in the chief's
/// hand-over.
#[test]
fn the_chief_s_open_work_names_an_inherited_held_brief_by_number_only() {
    let mut w = world_gated(true);
    let held = w
        .create(NewTask {
            from: OTHER.into(),
            to: Some(OTHER.into()),
            body: "Zanzibar parser plan\n\nThe secret words.".into(),
            ..NewTask::default()
        })
        .unwrap()
        .task
        .number;
    let mine = w
        .create(NewTask {
            from: "chief".into(),
            to: Some("chief".into()),
            body: "Write the release notes".into(),
            ..NewTask::default()
        })
        .unwrap()
        .task
        .number;
    remove(&mut w, OTHER, "chief");
    assert!(
        !w.ledger.sees_brief(w.project, held, "chief").unwrap(),
        "held from the chief"
    );
    let chief = w.id("chief");
    let open = w.ledger.coordinator_open_work(w.project, chief).unwrap();
    let titles: Vec<(i64, String)> = open
        .own
        .iter()
        .map(|task| (task.number, task.title.clone()))
        .collect();
    assert!(
        titles.contains(&(held, String::new())),
        "named by number only: {titles:?}"
    );
    assert!(
        titles.contains(&(mine, "Write the release notes".to_owned())),
        "its own keeps its title: {titles:?}"
    );
    assert_eq!(
        w.ledger.chief_open_work(w.project).unwrap(),
        open,
        "the chief's wrapper reads the same"
    );
}

/// L2. A lead's switch writes what it was switched from on its row, which its last switch says;
/// the chief, never switched, has none. Red before: a lead's switch wrote no `switched_from_*`.
#[test]
fn a_lead_s_switch_is_its_own_last_switch_and_not_the_chief_s() {
    let mut w = world();
    let lead = w.id(LEAD);
    let chief = w.id("chief");
    assert_eq!(w.ledger.last_switch_of(w.project, lead).unwrap(), None);
    w.ledger
        .switch_coordinator(w.project, lead, &to("codex", "gpt-6.1-sol", true))
        .unwrap();
    let last = w
        .ledger
        .last_switch_of(w.project, lead)
        .unwrap()
        .expect("its switch");
    assert_eq!(
        (last.from.harness.as_str(), last.from.model, last.cut),
        ("claude-code", None, true)
    );
    assert_eq!(w.ledger.last_switch_of(w.project, chief).unwrap(), None);
    assert_eq!(
        w.ledger.last_switch(w.project).unwrap(),
        None,
        "the chief's"
    );
    assert_eq!(
        refused(w.ledger.last_switch_of(w.project, w.zeus)).0,
        "not-a-coordinator"
    );
}

/// L3. A lead's history holds its own ended conversations alone; a chief added after the
/// chief's removal holds none of the removed chief's, nor does the lead read the chief's.
#[test]
fn each_coordinator_s_history_is_its_own_and_a_new_chief_s_is_empty() {
    let mut w = world();
    let lead = w.id(LEAD);
    let chief = w.id("chief");
    conversation_of(&mut w, lead, "lead words");
    conversation_of(&mut w, chief, "chief words");
    let said = |history: Vec<cf_ledger::ChiefConversation>| -> Vec<String> {
        history
            .into_iter()
            .flat_map(|c| c.items.into_iter().map(|item| item.text))
            .collect()
    };
    assert_eq!(
        said(w.ledger.coordinator_history(w.project, lead).unwrap()),
        ["lead words"]
    );
    assert_eq!(
        said(w.ledger.coordinator_history(w.project, chief).unwrap()),
        ["chief words"]
    );
    assert_eq!(
        said(w.ledger.chief_history(w.project).unwrap()),
        ["chief words"]
    );
    remove(&mut w, "chief", LEAD);
    let added = w
        .ledger
        .add_chief(
            w.project,
            &NewChief {
                harness: "claude-code".into(),
                model: None,
                effort: None,
                model_name: None,
            },
            None,
        )
        .unwrap();
    assert_ne!(added.id, chief);
    assert!(said(w.ledger.coordinator_history(w.project, added.id).unwrap()).is_empty());
    assert!(said(w.ledger.chief_history(w.project).unwrap()).is_empty());
    assert_eq!(
        refused(w.ledger.coordinator_history(w.project, w.zeus)).0,
        "not-a-coordinator"
    );
}

/// L4. A lead's switch takes back its queued fresh-start note of an older build and its note
/// that a turn was cut, queues nothing of its own, and logs `lead.switched` with `cut` and no
/// `note`; the chief's queued cut note is not touched.
#[test]
fn a_lead_s_switch_takes_back_its_old_notes_and_queues_nothing() {
    let mut w = world();
    let lead = w.id(LEAD);
    let afresh = note_from_none(&mut w, LEAD, &format!("{LEAD_AFRESH} on pi (m): …"));
    let cut = note_from_none(&mut w, LEAD, &format!("{CHIEF_CUT}. Go on."));
    let chief_cut = note_from_none(&mut w, "chief", &format!("{CHIEF_CUT}. Go on."));
    let before = w.count("SELECT COUNT(*) FROM message");
    w.ledger
        .switch_coordinator(w.project, lead, &to("codex", "gpt-6.1-sol", false))
        .unwrap();
    assert_eq!(
        w.count("SELECT COUNT(*) FROM message"),
        before,
        "nothing queued"
    );
    assert_eq!(state_and_recipient(&w, afresh).0, "cancelled");
    assert_eq!(state_and_recipient(&w, cut).0, "cancelled");
    assert_eq!(state_and_recipient(&w, chief_cut).0, "queued");
    assert_eq!(
        events(&w, "lead.switched"),
        [json!({
            "participant": lead,
            "handle": LEAD,
            "from": { "harness": "claude-code", "model": null, "effort": null },
            "to": { "harness": "codex", "model": "gpt-6.1-sol", "effort": null },
            "cut": false,
        })]
    );
    assert!(events(&w, "chief.switched").is_empty());
}

/// L8. A lead's queued hand-over goes before an older note and before its cut note; an older
/// build's fresh-start note likewise.
#[test]
fn a_lead_s_hand_over_heads_its_queue() {
    for opening in [LEAD_HANDOVER, LEAD_AFRESH] {
        let mut w = world();
        let lead = w.id(LEAD);
        w.ledger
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
        note_from_none(&mut w, LEAD, &format!("{CHIEF_CUT}. Go on."));
        let first = note_from_none(&mut w, LEAD, &format!("{opening} codex (m). …"));
        let head = w.ledger.next_delivery(lead).unwrap().expect("a head");
        assert_eq!(head.id, first, "{opening}");
    }
}

/// L9. A read of the history is logged per seat: the chief's `chief.history.read` as ever, a
/// lead's `lead.history.read` naming it.
#[test]
fn a_read_of_the_history_is_logged_for_its_seat() {
    let mut w = world();
    let lead = w.id(LEAD);
    let chief = w.id("chief");
    w.ledger
        .coordinator_history_read(w.project, chief, 2, Some("plum"), true)
        .unwrap();
    w.ledger.history_read(w.project, 1, None, false).unwrap();
    w.ledger
        .coordinator_history_read(w.project, lead, 1, None, false)
        .unwrap();
    assert_eq!(
        events(&w, "chief.history.read"),
        [
            json!({ "page": 2, "find": "plum", "tools": true }),
            json!({ "page": 1, "find": null, "tools": false }),
        ]
    );
    assert_eq!(
        events(&w, "lead.history.read"),
        [json!({ "participant": lead, "handle": LEAD, "page": 1, "find": null, "tools": false })]
    );
    assert_eq!(
        refused(
            w.ledger
                .coordinator_history_read(w.project, w.zeus, 1, None, false)
        )
        .0,
        "not-a-coordinator"
    );
}

/// L10. A seat note to the chief by its id writes the row and the `message.sent` a note to its
/// handle writes.
#[test]
fn a_seat_note_is_the_note_to_the_handle() {
    let mut w = world();
    let chief = w.id("chief");
    let by_handle = note_from_none(&mut w, "chief", "Same words");
    let by_id = w
        .ledger
        .seat_note(w.project, chief, "Same words")
        .unwrap()
        .id;
    let row = |id: i64| -> Vec<String> {
        w.ledger
            .sqlite()
            .query_row(
                "SELECT recipient_id, sender_id, kind, task_id, state, body, urgent, role_text
                   FROM message WHERE id = ?",
                [id],
                |row| {
                    Ok((0..8)
                        .map(|at| format!("{:?}", row.get_ref(at).unwrap()))
                        .collect())
                },
            )
            .unwrap()
    };
    assert_eq!(row(by_id), row(by_handle));
    let sent = events(&w, "message.sent");
    let mut last_two: Vec<Value> = sent[sent.len() - 2..].to_vec();
    for data in &mut last_two {
        data.as_object_mut().unwrap().remove("message");
    }
    assert_eq!(last_two[0], last_two[1]);
    assert_eq!(
        refused(w.ledger.seat_note(w.project + 99, chief, "x")).0,
        "unknown-participant"
    );
}
