//! A project opened with no chief (leads step 23a, `[LEAD-35]`; contracts section 4's `project.open`):
//! zero to three leads, and at least one coordinator; each lead checked as `lead.add` checks it;
//! nothing made where one is refused, through the typed request, the JSON one and the copied
//! staff's. A project opened with its chief and no lead is today's, to the row and the event,
//! whether its request leaves `leads` out or says an empty list.

#![allow(clippy::expect_used)]

use cf_base::time::Clock;
use cf_ledger::{
    open_ledger, Ledger, LedgerError, NewChief, NewLead, NewMember, NewProject, NewWakeUp, Options,
    ProjectView, SpecsChange,
};
use rusqlite::types::ValueRef;
use serde_json::{json, Value};

/// A clock that moves one second at each reading, from the same moment in every ledger.
struct Ticks(i64);

impl Clock for Ticks {
    fn now_ms(&mut self) -> i64 {
        self.0 += 1000;
        self.0
    }
}

fn ledger() -> (Ledger, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("a home");
    let ledger = open_ledger(
        &dir.path().join("consensflow.db"),
        Options {
            clock: Box::new(Ticks(1_790_000_000_000)),
            ..Options::default()
        },
    )
    .expect("a ledger");
    (ledger, dir)
}

fn lead(harness: &str, scope: &str, own_hands: bool) -> NewLead {
    NewLead {
        harness: harness.into(),
        model: Some("claude-opus-5".into()),
        effort: Some("high".into()),
        model_name: Some("Claude Opus 5".into()),
        scope: scope.into(),
        own_hands,
    }
}

fn worker() -> NewMember {
    NewMember {
        harness: "claude-code".into(),
        model: Some("claude-sonnet-5".into()),
        effort: None,
        model_name: None,
        designer: false,
        roles: vec!["worker".into()],
        tier: "standard".into(),
    }
}

fn chief() -> NewChief {
    NewChief {
        harness: "claude-code".into(),
        model: Some("claude-opus-5".into()),
        effort: None,
        model_name: None,
    }
}

fn request(chief: Option<NewChief>, leads: Vec<NewLead>, staff: Vec<NewMember>) -> NewProject {
    NewProject {
        directory: "/work/app".into(),
        name: "app".into(),
        chief,
        leads,
        staff,
        gate: false,
        wake_up: None,
        specs: None,
        staff_rules: None,
        compaction: None,
        advisor_tool: false,
        prompt_suggestion: false,
        own_hands: false,
    }
}

fn two_leads() -> Vec<NewLead> {
    vec![
        lead("devin", "the site", false),
        lead("codex", "the api", true),
    ]
}

/// The JSON a page would send for [`two_leads`] and a worker, with no chief.
fn two_leads_json() -> Value {
    json!({
        "directory": "/work/app",
        "name": "app",
        "leads": [
            { "harness": "devin", "model": "claude-opus-5", "effort": "high", "modelName": "Claude Opus 5", "scope": "the site", "ownHands": false },
            { "harness": "codex", "model": "claude-opus-5", "effort": "high", "modelName": "Claude Opus 5", "scope": "the api", "ownHands": true },
        ],
        "staff": [ { "harness": "claude-code", "model": "claude-sonnet-5", "roles": ["worker"], "tier": "standard" } ],
        "compaction": null,
    })
}

fn code<T>(result: Result<T, LedgerError>) -> (Option<&'static str>, String) {
    match result {
        Ok(_) => (None, String::new()),
        Err(refused) => (refused.code(), refused.to_string()),
    }
}

/// Every table of the ledger, every row by rowid, every value with its type: what a write left.
fn every_row(ledger: &Ledger) -> Vec<(String, Vec<Vec<String>>)> {
    let db = ledger.sqlite();
    let tables: Vec<String> = db
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
        .expect("the tables")
        .query_map([], |row| row.get(0))
        .expect("the tables")
        .collect::<rusqlite::Result<_>>()
        .expect("the tables");
    tables
        .into_iter()
        .map(|table| {
            let mut statement = db
                .prepare(&format!("SELECT * FROM \"{table}\""))
                .expect("its rows");
            let columns = statement.column_count();
            let rows = statement
                .query_map([], |row| {
                    (0..columns)
                        .map(|i| {
                            Ok(match row.get_ref(i)? {
                                ValueRef::Null => "NULL".to_owned(),
                                ValueRef::Integer(n) => format!("i{n}"),
                                ValueRef::Real(n) => format!("r{n}"),
                                ValueRef::Text(t) => format!("t{}", String::from_utf8_lossy(t)),
                                ValueRef::Blob(b) => format!("b{b:?}"),
                            })
                        })
                        .collect::<rusqlite::Result<Vec<_>>>()
                })
                .expect("its rows")
                .collect::<rusqlite::Result<Vec<_>>>()
                .expect("its rows");
            (table, rows)
        })
        .collect()
}

