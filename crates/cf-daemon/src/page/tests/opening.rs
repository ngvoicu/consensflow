//! A project opened from the page with its wake-up calls and its specs said
//! (`project.open` with `wakeUp` and `specs`, as `wakeup.set` and
//! `project.specs` take them): they are kept in the write that makes the project,
//! so the chief's first launch has them, and one the ledger refuses refuses the
//! whole start in the words the Project settings dialog is refused in, with no
//! project made and no window asked for. Not held to a Node recording: Node's
//! page said neither. The real dispatcher, over the engine's kit, stands behind
//! the page.

use cf_ledger::DEFAULT_WAKE_UP_TEXT;
use cf_proto::models::{ModelChoice, ModelListing};

use super::reading::home_installed;
use super::*;

/// The saved agents of the home: apollo, whom a chief may run on.
const APOLLO: &str = r#"[{"id":"apollo","kind":"claude-code","model":"m","workTier":"light"}]"#;

/// The page over a home with apollo saved, on a bridge, with a project of the
/// kit's already open (what the dialogs of an existing project are asked of).
struct Asked {
    _daemon: Bridge,
    app: Bridge,
    rig: Rig,
    existing: i64,
    _home: tempfile::TempDir,
}

fn asked() -> Asked {
    let (home, env) = home_installed(APOLLO);
    let rig = rig_over(env, None);
    let (daemon, app) = bridge_pair_over(&rig.spawn);
    register(&daemon, &rig.page, &rig.spawn);
    let existing = rig.kit.with_staff(&["zeus"]).id;
    Asked {
        _home: home,
        _daemon: daemon,
        app,
        rig,
        existing,
    }
}

/// What New project sends: the folder, the chief, no staff, and `said` besides.
fn opening(said: Value) -> Value {
    let mut body = json!({ "directory": "/work/fresh", "harness": "claude-code", "model": "claude-opus-5-5", "staff": [] });
    if let (Some(body), Some(said)) = (body.as_object_mut(), said.as_object()) {
        body.extend(said.clone());
    }
    body
}

/// The launches the engine's adapter was asked for, the chief's of each project.
fn chief_launches(held: &Asked) -> Vec<Value> {
    held.rig.kit.settle();
    held.rig
        .kit
        .adapter
        .prepared()
        .into_iter()
        .filter(|launch| launch["role"] == "chief")
        .collect()
}

#[tokio::test]
async fn a_project_opened_with_calls_and_specs_has_them_and_its_chief_is_given_the_specs_at_its_first_launch(
) {
    LocalSet::new()
        .run_until(async {
            let held = asked();
            let before = chief_launches(&held).len();
            let answer = ask(
                &held.app,
                "project.open",
                opening(json!({
                    "gate": true,
                    "wakeUp": { "on": true, "every": 90, "unit": "minutes", "text": "Anything left?" },
                    "specs": { "on": true, "folder": ".\\docs//specs/", "variant": "tdd" },
                })),
            )
            .await;
            assert_eq!(answer["ok"], true, "{answer}");
            let opened = answer["project"]["id"].as_i64().unwrap();
            assert_eq!(
                answer["project"]["specs"],
                json!({ "on": true, "folder": "docs/specs", "variant": "tdd" })
            );
            assert_eq!(answer["project"]["gate"], true);
            let calls = held.rig.kit.ledger.borrow().wake_up(opened).unwrap();
            assert_eq!(
                (calls.on, calls.every_ms, calls.text.as_deref()),
                (true, 5_400_000, Some("Anything left?"))
            );
            // The chief was launched once, as the project opened, and was given the specs then.
            let launches = chief_launches(&held);
            assert_eq!(launches.len(), before + 1);
            let launch = launches.last().unwrap();
            assert_eq!(launch["project"]["id"], opened);
            assert_eq!(launch["specs"]["variant"], "tdd");
            assert!(
                launch["instructions"]
                    .as_str()
                    .unwrap()
                    .contains("tdd in docs/specs at "),
                "{launch}"
            );
            // The dialog of an existing project reads it back as it was said.
            let read = ask(&held.app, "wakeup.get", json!({ "project": opened })).await;
            assert_eq!(read["wakeUp"]["every"], 90);
            assert_eq!(read["wakeUp"]["unit"], "minutes");
            assert_eq!(read["wakeUp"]["defaultText"], false);
            assert_eq!(held.rig.kicks.get(), 1, "the open woke the dispatcher; the read did not");
        })
        .await;
}

