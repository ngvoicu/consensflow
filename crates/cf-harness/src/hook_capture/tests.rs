use std::fs;

use super::*;

#[test]
fn a_hook_writes_its_event_and_payload_as_a_line_and_says_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("events.jsonl");
    let said = event_hook(
        &mut br#"{"conversation_id":"c1"}"#.as_slice(),
        Some(&file),
        Some("SessionStart"),
    );
    assert_eq!(said, None);
    event_hook(&mut "not json".as_bytes(), Some(&file), Some("Stop"));
    let lines: Vec<Value> = fs::read_to_string(&file)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        lines[0],
        json!({"event": "SessionStart", "payload": {"conversation_id": "c1"}})
    );
    assert_eq!(lines[1], json!({"event": "Stop", "payload": "not json"}));
}

#[test]
fn a_hook_with_no_file_or_no_event_writes_nothing() {
    assert_eq!(event_hook(&mut "{}".as_bytes(), None, Some("Stop")), None);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("events.jsonl");
    assert_eq!(event_hook(&mut "{}".as_bytes(), Some(&file), None), None);
    assert!(!file.exists());
}