fn rows_of(ledger: &Ledger, table: &str) -> usize {
    every_row(ledger)
        .into_iter()
        .find(|(name, _)| name == table)
        .map_or(0, |(_, rows)| rows.len())
}

fn events(ledger: &Ledger, project: i64) -> Vec<String> {
    ledger
        .events(project, 0, 500)
        .expect("its events")
        .into_iter()
        .map(|event| event.kind)
        .collect()
}

fn no_chief_in(project: &ProjectView) -> bool {
    !project.participants.iter().any(|p| p.seat().is_chief())
}

fn handles(project: &ProjectView) -> Vec<(String, String)> {
    project
        .participants
        .iter()
        .map(|p| (p.handle.clone(), p.role.clone()))
        .collect()
}

fn assert_two_leads_and_a_worker(project: &ProjectView) {
    assert!(no_chief_in(project), "no chief: {:?}", handles(project));
    assert_eq!(
        handles(project),
        [
            ("human".to_owned(), "human".to_owned()),
            ("lead-1".to_owned(), "lead".to_owned()),
            ("lead-2".to_owned(), "lead".to_owned()),
            ("claude-sonnet-5".to_owned(), "worker".to_owned()),
        ]
    );
    let leads: Vec<_> = project
        .participants
        .iter()
        .filter_map(|p| {
            p.lead.as_ref().map(|lead| {
                (
                    p.harness.clone(),
                    p.model.clone(),
                    p.effort.clone(),
                    lead.scope.clone(),
                    lead.own_hands,
                )
            })
        })
        .collect();
    assert_eq!(
        leads,
        [
            (
                Some("devin".to_owned()),
                Some("claude-opus-5".to_owned()),
                Some("high".to_owned()),
                "the site".to_owned(),
                false
            ),
            (
                Some("codex".to_owned()),
                Some("claude-opus-5".to_owned()),
                Some("high".to_owned()),
                "the api".to_owned(),
                true
            ),
        ]
    );
    assert!(
        !project.own_hands,
        "the project's own hands are the chief's"
    );
}

#[test]
fn a_project_of_two_leads_and_a_worker_opens_with_no_chief_typed_and_from_json_alike() {
    let (mut typed, _a) = ledger();
    let opened = typed
        .create_project(&request(None, two_leads(), vec![worker()]))
        .expect("two leads and a worker open with no chief");
    assert_two_leads_and_a_worker(&opened);
    assert_eq!(
        events(&typed, opened.id),
        [
            "member.added",
            "project.created",
            "lead.added",
            "lead.added"
        ],
        "no chief.added: a chief is added by add_chief alone"
    );

    let (mut parsed, _b) = ledger();
    let from_json = parsed
        .create_project(&NewProject::from_json(&two_leads_json()).expect("the JSON is read"))
        .expect("the JSON opens alike");
    assert_two_leads_and_a_worker(&from_json);
    assert_eq!(every_row(&typed), every_row(&parsed), "the same rows");

    let (mut copied, _c) = ledger();
    let through_copy = copied
        .create_project_with_staff(&two_leads_json())
        .expect("the copied staff's path opens alike");
    assert_eq!(every_row(&typed), every_row(&copied), "the same rows");
    assert_two_leads_and_a_worker(&through_copy);
}

#[test]
fn copied_staff_with_two_leads_keeps_its_backup_links_and_leaves_the_leads_out_of_its_primaries() {
    let (mut ledger, _dir) = ledger();
    let mut request = two_leads_json();
    request["staff"] = json!([
        { "id": 11, "harness": "claude-code", "model": "claude-sonnet-5", "roles": ["worker"], "tier": "standard" },
        { "id": 12, "backupOf": 11, "harness": "codex", "model": "gpt-5", "tier": "light" },
    ]);
    let opened = ledger
        .create_project_with_staff(&request)
        .expect("two leads, a worker and its backup");
    assert!(no_chief_in(&opened));
    let primary = opened
        .participants
        .iter()
        .find(|p| p.handle == "claude-sonnet-5")
        .expect("the worker");
    let backup = opened
        .participants
        .iter()
        .find(|p| p.backup_of.is_some())
        .expect("its backup");
    assert_eq!(backup.backup_of, Some(primary.id), "the link is rewritten");
    assert_eq!(
        opened
            .participants
            .iter()
            .filter(|p| p.lead.is_some())
            .count(),
        2
    );
}