#[tokio::test]
async fn a_start_that_says_nothing_of_them_or_says_what_a_project_has_leaves_them_as_they_were() {
    LocalSet::new()
        .run_until(async {
            let held = asked();
            for said in [
                json!({}),
                json!({ "wakeUp": null, "specs": null }),
                json!({ "wakeUp": { "on": false, "every": 1, "unit": "hours", "text": DEFAULT_WAKE_UP_TEXT } }),
            ] {
                let answer = ask(&held.app, "project.open", opening(said.clone())).await;
                assert_eq!(answer["ok"], true, "{said}: {answer}");
                assert!(answer["project"].get("specs").is_none(), "{said}: {answer}");
                let opened = answer["project"]["id"].as_i64().unwrap();
                let ledger = held.rig.kit.ledger.borrow();
                let calls = ledger.wake_up(opened).unwrap();
                assert_eq!((calls.on, calls.every_ms, calls.text), (false, 3_600_000, None));
                let kinds: Vec<String> = ledger
                    .events(opened, 0, 500)
                    .unwrap()
                    .into_iter()
                    .map(|event| event.kind)
                    .collect();
                assert!(
                    !kinds.iter().any(|kind| kind.starts_with("project.specs")
                        || kind == "project.wake_up_setting"),
                    "{said}: {kinds:?}"
                );
            }
        })
        .await;
}

#[tokio::test]
async fn a_setting_the_daemon_refuses_refuses_the_whole_start_in_the_dialogs_words_and_makes_no_project(
) {
    LocalSet::new()
        .run_until(async {
            let held = asked();
            let (project, launched) = (held.existing, chief_launches(&held).len());
            let inside = "the specs folder is a folder inside the project: ";
            let every = |every: Value, unit: Value| {
                json!({ "wakeUp": { "on": true, "every": every, "unit": unit } })
            };
            // (what New project sends, and what the dialog of an existing project sends for it)
            let cases = [
                (
                    json!({ "specs": { "on": true, "folder": "../elsewhere" } }),
                    json!({ "project": project, "on": true, "folder": "../elsewhere" }),
                    "project.specs",
                    format!("{inside}it stays inside it, with no `..`"),
                ),
                (
                    json!({ "specs": { "folder": "/etc/specs" } }),
                    json!({ "project": project, "folder": "/etc/specs" }),
                    "project.specs",
                    format!("{inside}it is relative to the project, not absolute"),
                ),
                (
                    json!({ "specs": { "variant": "full" } }),
                    json!({ "project": project, "variant": "full" }),
                    "project.specs",
                    "the specs variant is one of core, core-html, tdd, tdd-html, not \"full\""
                        .to_owned(),
                ),
                (
                    json!({ "specs": { "on": "yes" } }),
                    json!({ "project": project, "on": "yes" }),
                    "project.specs",
                    "specs are on (true), off (false) or follow the app's setting (null)"
                        .to_owned(),
                ),
                (
                    every(json!(0), json!("minutes")),
                    json!({ "project": project, "on": true, "every": 0, "unit": "minutes" }),
                    "wakeup.set",
                    "a wake-up comes every whole number of minutes, hours or days, not 0 \"minutes\""
                        .to_owned(),
                ),
                (
                    every(json!(5), json!("seconds")),
                    json!({ "project": project, "on": true, "every": 5, "unit": "seconds" }),
                    "wakeup.set",
                    "a wake-up comes every whole number of minutes, hours or days, not 5 \"seconds\""
                        .to_owned(),
                ),
                (
                    every(json!(9_007_199_254_740_991_i64), json!("days")),
                    json!({ "project": project, "on": true, "every": 9_007_199_254_740_991_i64, "unit": "days" }),
                    "wakeup.set",
                    "9007199254740991 days is longer than a wake-up can wait".to_owned(),
                ),
                (
                    json!({ "wakeUp": { "on": "yes", "every": 1, "unit": "hours" } }),
                    json!({ "project": project, "on": "yes", "every": 1, "unit": "hours" }),
                    "wakeup.set",
                    "wake-up calls are on (true) or off (false)".to_owned(),
                ),
                (
                    json!({ "wakeUp": { "on": true, "every": 1, "unit": "hours", "text": "  " } }),
                    json!({ "project": project, "on": true, "every": 1, "unit": "hours", "text": "  " }),
                    "wakeup.set",
                    "the wake-up text must be text, not empty, at most 1000000 characters"
                        .to_owned(),
                ),
            ];
            for (starting, saving, operation, words) in cases {
                let refused = ask(&held.app, "project.open", opening(starting.clone())).await;
                assert_eq!(refused, json!({ "ok": false, "error": words }), "{starting}");
                // The words the dialog of a project is refused in for the same.
                let dialog = ask(&held.app, operation, saving.clone()).await;
                assert_eq!(dialog["error"], refused["error"], "{operation} {saving}");
            }
            assert_eq!(held.rig.kicks.get(), 0, "nothing succeeded, nothing is woken");
            let projects = held.rig.kit.ledger.borrow().projects().unwrap();
            assert_eq!(projects.len(), 1, "only the project that was open");
            assert_eq!(projects[0].id, project);
            assert_eq!(chief_launches(&held).len(), launched, "no window was asked for");
        })
        .await;
}

