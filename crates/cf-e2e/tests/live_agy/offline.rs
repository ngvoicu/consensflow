//! The live cases' own machinery, proved on the rig's stand-in agy (`fake-agy`) in gateway mode:
//! the endpoint answers, refuses, cuts and holds as scripted, the cases drive the board and the
//! window, and the timeline holds the hooks, the transcripts and the requests. It says nothing of
//! agy: the stand-in's rows are the stand-in's.

use std::path::Path;
use std::time::Duration;

use cf_e2e::live::Log;
use cf_e2e::Result;
use serde_json::json;

use super::cases::{self, Case, Pace, Setup};
use super::watch::Timeline;
use super::FAKE_AGENT;

#[test]
fn the_cases_run_on_the_stand_in_agy_and_keep_what_it_did() -> Result {
    let log = Log::new("offline agy");
    let timeline = Timeline::default();
    let setup = Setup {
        member: json!({ "id": "agy-member", "kind": "agy", "model": "fake", "workTier": "standard" }),
        endpoint_model: Some("fake"),
        stand_in: Path::new(FAKE_AGENT),
        pace: Pace {
            // Longer than the endpoint holds an answer back for the typed case (20 s).
            quiet: Duration::from_secs(30),
            most: Duration::from_secs(90),
            first_request: Duration::from_secs(45),
        },
        // Main's tries of a failed turn, at a second a unit in place of thirty.
        vars: &[("CONSENSFLOW_TURN_RETRY_MS", "1000")],
    };
    let mut checks = Vec::new();
    cases::run(&log, setup, &Case::ENDPOINT, &timeline, &mut checks)?;
    for check in &checks {
        log.say(format!(
            "{} {}: {} ({})",
            check.who, check.what, check.ok, check.detail
        ));
    }
    let of = |source: &str| {
        timeline
            .since(0, source)
            .iter()
            .map(|line| line["said"].to_string())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let (hooks, rows, endpoint, board) =
        (of("hook"), of("transcript"), of("endpoint"), of("board"));
    assert!(hooks.contains("\"Stop\""), "no Stop was kept: {hooks}");
    assert!(
        rows.contains("API error (attempt 1)") && rows.contains("\"ERROR\""),
        "no failed row was kept: {rows}"
    );
    for did in [
        "words \\\"FLAKY_OK\\\"",
        "503",
        "cut",
        "a call run_command",
        "words \\\"TYPED_OK\\\"",
        "nothing listens now",
        "listening again",
        "healed",
    ] {
        assert!(
            endpoint.contains(did),
            "the endpoint never did {did}: {endpoint}"
        );
    }
    assert!(board.contains("typed a line"), "no line was typed: {board}");
    // A case for each, none left silent but the one the adapter is known to leave so: a turn that
    // ends on a step with no words after a tool's result (issues/agy-review-notes-left-open).
    assert_eq!(checks.len(), Case::ENDPOINT.len(), "{checks:?}");
    let missed: Vec<&str> = checks
        .iter()
        .filter(|check| !check.ok)
        .map(|check| check.who.as_str())
        .collect();
    assert_eq!(missed, ["nowords"], "{checks:?}");
    Ok(())
}
