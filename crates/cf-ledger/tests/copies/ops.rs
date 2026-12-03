//! The copies' rows as the engine reads and writes them while it makes a copy: named once,
//! then made, with what was carried in, and read with what it started from.

use cf_ledger::{Carried, CopyRow, LedgerError, Named};

use crate::fixture::{world, World};

fn named(branch: &str) -> Named {
    Named {
        folder: format!("/copies/{branch}"),
        branch: branch.into(),
        base: "abc".into(),
    }
}

fn file(path: &str, hash: &str) -> Carried {
    Carried {
        path: path.into(),
        sha256: Some(hash.into()),
    }
}

fn code<T: std::fmt::Debug>(taken: Result<T, LedgerError>) -> Option<&'static str> {
    taken.expect_err("refused").code()
}

/// A project with copies on, and a worker's task given its window: the copy it asked.
fn with_a_copy() -> (World, i64, i64) {
    let mut w = world().on();
    let (number, _) = w.at_work("worker");
    let copy = w.work(number).expect("a copy");
    (w, number, copy)
}

#[test]
fn a_copy_reads_as_its_row_and_a_project_lists_its_copies() {
    let (mut w, number, id) = with_a_copy();
    let (second, _) = w.at_work("integrator");
    let copy: CopyRow = w.ledger.copy(id).expect("the row");
    assert_eq!(
        (copy.id, copy.project_id, copy.task_number, copy.brings_in),
        (id, w.project, number, true)
    );
    assert_eq!(
        (
            copy.folder,
            copy.branch,
            copy.base,
            copy.named_at,
            copy.made_at,
            copy.removed_at,
            copy.carried
        ),
        (None, None, None, None, None, None, vec![])
    );
    let all = w.ledger.copies(w.project).expect("the copies");
    assert_eq!(
        all.iter().map(|copy| copy.task_number).collect::<Vec<_>>(),
        [number, second]
    );
    assert_eq!(code(w.ledger.copy(id + 100)), Some("unknown-copy"));
    assert_eq!(w.ledger.copies(w.project + 1).expect("none"), []);
}

#[test]
fn a_copy_is_named_once_and_with_every_name() {
    let (mut w, _, id) = with_a_copy();
    for blank in [
        Named {
            folder: " ".into(),
            ..named("cf/T-1")
        },
        Named {
            branch: String::new(),
            ..named("cf/T-1")
        },
        Named {
            base: String::new(),
            ..named("cf/T-1")
        },
    ] {
        assert!(w.ledger.copy_named(id, &blank).is_err(), "{blank:?}");
    }
    assert_eq!(w.ledger.copy(id).expect("the row").named_at, None);
    let copy = w.ledger.copy_named(id, &named("cf/T-1")).expect("named");
    assert_eq!(
        (
            copy.folder.as_deref(),
            copy.branch.as_deref(),
            copy.base.as_deref()
        ),
        (Some("/copies/cf/T-1"), Some("cf/T-1"), Some("abc"))
    );
    assert!(copy.named_at.is_some() && copy.made_at.is_none());
    // The same names again are refused too: a launch reads them, it does not name twice.
    for again in ["cf/T-1", "cf/T-1-2"] {
        assert_eq!(
            code(w.ledger.copy_named(id, &named(again))),
            Some("copy-already-named")
        );
    }
    assert_eq!(
        w.ledger.copy(id).expect("the row").branch.as_deref(),
        Some("cf/T-1")
    );
    assert_eq!(
        code(w.ledger.copy_named(id + 100, &named("x"))),
        Some("unknown-copy")
    );
}

#[test]
fn a_copy_is_made_only_once_named_and_again_where_its_folder_went() {
    let (mut w, _, id) = with_a_copy();
    assert_eq!(code(w.ledger.copy_made(id, &[])), Some("copy-not-named"));
    w.ledger.copy_named(id, &named("cf/T-1")).expect("named");
    let carried = [
        file(".mcp.json", "h1"),
        Carried {
            path: "node_modules".into(),
            sha256: None,
        },
    ];
    let made = w.ledger.copy_made(id, &carried).expect("made");
    assert!(made.made_at.is_some());
    assert_eq!(made.carried, carried);
    // The person's remove, then the copy made again with what is carried now.
    w.set("UPDATE copy SET removed_at = 'x'");
    let again = w
        .ledger
        .copy_made(id, &[file(".mcp.json", "h2")])
        .expect("made again");
    assert_eq!(again.removed_at, None);
    assert_eq!(again.carried, [file(".mcp.json", "h2")]);
    assert_eq!(
        code(w.ledger.copy_made(id + 100, &[])),
        Some("unknown-copy")
    );
}