#[test]
fn no_coordinator_is_refused_with_or_without_staff_and_nothing_is_made() {
    for staff in [Vec::new(), vec![worker()]] {
        let (mut ledger, _dir) = ledger();
        let before = every_row(&ledger);
        let (refused, words) =
            code(ledger.create_project(&request(None, Vec::new(), staff.clone())));
        assert_eq!(refused, Some("no-coordinator"));
        assert_eq!(words, "a project needs a chief or a lead");
        assert_eq!(every_row(&ledger), before, "nothing written");
    }
    let (mut ledger, _dir) = ledger();
    let mut asked = two_leads_json();
    asked.as_object_mut().expect("an object").remove("leads");
    let (refused, _) = code(ledger.create_project_with_staff(&asked));
    assert_eq!(refused, Some("no-coordinator"), "the JSON with neither");
    assert_eq!(rows_of(&ledger, "project"), 0);
}

#[test]
fn a_fourth_lead_or_an_invalid_last_one_refuses_the_whole_opening() {
    let mut four = two_leads();
    four.push(lead("pi", "the docs", false));
    four.push(lead("claude-code", "the tests", false));
    let mut blank_last = two_leads();
    blank_last.push(lead("pi", "   ", false));
    let cases: [(Vec<NewLead>, &str, &str); 2] = [
        (
            four,
            "too-many-leads",
            "a project has at most 3 leads: remove one first",
        ),
        (
            blank_last,
            "blank-scope",
            "a lead needs its scope: what it leads",
        ),
    ];
    for (leads, want, said) in cases {
        for with_chief in [None, Some(chief())] {
            let (mut ledger, _dir) = ledger();
            let before = every_row(&ledger);
            let (refused, words) =
                code(ledger.create_project(&request(with_chief, leads.clone(), vec![worker()])));
            assert_eq!((refused, words.as_str()), (Some(want), said));
            assert_eq!(every_row(&ledger), before, "{want}: nothing written");
        }
    }
}

#[test]
fn a_lead_in_json_is_checked_as_lead_add_checks_one() {
    let cases = [
        (
            json!({ "harness": "devin", "scope": "the site" }),
            "invalid-own-hands",
        ),
        (
            json!({ "harness": "devin", "scope": "the site", "ownHands": "yes" }),
            "invalid-own-hands",
        ),
        (
            json!({ "harness": "devin", "ownHands": false }),
            "blank-scope",
        ),
        (
            json!({ "harness": "devin", "scope": 7, "ownHands": false }),
            "blank-scope",
        ),
        (
            json!({ "harness": "devin", "scope": null, "ownHands": false }),
            "blank-scope",
        ),
        (
            json!({ "harness": "nope", "scope": "the site", "ownHands": false }),
            "invalid-harness",
        ),
    ];
    for (last, want) in cases {
        let (mut ledger, _dir) = ledger();
        let mut asked = two_leads_json();
        asked["leads"]
            .as_array_mut()
            .expect("the leads")
            .push(last.clone());
        let (refused, words) = code(ledger.create_project_with_staff(&asked));
        assert_eq!(refused, Some(want), "{last}: {words}");
        assert_eq!(rows_of(&ledger, "project"), 0, "{last}: nothing made");
        assert_eq!(rows_of(&ledger, "participant"), 0, "{last}: nothing made");
        assert_eq!(rows_of(&ledger, "event"), 0, "{last}: nothing logged");
    }
    let (mut ledger, _dir) = ledger();
    let mut asked = two_leads_json();
    asked["leads"] = json!("lead-1");
    assert_eq!(
        code(ledger.create_project_with_staff(&asked)).0,
        Some("invalid-leads")
    );
}

