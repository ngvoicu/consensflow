//! A permanent differential test: every document the publisher accepts is parsed by the updater
//! plugin's real `RemoteRelease`, at the version this app ships. The publisher accepts only the
//! documents ConsensFlow's own tooling writes (`cf_publish::valid::document_problems`); it does
//! not model the plugin, so this is what holds it to the plugin. A document the publisher refuses
//! and the plugin would take is allowed: it only refuses a publication.
//!
//! The documents: the checked-in cases of the feed-validity file, the four exact documents T-2205
//! found the publisher accepting and the plugin refusing (`differential-seeds.json`), and the
//! families of that review's corpus (3,072 platform addresses, 810 dates, 98 field types, built
//! from the two valid cases), then 3,000 seeded single-byte and single-field mutations of valid
//! documents; and the valid document padded with a megabyte of an unknown field, which the size
//! case replaced. About four thousand documents in all, a few seconds.

use serde_json::{json, Value};
use tauri_plugin_updater::RemoteRelease;

const REPO: &str = "ngvoicu/consensflow";

fn file() -> Value {
    serde_json::from_str(include_str!(
        "../../../../tests/fixtures/feed-validity/cases.json"
    ))
    .unwrap()
}

fn accepts(document: &Value, channel: &str) -> bool {
    let channel = cf_publish::version::Channel::from_name(channel).unwrap();
    cf_publish::valid::document_problems(
        &serde_json::to_vec(document).unwrap(),
        REPO,
        Some(channel),
        None,
    )
    .is_empty()
}

/// A small seeded generator (SplitMix64): the same documents on every run.
struct Seeded(u64);

impl Seeded {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn corpus() -> Vec<(Value, &'static str)> {
    let file = file();
    let cases = file["cases"].as_array().unwrap();
    let mut docs: Vec<(Value, &'static str)> = Vec::new();
    for case in cases {
        let mut document = case["document"].clone();
        if let Some(bytes) = case.get("notes_bytes") {
            document["notes"] = "x".repeat(bytes.as_u64().unwrap() as usize).into();
        }
        docs.push((document, channel_of(case["channel"].as_str().unwrap())));
    }
    // The one historical document the cases file no longer holds: the first valid document with
    // an unknown field of a megabyte, which the size limit's own case replaced with whitespace.
    let mut padded = cases[0]["document"].clone();
    padded["pad"] = "x".repeat(1024 * 1024).into();
    docs.push((padded, channel_of(cases[0]["channel"].as_str().unwrap())));
    let seeds: Value = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/feed-validity/differential-seeds.json"
    ))
    .unwrap();
    for seed in seeds.as_array().unwrap() {
        docs.push((seed["doc"].clone(), "alpha"));
    }
    let bases = [cases[0]["document"].clone(), cases[1]["document"].clone()];
    let channels = ["alpha", "stable"];
    let hosts = [
        "example.invalid",
        "localhost",
        "192.0.2.1",
        "192.0.2.300",
        "[2001:db8::1]",
        "[2001:db8::g]",
        "[2001:db8::1",
        "[::1]",
        "[example.invalid]",
        "bücher.example",
        "xn--bcher-kva.example",
        "example.7",
        "test.example.",
        "label-1.example",
        "",
        "1.2.3.4.5",
    ];
    for (b, base) in bases.iter().enumerate() {
        for place in ["entry", "top"] {
            for scheme in ["https", "http", "ftp"] {
                for host in hosts {
                    for port in ["", ":443", ":65535", ":65536"] {
                        for path in ["/release", "/package%20file", "/2026/item", "/r?edition=1"] {
                            let url = format!("{scheme}://{host}{port}{path}");
                            let mut document = base.clone();
                            if place == "top" {
                                document["url"] = json!(url);
                            } else {
                                document["platforms"]["other"] =
                                    json!({"url": url, "signature": "example"});
                            }
                            docs.push((document, channels[b]));
                        }
                    }
                }
            }
        }
    }
    for (b, base) in bases.iter().enumerate() {
        for year in [2000, 2024, 2100] {
            for month in ["02", "06", "12"] {
                for day in ["01", "28", "29", "30", "31"] {
                    for clock in ["12:00:00", "23:59:59", "23:59:60"] {
                        for zone in ["Z", "+02:00", "-12:30"] {
                            let mut document = base.clone();
                            document["pub_date"] =
                                json!(format!("{year}-{month}-{day}T{clock}{zone}"));
                            docs.push((document, channels[b]));
                        }
                    }
                }
            }
        }
    }
    let values = [
        Value::Null,
        json!(7),
        json!(true),
        json!({}),
        json!([]),
        json!(""),
        json!("example"),
    ];
    for (b, base) in bases.iter().enumerate() {
        for field in [
            "notes",
            "version",
            "name",
            "signature",
            "platforms",
            "url",
            "pub_date",
        ] {
            for value in &values {
                let mut document = base.clone();
                document[field] = value.clone();
                docs.push((document, channels[b]));
            }
        }
    }
    // Seeded mutations of the two valid documents: one byte of the text changed to a character
    // that URLs, dates, versions and base64 are made of, or a field dropped or doubled.
    let alphabet: Vec<char> = "0123456789abcdefABCDEF.:/-+_=%@?#[] \\\"é"
        .chars()
        .collect();
    let mut random = Seeded(0x00C0_FFEE);
    for _ in 0..3000 {
        let b = random.below(2);
        let text = serde_json::to_string(&bases[b]).unwrap();
        let mut chars: Vec<char> = text.chars().collect();
        let at = random.below(chars.len());
        match random.below(4) {
            0 => chars[at] = alphabet[random.below(alphabet.len())],
            1 => chars.insert(at, alphabet[random.below(alphabet.len())]),
            2 => {
                chars.remove(at);
            }
            _ => {
                let to = (at + 1 + random.below(12)).min(chars.len());
                chars.drain(at..to);
            }
        }
        if let Ok(document) = serde_json::from_str::<Value>(&chars.into_iter().collect::<String>())
        {
            docs.push((document, channels[b]));
        }
    }
    docs
}