const RULES: &str = "- Push to origin only.\n- Tests use the .smoke bundle id.";

#[tokio::test]
async fn a_project_opened_with_rules_and_a_compaction_has_them_and_its_chief_is_given_the_rules_at_its_first_launch(
) {
    LocalSet::new()
        .run_until(async {
            let held = asked();
            let before = chief_launches(&held).len();
            let answer = ask(
                &held.app,
                "project.open",
                opening(json!({
                    "rules": RULES,
                    "compaction": 250_000,
                    "advisorTool": true,
                    "promptSuggestion": true,
                })),
            )
            .await;
            assert_eq!(answer["ok"], true, "{answer}");
            let opened = answer["project"]["id"].as_i64().unwrap();
            assert_eq!(answer["project"]["staffRules"], RULES);
            assert_eq!(answer["project"]["compaction"], 250_000);
            assert_eq!(answer["project"]["advisorTool"], true);
            assert_eq!(answer["project"]["promptSuggestion"], true);
            // The chief was launched once, as the project opened, and was given the rules then.
            let launches = chief_launches(&held);
            assert_eq!(launches.len(), before + 1);
            let launch = launches.last().unwrap();
            assert_eq!(launch["project"]["id"], opened);
            assert!(
                launch["instructions"]
                    .as_str()
                    .unwrap()
                    .contains("Tests use the .smoke bundle id."),
                "{launch}"
            );
            // The dialog of an existing project reads them back as they were said.
            let board = ask(&held.app, "board.get", json!({ "project": opened })).await;
            assert_eq!(board["board"]["project"]["staffRules"], RULES);
            assert_eq!(board["board"]["project"]["compaction"], 250_000);
            assert_eq!(board["board"]["project"]["advisorTool"], true);
            assert_eq!(board["board"]["project"]["promptSuggestion"], true);
            // The roles its cards name come with it, in the table's order.
            assert_eq!(board["roles"], cf_ledger::roles::page_view());
        })
        .await;
}

#[tokio::test]
async fn a_project_opened_without_the_flag_has_the_advisor_tool_off_and_one_the_daemon_refuses_makes_no_project(
) {
    LocalSet::new()
        .run_until(async {
            let held = asked();
            let answer = ask(&held.app, "project.open", opening(json!({}))).await;
            assert_eq!(answer["ok"], true, "{answer}");
            assert!(
                answer["project"].get("advisorTool").is_none(),
                "off, no key"
            );
            let projects = held.rig.kit.ledger.borrow().projects().unwrap().len();
            let refused = ask(
                &held.app,
                "project.open",
                opening(json!({ "advisorTool": "yes" })),
            )
            .await;
            assert_eq!(
                refused,
                json!({ "ok": false, "error": "the advisor tool is on (true) or off (false)" })
            );
            // The words the dialog of a project is refused in for the same.
            let dialog = ask(
                &held.app,
                "project.advisor_tool",
                json!({ "project": answer["project"]["id"], "advisorTool": "yes" }),
            )
            .await;
            assert_eq!(dialog["error"], refused["error"]);
            assert_eq!(
                held.rig.kit.ledger.borrow().projects().unwrap().len(),
                projects,
                "no project was made"
            );
        })
        .await;
}

