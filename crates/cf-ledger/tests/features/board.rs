//! A feature and the tasks under it on the board's cards (leads step 13a; the review of
//! T-2537): each card says what the task's own view says of its feature, the feature it is
//! under and who added it, so the page tells a feature the chief handed a lead as the lead's
//! and a task under it as under it. A card with none of them reads as it always did.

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

const OWNED: [&str; 3] = ["feature", "under", "addedBy"];

#[test]
fn a_feature_handed_to_a_lead_and_a_task_under_it_say_so_on_their_cards() {
    let mut w = world();
    let feature = w.hand(LEAD).expect("handed").task.number;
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

    let handed = card(&w, feature);
    assert!(
        handed["feature"].is_object(),
        "the feature's card: {handed}"
    );
    assert_eq!(handed["feature"], view(&w, feature)["feature"]);
    assert_eq!(handed["assignee"], LEAD);
    let under = card(&w, child);
    assert_eq!(under["under"], format!("T-{feature}"));
    for (number, card) in [
        (feature, &handed),
        (child, &under),
        (plain, &card(&w, plain)),
    ] {
        let view = view(&w, number);
        for key in OWNED {
            assert_eq!(card.get(key), view.get(key), "T-{number}'s {key}");
        }
    }
    // A task with none of them has none of the keys: its card is as it was.
    let plain = card(&w, plain);
    for key in OWNED {
        assert!(plain.get(key).is_none(), "T-{plain}: no {key}");
    }
}

/// The page's tests read these very cards (`app/tests/fixtures/lead-board.json`), so a field
/// the board leaves out fails the page's tests of whose a feature is: the file is the board's
/// cards of a feature the chief handed Lead 1, a task under it, and a chief's task of its own.
/// `CF_WRITE_GOLDENS=1` writes it again after a change meant to move it.
#[test]
fn the_page_reads_the_boards_own_cards_of_a_feature() {
    let mut w = world();
    let feature = w.hand(LEAD).expect("handed").task.number;
    w.arrives(feature);
    // These records come through the ledger's real landing and check operations, so the
    // page fixture holds the same shape as Step 20/21, including independence.
    let copy = w.feature_copy(feature).expect("copy");
    super::accept::make(&mut w, copy, "cf/T-1");
    let look = cf_ledger::Look {
        head: "e4f5a6b7c8d9".into(),
        target: "a1b2c3d4e5f6".into(),
        branch: "main".into(),
    };
    w.ledger
        .looked(w.project, feature, LEAD, &look)
        .expect("looked");
    w.ledger
        .begin_landing(w.project, feature, LEAD, false)
        .expect("landing");
    w.ledger
        .landed(&cf_ledger::Landed {
            project: w.project,
            number: feature,
            by: LEAD.into(),
            copy,
            head: look.head.clone(),
            branch: look.branch,
            target_was: look.target,
        })
        .expect("landed");
    w.ledger
        .check_feature(
            w.project,
            feature,
            &cf_ledger::NewCheck {
                head: look.head,
                passed: true,
                words: "Verified the feature".into(),
                by_task: None,
                recorded_by: "chief".into(),
            },
        )
        .expect("checked");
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
    // Its times are the clock's: one fixed time stands for each, as the page's fixtures write.
    let cards: Vec<Value> = [feature, child, plain]
        .iter()
        .map(|n| {
            let mut card = card(&w, *n);
            for key in ["createdAt", "updatedAt", "stateSince"] {
                card[key] = Value::from("2026-09-19T12:00:00.000Z");
            }
            if let Some(feature) = card.get_mut("feature") {
                feature["copy"]["madeAt"] = Value::from("2026-09-19T12:00:00.000Z");
                for name in ["landed", "checked"] {
                    for row in feature[name].as_array_mut().expect("record list") {
                        row["at"] = Value::from("2026-09-19T12:00:00.000Z");
                    }
                }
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
        "the board's cards of a feature moved: if they are meant to, run again with CF_WRITE_GOLDENS=1 and read the diff of {}",
        path.display()
    );
}

/// Whether this run writes the golden again (a test's own switch, read where it is used).
#[allow(clippy::disallowed_methods)]
fn writing_goldens() -> bool {
    std::env::var_os("CF_WRITE_GOLDENS").is_some()
}