#[test]
fn carried_paths_are_a_copys_and_those_of_every_copy_it_started_from() {
    let mut w = world();
    let (feature, copy) = w.feature(true);
    let copy = copy.expect("the feature's copy");
    w.ledger.copy_named(copy, &named("cf/T-1")).expect("named");
    w.ledger
        .copy_made(copy, &[file(".mcp.json", "a"), file("CLAUDE.md", "b")])
        .expect("made");
    let part = w.under("worker", feature);
    w.assign(part);
    let first = w.work(part).expect("a copy");
    w.ledger.copy_named(first, &named("cf/T-2")).expect("named");
    w.ledger
        .copy_made(first, &[file("AGENTS.md", "c"), file(".mcp.json", "a")])
        .expect("made");
    w.release(part);
    w.assign(part);
    let second = w.work(part).expect("a new copy");
    assert_eq!(
        w.ledger.carried_paths(second).expect("paths"),
        ["AGENTS.md", ".mcp.json", "CLAUDE.md"]
    );
    assert_eq!(
        w.ledger.carried_paths(copy).expect("paths"),
        [".mcp.json", "CLAUDE.md"]
    );
    assert_eq!(
        code(w.ledger.carried_paths(second + 100)),
        Some("unknown-copy")
    );
}

#[test]
fn a_suspended_project_with_an_accepted_task_a_copy_and_a_feature_deletes() {
    let (mut w, number, _) = with_a_copy();
    w.finish(number);
    w.accept(number);
    let (feature, _) = w.feature(true);
    let part = w.under("worker", feature);
    w.assign(part);
    w.set("UPDATE project SET state = 'suspended'");
    w.ledger.delete_project(w.project).expect("deleted");
    let rows: i64 = w
        .ledger
        .sqlite()
        .query_row(
            "SELECT (SELECT COUNT(*) FROM copy) + (SELECT COUNT(*) FROM feature)",
            [],
            |row| row.get(0),
        )
        .expect("read");
    assert_eq!(rows, 0);
}

/// A copy made again carries what is there now; what an earlier making carried is still in
/// its branch and in those started from it, and is still checked there.
#[test]
fn a_copy_made_again_keeps_every_path_it_was_ever_given() {
    let mut w = world();
    let (_, copy) = w.feature(true);
    let copy = copy.expect("the feature's copy");
    w.ledger.copy_named(copy, &named("cf/T-1")).expect("named");
    w.ledger
        .copy_made(copy, &[file("A.txt", "a")])
        .expect("made");
    w.set(&format!(
        "INSERT INTO copy (id, project_id, task_number, from_copy_id, created_at) VALUES (90, {}, 2, {copy}, 'x')",
        w.project
    ));
    assert_eq!(w.ledger.carried_paths(90).expect("paths"), ["A.txt"]);
    w.set(&format!(
        "UPDATE copy SET removed_at = 'x' WHERE id = {copy}"
    ));
    let again = w
        .ledger
        .copy_made(copy, &[file("B.txt", "b")])
        .expect("made again");
    // What stands in the folder now, with its hash, is what a Remove compares.
    assert_eq!(again.carried, [file("B.txt", "b")]);
    assert_eq!(
        w.ledger.carried_paths(90).expect("paths"),
        ["A.txt", "B.txt"]
    );
    w.ledger.copy_made(copy, &[]).expect("made with nothing");
    assert_eq!(
        w.ledger.carried_paths(copy).expect("paths"),
        ["A.txt", "B.txt"]
    );
}

/// What the history is made of: text that says a path. A `null` or a number is no `Carried`
/// at all, and a blank is refused before anything is written.
#[test]
fn a_copy_is_made_of_paths_that_say_something() {
    let (mut w, _, id) = with_a_copy();
    w.ledger.copy_named(id, &named("cf/T-1")).expect("named");
    w.ledger.copy_made(id, &[file("A.txt", "a")]).expect("made");
    for blank in ["", "  "] {
        let refused = w
            .ledger
            .copy_made(id, &[file("B.txt", "b"), file(blank, "c")]);
        assert_eq!(code(refused), Some("invalid-text"), "{blank:?}");
    }
    let copy = w.ledger.copy(id).expect("the row");
    assert_eq!(copy.carried, [file("A.txt", "a")]);
    assert_eq!(w.ledger.carried_paths(id).expect("paths"), ["A.txt"]);
    for not_text in [r#"{"path":null}"#, r#"{"path":7}"#, "null", r#"{}"#] {
        assert!(
            serde_json::from_str::<Carried>(not_text).is_err(),
            "{not_text}"
        );
    }
}
