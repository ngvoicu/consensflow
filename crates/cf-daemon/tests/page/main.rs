//! The page's operations held to Node's recordings: every page trace of
//! `tests/goldens/` (`core-page-*` and `corners-page-*`) played as
//! `tests/goldens/FORMAT.md` says. Each operation is asked over a bridge as the
//! app asks it, with the dispatcher of Node's tests as the engine; its reply is
//! compared as the bytes the bridge carried, its kicks, the files it wrote
//! (none, where the trace says none), the events its ledger calls logged and
//! every call it made on a stand-in, with its arguments, in its place among the
//! ledger's own; and the ledger is left as Node left it.

// The player's own scaffolding: a failure in it is the test's.
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod notes;
mod player;
mod standin;
mod wire;

// What the players share, taken whole.
#[path = "../support/departed.rs"]
mod departed;
#[path = "../support/ledger.rs"]
mod ledger;
#[path = "../support/mod.rs"]
mod support;
#[path = "../support/world.rs"]
mod world;
#[path = "../support/wrote.rs"]
mod wrote;

use cf_proto::page::PageOperation;
use departed::Departed;
use support::trace::{self, Tally};

/// The suites of the page's traces: the 28 tests of Node's page suite and the 8
/// of its corners.
const SUITES: [&str; 2] = ["core-page", "corners-page"];

/// The traces the receipt and stop redesign moved on purpose, the transcript of
/// a task that reached no window (the second review of 3.0.6's field work,
/// 2026-10-16), and the refusal of a cancel that open tasks wait for, found by
/// playing them against the daemon.
const DEPARTED: &[Departed] = &[
    (
        "core-page-013",
        "a release cancels the old window's kept rows with the reason `carried into T-n's brief for its next window`; Node gave none",
    ),
    (
        "core-page-022",
        "the human cancels T-1 while T-2 waits for it: the cancel is refused (`waited-for`) until T-2 is cancelled, where Node cancels it and T-2 stays blocked for good",
    ),
    ("core-page-024", UNREACHED),
    ("core-page-004", NO_AGENTS_LIST),
    ("corners-page-006", NO_AGENTS_LIST),
    ("core-page-006", NAMED_BY_HARNESS),
    ("core-page-008", NAMED_BY_HARNESS),
    ("corners-page-004", NAMED_BY_HARNESS),
    ("core-page-007", LAST_STAFF_OWN_FIELDS),
    ("core-page-009", LAST_STAFF_OWN_FIELDS),
    ("core-page-025", UNREACHED),
    ("corners-page-008", UNREACHED),
];

/// The saved agents are gone (harness-models): the pickers ask which harnesses are not
/// installed (`harnesses.missing`), and no operation lists agents.
const NO_AGENTS_LIST: &str = "`agents.list` is no operation: there are no saved agents to list, and the pickers ask `harnesses.missing` for the harnesses not installed here";

/// A member names its harness, model and tier (harness-models): one Node's page named by an
/// agent it refused before its ledger recorded any is refused here in this daemon's words.
const NAMED_BY_HARNESS: &str = "a member is asked for by its harness, model and tier: one Node's page named by an agent it refused (`no agent named …`, `ConsensFlow cannot open … windows`, `only an image agent can be an image designer`) names no harness here, and is refused in this daemon's words";

/// The last staff is its members' own fields (harness-models).
const LAST_STAFF_OWN_FIELDS: &str = "the last staff is each member's own harness, model, effort, tier and roles, read from the ledger, where Node's was the members still among the saved agents, in the roles their agents fit";

/// A task whose brief reached no window has no transcript of its own.
const UNREACHED: &str =
    "the drawer of a task whose brief reached no window shows no transcript: the copy of the window its brief waits for, which shows none of its headers, is none of its, where Node showed the window's whole copy";