fn channel_of(name: &str) -> &'static str {
    if name == "stable" {
        "stable"
    } else {
        "alpha"
    }
}

#[test]
fn every_document_the_publisher_accepts_is_parsed_by_the_updater_plugin() {
    let docs = corpus();
    assert!(docs.len() > 3500, "{} documents", docs.len());
    let (mut accepted, mut wrong) = (0, Vec::new());
    for (document, channel) in &docs {
        if !accepts(document, channel) {
            continue;
        }
        accepted += 1;
        if let Err(why) = serde_json::from_value::<RemoteRelease>(document.clone()) {
            wrong.push(format!("{document}: the plugin refuses it ({why})"));
        }
    }
    // The valid forms themselves are accepted, so the test holds something.
    assert!(accepted >= 3, "only {accepted} of {} accepted", docs.len());
    assert!(
        wrong.is_empty(),
        "{} of {accepted} accepted documents are refused by the plugin:\n{}",
        wrong.len(),
        wrong
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

/// The retained releases' real documents (alpha.81, alpha.16, 3.0.5), as GitHub serves them, are
/// accepted by the publisher and parsed by the plugin.
#[test]
fn the_real_documents_of_the_retained_releases_are_accepted_and_parsed() {
    for (name, text, channel) in [
        (
            "alpha.81",
            include_str!("../../../../tools/cf-publish/tests/fixtures/real-alpha81-latest.json"),
            "alpha",
        ),
        (
            "alpha.16",
            include_str!("../../../../tools/cf-publish/tests/fixtures/real-alpha16-latest.json"),
            "alpha",
        ),
        (
            "3.0.5",
            include_str!("../../../../tools/cf-publish/tests/fixtures/real-3.0.5-latest.json"),
            "stable",
        ),
    ] {
        let document: Value = serde_json::from_str(text).unwrap();
        assert!(accepts(&document, channel), "{name}");
        serde_json::from_value::<RemoteRelease>(document).unwrap();
    }
}
