//! What a run's Pi is given of the account's Pi (K4, `live-kit-pi-of-its-own.md` section 3): one
//! seed, and nothing else. From the account's `auth.json`, the entry of the one provider of the
//! run's Pi model, with only the fields of a table copied:
//!
//! | Kind | Copied |
//! |---|---|
//! | an API key (`api_key`) | its kind and the key |
//! | an OAuth login (`oauth`) | its kind, the access token and its expiry, never the refresh token, and only where it lasts the run and its margin |
//!
//! Any other field is left out, a stored map of variables (`env`) among them: Pi reads that map
//! before the environment. Only a literal key is taken: Pi resolves a stored key when it uses it
//! (Pi 1.7.0, `dist/core/resolve-config-value.js`): one that begins `!` is a command it runs, and a
//! `$NAME` or `${NAME}` anywhere in it is a variable it reads. A command would run the person's
//! command in a kit window, where it could reach the Keychain; a variable finds none in the sealed
//! environment. Both are refused before anything is installed, by Pi's own rule ([`shape`]), and
//! neither the key nor a variable's name is said.
//!
//! **No renewal.** The kit starts no Pi on an account's own folder: a login that runs short is
//! refused, in fixed words ([`PiSaid::Short`]); the person renews it by sending one message on that provider in `pi`.

use std::time::Duration;

use serde_json::{Map, Value};

use super::super::own_pi::Catalog;
use super::super::pi_said::PiSaid;

/// The provider a Pi model name is on: what comes before the first `/`
/// (`openrouter/meta/muse-spark-1.3` is on `openrouter`). A name with no `/` names none.
pub fn provider_of(model: &str) -> Option<String> {
    let (provider, _) = model.split_once('/')?;
    (!provider.is_empty()).then(|| provider.to_owned())
}

/// What Pi makes of a stored key when it uses it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// The key as it is (a `$$` is a `$`, a `$!` a `!`).
    Literal,
    /// A command Pi runs (`!…`).
    Command,
    /// A key with a variable in it (`$NAME`, `${NAME}`), between other characters too.
    Variable,
}

/// Whether `c` may begin a variable's name, as Pi's `ENV_VAR_NAME_PREFIX_RE` has it.
fn begins_name(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

/// Whether `name` is a whole variable's name, as Pi's `ENV_VAR_NAME_RE` has it.
fn is_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(begins_name) && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `key`'s shape, read with Pi's own rule (`parseConfigValueReference` and
/// `parseConfigValueTemplate`, Pi 1.7.0).
pub fn shape(key: &str) -> Shape {
    if key.starts_with('!') {
        return Shape::Command;
    }
    let chars: Vec<char> = key.chars().collect();
    let mut at = 0;
    while at < chars.len() {
        if chars[at] != '$' {
            at += 1;
            continue;
        }
        match chars.get(at + 1) {
            Some('$' | '!') => at += 2,
            Some('{') => {
                let rest: String = chars[at + 2..].iter().collect();
                match rest.find('}') {
                    Some(end) if is_name(&rest[..end]) => return Shape::Variable,
                    Some(end) => at += 2 + rest[..end].chars().count() + 1,
                    None => at += 1,
                }
            }
            Some(&c) if begins_name(c) => return Shape::Variable,
            _ => at += 1,
        }
    }
    Shape::Literal
}

/// When the OAuth `entry` ends: its `expires`, milliseconds since the epoch.
fn expires(entry: &Value) -> Option<i64> {
    entry["expires"]
        .as_i64()
        // Pi writes a number, which JSON may have given as a float.
        .or_else(|| entry["expires"].as_f64().map(|expires| expires as i64))
}

/// The seed: of `text`, the account's `auth.json`, the entry of `provider` with the table's fields
/// alone, for a run that needs it to last `left` from `now` (milliseconds since the epoch). Why
/// not, in a fixed sentence: the providers named are only those of `catalog`.
pub fn seed(
    text: &str,
    provider: &str,
    now: i64,
    left: Duration,
    catalog: &Catalog,
) -> std::result::Result<Value, PiSaid> {
    let held: Value = serde_json::from_str(text).map_err(|_| PiSaid::LoginShape)?;
    let held = held.as_object().ok_or(PiSaid::LoginShape)?;
    let Some(entry) = held.get(provider) else {
        let mut providers: Vec<&'static str> = held
            .keys()
            .filter_map(|name| catalog.provider(name))
            .collect();
        providers.sort_unstable();
        return Err(PiSaid::NoLogin {
            others: held.len() - providers.len(),
            providers,
        });
    };
    let text_of = |name: &str| {
        entry[name]
            .as_str()
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };
    let mut copied = Map::new();
    match entry["type"].as_str() {
        Some("api_key") => {
            let key = text_of("key").ok_or(PiSaid::LoginShape)?;
            match shape(&key) {
                Shape::Literal => {}
                Shape::Command => return Err(PiSaid::KeyIsCommand),
                Shape::Variable => return Err(PiSaid::KeyHoldsVariable),
            }
            copied.insert("type".to_owned(), Value::from("api_key"));
            copied.insert("key".to_owned(), Value::from(key));
        }
        Some("oauth") => {
            let access = text_of("access").ok_or(PiSaid::LoginShape)?;
            let ends = expires(entry).ok_or(PiSaid::LoginShape)?;
            let remaining = Duration::from_millis(u64::try_from(ends - now).unwrap_or(0));
            if remaining < left {
                return Err(PiSaid::Short {
                    provider: catalog
                        .provider(provider)
                        .ok_or(PiSaid::ModelNotInCatalog)?,
                    left: remaining,
                    needs: left,
                });
            }
            copied.insert("type".to_owned(), Value::from("oauth"));
            copied.insert("access".to_owned(), Value::from(access));
            copied.insert("expires".to_owned(), entry["expires"].clone());
        }
        _ => return Err(PiSaid::LoginShape),
    }
    let mut seed = Map::new();
    seed.insert(provider.to_owned(), Value::Object(copied));
    Ok(Value::Object(seed))
}

#[cfg(test)]
mod tests;