/// A project opened with no `compaction` (a request that says nothing of it, as `cf`, the API, the
/// kit asks) starts on a size of 300,000 tokens; `null` is the harness's own point,
/// the one choice New project keeps beside a size; a project that was already there, with none,
/// is as it was (T-1400).
#[tokio::test]
async fn a_project_opened_with_no_compaction_starts_on_300000_and_null_is_the_harness_s_own_point()
{
    LocalSet::new()
        .run_until(async {
            let held = asked();
            let board = |project: i64| {
                let app = &held.app;
                async move {
                    ask(app, "board.get", json!({ "project": project })).await["board"]["project"]
                        .clone()
                }
            };
            // The project the kit made before: none, no key, as before.
            assert!(board(held.existing).await.get("compaction").is_none());
            let answer = ask(&held.app, "project.open", opening(json!({}))).await;
            assert_eq!(answer["ok"], true, "{answer}");
            assert_eq!(answer["project"]["compaction"], 300_000, "{answer}");
            let opened = answer["project"]["id"].as_i64().unwrap();
            assert_eq!(board(opened).await["compaction"], 300_000);
            let listed = ask(&held.app, "projects.list", json!({})).await["projects"].clone();
            let listed = listed
                .as_array()
                .unwrap()
                .iter()
                .find(|project| project["id"] == opened)
                .unwrap()
                .clone();
            assert_eq!(listed["compaction"], 300_000);
            // The harness's own point, said: none, and no key on any view.
            let own = ask(
                &held.app,
                "project.open",
                opening(json!({ "compaction": null })),
            )
            .await;
            assert_eq!(own["ok"], true, "{own}");
            assert!(own["project"].get("compaction").is_none(), "{own}");
            let own = own["project"]["id"].as_i64().unwrap();
            assert!(board(own).await.get("compaction").is_none());
            // The project the kit made before is as it was.
            assert!(board(held.existing).await.get("compaction").is_none());
        })
        .await;
}

#[tokio::test]
async fn a_project_opened_without_the_flag_has_the_prompt_suggestion_off_and_one_the_daemon_refuses_makes_no_project(
) {
    LocalSet::new()
        .run_until(async {
            let held = asked();
            let answer = ask(&held.app, "project.open", opening(json!({}))).await;
            assert_eq!(answer["ok"], true, "{answer}");
            assert!(
                answer["project"].get("promptSuggestion").is_none(),
                "off, no key"
            );
            let projects = held.rig.kit.ledger.borrow().projects().unwrap().len();
            let refused = ask(
                &held.app,
                "project.open",
                opening(json!({ "promptSuggestion": "yes" })),
            )
            .await;
            assert_eq!(
                refused,
                json!({ "ok": false, "error": "the prompt suggestion is on (true) or off (false)" })
            );
            // The words the dialog of a project is refused in for the same.
            let dialog = ask(
                &held.app,
                "project.prompt_suggestion",
                json!({ "project": answer["project"]["id"], "promptSuggestion": "yes" }),
            )
            .await;
            assert_eq!(dialog["error"], refused["error"]);
            assert_eq!(
                held.rig.kit.ledger.borrow().projects().unwrap().len(),
                projects,
                "no project was made"
            );
        })
        .await;
}