/// The operations this build added to Node's: no recording of Node's asks
/// them, and the page's own unit tests (`src/page/tests`) do. `harnesses.missing` is
/// what is left of Node's `agents.list`.
const ADDED: [PageOperation; 47] = [
    PageOperation::HarnessesMissing,
    PageOperation::WakeUpGet,
    PageOperation::WakeUpSet,
    PageOperation::ProjectSpecs,
    PageOperation::ProjectRename,
    PageOperation::ProjectDescribe,
    PageOperation::SpecsGet,
    PageOperation::SpecsSet,
    PageOperation::SpecsTree,
    PageOperation::SpecsFile,
    PageOperation::SpecsPresent,
    PageOperation::SpecsOpen,
    PageOperation::TaskFinish,
    PageOperation::HistoryGet,
    PageOperation::HistoryPart,
    PageOperation::ComputerUseGet,
    PageOperation::ComputerUseOpen,
    PageOperation::ProjectMeeting,
    PageOperation::ProjectRules,
    PageOperation::ProjectCompaction,
    PageOperation::ProjectAdvisorTool,
    PageOperation::ProjectPromptSuggestion,
    PageOperation::ModelsGet,
    PageOperation::MemberEdit,
    PageOperation::ProjectOwnHands,
    PageOperation::BackupAdd,
    PageOperation::BackupChange,
    PageOperation::BackupRemove,
    PageOperation::MemberVacation,
    PageOperation::MemberVacationBack,
    PageOperation::LeadAdd,
    PageOperation::LeadChange,
    PageOperation::LeadReopen,
    PageOperation::ChiefReopen,
    PageOperation::CopiesBecause,
    PageOperation::ChiefAdd,
    PageOperation::FeatureReopen,
    PageOperation::QuestionAnswer,
    PageOperation::CoordinatorLeaving,
    PageOperation::CoordinatorRemove,
    PageOperation::LeadSwitch,
    PageOperation::CopiesList,
    PageOperation::CopyLook,
    PageOperation::CopyRemove,
    PageOperation::ProjectBuildFolders,
    PageOperation::ChangesList,
    PageOperation::ChangesFile,
];

/// Every operation of Node's page is asked by some trace: what the traces hold
/// is the whole of what Node's page could ask.
#[test]
fn the_traces_ask_every_operation_of_the_page() {
    let mut asked = std::collections::BTreeSet::new();
    let (mut operations, mut calls) = (0, 0);
    for name in trace::names(&SUITES) {
        let played = trace::load(&name);
        for step in played["steps"].as_array().unwrap() {
            // Node's `agents.list` is no operation here (`NO_AGENTS_LIST`).
            if step["kind"] == "operation" && step["name"] != "agents.list" {
                operations += 1;
                calls += step["seams"].as_array().map_or(0, Vec::len);
                asked.insert(step["name"].as_str().unwrap().to_owned());
            }
        }
    }
    let every: std::collections::BTreeSet<String> = PageOperation::ALL
        .into_iter()
        .filter(|operation| !ADDED.contains(operation))
        .map(|operation| operation.as_str().to_owned())
        .collect();
    assert_eq!(asked, every);
    println!("{operations} operations and {calls} calls on the stand-ins in the traces");
}

/// Every page trace of Node's but the departed answers here as it answered there.
#[test]
fn every_page_trace_is_answered_as_node_answered() {
    // Node's recordings never had the slot rule: they seat members it now refuses.
    let _off = cf_ledger::testing::slot_rule_off();
    let names = trace::names(&SUITES);
    assert_eq!(
        names.len(),
        36,
        "{names:?}: the traces are fixed recordings (tests/goldens/README.md)"
    );
    let to_hold = departed::held(&names, DEPARTED);
    let mut held = Tally::default();
    let failed: Vec<String> = to_hold
        .iter()
        .filter_map(|name| match player::play(name) {
            Ok(tally) => {
                held += tally;
                None
            }
            Err(problems) => Some(format!("{name}:\n  {}", problems.join("\n  "))),
        })
        .collect();
    println!(
        "{} page traces played, {} departed, {} not answered as Node's",
        to_hold.len(),
        names.len() - to_hold.len(),
        failed.len()
    );
    for line in departed::said(&names, DEPARTED) {
        println!("{line}");
    }
    println!("held: {held}");
    assert!(
        failed.is_empty(),
        "{} of {} traces answered otherwise:\n{}",
        failed.len(),
        to_hold.len(),
        failed.join("\n")
    );
}

/// A trace is named in [`DEPARTED`] because it differs from Node's, and for no
/// other reason.
#[test]
fn every_departed_trace_is_there_and_still_departs() {
    let wrong = departed::wrong(DEPARTED, &SUITES, |name| player::play(name).is_ok());
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