#[test]
fn a_bad_backup_link_after_the_leads_leaves_no_project_lead_event_or_member() {
    let (mut ledger, _dir) = ledger();
    let mut asked = two_leads_json();
    asked["staff"] = json!([
        { "id": 11, "harness": "claude-code", "model": "claude-sonnet-5", "roles": ["worker"], "tier": "standard" },
        { "id": 12, "backupOf": 99, "harness": "codex", "model": "gpt-5", "tier": "light" },
    ]);
    let before = every_row(&ledger);
    let (refused, _) = code(ledger.create_project_with_staff(&asked));
    assert_eq!(refused, Some("invalid-staff-link"));
    assert_eq!(every_row(&ledger), before, "the whole write is rolled back");
}

#[test]
fn a_chief_only_project_is_the_same_rows_whether_leads_is_left_out_or_empty() {
    let chief_only = json!({
        "directory": "/work/app",
        "name": "app",
        "chief": { "harness": "claude-code", "model": "claude-opus-5" },
        "staff": [ { "harness": "claude-code", "model": "claude-sonnet-5", "roles": ["worker"], "tier": "standard" } ],
        "wakeUp": { "on": true, "every": 30, "unit": "minutes" },
        "specs": { "on": true },
        "ownHands": true,
    });
    let mut said_empty = chief_only.clone();
    said_empty["leads"] = json!([]);
    let (mut omitted, _a) = ledger();
    let left_out = omitted
        .create_project(&NewProject::from_json(&chief_only).expect("read"))
        .expect("opened");
    let (mut empty, _b) = ledger();
    let listed = empty
        .create_project(&NewProject::from_json(&said_empty).expect("read"))
        .expect("opened");
    assert_eq!(
        serde_json::to_value(&left_out).expect("a view"),
        serde_json::to_value(&listed).expect("a view")
    );
    assert_eq!(every_row(&omitted), every_row(&empty));
    let (mut copied, _c) = ledger();
    copied
        .create_project_with_staff(&said_empty)
        .expect("opened");
    assert_eq!(every_row(&omitted), every_row(&copied));
    assert_eq!(
        events(&omitted, left_out.id),
        [
            "member.added",
            "project.created",
            "project.own_hands",
            "project.wake_up_setting",
            "project.specs",
            "project.compaction",
        ],
        "today's events, and no chief.added"
    );
    let typed = NewProject::from_json(&chief_only).expect("read");
    assert_eq!(typed.chief, Some(chief()));
    assert!(typed.leads.is_empty());
}

#[test]
fn a_project_with_no_chief_opens_with_its_wake_up_and_specs_off_and_refuses_them_on() {
    let off =
        NewWakeUp::from_json(&json!({ "on": false, "every": 1, "unit": "hours" })).expect("off");
    let mut opened = request(None, two_leads(), Vec::new());
    opened.wake_up = Some(off);
    opened.specs = Some(SpecsChange::from_json(&json!({ "on": false })).expect("off"));
    let (mut ledger, _dir) = ledger();
    ledger
        .create_project(&opened)
        .expect("off is taken with no chief");
    let mut inherit = request(None, two_leads(), Vec::new());
    inherit.specs = Some(SpecsChange::from_json(&json!({})).expect("the app's"));
    let (mut ledger, _dir) = self::ledger();
    ledger
        .create_project(&inherit)
        .expect("the app's word is taken");

    let mut wake = request(None, two_leads(), vec![worker()]);
    wake.wake_up = Some(
        NewWakeUp::from_json(&json!({ "on": true, "every": 30, "unit": "minutes" })).expect("on"),
    );
    let mut specs = request(None, two_leads(), vec![worker()]);
    specs.specs = Some(SpecsChange::from_json(&json!({ "on": true })).expect("on"));
    for (asked, said) in [
        (wake, "project wake-ups need a chief"),
        (specs, "project specs need a chief"),
    ] {
        let (mut ledger, _dir) = self::ledger();
        let before = every_row(&ledger);
        let (refused, words) = code(ledger.create_project(&asked));
        assert_eq!((refused, words.as_str()), (Some("no-chief"), said));
        assert_eq!(every_row(&ledger), before, "{said}: nothing written");
    }
}

#[test]
fn the_chiefs_own_hands_said_with_no_chief_is_kept_by_nothing() {
    let mut asked = request(None, two_leads(), Vec::new());
    asked.own_hands = true;
    let (mut ledger, _dir) = ledger();
    let opened = ledger.create_project(&asked).expect("opened");
    assert!(!opened.own_hands, "no chief's switch to set");
    assert!(!events(&ledger, opened.id).contains(&"project.own_hands".to_owned()));
}
