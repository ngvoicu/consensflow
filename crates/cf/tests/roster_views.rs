//! `cf staff` and `cf whoami` (leads step 11c). With no lead each prints what it printed before
//! leads, plain and `--json`, to the byte: the daemon's own no-lead answers
//! (`no_lead_views.json`) are fed to the command and its output held to the goldens beside this
//! file, which the command at `11ea195a5`, before the step, printed. With a lead `cf staff` says the coordinators,
//! each with what it runs on and its own hands and what each lead leads whole, and `cf whoami`
//! tells a lead what it leads.

// The tests' own helpers: a failure in one is the test's.
#![allow(clippy::expect_used)]

mod common;

use cf_board::scripted::{reply, scripted};
use common::cf;
use serde_json::{json, Value};

const NO_LEAD: &str = include_str!("../../cf-daemon/src/api/routes/tests/no_lead_views.json");
const GOLDENS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/roster_views");

fn answer(key: &str) -> Value {
    let views: Value = serde_json::from_str(NO_LEAD).expect("the daemon's golden");
    views[key]["body"].clone()
}

/// What `cf` prints for `args` with `body` the daemon's answer: its code and its output.
fn printed(body: Value, args: &[&str]) -> (Option<i32>, String) {
    let api = scripted(vec![reply(200, body)]);
    let result = cf(
        args,
        &[
            ("CONSENSFLOW_URL", &api.url),
            ("CONSENSFLOW_TOKEN", "tok"),
            ("CONSENSFLOW_CF", "/opt/consensflow/bin/cf"),
        ],
        "",
    );
    assert_eq!(
        String::from_utf8_lossy(&result.stderr),
        "",
        "{args:?} wrote to stderr"
    );
    (
        result.status.code(),
        String::from_utf8_lossy(&result.stdout).into_owned(),
    )
}

/// Each no-lead case: its golden's name, the daemon's answer and the command.
fn no_lead_cases() -> Vec<(String, Value, Vec<&'static str>)> {
    let mut own_hands = answer("chief /api/staff");
    own_hands["ownHands"] = json!(true);
    let mut in_a_copy = answer("zeus /api/whoami");
    in_a_copy["copy"] = json!({ "folder": "/copies/1-abcdef/app", "branch": "cf/T-2" });
    let mut cases = Vec::new();
    for (name, body) in [
        ("chief-staff", answer("chief /api/staff")),
        ("zeus-staff", answer("zeus /api/staff")),
        ("own-hands-staff", own_hands),
        ("chief-whoami", answer("chief /api/whoami")),
        ("zeus-whoami", answer("zeus /api/whoami")),
        ("copy-whoami", in_a_copy),
    ] {
        let command = if name.ends_with("staff") {
            "staff"
        } else {
            "whoami"
        };
        cases.push((format!("{name}.txt"), body.clone(), vec![command]));
        cases.push((format!("{name}.json"), body, vec![command, "--json"]));
    }
    cases
}

#[test]
fn with_no_lead_staff_and_whoami_print_what_they_printed_before_leads_to_the_byte() {
    for (name, body, args) in no_lead_cases() {
        let (code, out) = printed(body, &args);
        assert_eq!(code, Some(0), "{name}");
        let path = format!("{GOLDENS}/{name}");
        let golden = std::fs::read_to_string(&path).expect("the golden is there");
        assert!(
            golden == out,
            "{name} differs:\n{out}\n---- golden:\n{golden}"
        );
    }
}

/// A coordinator of `/api/staff`.
fn coordinator(handle: &str, harness: &str, model: &str, effort: Value, own_hands: bool) -> Value {
    json!({
        "handle": handle, "harness": harness,
        "harnessName": if harness == "codex" { "Codex" } else { "Claude Code" },
        "model": model, "modelName": model, "effort": effort, "ownHands": own_hands,
    })
}

#[test]
fn with_leads_staff_says_the_coordinators_and_what_each_lead_leads_whole() {
    let scope = format!(
        "Payments:{}",
        " Read cf staff and `cf task list`.".repeat(160)
    );
    assert!(scope.chars().count() > 5_000);
    let mut body = answer("chief /api/staff");
    body["chief"] = coordinator("chief", "claude-code", "mybuilder", Value::Null, false);
    let mut first = coordinator("lead-1", "codex", "gpt-6-astra", json!("high"), false);
    first["scope"] = json!(scope);
    let mut second = coordinator("lead-2", "claude-code", "claude-opus-5", Value::Null, true);
    second["scope"] = json!("Mobile app");
    body["leads"] = json!([first, second]);
    let (code, out) = printed(body.clone(), &["staff"]);
    assert_eq!(code, Some(0));
    let (_, members) = printed(answer("chief /api/staff"), &["staff"]);
    assert_eq!(
        out,
        format!(
            "{members}Coordinators:\n@chief · Claude Code · mybuilder · own hands: off\n@lead-1 · Codex · gpt-6-astra · high · own hands: off\n  leads: {scope}\n@lead-2 · Claude Code · claude-opus-5 · own hands: on\n  leads: Mobile app\n"
        )
    );
    // `--json` keeps the members as they were and gives the coordinators whole.
    let (_, out) = printed(body.clone(), &["staff", "--json"]);
    let said: Value = serde_json::from_str(&out).expect("json");
    assert_eq!(said["members"], body["members"]);
    assert_eq!(said["chief"], body["chief"]);
    assert_eq!(said["leads"], body["leads"]);
    // A project of leads with no chief says the leads alone.
    let mut no_chief = body;
    no_chief.as_object_mut().unwrap().remove("chief");
    let (_, out) = printed(no_chief, &["staff"]);
    assert!(
        out.contains("Coordinators:\n@lead-1 · Codex") && !out.contains("@chief"),
        "{out}"
    );
}

#[test]
fn a_lead_s_whoami_says_what_it_leads_and_its_own_hands() {
    let scope = format!("Reports.{}", " Run cf staff first.".repeat(260));
    let mut body = answer("chief /api/whoami");
    body["participant"] = json!({
        "handle": "lead-1", "role": "lead", "lead": { "scope": scope, "ownHands": true },
    });
    body["copy"] = json!({ "folder": "/copies/1-abcdef/app", "branch": "cf/T-9" });
    let (code, out) = printed(body.clone(), &["whoami"]);
    assert_eq!(code, Some(0));
    assert_eq!(
        out,
        format!(
            "@lead-1 (lead) in project app; working in /copies/1-abcdef/app on branch cf/T-9, a copy of the project's folder /work/app\nYou lead: {scope}\nOwn hands: on\n"
        )
    );
    let (_, out) = printed(body.clone(), &["whoami", "--json"]);
    let said: Value = serde_json::from_str(&out).expect("json");
    assert_eq!(said["participant"]["lead"], body["participant"]["lead"]);
}

/// The own-hands sentence is the chief's: a project of leads with no chief never says it, even
/// from a daemon that sends the switch.
#[test]
fn with_leads_and_no_chief_staff_says_no_chief_s_own_hands() {
    let mut body = answer("chief /api/staff");
    let mut lead = coordinator("lead-1", "claude-code", "claude-opus-5", Value::Null, false);
    lead["scope"] = json!("Mobile app");
    body["leads"] = json!([lead]);
    body["ownHands"] = json!(true);
    let (code, out) = printed(body, &["staff"]);
    assert_eq!(code, Some(0));
    assert!(!out.contains("The chief works with its own hands"), "{out}");
    assert!(
        out.contains("Coordinators:\n@lead-1 · Claude Code"),
        "{out}"
    );
}
