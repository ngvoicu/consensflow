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

/// The caller `cf whoami` says: a coordinator of `role`, holding no task.
fn coordinator(handle: &str, role: &str) -> serde_json::Value {
    json!({ "participant": { "handle": handle, "role": role }, "task": null })
}

fn run(
    api: &cf_board::scripted::ScriptedApi,
    args: &[&str],
    input: &str,
) -> (Option<i32>, String, String) {
    let result = common::cf(
        args,
        &[("CONSENSFLOW_URL", &api.url), ("CONSENSFLOW_TOKEN", "tok")],
        input,
    );
    (
        result.status.code(),
        String::from_utf8_lossy(&result.stdout).into_owned(),
        String::from_utf8_lossy(&result.stderr).into_owned(),
    )
}

#[test]
fn a_coordinator_tells_another_by_name_in_each_form_and_the_name_is_apart_from_its_words() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("note.md");
    std::fs::write(&file, "Landing is green.\n  Two lines.").unwrap();
    let file = file.to_string_lossy().into_owned();
    for (caller, role, to) in [
        ("chief", "chief", "@lead-1"),
        ("lead-1", "lead", "@chief"),
        ("lead-1", "lead", "@lead-2"),
    ] {
        for (args, input) in [
            (vec!["tell", to, "Landing is green.\n  Two lines."], ""),
            (vec!["tell", to, "-"], "Landing is green.\n  Two lines."),
            (vec!["tell", to, "--file", &file], ""),
        ] {
            let api = scripted(vec![
                reply(200, coordinator(caller, role)),
                reply(
                    201,
                    json!({"message": {"id": 41, "recipient": &to[1..], "kind": "note"}}),
                ),
            ]);
            let (status, out, err) = run(&api, &args, input);
            assert_eq!((status, err.as_str()), (Some(0), ""), "{args:?}");
            assert_eq!(
                out,
                format!("m-41 told {to}; nothing waits on it.\n"),
                "{args:?}"
            );
            let requests = api.received();
            assert_eq!(requests.len(), 2, "{args:?}");
            assert_eq!(requests[0].path, "/api/whoami");
            assert_eq!(requests[1].path, "/api/notes");
            assert_eq!(
                requests[1].json().unwrap(),
                json!({"named": to, "body": "Landing is green.\n  Two lines."}),
                "{args:?}"
            );
        }
    }
}

#[test]
fn a_coordinators_tell_to_no_coordinator_is_its_usage() {
    let api = scripted(vec![
        reply(200, coordinator("lead-1", "lead")),
        reply(
            400,
            json!({"error": "not-named", "message": "name the task or who it is for: cf tell T-3 \"…\" · cf tell @chief \"…\""}),
        ),
    ]);
    let (status, out, err) = run(&api, &["tell", "@zeus", "hi"], "");
    assert_eq!((status, out.as_str()), (Some(2), ""));
    assert!(
        err.starts_with("cf: name the task or who it is for: "),
        "{err}"
    );
}

#[test]
fn a_coordinator_asks_a_name_or_a_task_in_each_form_and_nothing_waits_on_it() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("question.md");
    std::fs::write(&file, "Which branch?\n  And which commit?").unwrap();
    let file = file.to_string_lossy().into_owned();
    for (to, mail, said) in [
        ("@lead-2", "named", "m-42 asked @lead-2; its answer comes to you as a message, and nothing waits on it.\n"),
        ("@chief", "named", "m-42 asked @chief; its answer comes to you as a message, and nothing waits on it.\n"),
        ("T-31", "fact", "m-42 asked @zeus's window a question of fact; its answer comes to you as a message, and nothing waits on it.\n"),
    ] {
        let recipient = if mail == "fact" { "zeus" } else { &to[1..] };
        for (args, input, sent) in [
            (
                vec!["ask", to, "Which branch?\n  And which commit?"],
                "",
                json!({"body": format!("{to} Which branch?\n  And which commit?")}),
            ),
            (
                vec!["ask", to, "-"],
                "Which branch?\n  And which commit?",
                json!({"to": to, "body": "Which branch?\n  And which commit?"}),
            ),
            (
                vec!["ask", to, "--file", &file],
                "",
                json!({"to": to, "body": "Which branch?\n  And which commit?"}),
            ),
        ] {
            let api = scripted(vec![reply(
                201,
                json!({"message": {"id": 42, "recipient": recipient, "kind": "question"}, "mail": mail}),
            )]);
            let (status, out, err) = run(&api, &args, input);
            assert_eq!((status, err.as_str()), (Some(0), ""), "{args:?}");
            assert_eq!(out, said, "{args:?}");
            let requests = api.received();
            assert_eq!(requests.len(), 1, "one POST, no lookup: {args:?}");
            assert_eq!(requests[0].path, "/api/questions");
            let mut body = requests[0].json().unwrap();
            assert!(body["askedAt"].is_number(), "{body}");
            body.as_object_mut().unwrap().remove("askedAt");
            assert_eq!(body, sent, "{args:?}");
        }
    }
}

#[test]
fn an_answer_to_a_coordinators_question_goes_in_each_form() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("answer.md");
    std::fs::write(&file, "wt/landing\n  at 3120ea7").unwrap();
    let file = file.to_string_lossy().into_owned();
    for (args, input) in [
        (vec!["answer", "m-42", "wt/landing\n  at 3120ea7"], ""),
        (vec!["answer", "m-42", "-"], "wt/landing\n  at 3120ea7"),
        (vec!["answer", "m-42", "--file", &file], ""),
    ] {
        let api = scripted(vec![reply(
            201,
            json!({"message": {"id": 43, "recipient": "lead-1", "kind": "answer", "state": "queued"}}),
        )]);
        let (status, _, err) = run(&api, &args, input);
        assert_eq!((status, err.as_str()), (Some(0), ""), "{args:?}");
        let requests = api.received();
        assert_eq!(requests.last().unwrap().path, "/api/answers");
        assert_eq!(
            requests.last().unwrap().json().unwrap(),
            json!({"question": 42, "body": "wt/landing\n  at 3120ea7"}),
            "{args:?}"
        );
    }
}

#[test]
fn a_question_of_fact_reads_as_one_to_its_recipient_and_plain_to_its_asker() {
    for (reader, answers) in [("zeus", true), ("lead-1", false)] {
        let api = scripted(vec![
            reply(
                200,
                json!({"message": {
                    "id": 42, "sender": "lead-1", "recipient": "zeus", "kind": "question",
                    "state": "delivered", "body": "Which branch?", "taskNumber": null,
                    "urgent": false, "recipientRole": "worker"
                }}),
            ),
            reply(
                200,
                json!({"participant": {"handle": reader, "role": "worker"}}),
            ),
            reply(200, json!({})),
        ]);
        let (status, out, err) = run(&api, &["inbox", "read", "m-42"], "");
        assert_eq!((status, err.as_str()), (Some(0), ""), "{reader}");
        assert!(out.contains("Which branch?"), "{out}");
        assert_eq!(
            out.contains("A question of fact from @lead-1, who reads the project's evidence."),
            answers,
            "{reader}: {out}"
        );
        assert_eq!(
            out.contains("answer m-42 \"…\""),
            answers,
            "{reader}: {out}"
        );
        assert_eq!(
            out.contains("then end this turn"),
            answers,
            "{reader}: {out}"
        );
    }
}
