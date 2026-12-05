//! A role read by the actual command reaches the actual daemon's ledger.
#![allow(clippy::expect_used)]

mod common;
#[allow(dead_code)]
mod daemon;

use std::time::{Duration, Instant};

use cf_ledger::{open_ledger, Options};
use daemon::{Client, Daemon, Root};
use serde_json::{json, Value};

#[test]
fn a_delivered_rendered_role_is_printed_and_read_through_the_daemon() {
    let root = Root::new();
    let (project, _) = root.open_project_with_a_question();
    let prefix = "Document cf staff output";
    let body = format!("{prefix}{}", "x".repeat(28_899 - prefix.len()));
    assert_eq!(cf_base::role_read::role_parts(&body).len(), 1);
    let id = {
        let mut ledger =
            open_ledger(&root.home().join("consensflow.db"), Options::default()).unwrap();
        let note = ledger
            .note_role(project, "chief", &body, "the role")
            .unwrap();
        ledger.begin_delivery(note.id).unwrap();
        ledger.confirm_delivery(note.id, None).unwrap();
        assert_eq!(ledger.message(note.id).unwrap().unwrap().state, "delivered");
        ledger.close().unwrap();
        note.id
    };
    let mut daemon = Daemon::start(&root);
    let frames = daemon.frames();
    daemon.resume(project);
    let until = Instant::now() + Duration::from_secs(20);
    let token = loop {
        assert!(Instant::now() < until, "chief did not open");
        let Some(frame) = frames.next(Duration::from_millis(200)) else {
            continue;
        };
        if frame["kind"] == "req" && frame["op"] == "pane.open" {
            let pane = &frame["body"];
            let token = pane["id"]
                .as_str()
                .filter(|id| id.ends_with("-chief"))
                .and_then(|_| pane["env"]["CONSENSFLOW_TOKEN"].as_str())
                .map(str::to_owned);
            daemon.send(&json!({"v": 1, "id": frame["id"], "kind": "res", "op": "pane.open", "body": {"ok": true, "id": pane["id"], "generation": pane["generation"]}}));
            if let Some(token) = token {
                break token;
            }
        }
    };
    let url = daemon.url();
    let wrong = json!({"answers": [id], "via": "inbox", "part": 1, "parts": 2}).to_string();
    let mut client = Client::connect(&url);
    client.write(&format!("POST /api/answers/read HTTP/1.1\r\nHost: t\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{wrong}", wrong.len()));
    let (response, ended) = client.read_to_the_end();
    assert!(
        ended && response.starts_with("HTTP/1.1 400"),
        "incorrect count not refused"
    );
    assert!(response.contains("invalid-read"));
    let output = common::cf(
        &["inbox", "read", &format!("m-{id}")],
        &[
            ("CONSENSFLOW_URL", &url),
            ("CONSENSFLOW_TOKEN", &token),
            ("CONSENSFLOW_CF", "/opt/consensflow/bin/cf"),
        ],
        "",
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains(&body));
    let mut client = Client::connect(&url);
    client.write(&format!("GET /api/inbox/{id} HTTP/1.1\r\nHost: t\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"));
    let (response, ended) = client.read_to_the_end();
    assert!(ended && response.starts_with("HTTP/1.1 200"));
    let payload: Value = serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(payload["message"]["state"], "read");
}
