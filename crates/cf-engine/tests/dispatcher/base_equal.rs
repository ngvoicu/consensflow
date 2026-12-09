//! What a hold keeps, shows and tells of a harness's words reads byte for byte as the base's
//! (T-2353, round 2: this branch adds no free text of a harness's anywhere). For each input of
//! `base_equal.inputs.json` (the probe inputs of T-2350, T-2351 and T-2361, the repository's
//! refusal fixtures, and the cases of the checks' findings), as an account's refusal (billing
//! and login), a model's move and a busy refusal, the test records what the member's window
//! says (first look, and a look an hour on), the notes the chief and the human are told, the
//! task's aside, the board's mark of the member and the `member.out` events, and compares them
//! with `base_equal.golden.json`: the same test run on the base (`3375b7162`) with
//! `CF_RECORD_GOLDEN=<path>`. The only differences the form allows are the keys it adds:
//! `participant` and `form` of a `member.out` event, `outForm` of the board's participant.
//!
//! A busy hold's words take the screen of a busy reason since the issue
//! `a-busy-note-can-carry-a-short-token-or-a-split-url-password` (`base_as_screened`): where
//! they may hold a credential they are withheld whole, and else told as the base told them.
//!
//! The one thing that differs on purpose since T-2367's round 3: the three notes of an account
//! hold (the requester's, the human's, the task's aside) say the hold from its closed form and
//! no word of the harness's. The base's observation is changed in exactly those three places,
//! each in its own field and at its own place in its list (`base_as_closed`), and the whole of
//! it is then compared with this build's: every other note, aside and mark stays byte for byte
//! the base's.

use std::fmt::Write as _;

use cf_engine::testing::Context;
use cf_harness::records::Quota;
use serde_json::{json, Value};

use crate::fixtures::{now, Tiers};

fn quota_of(kind: &str, words: &str, at: String) -> Quota {
    match kind {
        "login" => Quota::Unavailable {
            at: Some(at),
            because: format!("its login was refused: {}", words.trim()),
        },
        "billing" => Quota::Unavailable {
            at: Some(at),
            because: format!("its billing was refused: {}", words.trim()),
        },
        "moved" => Quota::Moved {
            at: Some(at),
            because: words.to_owned(),
        },
        _ => Quota::Busy {
            at: Some(at),
            because: words.to_owned(),
        },
    }
}

/// The three notes of an account hold: what the requester is told (a note to the chief), what the
/// person is told (a note to the human), and the task's aside.
struct AccountNotes {
    requester: String,
    person: String,
    aside: String,
}

/// The notes as the base wrote them: the reader's whole reason, `said`, in the parenthesis of
/// "its account is unavailable".
fn base_notes(said: &str) -> AccountNotes {
    AccountNotes {
        requester: format!("T-1 waits with @zeus-amber-pine: its account is unavailable ({said}), and nothing resets that; it goes on when the human says the account works again."),
        person: format!("@zeus-amber-pine's account is unavailable: {said}. Nothing is sent to it until you say it works again: press Try again now on @zeus once it does."),
        aside: format!("waits with @zeus-amber-pine: its account is unavailable ({said}) until the human says it works"),
    }
}

/// The same notes as this build writes them: the closed form's words, `said`, in place of
/// "its account is unavailable" in the requester's note and the aside, and after the colon in
/// the person's.
fn closed_notes(said: &str) -> AccountNotes {
    AccountNotes {
        requester: format!("T-1 waits with @zeus-amber-pine: {said}, and nothing resets that; it goes on when the human says the account works again."),
        person: format!("@zeus-amber-pine's account is unavailable: {said}. Nothing is sent to it until you say it works again: press Try again now on @zeus once it does."),
        aside: format!("waits with @zeus-amber-pine: {said} until the human says it works"),
    }
}

/// `base`, the base's observation of an account hold of `reason`, with each of its three notes
/// changed to the closed form's words where it stands: the requester's in `chiefNotes`, the
/// person's in `humanNotes`, each at its own place in its list, and the aside in `aside`.
/// Nothing else moves, and a note that the base's observation lacks at its place is a failure of
/// the golden, not a case that passes.
fn base_as_closed(mut base: Value, reason: &str, closed: &str) -> Value {
    let (was, now) = (base_notes(reason), closed_notes(closed));
    for (field, was, now) in [
        ("chiefNotes", &was.requester, &now.requester),
        ("humanNotes", &was.person, &now.person),
    ] {
        let mut changed = 0;
        for note in base[field].as_array_mut().expect("a list of notes") {
            if note == was {
                *note = json!(now);
                changed += 1;
            }
        }
        assert!(changed >= 1, "the base told no {field} entry {was:?}");
    }
    assert_eq!(base["aside"], json!(was.aside), "the base's aside");
    base["aside"] = json!(now.aside);
    base
}

/// `base`, the base's observation of a busy hold of `words`, with the words where they stand
/// in its texts (the activity, the requester's note) replaced by what the screen of a busy
/// reason makes of them ([`cf_engine::busy_reason`]): the words as they were, or the sentence
/// that withholds them. Nothing else moves.
fn base_as_screened(base: Value, words: &str) -> Value {
    let screened = cf_engine::busy_reason(words);
    match base {
        Value::String(text) => Value::String(text.replace(words, &screened)),
        Value::Array(items) => Value::Array(
            items
                .into_iter()
                .map(|item| base_as_screened(item, words))
                .collect(),
        ),
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(key, value)| (key, base_as_screened(value, words)))
                .collect(),
        ),
        other => other,
    }
}

