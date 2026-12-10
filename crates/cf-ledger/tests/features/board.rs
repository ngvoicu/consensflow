//! A 3.0.7 feature and the tasks under it on the board's cards (`no-git` section 5.3): the board
//! reads a task's own columns, so a feature the chief handed a lead is the lead's task, a task under
//! it is a plain task, and neither card nor view says anything of a feature, a landing or a check
//! the dormant rows still hold. `addedBy` stays where the requester changed.

use serde_json::Value;

use crate::fixture::{world, LEAD};

/// The card of task `number` on the board, as JSON, wherever the board holds it.
fn card(w: &crate::fixture::World, number: i64) -> Value {
    let board = w.ledger.board(w.project).expect("the board");
    board
        .open
        .iter()
        .chain(board.lanes.iter().flat_map(|lane| lane.tasks.iter()))
        .find(|card| card.number == number)
        .map(|card| serde_json::to_value(card).expect("json"))
        .unwrap_or_else(|| panic!("T-{number} is on the board"))
}

fn view(w: &crate::fixture::World, number: i64) -> Value {
    serde_json::to_value(&w.thread(number).task).expect("json")
}

/// The keys 3.0.7 wrote of a feature on a card and a view: none is read now.
const GONE: [&str; 2] = ["feature", "under"];

/// A 3.0.7 feature handed to Lead 1, with its landing and a passed check as 3.0.7 wrote them, a
/// task under it and a chief's task of its own; their numbers.
fn legacy_board(w: &mut crate::fixture::World) -> (i64, i64, i64) {
    let feature = w.hand(LEAD).expect("handed").task.number;
    w.arrives(feature);
    let head = "e4f5a6b7c8d9";
    w.ledger
        .sqlite()
        .execute(
            "INSERT INTO feature_landing (feature_id, head, branch, target_was, by_id, at)
             VALUES ((SELECT id FROM task WHERE number = ?1), ?2, ?3, ?4, ?5, 'x')",
            rusqlite::params![feature, head, "main", "a1b2c3d4e5f6", w.id(LEAD)],
        )
        .expect("landed in 3.0.7");
    w.ledger
        .sqlite()
        .execute(
            "INSERT INTO feature_check (feature_id, head, result, by_id, words, recorded_by_id, at)
             VALUES ((SELECT id FROM task WHERE number = ?1), ?2, 'passed', ?3,
                     'Verified the feature', ?3, 'x')",
            rusqlite::params![feature, head, w.id("chief")],
        )
        .expect("checked in 3.0.7");
    let child = w
        .under(LEAD, "worker", Some(feature))
        .expect("under it")
        .task
        .number;
    let plain = w
        .under("chief", "researcher", None)
        .expect("a task")
        .task
        .number;
    (feature, child, plain)
}

#[test]
fn a_feature_handed_to_a_lead_and_a_task_under_it_are_plain_cards() {
    let mut w = world();
    let (feature, child, plain) = legacy_board(&mut w);

    let handed = card(&w, feature);
    assert_eq!(handed["assignee"], LEAD);
    assert_eq!(handed["requester"], "chief");
    for number in [feature, child, plain] {
        let (card, view) = (card(&w, number), view(&w, number));
        for key in GONE {
            assert!(
                card.get(key).is_none(),
                "T-{number}'s card: no {key}: {card}"
            );
            assert!(
                view.get(key).is_none(),
                "T-{number}'s view: no {key}: {view}"
            );
        }
        assert_eq!(
            card.get("addedBy"),
            view.get("addedBy"),
            "T-{number}'s addedBy"
        );
    }
}

/// The page's tests read these very cards (`app/tests/fixtures/lead-board.json`): the board's
/// cards of a 3.0.7 feature the chief handed Lead 1, a task under it, and a chief's task of its
/// own, each as plain as any other. `CF_WRITE_GOLDENS=1` writes it again after a change meant to
/// move it.
#[test]
fn the_page_reads_the_boards_own_cards_of_a_feature() {
    let mut w = world();
    let (feature, child, plain) = legacy_board(&mut w);
    // Its times are the clock's: one fixed time stands for each, as the page's fixtures write.
    let cards: Vec<Value> = [feature, child, plain]
        .iter()
        .map(|n| {
            let mut card = card(&w, *n);
            for key in ["createdAt", "updatedAt", "stateSince"] {
                card[key] = Value::from("2026-09-19T12:00:00.000Z");
            }
            card
        })
        .collect();
    let written =
        serde_json::to_string_pretty(&serde_json::json!({ "cards": cards })).expect("json") + "\n";
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../app/tests/fixtures/lead-board.json");
    if writing_goldens() {
        std::fs::write(&path, &written).expect("written");
    }
    let held = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        held == written,
        "the board's cards moved: if they are meant to, run again with CF_WRITE_GOLDENS=1 and read the diff of {}",
        path.display()
    );
}

/// Whether this run writes the golden again (a test's own switch, read where it is used).
#[allow(clippy::disallowed_methods)]
fn writing_goldens() -> bool {
    std::env::var_os("CF_WRITE_GOLDENS").is_some()
}
