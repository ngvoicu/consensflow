//! The commands shown to coordinators reach the task route with their placement and tier.
#![allow(clippy::expect_used)]
mod common;
use cf_board::scripted::{reply, scripted};
use serde_json::json;

#[test]
fn lead_and_chief_examples_send_complete_tasks() {
    for (flags, fields) in [
        (
            vec!["--tier", "standard", "--feature", "T-9"],
            json!({"feature": 9}),
        ),
        (
            vec!["--frontend", "--tier", "standard", "--feature", "T-9"],
            json!({"frontend": true, "feature": 9}),
        ),
        (
            vec!["--architect", "--tier", "standard", "--feature", "T-9"],
            json!({"architect": true, "feature": 9}),
        ),
        (
            vec!["--integrate", "--tier", "standard", "--feature", "T-9"],
            json!({"integrate": true, "feature": 9}),
        ),
        (
            vec!["--review", "--tier", "standard", "--of", "T-9"],
            json!({"review": true, "of": 9}),
        ),
        (
            vec!["--test", "--tier", "standard", "--of", "T-9"],
            json!({"test": true, "of": 9}),
        ),
    ] {
        let api = scripted(vec![reply(
            201,
            json!({"task": {"number": 3, "state": "open", "pool": "worker", "tier": "standard", "blockedBy": []}, "gated": false}),
        )]);
        let mut args = vec!["task", "add"];
        args.extend(flags);
        args.push("Check it");
        let result = common::cf(
            &args,
            &[("CONSENSFLOW_URL", &api.url), ("CONSENSFLOW_TOKEN", "tok")],
            "",
        );
        assert_eq!(
            result.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let requests = api.received();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].path, "/api/tasks");
        let body = requests[0].json().unwrap();
        assert_eq!(body["tier"], "standard");
        assert_eq!(body["body"], "Check it");
        for (key, value) in fields.as_object().unwrap() {
            assert_eq!(&body[key], value);
        }
    }
}

#[test]
fn inbox_read_preserves_literal_cf_in_a_rendered_role_note() {
    let body = "Document cf staff output\n/opt/consensflow/bin/cf staff";
    let api = scripted(vec![reply(
        200,
        json!({
            "role": true,
            "message": {"id": 12, "sender": null, "kind": "note", "state": "read", "body": body}
        }),
    )]);
    let result = common::cf(
        &["inbox", "read", "m-12"],
        &[
            ("CONSENSFLOW_URL", &api.url),
            ("CONSENSFLOW_TOKEN", "tok"),
            ("CONSENSFLOW_CF", "/opt/consensflow/bin/cf"),
        ],
        "",
    );
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = String::from_utf8_lossy(&result.stdout);
    assert!(text.contains(body), "{text}");
}

#[test]
fn inbox_read_acknowledges_a_delivered_rendered_role_in_one_part() {
    let prefix = "Document cf staff output";
    let body = format!("{prefix}{}", "x".repeat(28_899 - prefix.len()));
    let api = scripted(vec![
        reply(
            200,
            json!({"role": true, "message": {"id": 12, "sender": null, "kind": "note", "state": "delivered", "body": body}}),
        ),
        reply(200, json!({})),
    ]);
    let result = common::cf(
        &["inbox", "read", "m-12"],
        &[
            ("CONSENSFLOW_URL", &api.url),
            ("CONSENSFLOW_TOKEN", "tok"),
            ("CONSENSFLOW_CF", "/opt/consensflow/bin/cf"),
        ],
        "",
    );
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = String::from_utf8_lossy(&result.stdout);
    assert!(text.contains(&body), "role body was not printed whole");
    let requests = api.received();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].path, "/api/answers/read");
    assert_eq!(
        requests[1].json().unwrap(),
        json!({"answers": [12], "via": "inbox"})
    );
}