/// What the hold of `kind` with `words` kept and told, as the base kept and told it.
fn observe(kind: &str, words: &str) -> Value {
    // The base held a refused login at its first refusal: with the tries off so does this build.
    let context = Context::tries_off();
    let tiers = Tiers::new(&context, &["zeus", "diana"]);
    tiers.open();
    context.pass().unwrap();
    context.pass().unwrap();
    let at = now(&context);
    context
        .adapter
        .refuse("zeus-amber-pine", quota_of(kind, words, at));
    context.pass().unwrap();
    let zeus = tiers.id("zeus-amber-pine");
    let first = context.dispatcher.activity(zeus).reason;
    context.advance(3_600_000);
    context.pass().unwrap();
    let later = context.dispatcher.activity(zeus).reason;
    let events = context
        .ledger
        .borrow()
        .events(tiers.project.id, 0, 5000)
        .unwrap();
    let mut outs: Vec<Value> = events
        .iter()
        .filter(|event| event.kind == "member.out")
        .map(|event| {
            let mut data = event.data.clone();
            if let Some(map) = data.as_object_mut() {
                // What the closed form adds, and nothing else.
                map.remove("participant");
                map.remove("form");
            }
            data
        })
        .collect();
    outs.dedup();
    let board =
        serde_json::to_value(context.ledger.borrow().board(tiers.project.id).unwrap()).unwrap();
    let mut lane = board["lanes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|lane| lane["participant"]["handle"] == "zeus")
        .unwrap()
        .clone();
    if let Some(map) = lane["participant"].as_object_mut() {
        map.remove("outForm");
    }
    json!({
        "first": first,
        "later": later,
        "memberOut": outs,
        "participant": lane["participant"],
        "chiefNotes": tiers.notes("chief"),
        "humanNotes": crate::fixtures::notes(&context, context.id(tiers.project.id, "human")),
        "aside": tiers.task(1).task.aside,
    })
}

// The golden is recorded by running this test on the base: the one reading of the environment.
#[allow(clippy::disallowed_methods)]
#[test]
fn a_hold_keeps_shows_and_tells_of_a_harness_s_words_what_the_base_did() {
    let inputs: Vec<String> =
        serde_json::from_str(include_str!("base_equal.inputs.json")).expect("the inputs");
    let mut observed = serde_json::Map::new();
    for words in &inputs {
        for kind in ["login", "billing", "moved", "busy"] {
            observed.insert(format!("{kind}: {words}"), observe(kind, words));
        }
    }
    let observed = Value::Object(observed);
    if let Ok(path) = std::env::var("CF_RECORD_GOLDEN") {
        std::fs::write(path, serde_json::to_string_pretty(&observed).unwrap()).unwrap();
        return;
    }
    let golden: Value = serde_json::from_str(include_str!("base_equal.golden.json")).unwrap();
    let (observed, golden) = (observed.as_object().unwrap(), golden.as_object().unwrap());
    assert_eq!(observed.len(), golden.len(), "the inputs");
    let mut differ = String::new();
    for (case, base) in golden {
        let mut base = base.clone();
        let (kind, words) = case.split_once(": ").expect("a case is `kind: words`");
        if kind == "busy" {
            base = base_as_screened(base, words);
        }
        if kind == "login" || kind == "billing" {
            let reason = format!("its {kind} was refused: {}", words.trim());
            let form = cf_harness::records::hold_form(&reason).expect("an account's reason");
            base = base_as_closed(base, &reason, &form.words());
        }
        let (mine, theirs) = (observed.get(case), &base);
        if mine != Some(theirs) {
            let _ = writeln!(differ, "{case}");
        }
    }
    assert!(differ.is_empty(), "differs from the base:\n{differ}");
}

/// A busy hold tells none of a credential its harness's words held, in the member's activity
/// text or its requester's note (the issue
/// `a-busy-note-can-carry-a-short-token-or-a-split-url-password`): Pi's short labelled token,
/// and Claude Code's URL whose password went to its second text block.
#[test]
fn a_busy_hold_tells_none_of_a_credential_in_its_harnesss_words() {
    for (words, secret) in [
        (
            "503 upstream connect error; issuer_token: Zq7vN2mLk4Rt",
            "Zq7vN2mLk4Rt",
        ),
        (
            "503 overloaded https://user:\nZq7vN2mLk4RtX9@host.invalid/path",
            "Zq7vN2mLk4RtX9",
        ),
    ] {
        let observed = observe("busy", words);
        let told = observed.to_string();
        assert!(!told.contains(secret), "{words}: {told}");
        let notes = observed["chiefNotes"].as_array().expect("the notes");
        assert_eq!(notes.len(), 1, "{words}: the requester is told once");
        assert!(
            notes[0]
                .as_str()
                .is_some_and(|note| note.contains("words withheld")),
            "{words}: {}",
            notes[0]
        );
    }
}