#[tokio::test]
async fn rules_and_a_size_the_daemon_refuses_refuse_the_whole_start_in_the_dialogs_words_and_make_no_project(
) {
    LocalSet::new()
        .run_until(async {
            let held = asked();
            let (project, launched) = (held.existing, chief_launches(&held).len());
            let cases = [
                (
                    json!({ "rules": "x".repeat(8_001) }),
                    json!({ "project": project, "rules": "x".repeat(8_001) }),
                    "project.rules",
                ),
                (
                    json!({ "rules": 42 }),
                    json!({ "project": project, "rules": 42 }),
                    "project.rules",
                ),
                (
                    json!({ "compaction": 99_999 }),
                    json!({ "project": project, "compaction": 99_999 }),
                    "project.compaction",
                ),
                (
                    json!({ "compaction": "400000" }),
                    json!({ "project": project, "compaction": "400000" }),
                    "project.compaction",
                ),
            ];
            for (starting, saving, operation) in cases {
                let refused = ask(&held.app, "project.open", opening(starting.clone())).await;
                assert_eq!(refused["ok"], false, "{starting}: {refused}");
                // The words the dialog of a project is refused in for the same.
                let dialog = ask(&held.app, operation, saving.clone()).await;
                assert_eq!(dialog["ok"], false, "{operation} {saving}");
                assert_eq!(dialog["error"], refused["error"], "{operation} {saving}");
            }
            assert_eq!(
                held.rig.kicks.get(),
                0,
                "nothing succeeded, nothing is woken"
            );
            let projects = held.rig.kit.ledger.borrow().projects().unwrap();
            assert_eq!(projects.len(), 1, "only the project that was open");
            assert_eq!(
                chief_launches(&held).len(),
                launched,
                "no window was asked for"
            );
        })
        .await;
}

/// A chief's model is one its harness lists and runs, where the home keeps its list
/// (CHF-08): the picker read it to offer it.
#[tokio::test]
async fn a_chief_on_a_model_its_harness_does_not_list_or_will_not_run_is_refused() {
    LocalSet::new()
        .run_until(async {
            let held = asked();
            let mut gated = ModelChoice::new("claude-opus-9", "Opus 9");
            gated.disabled = true;
            let listing = ModelListing::read(
                vec![ModelChoice::new("claude-opus-5-5", "Opus 5.5"), gated],
                1_793_000_000_000,
                "the test's",
            );
            // The list the picker showed, whose read the page names with what it submits.
            let read = held.rig.page.models.record(cf_proto::agents::Harness::Claude, listing);
            for (model, said) in [
                (
                    "claude-gone-9",
                    "claude-code does not list claude-gone-9: pick one of its models",
                ),
                (
                    "claude-opus-9",
                    "claude-code lists claude-opus-9 but will not run it: pick another of its models",
                ),
            ] {
                let answer = ask(
                    &held.app,
                    "project.open",
                    opening(json!({ "model": model, "read": read })),
                )
                .await;
                assert_eq!(answer, json!({ "ok": false, "error": said }), "{model}");
            }
            let answer = ask(&held.app, "project.open", opening(json!({ "read": read }))).await;
            assert_eq!(answer["ok"], true, "a model it lists: {answer}");
        })
        .await;
}

/// A chief on Muse Code is a harness and a model as any other's (the Muse round of
/// CHF-04 to CHF-08): refused on a model its kept listing does not list, and one it lists
/// goes on to the engine.
#[tokio::test]
async fn a_chief_on_muse_is_its_harness_and_a_model_muse_lists() {
    LocalSet::new()
        .run_until(async {
            let held = asked();
            let listing = ModelListing::read(
                vec![ModelChoice::new("muse-spark-1.3", "Muse Spark 1.3")],
                1_793_000_000_000,
                "the test's",
            );
            let read = held.rig.page.models.record(cf_proto::agents::Harness::Muse, listing);
            let refused = ask(
                &held.app,
                "project.open",
                opening(json!({ "harness": "muse", "model": "muse-gone-9", "read": read })),
            )
            .await;
            assert_eq!(
                refused,
                json!({ "ok": false, "error": "muse does not list muse-gone-9: pick one of its models" })
            );
            // A model it lists passes the daemon's word: what answers next is the engine, whose
            // kit here fakes no Muse window (its launch is the engine's chief_models cases').
            let taken = ask(
                &held.app,
                "project.open",
                opening(json!({ "harness": "muse", "model": "muse-spark-1.3", "read": read })),
            )
            .await;
            assert_eq!(
                taken,
                json!({ "ok": false, "error": "ConsensFlow cannot open muse windows" })
            );
        })
        .await;
}

