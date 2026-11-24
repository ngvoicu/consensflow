//! The publisher's side of the one file of cases that the app's test reads too
//! (`tests/fixtures/feed-validity/cases.json`; the app's side is in `app/src-tauri/src/updates.rs`):
//! `document_problems` finds nothing in a case's document exactly where the case says the
//! installed app takes it. A document the publisher passes and the app refuses would be a feed no
//! app can read; one the publisher refuses and the app takes, a release the publisher can't offer.

// A failure in a test is the test's answer.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use cf_publish::valid::document_problems;
use cf_publish::version::Channel;
use serde_json::Value;

#[test]
fn every_case_of_the_feed_validity_file_gets_the_verdict_the_app_gives() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/feed-validity/cases.json"
    ))
    .expect("the file of cases");
    let file: Value = serde_json::from_str(&text).expect("the file of cases is JSON");
    let repo = file["repo"]
        .as_str()
        .expect("the file names the repository");
    let cases = file["cases"].as_array().expect("the file has cases");
    assert!(!cases.is_empty());
    let mut wrong = Vec::new();
    for case in cases {
        let name = case["name"].as_str().expect("each case has a name");
        let channel = case["channel"]
            .as_str()
            .and_then(Channel::from_name)
            .unwrap_or_else(|| panic!("{name}: the case names no channel"));
        let valid = case["valid"]
            .as_bool()
            .unwrap_or_else(|| panic!("{name}: the case gives no verdict"));
        let mut document = case["document"].clone();
        if let Some(bytes) = case.get("notes_bytes") {
            let bytes = usize::try_from(bytes.as_u64().expect("notes_bytes is a count")).unwrap();
            document["notes"] = "x".repeat(bytes).into();
        }
        if let Some(bytes) = case.get("pad_bytes") {
            let bytes = usize::try_from(bytes.as_u64().expect("pad_bytes is a count")).unwrap();
            document["pad"] = "x".repeat(bytes).into();
        }
        let bytes = serde_json::to_vec(&document).unwrap();
        let problems = document_problems(&bytes, repo, Some(channel), None);
        if problems.is_empty() != valid {
            wrong.push(format!(
                "{name}: the case's verdict is {}, the publisher finds {problems:?}",
                if valid { "valid" } else { "not valid" }
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
