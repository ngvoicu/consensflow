//! Live: what each harness lists of its models (CHF-03), read as the daemon reads it
//! ([`Adapter::models`](cf_harness::contract::Adapter::models), through `harness-ask`), with
//! no model turn. It is opt-in (`cargo xtask live models`, `npm run live:models`): it needs
//! each harness named installed and logged in, and is no part of `check` or of CI. It spends
//! no quota: Claude's `initialize`, Codex's `model/list`, Pi's `get_available_models` and
//! `devin models list` run no turn.
//!
//! Each read runs on the home the kit gives every live window of the harness
//! ([`machine::installed`]: Claude Code on a config folder of the run's own, Codex, Pi and
//! Devin on a home of the run's own, each with a copy of the login), never the owner's, and
//! the owner's setup and login are looked at after it as a rig's end looks: a read that
//! changed one, or rotated a login, is a failure.
//!
//! It checks, for each harness, that the list is the account's (not stale), names models
//! with a label, a contributor model only with its warning and never as the default, and
//! a default where the list has a model that is neither. The run says ids and counts,
//! never a login.
//!
//! ```text
//! cargo xtask live models                 every harness installed
//! cargo xtask live models claude devin    some
//! ```

use std::path::Path;

use cf_e2e::live::machine::Installed;
use cf_e2e::live::report::{self, Check};
use cf_e2e::live::{self, ask, machine, Harness, Log};
use cf_e2e::process::own_var;
use cf_e2e::{Error, Result};
use serde_json::{json, Value};

/// The harnesses this ConsensFlow reads the models of.
const READ: [Harness; 4] = [Harness::Claude, Harness::Codex, Harness::Pi, Harness::Devin];

/// The harnesses the run names, every one read where it names none.
fn named() -> Result<Vec<Harness>> {
    let words = live::list("harness");
    if words.is_empty() {
        return Ok(READ.to_vec());
    }
    words
        .iter()
        .map(|word| {
            Harness::from_name(word)
                .filter(|harness| READ.contains(harness))
                .ok_or_else(|| {
                    Error::Daemon(format!("no harness whose models are read is called {word}"))
                })
        })
        .collect()
}

/// What `harness` is read with: the run's search path and shell, ConsensFlow's home in
/// `scratch`, and the variables of the home the kit gives the harness's windows.
fn env(installed: &Installed, scratch: &Path) -> Result<Value> {
    Ok(env_with(&own_var, installed.home_vars()?, scratch))
}

/// [`env`], where the machine's variables are `lookup`'s and the home's are `home`.
fn env_with(
    lookup: &dyn Fn(&str) -> Option<String>,
    home: Vec<(String, String)>,
    scratch: &Path,
) -> Value {
    let mut vars = serde_json::Map::new();
    // `SystemRoot` and the system's other variables, which Codex on Windows needs to give a fresh
    // list and a default (T-1937); a machine without them has none to give.
    for name in [
        "PATH",
        "USER",
        "LANG",
        "TMPDIR",
        "SHELL",
        "SystemRoot",
        "WINDIR",
        "ComSpec",
        "PATHEXT",
    ] {
        if let Some(value) = lookup(name) {
            vars.insert(name.to_owned(), Value::String(value));
        }
    }
    vars.insert(
        "CONSENSFLOW_HOME".to_owned(),
        json!(scratch.join("consensflow")),
    );
    // A home of the run's own for every variable a program finds one by, then what the harness's
    // plan says over it: a plan that names only its own folder (Codex's `CODEX_HOME`) leaves the
    // read with no `HOME` of the caller's (K3 review T-1978, 2).
    for (name, value) in cf_e2e::standin_process::home_vars(&scratch.join("home")) {
        vars.insert(name.to_owned(), json!(value));
    }
    for (name, value) in home {
        vars.insert(name, Value::String(value));
    }
    Value::Object(vars)
}

/// The state of a list (`freshness.state`) from a closed list: the product's two words, or that
/// it is none of them; never a word as it came (K4 section 6).
fn state_of(freshness: &Value) -> &'static str {
    match freshness["state"].as_str() {
        Some("fresh") => "fresh",
        Some("stale") => "stale",
        _ => "a state the kit does not know",
    }
}