/// New project's staff with a member whose roles have no tier (the seam's scout, no image
/// agent): it is opened with none given, kept in the lowest, and refused one; a member that holds
/// it beside a role with tiers is opened in the tier picked for it.
#[tokio::test]
async fn a_project_opened_with_a_member_whose_roles_have_no_tier_keeps_it_in_the_lowest() {
    LocalSet::new()
        .run_until(async {
            let held = asked();
            let _scout = cf_ledger::roles::seam::put(&cf_ledger::roles::seam::WITH_A_SCOUT);
            held.rig
                .kit
                .ledger
                .borrow()
                .sqlite()
                .execute_batch("PRAGMA ignore_check_constraints = ON")
                .unwrap();
            let refused = ask(
                &held.app,
                "project.open",
                opening(json!({ "staff": [
                    { "harness": "claude-code", "model": "claude-opus-5-5", "effort": "high", "tier": "standard", "roles": ["scout"] },
                ] })),
            )
            .await;
            assert_eq!(
                refused,
                json!({ "ok": false, "error": "a field scout takes no tier: its tasks have none" })
            );
            // Two scouts hold the one slot of a role with no tier, as the update could leave it.
            let _off = cf_ledger::testing::slot_rule_off();
            let answer = ask(
                &held.app,
                "project.open",
                opening(json!({ "staff": [
                    { "harness": "claude-code", "model": "claude-opus-5-5", "effort": "high", "roles": ["scout"] },
                    { "harness": "claude-code", "model": "claude-opus-5-5", "effort": "max", "tier": "complex", "roles": ["scout", "worker"] },
                ] })),
            )
            .await;
            assert_eq!(answer["ok"], true, "{answer}");
            let opened = answer["project"]["id"].as_i64().unwrap();
            let board = ask(&held.app, "board.get", json!({ "project": opened })).await;
            let tiers: Vec<(Value, Value)> = board["board"]["lanes"]
                .as_array()
                .unwrap()
                .iter()
                .map(|lane| &lane["participant"])
                .filter(|participant| participant["member"].is_null())
                .filter(|participant| {
                    participant["roles"]
                        .as_array()
                        .is_some_and(|roles| roles.contains(&json!("scout")))
                })
                .map(|participant| (participant["roles"].clone(), participant["tier"].clone()))
                .collect();
            assert_eq!(
                tiers,
                [
                    (json!(["scout"]), json!("light")),
                    (json!(["scout", "worker"]), json!("complex")),
                ]
            );
        })
        .await;
}

#[tokio::test]
async fn project_list_does_not_repeat_worker_sessions() {
    LocalSet::new()
        .run_until(async {
            let held = asked();
            held.rig.kit.pool_task(held.existing, "worker", "A task");
            held.rig.kit.pass().unwrap();
            held.rig.kit.pass().unwrap();
            let project = held
                .rig
                .kit
                .ledger
                .borrow()
                .project(held.existing)
                .unwrap()
                .unwrap();
            assert!(project.participants.iter().any(|p| p.member_id.is_some()));
            let listed = ask(&held.app, "projects.list", json!({})).await;
            let participants = listed["projects"][0]["participants"].as_array().unwrap();
            assert_eq!(
                participants.len(),
                project
                    .participants
                    .iter()
                    .filter(|p| p.member_id.is_none())
                    .count()
            );
        })
        .await;
}

