//! The seed (K4 section 3; section 9 row 11, and row 8's short login), on a decoy account's
//! `auth.json` text.

use std::time::Duration;

use serde_json::json;

use super::*;
use crate::live::own_pi::pin;

const NOW: i64 = 1_800_000_000_000;

fn hours(count: u64) -> Duration {
    Duration::from_secs(count * 3600)
}

/// The decoy's `auth.json`: marker keys in two providers, a stored map of variables, and fields
/// beside the table's.
fn decoy_auth() -> String {
    json!({
        "openrouter": {
            "type": "api_key",
            "key": "sk-DECOY-KEY-ONE",
            "env": { "DECOY_VAR": "DECOY-ENV-MARK" },
            "label": "DECOY-LABEL-MARK"
        },
        "openai": {
            "type": "oauth",
            "access": "DECOY-ACCESS-MARK",
            "refresh": "DECOY-REFRESH-MARK",
            "expires": NOW + 3 * 3_600_000,
            "accountId": "DECOY-ACCOUNT-MARK"
        },
        "someones-own-provider": { "type": "api_key", "key": "sk-DECOY-KEY-TWO" }
    })
    .to_string()
}

/// Row 11: an API key's seed holds its kind and the key, of the one provider, and nothing else: not
/// the second provider, not the `env` map, not a field beside the table's.
#[test]
fn a_keys_seed_holds_its_kind_and_key_of_the_one_provider_and_nothing_else() {
    let seed = seed(&decoy_auth(), "openrouter", NOW, hours(1), &pin().catalog).unwrap();
    assert_eq!(
        seed,
        json!({ "openrouter": { "type": "api_key", "key": "sk-DECOY-KEY-ONE" } })
    );
}

/// Row 11: an OAuth login's seed holds its kind, the access token and its expiry, never the refresh
/// token or another field.
#[test]
fn an_oauth_seed_holds_the_access_token_and_its_expiry_and_no_refresh_token() {
    let seed = seed(&decoy_auth(), "openai", NOW, hours(1), &pin().catalog).unwrap();
    assert_eq!(
        seed,
        json!({ "openai": { "type": "oauth", "access": "DECOY-ACCESS-MARK", "expires": NOW + 3 * 3_600_000 } })
    );
}

/// Row 11: a key that is a command, and a key with a variable between other characters, are
/// refused, and the refusal holds neither marker.
#[test]
fn a_command_key_and_a_key_holding_a_variable_are_refused_saying_neither() {
    for (key, refused) in [
        (
            "!security find-generic-password -w DECOY-CMD-MARK",
            PiSaid::KeyIsCommand,
        ),
        ("sk-DECOY-${DECOY_VAR}-tail", PiSaid::KeyHoldsVariable),
        ("prefix$DECOY_VAR", PiSaid::KeyHoldsVariable),
    ] {
        let text = json!({ "openrouter": { "type": "api_key", "key": key } }).to_string();
        let said = seed(&text, "openrouter", NOW, hours(1), &pin().catalog).unwrap_err();
        assert_eq!(said, refused, "{key}");
        let words = said.to_string();
        assert!(
            !words.contains("DECOY") && !words.contains("security"),
            "{words}"
        );
    }
}

/// Pi's own rule of a stored key, case by case (`resolve-config-value.js`, Pi 1.7.0).
#[test]
fn a_keys_shape_is_read_with_pis_own_rule() {
    for (key, shape_of) in [
        ("sk-plain", Shape::Literal),
        ("!cmd", Shape::Command),
        ("a$NAME", Shape::Variable),
        ("a${NAME}b", Shape::Variable),
        ("a$$NAME", Shape::Literal),
        ("a$!b", Shape::Literal),
        ("a${not a name}b", Shape::Literal),
        ("a${unclosed", Shape::Literal),
        ("a$1b", Shape::Literal),
        ("trailing$", Shape::Literal),
    ] {
        assert_eq!(shape(key), shape_of, "{key}");
    }
}

/// Row 11: no stored login for the model's provider is said with the providers of Pi's own catalog
/// the account has, and a count of the others: never a provider's name the catalog does not have.
#[test]
fn no_login_for_the_provider_names_only_catalog_providers_and_counts_the_others() {
    let said = seed(&decoy_auth(), "groq", NOW, hours(1), &pin().catalog).unwrap_err();
    assert_eq!(
        said,
        PiSaid::NoLogin {
            providers: vec!["openai", "openrouter"],
            others: 1
        }
    );
    assert!(
        !said.to_string().contains("someones-own-provider"),
        "{said}"
    );
}

/// Row 8: a login that runs short is refused in the fixed words: how long it has left, how long the
/// run needs, and that the person renews it by running `pi` once. The kit renews nothing.
#[test]
fn a_login_that_runs_short_is_refused_in_the_fixed_words() {
    let said = seed(&decoy_auth(), "openai", NOW, hours(4), &pin().catalog).unwrap_err();
    assert_eq!(
        said,
        PiSaid::Short {
            provider: "openai",
            left: hours(3),
            needs: hours(4)
        }
    );
    let words = said.to_string();
    assert!(
        words.contains("has 3 h left") && words.contains("needs 4 h"),
        "{words}"
    );
    // The provider is named: a person with two logins of one family cannot tell which it is.
    assert!(
        words.starts_with("Pi's login for openai has")
            && words.contains("send one message on openai in pi"),
        "{words}"
    );
    assert!(!words.contains("DECOY"), "{words}");
}

/// The provider of a Pi model is what comes before its first `/`.
#[test]
fn a_pi_model_is_on_the_provider_before_its_first_slash() {
    assert_eq!(
        provider_of("openrouter/meta/muse-spark-1.3").as_deref(),
        Some("openrouter")
    );
    assert_eq!(provider_of("gpt"), None);
}