/// What one harness's list came to.
fn checks_of(harness: Harness, listed: &Value, log: &Log) -> Vec<Check> {
    let who = harness.name();
    let listing = &listed["listing"];
    let models = listing["models"].as_array().cloned().unwrap_or_default();
    let freshness = &listing["freshness"];
    let ids: Vec<String> = models
        .iter()
        .map(|model| match model["provider"].as_str() {
            Some(provider) => format!("{provider}/{}", live::text(&model["id"])),
            None => live::text(&model["id"]),
        })
        .collect();
    if harness == Harness::Pi {
        // K4 section 6: of Pi's list, a count, its state, and the names the pinned Pi's own
        // catalog has; never the daemon's reason or a name the catalog does not have.
        let catalog = &cf_e2e::live::own_pi::pin().catalog;
        let shown = |id: &str| {
            catalog
                .model(id)
                .map_or("a model not in Pi's own catalog".to_owned(), |_| {
                    id.to_owned()
                })
        };
        log.say(format!(
            "{who}: {} models, freshness {}, default {}; first: {}",
            ids.len(),
            state_of(freshness),
            listed["default"].as_str().map_or("none".to_owned(), shown),
            ids.iter()
                .take(6)
                .map(|id| shown(id))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    } else {
        log.say(format!(
            "{who}: {} models by {}, freshness {}, default {}; first: {}",
            ids.len(),
            live::text(&listing["how"]),
            freshness,
            listed["default"],
            ids.iter().take(6).cloned().collect::<Vec<_>>().join(", ")
        ));
    }
    let contributors: Vec<&String> = models
        .iter()
        .zip(&ids)
        .filter(|(model, _)| model["contributor"] == true)
        .map(|(_, id)| id)
        .collect();
    let warned = contributors
        .iter()
        .all(|id| listed["warnings"].get(id.as_str()).is_some());
    let default = listed["default"].as_str();
    let usable = models
        .iter()
        .any(|model| model["contributor"] != true && model["disabled"] != true);
    vec![
        Check::new(
            who,
            "lists models",
            !models.is_empty(),
            format!("{} models", ids.len()),
        ),
        Check::new(
            who,
            "the account's list, not stale",
            freshness["state"] == "fresh",
            if harness == Harness::Pi {
                state_of(freshness).to_owned()
            } else {
                format!("{freshness}")
            },
        ),
        Check::new(
            who,
            "every model has a label",
            models
                .iter()
                .all(|model| !live::text(&model["label"]).is_empty()),
            String::new(),
        ),
        Check::new(
            who,
            "a contributor model has its warning",
            warned,
            format!("{} contributor models", contributors.len()),
        ),
        Check::new(
            who,
            "a default where one can be, never a contributor model",
            default.is_some() == usable
                && default.is_none_or(|id| !contributors.iter().any(|c| *c == id)),
            if harness == Harness::Pi {
                format!(
                    "default {}",
                    default
                        .and_then(|id| cf_e2e::live::own_pi::pin().catalog.model(id))
                        .map_or("none of Pi's own catalog", |_| default.unwrap_or_default())
                )
            } else {
                format!("default {}", default.unwrap_or("none"))
            },
        ),
    ]
}

#[test]
#[ignore = "opt-in: reads each harness's model list as the daemon does, no model turn; cargo xtask live models (npm run live:models)"]
fn each_harness_lists_its_models_with_no_model_turn_and_no_login_of_the_owner_s_changed() -> Result
{
    // No window runs here, and no model: a `--models` is read for Pi's alone, whose model chooses
    // the login its read runs on (K4 section 3).
    let log = Log::models_read("live models", "it reads what each harness lists")?;
    ask::prepare()?;
    let harnesses = named()?;
    let mut checks = Vec::new();
    for harness in harnesses {
        // A Pi that could not be installed is its check's failure, said in the kit's own sentence,
        // so that the run still ends on what it kept to explain it (K4 section 6).
        let installed = match machine::installed(harness) {
            Ok(installed) => installed,
            Err(failed) if harness == Harness::Pi => {
                checks.push(Check::failed(
                    harness.name(),
                    "lists models",
                    pi_failure(harness, &failed),
                ));
                continue;
            }
            Err(failed) => return Err(failed),
        };
        // The run's Pi reads in its own root, where nothing Pi reads lies above (K4 section 4).
        let place = match installed.own_pi() {
            Some(own) => own.root().folder("models")?,
            None => machine::live_folder("models")?,
        };
        let made =
            cf_e2e::door::made_in(&place, &format!("{}-", harness.name())).map_err(|source| {
                Error::File {
                    action: "make a folder in",
                    path: place.clone(),
                    source,
                }
            })?;
        let scratch = made.hand_on();
        let listed = env(&installed, &scratch).and_then(|env| {
            ask::question(&json!({ "op": "models", "kind": harness.kind(), "env": env }))
        });
        let kept = installed.finish_homes();
        drop(installed);
        let removed = taken_away(&scratch);
        // The run's Pi's folders are no path outside its root to say (K4 section 6).
        log.say(format!(
            "{}: its throwaway{} removed: {}",
            harness.name(),
            if harness == Harness::Pi {
                String::new()
            } else {
                format!(" {}", scratch.display())
            },
            removed
        ));
        checks.push(Check::new(
            harness.name(),
            "the owner's setup and login are as they were after the read",
            kept.is_ok(),
            kept.err().map(|said| said.to_string()).unwrap_or_default(),
        ));
        match listed {
            Ok(listed) => checks.extend(checks_of(harness, &listed, &log)),
            Err(failed) => checks.push(Check::failed(
                harness.name(),
                "lists models",
                pi_failure(harness, &failed),
            )),
        }
    }
    let concluded = report::conclude(&log, "what each harness's list came to", &checks);
    // The last line names where a failed Pi step's words are kept, masked.
    for folder in cf_e2e::live::pi_kept::kept() {
        log.say(cf_e2e::live::pi_kept::line(&folder));
    }
    concluded
}

/// Takes the scratch folder `scratch` away, where it is still there, and says whether it is gone,
/// whoever took it: the run's Pi takes its root, the scratch with it, before this is asked (T-2468).
fn taken_away(scratch: &Path) -> bool {
    cf_e2e::door::Door::of_run().remove_made(scratch);
    matches!(
        cf_e2e::door::reads::symlink_metadata(scratch),
        Err(failed) if failed.kind() == std::io::ErrorKind::NotFound
    )
}

/// What the run says of a read of `harness` that failed with `failed`: for Pi, a refusal of the
/// kit's own is its own fixed sentence, which says which gate stopped the run, and any other
/// failure (what the helper or Pi said) is the fixed sentence of a read that gave no list, never
/// its words (K4 section 6); for the others, what failed.
fn pi_failure(harness: Harness, failed: &Error) -> String {
    match (harness, failed) {
        (Harness::Pi, Error::Pi(said)) => said.to_string(),
        (Harness::Pi, _) => cf_e2e::live::pi_said::PiSaid::ReadFailed {
            pin: cf_e2e::live::own_pi::pin().version.clone(),
        }
        .to_string(),
        _ => failed.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A harness whose plan names only its own folder (Codex's `CODEX_HOME`) is read on the run's
    /// own home for the rest, never the caller's `HOME`, profile, AppData or XDG folders.
    /// T-2468: the run's Pi takes its root, the scratch with it, before the suite takes the
    /// scratch away, and the line said `removed: false` of a folder that was gone.
    #[test]
    fn a_scratch_that_is_gone_already_is_said_as_removed() {
        let root = cf_e2e::door::made("t-").unwrap();
        let scratch = cf_e2e::door::made_in(root.path(), "pi-").unwrap().hand_on();
        assert!(cf_e2e::door::Door::of_run()
            .remove_made(root.path())
            .is_gone());
        assert!(
            taken_away(&scratch),
            "a folder that is gone is said as not removed"
        );
        // One still there is taken, and one the run did not make stays and is said as there.
        let root = cf_e2e::door::made("t-").unwrap();
        let scratch = cf_e2e::door::made_in(root.path(), "pi-").unwrap().hand_on();
        assert!(taken_away(&scratch) && !scratch.exists());
        let not_made = root.path().join("not-made");
        cf_e2e::door::make_dir(&not_made).unwrap();
        assert!(!taken_away(&not_made) && not_made.exists());
    }

    #[test]
    fn a_read_whose_plan_names_only_its_own_folder_has_no_home_of_the_callers() {
        let machine = |name: &str| match name {
            "HOME" | "USERPROFILE" | "APPDATA" | "LOCALAPPDATA" | "XDG_CONFIG_HOME"
            | "HOMEDRIVE" | "HOMEPATH" => Some(format!("/the-callers/{name}")),
            "PATH" => Some("p".to_owned()),
            _ => None,
        };
        let plan = vec![("CODEX_HOME".to_owned(), "/scratch/home/.codex".to_owned())];
        let env = env_with(&machine, plan, Path::new("/scratch"));
        let slashed = |name: &str| env[name].as_str().unwrap_or("").replace('\\', "/");
        assert_eq!(slashed("HOME"), "/scratch/home");
        assert_eq!(slashed("USERPROFILE"), "/scratch/home");
        assert_eq!(slashed("XDG_CONFIG_HOME"), "/scratch/home/.config");
        assert_eq!(slashed("CODEX_HOME"), "/scratch/home/.codex");
        assert!(
            !env.to_string().contains("the-callers"),
            "a variable of the caller's reached the read: {env}"
        );
    }

    /// T-1937: a Windows Codex given no `SystemRoot` gets a stale model list with no default
    /// (0.170.0 and 0.171.0 alike); with it, a fresh one. The read is given the system's own
    /// variables, and the run's home still wins over the machine's.
    #[test]
    fn a_models_read_is_given_the_windows_system_variables_the_machine_has() {
        let machine = |name: &str| match name {
            "SystemRoot" => Some(r"C:\Windows".to_owned()),
            "WINDIR" => Some(r"C:\Windows".to_owned()),
            "ComSpec" => Some(r"C:\Windows\system32\cmd.exe".to_owned()),
            "PATHEXT" => Some(".EXE;.CMD".to_owned()),
            "PATH" => Some("p".to_owned()),
            "HOME" => Some("the-callers-home".to_owned()),
            _ => None,
        };
        let home = vec![("HOME".to_owned(), "the-runs-home".to_owned())];
        let env = env_with(&machine, home, Path::new("/scratch"));
        for name in ["SystemRoot", "WINDIR", "ComSpec", "PATHEXT"] {
            assert!(env[name].is_string(), "{name} was left out: {env}");
        }
        assert_eq!(env["HOME"], "the-runs-home");
        assert!(
            env["TEMP"].is_null(),
            "a variable the machine lacks is not made up"
        );
    }

    /// K4 row 14: the models suite's own lines and checks of a Pi list whose ids and default
    /// Pi's own catalog lacks, and the line of a failed read, hold none of what Pi answered: a
    /// count, a state, and a name only where the pinned catalog has it.
    #[test]
    fn the_suites_pi_lines_say_nothing_pi_answered_that_the_catalog_lacks() {
        let listed = json!({
            "listing": {
                "how": "MARK-how",
                "freshness": { "state": "stale", "why": "sk-MARK-KEY in /Users/MARK/.pi" },
                "models": [
                    { "provider": "MARK-PROVIDER", "id": "MARK-ID", "label": "x" },
                    { "provider": "openai", "id": "gpt-5.6-luna", "label": "y" },
                ],
            },
            "default": "MARK-PROVIDER/MARK-DEFAULT",
            "warnings": {},
        });
        let log = Log::new("live models");
        let (checks, said) = cf_e2e::live::capturing(|| checks_of(Harness::Pi, &listed, &log));
        let table = checks
            .iter()
            .map(|check| format!("{check:?}"))
            .collect::<Vec<_>>()
            .join("\n");
        let all = format!("{}\n{table}", said.join("\n"));
        assert!(!said.is_empty(), "the suite said nothing");
        assert!(
            !all.contains("MARK"),
            "the suite said what Pi answered: {all}"
        );
        assert!(all.contains("openai/gpt-5.6-luna"), "{all}");
        let failed = pi_failure(
            Harness::Pi,
            &Error::Daemon("the helper said sk-MARK".into()),
        );
        assert!(!failed.contains("MARK"), "{failed}");
        let refused = pi_failure(
            Harness::Pi,
            &Error::Pi(cf_e2e::live::pi_said::PiSaid::NoRunsPi),
        );
        assert_eq!(refused, cf_e2e::live::pi_said::PiSaid::NoRunsPi.to_string());
    }

    /// T-2455 finding 8: the state of Pi's list is said from a closed list (fresh, stale, or a
    /// state the kit does not know), in the suite's line and in its check, never as it came.
    #[test]
    fn the_suite_says_pis_list_state_from_a_closed_list() {
        let log = Log::new("live models");
        for (state, said_as) in [
            (json!("fresh"), "fresh"),
            (json!("stale"), "stale"),
            (
                json!("sk-T2459MARKabcdefghij0123-STATE"),
                "a state the kit does not know",
            ),
            (json!({ "MARK": 1 }), "a state the kit does not know"),
            (Value::Null, "a state the kit does not know"),
        ] {
            let listed = json!({
                "listing": {
                    "freshness": { "state": state },
                    "models": [{ "provider": "openai", "id": "gpt-5.6-luna", "label": "y" }],
                },
                "default": "openai/gpt-5.6-luna",
                "warnings": {},
            });
            let (checks, said) = cf_e2e::live::capturing(|| checks_of(Harness::Pi, &listed, &log));
            let table = format!("{checks:?}");
            assert!(
                said[0].contains(&format!(", freshness {said_as}, ")),
                "{state}: {said:?}"
            );
            assert!(
                !said[0].contains("MARK") && !table.contains("MARK"),
                "{said:?} {table}"
            );
        }
    }
}