#[tokio::test]
async fn large_board_fits_the_bridge_and_startup_retirement_heals_old_sessions() {
    use cf_bridge::local::BridgeBuilder;
    use cf_proto::bridge::Role;
    LocalSet::new().run_until(async {
        let held = asked();
        {
            let ledger = held.rig.kit.ledger.borrow();
            let db = ledger.sqlite();
            db.execute_batch(&format!("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i < 1100)
                INSERT INTO participant (project_id, handle, role, roles, harness, model, model_name, tier, member_id, created_at)
                SELECT p.project_id, 'session-' || printf('%0128d', n.i), 'worker', p.roles, p.harness, p.model, p.model_name, p.tier, p.id, 'now'
                FROM participant p CROSS JOIN n WHERE p.project_id = {} AND p.handle = 'zeus'", held.existing)).unwrap();
            db.execute_batch(&format!("INSERT INTO task (project_id, number, title, body, requester_id, assignee_id, state, created_at, updated_at, deleted_at)
                SELECT p.project_id, 1000000 + p.id, 'Finished', 'Finished', chief.id, p.id, 'accepted', 'now', 'now', 'now'
                FROM participant p JOIN participant chief ON chief.project_id = p.project_id AND chief.role = 'chief'
                WHERE p.project_id = {} AND p.handle LIKE 'session-%'", held.existing)).unwrap();
        }
        async fn pair(held: &Asked, limit: usize) -> (Bridge, Bridge) {
            let (left, right) = tokio::io::duplex(256 * 1024);
            let (input, output) = tokio::io::split(left);
            let (other_input, other_output) = tokio::io::split(right);
            let builder = if limit == 16 * 1024 * 1024 {
                crate::host::daemon_bridge(&held.rig.spawn)
            } else {
                BridgeBuilder::new(Role::Daemon).max_frame_bytes(limit)
            };
            let (daemon, daemon_work) = builder.connect(input, output);
            let (app, app_work) = BridgeBuilder::new(Role::Host).max_frame_bytes(limit).connect(other_input, other_output);
            tokio::task::spawn_local(daemon_work);
            tokio::task::spawn_local(app_work);
            register(&daemon, &held.rig.page, &held.rig.spawn);
            (daemon, app)
        }
        let (_old_daemon, old_app) = pair(&held, 1024 * 1024).await;
        let old = ask(&old_app, "board.get", json!({"project":held.existing})).await;
        assert_eq!(old["error"], "too-large", "{old}");
        let (_new_daemon, new_app) = pair(&held, 16 * 1024 * 1024).await;
        let large = ask(&new_app, "board.get", json!({"project":held.existing})).await;
        assert_eq!(large["ok"], true);
        assert_eq!(large["board"]["project"]["participants"].as_array().unwrap().len(), 1103);
        assert_eq!(held.rig.kit.ledger.borrow_mut().retire_idle_sessions(&[]).unwrap(), 1100);
        let small = ask(&new_app, "board.get", json!({"project":held.existing})).await;
        assert_eq!(small["ok"], true);
        assert_eq!(small["board"]["project"]["participants"].as_array().unwrap().len(), 3);
    }).await;
}

#[tokio::test]
async fn project_list_stays_small_across_projects_with_many_sessions() {
    LocalSet::new().run_until(async {
        let held = asked();
        for number in 0..4 {
            let project = held.rig.kit.ledger.borrow_mut().create_project(&cf_ledger::NewProject {
                directory: format!("/work/extra-{number}"), name: format!("extra-{number}"),
                chief: Some(cf_ledger::NewChief { harness: "claude-code".into(), model: Some("fake".into()), effort: None, model_name: None }),
                leads: Vec::new(),
                staff: vec![cf_ledger::NewMember { model: Some("fake".into()), effort: None, model_name: Some("zeus".into()), harness: "claude-code".into(), designer: false, roles: vec!["worker".into()], tier: "standard".into() }],
                gate: false, wake_up: None, specs: None, staff_rules: None, compaction: None, advisor_tool: false, prompt_suggestion: false, own_hands: false,
            }).unwrap();
            let ledger = held.rig.kit.ledger.borrow();
            ledger.sqlite().execute_batch(&format!("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i < 1000)
                INSERT INTO participant (project_id, handle, role, roles, harness, model, model_name, tier, member_id, created_at)
                SELECT p.project_id, 'session-' || n.i, 'worker', p.roles, p.harness, p.model, p.model_name, p.tier, p.id, 'now'
                FROM participant p CROSS JOIN n WHERE p.project_id = {} AND p.member_id IS NULL AND p.role = 'worker'", project.id)).unwrap();
        }
        let listed = ask(&held.app, "projects.list", json!({})).await;
        assert_eq!(listed["ok"], true);
        let projects = listed["projects"].as_array().unwrap();
        assert_eq!(projects.len(), 5);
        assert!(projects.iter().all(|project| project["participants"].as_array().unwrap().len() == 3));
        assert!(serde_json::to_vec(&listed).unwrap().len() < 30_000);
    }).await;
}
