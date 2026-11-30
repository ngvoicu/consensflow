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
        let mut bytes = serde_json::to_vec(&document).unwrap();
        // The size alone, in an otherwise valid document: whitespace, which JSON takes.
        if let Some(size) = case.get("body_bytes") {
            let size = usize::try_from(size.as_u64().expect("body_bytes is a count")).unwrap();
            bytes.resize(size, b' ');
        }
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

/// T-2205's finding 35: the documents the publisher once accepted and the updater plugin refused
/// (an unrelated platform's address with an invalid IPv4 host, an empty host, port 65536, a typed
/// top-level `url`, a `name` beside `version`) are refused here: the publisher accepts only the
/// documents ConsensFlow's own tooling writes, so an entry, a field or an address it does not
/// write is refused whatever it holds.
#[test]
fn what_the_tooling_does_not_write_is_refused_whatever_it_holds() {
    let file: Value = serde_json::from_str(
        &std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/feed-validity/cases.json"
        ))
        .expect("the file of cases"),
    )
    .expect("JSON");
    let base = file["cases"][0]["document"].clone();
    let refused = |document: &Value| {
        !document_problems(
            &serde_json::to_vec(document).unwrap(),
            "ngvoicu/consensflow",
            Some(Channel::Alpha),
            None,
        )
        .is_empty()
    };
    let seeds: Value = serde_json::from_str(
        &std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/feed-validity/differential-seeds.json"
        ))
        .expect("the seeds"),
    )
    .expect("JSON");
    for seed in seeds.as_array().expect("seeds") {
        assert!(refused(&seed["doc"]), "{}", seed["case"]);
    }
    let mut asked = 0;
    for scheme in ["https", "http", "ftp"] {
        for host in [
            "example.invalid",
            "192.0.2.1",
            "192.0.2.300",
            "[2001:db8::g]",
            "bücher.example",
            "",
        ] {
            for port in ["", ":443", ":65536"] {
                let url = format!("{scheme}://{host}{port}/release");
                let mut other = base.clone();
                other["platforms"]["other"] =
                    serde_json::json!({"url": url, "signature": "ZXhhbXBsZQ=="});
                assert!(refused(&other), "an entry {url}");
                let mut top = base.clone();
                top["url"] = serde_json::json!(url);
                assert!(refused(&top), "a top-level url {url}");
                asked += 2;
            }
        }
    }
    assert_eq!(asked, 108);
    // And the document the tooling writes is accepted.
    assert!(!refused(&base));
}
