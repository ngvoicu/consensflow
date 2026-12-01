// The tests are for the machines the logins are copied on: the Unix ones.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;

use serde_json::json;

use super::*;
use crate::process::Run;
use std::fs;

/// What a login holds that must never be said or kept in a home that is not its owner's.
const ACCESS: &str = "pi-access-0123456789";
const REFRESH: &str = "pi-refresh-9876543210";
const KEY: &str = "sk-or-KEY-abcdefghij";
const OTHER: &str = "other-provider-SECRET-zzzz";
const SENTINEL: &str = "SENTINEL-the-owners-own-0001";
const SECRETS: [&str; 4] = [ACCESS, REFRESH, KEY, OTHER];

const NOW: u64 = 1_800_000_000;

/// `seconds` after the epoch, in milliseconds.
fn at(seconds: u64) -> i64 {
    i64::try_from(seconds * 1000).unwrap()
}

fn hours(hours: u64) -> Duration {
    Duration::from_secs(hours * 3600)
}

/// The expiry, in milliseconds, of a login that lasts `lasting` after `NOW`.
fn ends(lasting: Duration) -> i64 {
    at(NOW + lasting.as_secs())
}

fn oauth(secret: &str, lasting: Duration) -> Value {
    json!({ "type": "oauth", "access": secret, "refresh": format!("r-{secret}"), "expires": ends(lasting) })
}

/// The owner's `auth.json`: a key for `openrouter` and OAuth logins for `openai` (the run's
/// models', lasting `openai`) and `anthropic` (another provider's).
fn auth(openai: Duration) -> String {
    json!({
        "openrouter": { "type": "api_key", "key": KEY },
        "openai": { "type": "oauth", "access": ACCESS, "refresh": REFRESH, "expires": ends(openai) },
        "anthropic": oauth(OTHER, hours(9)),
    })
    .to_string()
}

fn said_anywhere(text: &str) -> bool {
    SECRETS.iter().any(|secret| text.contains(secret))
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

/// Every file below `folder`, relative to it (a link is a file, not followed), sorted.
fn files_below(folder: &Path) -> Vec<String> {
    fn walk(folder: &Path, base: &Path, into: &mut Vec<String>) {
        for entry in fs::read_dir(folder).unwrap().flatten() {
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                walk(&entry.path(), base, into);
            } else {
                into.push(
                    entry
                        .path()
                        .strip_prefix(base)
                        .unwrap()
                        .display()
                        .to_string(),
                );
            }
        }
    }
    let mut found = Vec::new();
    walk(folder, folder, &mut found);
    found.sort();
    found
}

fn write(path: &Path, text: &str) {
    crate::door::make_dir(path.parent().unwrap()).unwrap();
    crate::door::write(path, text).unwrap();
}

/// The owner: a home with the setups of the three harnesses in it, each file holding the
/// sentinel, and the scratch folder their homes are made in.
struct Owner {
    home: crate::door::Made,
    parent: crate::door::Made,
}

impl Owner {
    fn new() -> Self {
        let owner = Self {
            home: crate::door::made("t-").unwrap(),
            parent: crate::door::made("t-").unwrap(),
        };
        let h = owner.home.path();
        for file in [
            ".pi/agent/settings.json",
            ".pi/agent/models.json",
            ".pi/agent/mcp-auth.json",
            ".pi/agent/extensions/ext.js",
            ".codex/config.toml",
            ".codex/history.jsonl",
            ".config/devin/config.json",
            ".config/other-tool/config.json",
            ".local/share/devin/credentials.toml",
            ".local/share/devin/cli/trusted_workspaces.json",
            ".local/share/devin/cli/sessions.db",
            ".local/share/other-tool/auth.json",
            ".config/muse/auth.json",
            ".config/muse/settings.json",
            ".config/muse/trust.json",
            ".local/share/muse/session-index.db",
        ] {
            write(&h.join(file), SENTINEL);
        }
        write(&h.join(".pi/agent/auth.json"), &auth(hours(9)));
        write(&h.join(".codex/auth.json"), &auth(hours(9)));
        write(
            &h.join(".local/share/devin/credentials.toml"),
            "api_key = 'fake'\n",
        );
        owner
    }

    fn path(&self, below: &str) -> PathBuf {
        self.home.path().join(below)
    }

    /// Pi's, on the model `model`, for a run of `run`.
    fn pi(&self, model: &str, run: Duration) -> Isolation {
        let mut made = Isolation::pi(self.home.path(), self.path(".pi/agent"), model, run);
        made.parent = self.parent.path().to_path_buf();
        made
    }

    /// What a run on `model` for `run` takes of the owner's Pi folder before the install.
    fn pi_before(&self, model: &str, run: Duration) -> PiBefore {
        Isolation::pi_before_on(
            self.home.path(),
            self.path(".pi/agent"),
            &[model.to_owned()],
            run,
        )
        .unwrap()
    }

    /// Pi's home given what was taken `before` the install, on `model` for `run`.
    fn pi_seen(&self, before: PiBefore, model: &str, run: Duration) -> Isolation {
        let mut made = Isolation::pi_seen(
            self.home.path(),
            self.path(".pi/agent"),
            before,
            &[model.to_owned()],
            run,
        );
        made.parent = self.parent.path().to_path_buf();
        made
    }

    /// Pi's, on the models `models`, for a run of `run`.
    fn pi_on(&self, models: &[&str], run: Duration) -> Isolation {
        let models: Vec<String> = models.iter().map(|model| (*model).to_owned()).collect();
        let mut made = Isolation::pi_on(self.home.path(), self.path(".pi/agent"), &models, run);
        made.parent = self.parent.path().to_path_buf();
        made
    }

    fn codex(&self) -> Isolation {
        let mut made = Isolation::codex(self.home.path(), self.path(".codex"));
        made.parent = self.parent.path().to_path_buf();
        made
    }

    fn muse(&self) -> Isolation {
        let mut made = Isolation::muse(
            self.home.path(),
            self.path(".config"),
            self.path(".local/share"),
        );
        made.parent = self.parent.path().to_path_buf();
        made
    }

    fn devin(&self) -> Isolation {
        let mut made = Isolation::devin(
            self.home.path(),
            self.path(".config"),
            self.path(".local/share"),
        );
        made.parent = self.parent.path().to_path_buf();
        made
    }

    /// What is in the temporary folder the homes are made in.
    fn made(&self) -> usize {
        fs::read_dir(self.parent.path()).unwrap().count()
    }
}

// ---------------------------------------------------------------------- Pi's login

#[test]
fn codex_copy_loads_the_0_169_token_shape_without_a_refresh_token() {
    // Codex 0.169.0's AuthDotJson and TokenData deserialize these fields:
    // https://github.com/openai/codex/blob/rust-v0.169.0/codex-rs/login/src/auth/storage.rs#L51-L64
    // https://github.com/openai/codex/blob/rust-v0.169.0/codex-rs/login/src/token_data.rs#L10-L33
    // get_token_data also requires last_refresh to be present:
    // https://github.com/openai/codex/blob/rust-v0.169.0/codex-rs/login/src/auth/manager.rs#L656-L667
    #[derive(serde::Deserialize)]
    struct TokenData {
        id_token: String,
        access_token: String,
        refresh_token: String,
        account_id: Option<String>,
    }
    #[derive(serde::Deserialize)]
    struct AuthDotJson {
        tokens: TokenData,
        last_refresh: String,
    }

    let owner = Owner::new();
    write(
        &owner.path(".codex/auth.json"),
        &json!({
            "OPENAI_API_KEY": null,
            "tokens": {
                // Three nonempty JWT parts, with a base64url-encoded empty JSON payload.
                "id_token": "a.e30.a",
                "access_token": ACCESS,
                "refresh_token": REFRESH,
                "account_id": "fabricated-account",
                "nested": [{"another_Refresh_token": REFRESH}]
            },
            "last_refresh": "2020-01-01T00:00:00Z"
        })
        .to_string(),
    );
    let isolation = owner.codex();
    let home = isolation.made_at(at(NOW)).unwrap();
    let text = fs::read_to_string(home.join("codex/auth.json")).unwrap();
    assert!(
        !text.contains(REFRESH),
        "the input refresh token was copied"
    );
    let copy: AuthDotJson = serde_json::from_str(&text)
        .unwrap_or_else(|error| panic!("Codex's required fields did not parse: {error}"));
    assert_eq!(copy.tokens.id_token, "a.e30.a");
    assert_eq!(copy.tokens.access_token, ACCESS);
    assert_eq!(
        copy.tokens.refresh_token, "",
        "the placeholder must not be a token"
    );
    assert_eq!(
        copy.tokens.account_id.as_deref(),
        Some("fabricated-account")
    );
    let last_refresh: jiff::Timestamp = copy.last_refresh.parse().unwrap();
    assert_eq!(last_refresh.as_millisecond(), at(NOW));
}

#[test]
fn codex_api_key_copy_adds_no_token_fields_and_invalid_tokens_are_refused() {
    let copy = super::super::login::codex_copy(
        &json!({"OPENAI_API_KEY": "fake-api-key", "refresh_key": REFRESH}).to_string(),
        at(NOW),
    )
    .unwrap();
    let copy: Value = serde_json::from_str(&copy).unwrap();
    assert_eq!(copy["OPENAI_API_KEY"], "fake-api-key");
    assert!(copy.get("tokens").is_none());
    assert!(copy.get("last_refresh").is_none());
    assert!(!copy.to_string().contains(REFRESH));
    assert!(super::super::login::codex_copy(r#"{"tokens": 3}"#, at(NOW)).is_err());
}

#[test]
fn codex_login_copy_has_no_refresh_keys_at_any_depth() {
    let owner = Owner::new();
    let isolation = owner.codex();
    let home = isolation.made_at(at(NOW)).unwrap();
    let copied: Value =
        serde_json::from_slice(&fs::read(home.join("codex/auth.json")).unwrap()).unwrap();
    assert!(
        copied["openai"].get("refresh").is_none(),
        "refresh key was copied"
    );
    assert_eq!(copied["openai"]["access"], ACCESS);
}

/// K3 review T-1978, 2: a program of Codex started outside a rig is given the run's own folder
/// for the rest of what it finds a home by, not the caller's: Codex's plan names `CODEX_HOME`
/// alone.
#[test]
fn a_standalone_codex_is_given_a_profile_of_the_runs_own_beside_its_codex_home() {
    let owner = Owner::new();
    let isolation = owner.codex();
    let vars = isolation.standalone_vars().unwrap();
    let get = |name: &str| {
        vars.iter()
            .rev()
            .find(|(given, _)| given == name)
            .map(|(_, value)| value.clone())
    };
    let made = isolation.made_at(at(NOW)).unwrap();
    assert_eq!(
        get("CODEX_HOME"),
        Some(made.join("codex").to_string_lossy().into_owned())
    );
    for name in [
        "HOME",
        "USERPROFILE",
        "XDG_CONFIG_HOME",
        "APPDATA",
        "LOCALAPPDATA",
    ] {
        let value = get(name).unwrap_or_else(|| panic!("{name} is not given: {vars:?}"));
        assert!(
            Path::new(&value).starts_with(&made),
            "{name} is {value}, outside the run's home {}",
            made.display()
        );
    }
    assert!(vars
        .iter()
        .all(|(_, value)| !value.starts_with(owner.home.path().to_string_lossy().as_ref())));
}

/// The same through the install a case asks (`home_outside_a_rig`, `home_vars`): the profile is
/// the run's own, not the caller's, beside Codex's folder.
#[test]
fn an_install_started_outside_a_rig_is_given_the_runs_profile_by_both_its_readers() {
    let owner = Owner::new();
    let install = crate::live::machine::Installed::at(
        Harness::Codex,
        "/codex/bin/codex",
        owner.home.path().join(".codex"),
    )
    .with_isolation(std::sync::Arc::new(owner.codex()));
    for vars in [
        install.home_outside_a_rig().unwrap(),
        install.home_vars().unwrap(),
    ] {
        let home = vars
            .iter()
            .find(|(name, _)| name == "HOME")
            .map(|(_, value)| value.clone())
            .unwrap_or_else(|| panic!("no HOME: {vars:?}"));
        assert!(
            !Path::new(&home).starts_with(owner.home.path()),
            "HOME is the caller's: {home}"
        );
        assert!(vars.iter().any(|(name, _)| name == "CODEX_HOME"));
    }
}

#[test]
fn kit_round3_devin_does_not_carry_git_credentials() {
    let owner = Owner::new();
    write(&owner.path(".config/git/config"), "[user]\nname = owner\n");
    write(
        &owner.path(".config/git/credentials"),
        "fabricated credential",
    );
    let isolation = owner.devin();
    let home = isolation.made_at(at(NOW)).unwrap();
    assert!(
        !home.join("config/git/credentials").exists(),
        "the owner's git credentials were copied"
    );
}

#[test]
fn kit_disclosure_valid_devin_login_is_not_refused() {
    let text = "api_key = 'fake'\n";
    let parsed: std::result::Result<toml::Value, _> = toml::from_str(text);
    assert!(parsed.is_ok(), "fabricated TOML did not parse: {parsed:?}");
    assert!(super::super::login::toml_copy(text, "Devin").is_ok());
    assert!(super::super::login::toml_copy(
        "api_key = 'fake'\n[nested]\nrefreshToken = 'fake'\n",
        "Devin"
    )
    .is_err());
}

#[test]
fn devin_login_with_a_refresh_key_is_never_copied() {
    let owner = Owner::new();
    write(
        &owner.path(".local/share/devin/credentials.toml"),
        "api_key = 'fake'\nrefresh_token = 'fake'\n",
    );
    let isolation = owner.devin();
    match isolation.made_at(at(NOW)) {
        Err(_) => (),
        Ok(home) => {
            let copy = fs::read_to_string(home.join("data/devin/credentials.toml")).unwrap();
            assert!(
                !copy.to_ascii_lowercase().contains("refresh_token"),
                "refresh key was copied"
            );
        }
    }
}

#[test]
fn a_pi_model_is_on_the_provider_before_its_first_slash() {
    assert_eq!(
        pi::provider_of("openrouter/meta/muse-spark-1.3").as_deref(),
        Some("openrouter")
    );
    assert_eq!(
        pi::provider_of("openai-codex/gpt-5.6-luna:high").as_deref(),
        Some("openai-codex")
    );
    // Pi finds the provider of a name with none, which nothing here can.
    assert_eq!(pi::provider_of("gpt-6-luna"), None);
    assert_eq!(pi::provider_of("/gpt-6-luna"), None);
}

#[test]
fn a_pi_run_is_given_a_folder_of_its_own_with_the_login_it_needs_and_nothing_else_of_the_owners() {
    let owner = Owner::new();
    let isolation = owner.pi("openrouter/meta/muse-spark-1.3", Duration::from_secs(3600));
    let home = isolation.made_at(at(NOW)).unwrap();
    // The variable Pi reads its folder by, naming the run's, and the one that keeps Pi from
    // installing at its start.
    let vars = isolation.vars_in(&home);
    assert_eq!(
        vars,
        [
            (
                "PI_CODING_AGENT_DIR".to_owned(),
                home.join("pi/agent").display().to_string()
            ),
            (
                "PI_CODING_AGENT_SESSION_DIR".to_owned(),
                home.join("pi/agent/sessions").display().to_string()
            ),
            ("PI_OFFLINE".to_owned(), "1".to_owned()),
            ("PI_TELEMETRY".to_owned(), "0".to_owned())
        ]
    );
    assert!(!vars[0].1.contains(&owner.home.path().display().to_string()));
    // Only the login: not the settings, the models, the MCP logins, the extensions or the sessions.
    assert_eq!(files_below(&home), ["pi/agent/auth.json"]);
    let copied = fs::read_to_string(home.join("pi/agent/auth.json")).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&copied).unwrap(),
        json!({ "openrouter": { "type": "api_key", "key": KEY } })
    );
    for secret in [ACCESS, REFRESH, OTHER, SENTINEL] {
        assert!(!copied.contains(secret), "{copied}");
    }
    // Readable by the owner alone.
    assert_eq!(mode(&home), 0o700);
    assert_eq!(mode(&home.join("pi/agent/auth.json")), 0o600);
    // The same home is the one asked again, and it goes with the isolation.
    assert_eq!(isolation.made_at(at(NOW)).unwrap(), home);
    drop(isolation);
    assert!(!home.exists());
}

/// Pi installs a package its settings name and it has not got, and updates and downloads at its
/// start (Pi 1.5.0, `dist/core/package-manager.js`: `installMissing` returns before installing
/// when `PI_OFFLINE` is set): every window of the kit's Pi starts with it, so what runs is what
/// the kit copied.
#[test]
fn a_pi_window_of_the_kit_starts_offline() {
    let owner = Owner::new();
    write(&owner.path(".pi/agent/auth.json"), &auth(hours(2)));
    let isolation = owner.pi("openai/gpt-6-luna", hours(1));
    let vars = HarnessHome::vars(&isolation).unwrap();
    assert!(
        vars.iter()
            .any(|(name, value)| name == "PI_OFFLINE" && value == "1"),
        "{vars:?}"
    );
}

#[test]
fn a_login_that_is_too_short_is_refused_before_anything_is_made_and_one_that_fits_the_run_is_not() {
    let owner = Owner::new();
    write(&owner.path(".pi/agent/auth.json"), &auth(hours(2)));
    // An hour's run needs an hour and ten minutes of the `openai` login's two.
    let fits = owner.pi("openai/gpt-6-luna", hours(1));
    assert!(fits.made_at(at(NOW)).is_ok());
    // Two hours' run, and the margin, does not fit it.
    let longer = owner.pi("openai/gpt-6-luna", hours(2));
    let said = longer.made_at(at(NOW)).unwrap_err().to_string();
    assert!(said.contains("has 2 h left"), "{said}");
    assert!(said.contains("the run needs 2 h 10 min"), "{said}");
    assert!(!said_anywhere(&said), "{said}");
    // Only the home that fit is on disk.
    assert_eq!(owner.made(), 1);
}

#[test]
fn a_codex_run_is_given_the_login_alone_and_what_it_configures_goes_in_its_own_home() {
    let owner = Owner::new();
    let isolation = owner.codex();
    let home = isolation.made_at(at(NOW)).unwrap();
    assert_eq!(
        isolation.vars_in(&home),
        [(
            "CODEX_HOME".to_owned(),
            home.join("codex").display().to_string()
        )]
    );
    assert_eq!(files_below(&home), ["codex/auth.json"]);
    let copied: Value =
        serde_json::from_slice(&fs::read(home.join("codex/auth.json")).unwrap()).unwrap();
    let mut expected: Value = serde_json::from_str(&auth(hours(9))).unwrap();
    super::super::login::without_refresh(&mut expected);
    assert_eq!(copied, expected);
    assert_eq!(mode(&home.join("codex/auth.json")), 0o600);
    // A check that configures Codex writes in the run's home; the owner's config is as it was.
    isolation
        .write("CODEX_HOME", "config.toml", "[mcp_servers.x]\n")
        .unwrap();
    isolation
        .write("CODEX_HOME", "skills/s/SKILL.md", "skill")
        .unwrap();
    let said = isolation
        .write("XDG_CONFIG_HOME", "x", "y")
        .unwrap_err()
        .to_string();
    assert!(
        said.contains("windows run on no home for XDG_CONFIG_HOME"),
        "{said}"
    );
    assert!(home.join("codex/config.toml").is_file());
    assert_eq!(
        fs::read_to_string(owner.path(".codex/config.toml")).unwrap(),
        SENTINEL
    );
    assert!(isolation.finish().is_ok());
}

#[test]
fn a_pi_run_is_set_in_its_own_folder_and_the_owners_pi_settings_and_the_one_a_caller_names_are_as_they_were(
) {
    // `live compaction-screens`: Pi is told to keep one token (`settings.json`). It used to be a
    // flag naming a Pi folder; no flag names one now, and the settings go in the folder the kit
    // made for the run, whatever the owner's shell or a caller's folder holds.
    let owner = Owner::new();
    let caller = crate::door::made("t-").unwrap();
    let callers = caller.path().join("agent");
    write(&callers.join("settings.json"), "{\"theirs\":true}");
    write(&callers.join("sessions/a.jsonl"), "a session of theirs");
    let before = (
        fs::read(callers.join("settings.json")).unwrap(),
        fs::read(callers.join("sessions/a.jsonl")).unwrap(),
        fs::read(owner.path(".pi/agent/settings.json")).unwrap(),
    );
    let isolation = owner.pi("openrouter/x", hours(1));
    let home = isolation.made_at(at(NOW)).unwrap();
    let settings = "{\"compaction\":{\"keepRecentTokens\":1}}\n";
    isolation
        .write("PI_CODING_AGENT_DIR", "settings.json", settings)
        .unwrap();
    let vars = isolation.vars_in(&home);
    let folder = vars
        .iter()
        .find(|(name, _)| name == "PI_CODING_AGENT_DIR")
        .map(|(_, folder)| PathBuf::from(folder))
        .unwrap();
    assert!(folder.starts_with(&home), "{folder:?} is not in {home:?}");
    assert_eq!(
        fs::read_to_string(folder.join("settings.json")).unwrap(),
        settings
    );
    assert_eq!(
        before,
        (
            fs::read(callers.join("settings.json")).unwrap(),
            fs::read(callers.join("sessions/a.jsonl")).unwrap(),
            fs::read(owner.path(".pi/agent/settings.json")).unwrap(),
        ),
        "a file of the owner's or a caller's was written"
    );
    assert!(isolation.finish().is_ok());
    crate::door::again_under_audit("live::isolation::tests::a_pi_run_is_set_in_its_own_folder_and_the_owners_pi_settings_and_the_one_a_caller_names_are_as_they_were").unwrap();
}

#[cfg(unix)]
#[test]
fn a_home_made_in_a_folder_reached_through_a_link_is_named_through_the_link() {
    // `live linked-folder`'s leg A (T-1038): the folders a Devin window is given are spelled
    // as the folder the home is made in spells them, a Mac's `/var/folders/…` kept so, not
    // resolved to `/private/var/folders/…`.
    let owner = Owner::new();
    let linked = owner.home.path().join("linked-temp");
    crate::door::symlink(owner.parent.path(), &linked).unwrap();
    let isolation = owner.devin().made_in(&linked);
    let home = isolation.made_at(at(NOW)).unwrap();
    assert!(home.starts_with(&linked), "{}", home.display());
    for (name, value) in isolation.vars_in(&home) {
        assert!(Path::new(&value).starts_with(&linked), "{name}: {value}");
        if name == "GIT_CONFIG_GLOBAL" {
            assert_eq!(Path::new(&value), home.join("config/git/config"));
            continue;
        }
        assert_eq!(
            fs::canonicalize(&value)
                .unwrap()
                .parent()
                .unwrap()
                .parent()
                .unwrap(),
            fs::canonicalize(owner.parent.path()).unwrap(),
            "{name}: the same folder as the one it links to"
        );
    }
    assert_eq!(owner.made(), 1);
}

#[test]
fn a_devin_run_is_given_the_four_xdg_folders_with_its_login_and_none_of_the_other_programs_ones() {
    let owner = Owner::new();
    let isolation = owner.devin();
    let home = isolation.made_at(at(NOW)).unwrap();
    let vars = isolation.vars_in(&home);
    let names: Vec<&str> = vars.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_STATE_HOME",
            "XDG_CACHE_HOME",
            "GIT_CONFIG_GLOBAL"
        ]
    );
    for (name, value) in &vars {
        assert!(
            value.starts_with(&home.display().to_string()),
            "{name}: {value}"
        );
    }
    // Devin's login and config; its sessions, logs and trusted folders are not copied.
    assert!(home.join("data/devin/credentials.toml").is_file());
    assert!(home.join("config/devin/config.json").is_file());
    assert!(!home.join("data/devin/cli").exists());
    assert_eq!(mode(&home.join("data/devin/credentials.toml")), 0o600);
    // What other programs keep there is not in the run's (T-1373): neither linked nor copied.
    for below in ["data/other-tool", "config/other-tool"] {
        assert!(fs::symlink_metadata(home.join(below)).is_err(), "{below}");
    }
    write(
        &home.join("data/devin/cli/sessions.db"),
        "the run's session",
    );
    write(
        &home.join("cache/devin/telemetry_state.json"),
        "the run's cache",
    );
    assert_eq!(
        fs::read_to_string(owner.path(".local/share/devin/cli/sessions.db")).unwrap(),
        SENTINEL
    );
    assert!(
        isolation.finish().is_ok(),
        "the run wrote in its own folders only"
    );
    // Dropping the home takes none of the owner's.
    drop(isolation);
    assert!(owner.path(".local/share/other-tool/auth.json").is_file());
}

/// A link in the run's XDG folders to a folder of the owner's is a way for any program of the rig
/// to write there: the owner's `~/.local/share/claude` (Claude Code's versions, which its updater
/// writes) was the run's `$XDG_DATA_HOME/claude` in a rig that seated Devin and Claude (T-1373).
/// A Devin home holds no link, and none of the owner's but Devin's own login and config and a
/// generated git config, which a window's git reads by `GIT_CONFIG_GLOBAL`.
#[cfg(unix)]
#[test]
fn a_devin_home_holds_no_link_to_the_owners_folders_and_has_its_own_git_config() {
    let owner = Owner::new();
    write(
        &owner.path(".local/share/claude/versions/2.1.321"),
        "the owner's Claude Code",
    );
    write(
        &owner.path(".config/git/config"),
        "[user]\n\tname = the owner\n",
    );
    let isolation = owner.devin();
    let home = isolation.made_at(at(NOW)).unwrap();
    let mut links = Vec::new();
    let mut folders = vec![home.clone()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).unwrap().flatten() {
            let kind = entry.file_type().unwrap();
            if kind.is_symlink() {
                links.push(entry.path());
            } else if kind.is_dir() {
                folders.push(entry.path());
            }
        }
    }
    assert_eq!(links, Vec::<PathBuf>::new(), "links to the owner's folders");
    assert!(fs::symlink_metadata(home.join("data/claude")).is_err());
    let git = home.join("config/git/config");
    assert!(fs::symlink_metadata(&git).unwrap().is_file());
    assert_eq!(
        fs::read_to_string(&git).unwrap(),
        "[user]\n\tname = ConsensFlow Live\n\temail = live@consensflow.invalid\n"
    );
}

/// T-1081: Devin's home moves the XDG folders, and Muse keeps its settings and sessions below
/// them too. A home that reached the owner's Muse through a link put the owner's sessions where
/// the daemon looks for a rig's Muse window's, and the owner's settings where it reads a
/// launch's hooks: the folders of the harnesses on the XDG layout are reached by no home.
#[test]
fn a_devin_home_reaches_none_of_the_owners_muse() {
    let owner = Owner::new();
    write(&owner.path(".config/muse/settings.json"), SENTINEL);
    write(&owner.path(".local/share/muse/session-index.db"), SENTINEL);
    let isolation = owner.devin();
    let home = isolation.made_at(at(NOW)).unwrap();
    for below in ["config/muse", "data/muse"] {
        assert!(
            fs::symlink_metadata(home.join(below)).is_err(),
            "{below} is in the run's home"
        );
    }
}

#[test]
fn the_variables_of_a_home_name_none_of_the_owners_folders() {
    let owner = Owner::new();
    for isolation in [
        owner.pi("openrouter/x", hours(1)),
        owner.codex(),
        owner.devin(),
    ] {
        let home = isolation.made_at(at(NOW)).unwrap();
        for (name, value) in isolation.vars_in(&home) {
            assert!(
                !value.starts_with(&owner.home.path().display().to_string()),
                "{name} is {value}"
            );
        }
    }
}

// ----------------------------------------------------------- the owner's, untouched

/// The owner's files that each harness's run is held not to change.
fn watched(owner: &Owner, which: &str) -> Vec<PathBuf> {
    let below: &[&str] = match which {
        "pi" => &[
            ".pi/agent/auth.json",
            ".pi/agent/settings.json",
            ".pi/agent/models.json",
            ".pi/agent/mcp-auth.json",
        ],
        "codex" => &[".codex/auth.json", ".codex/config.toml"],
        "muse" => &[
            ".config/muse/auth.json",
            ".config/muse/settings.json",
            ".config/muse/trust.json",
            ".local/share/muse/session-index.db",
        ],
        _ => &[
            ".local/share/devin/credentials.toml",
            ".config/devin/config.json",
            ".local/share/devin/cli/trusted_workspaces.json",
        ],
    };
    below.iter().map(|file| owner.path(file)).collect()
}

fn isolation_of(owner: &Owner, which: &str) -> Isolation {
    match which {
        "pi" => owner.pi("openrouter/x", hours(1)),
        "codex" => owner.codex(),
        "muse" => owner.muse(),
        _ => owner.devin(),
    }
}

/// What a Pi run calls a watched file of the owner's: its role, never its path (K4 section 6).
fn role_of(owner: &Owner, file: &Path) -> String {
    let below = file.strip_prefix(owner.path(".pi/agent")).unwrap();
    PI_WATCHED
        .iter()
        .find(|(name, _)| Path::new(name) == below)
        .map(|(_, role)| (*role).to_owned())
        .unwrap()
}

#[test]
fn a_run_that_changes_a_file_of_the_owners_fails_naming_it_and_saying_none_of_what_it_holds() {
    for which in ["pi", "codex", "devin", "muse"] {
        let owner = Owner::new();
        for file in watched(&owner, which) {
            let isolation = isolation_of(&owner, which);
            isolation.made_at(at(NOW)).unwrap();
            assert!(
                isolation.finish().is_ok(),
                "{which}: nothing happened to the owner's"
            );
            let before = fs::read(&file).unwrap();
            let shown = if which == "pi" {
                role_of(&owner, &file)
            } else {
                format!(
                    "~/{}",
                    file.strip_prefix(owner.home.path()).unwrap().display()
                )
            };
            // The file written (a refresh, a trust table, a setting).
            crate::door::write(&file, format!("{SENTINEL}-written-by-the-run")).unwrap();
            let said = isolation.finish().unwrap_err().to_string();
            assert!(
                said.contains(&format!("{shown} is not as it was")),
                "{which}: {said}"
            );
            if which == "pi" {
                assert!(
                    said.starts_with("pi: THE GUARD FOUND THE OWNER'S PI FOLDER CHANGED DURING THE RUN, by the metadata alone of its files (none read): "),
                    "{said}"
                );
                assert!(
                    said.contains("the owner's own Pi could also have changed it"),
                    "{said}"
                );
                assert!(
                    !said.contains(".pi/agent") && !said.contains('\n'),
                    "{said}"
                );
            } else {
                assert!(
                    said.contains("THE OWNER'S") && said.contains("CHANGED DURING THE RUN"),
                    "{said}"
                );
                assert!(
                    said.contains(
                        "Login files were compared by size, modification time and file identity only"
                    ),
                    "{said}"
                );
                assert!(
                    said.contains("the owner's own") && said.contains("could also have changed it"),
                    "the owner's own harness could have: {said}"
                );
            }
            assert!(!said.contains(SENTINEL) && !said_anywhere(&said), "{said}");
            // The file gone.
            crate::door::remove(&file).unwrap();
            let said = isolation.finish().unwrap_err().to_string();
            assert!(
                said.contains(&format!("{shown} is gone")),
                "{which}: {said}"
            );
            // Restoring bytes restores a content comparison, but a replaced login has
            // a different identity and must still be reported as changed.
            crate::door::write(&file, &before).unwrap();
            if isolation.plan.login_watched.contains(&Owned::from(&file)) {
                assert!(isolation.finish().is_err(), "{which}: {shown} was replaced");
            } else {
                assert!(isolation.finish().is_ok(), "{which}: {shown} is as it was");
            }
        }
    }
}

/// K4 round 3 (T-2455's first decision): the guard reads no file and lists no folder of the
/// owner's Pi folder. With every watched file but the login unreadable and the sessions folder
/// unlistable, a run that touched nothing is said as it was, in one fixed line through the run's
/// captured output; a session written meanwhile, under any name, is seen by the folder's own
/// metadata.
#[test]
fn the_pi_guard_reads_no_file_and_lists_no_folder_of_the_owners_pi_folder() {
    let owner = Owner::new();
    let sessions = owner.path(".pi/agent/sessions");
    write(&sessions.join("--Users-me-Projects-app--/s.jsonl"), "{}");
    let shut: Vec<PathBuf> = ["settings.json", "models.json", "mcp-auth.json", "sessions"]
        .iter()
        .map(|name| owner.path(".pi/agent").join(name))
        .collect();
    let mode_of = |path: &Path, mode: u32| {
        crate::door::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    };
    for path in &shut {
        mode_of(path, 0o000);
    }
    let isolation = owner.pi("openrouter/x", hours(1));
    isolation.made_at(at(NOW)).unwrap();
    let (kept, said) = crate::live::capturing(|| isolation.finish());
    for path in &shut {
        let mode = if path.ends_with("sessions") {
            0o700
        } else {
            0o600
        };
        mode_of(path, mode);
    }
    assert!(kept.is_ok(), "{kept:?}");
    assert_eq!(said, [PI_AS_IT_WAS]);
    // The owner's own Pi, or the run's, writes a session: the folder is not as it was.
    write(&sessions.join("--Users-me-elsewhere--/s.jsonl"), "{}");
    let said = isolation.finish().unwrap_err().to_string();
    assert!(
        said.contains("the sessions folder is not as it was"),
        "{said}"
    );
    assert!(
        !said.contains("elsewhere") && !said.contains(".pi/agent"),
        "{said}"
    );
}

/// K4 round 3: the guard's first look is taken before anything of Pi is installed or started, so a
/// write by the install's own first start of Pi (its version read) is seen; and the owner's login
/// file is opened once in the run, for the seed, which the windows' home is given from memory.
#[test]
fn the_pi_guards_first_look_is_before_the_install_and_the_login_file_is_opened_once() {
    let owner = Owner::new();
    LOGIN_OPENS.with(|opens| opens.set(0));
    let before = owner.pi_before("openrouter/x", hours(1));
    // The install's first start of Pi writes the owner's settings.
    crate::door::write(
        owner.path(".pi/agent/settings.json"),
        "written at the install",
    )
    .unwrap();
    let isolation = owner.pi_seen(before, "openrouter/x", hours(1));
    let home = isolation.made_at(at(NOW)).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(
            &fs::read_to_string(home.join("pi/agent/auth.json")).unwrap()
        )
        .unwrap(),
        json!({ "openrouter": { "type": "api_key", "key": KEY } })
    );
    let said = isolation.finish().unwrap_err().to_string();
    assert!(said.contains("settings.json is not as it was"), "{said}");
    assert_eq!(
        LOGIN_OPENS.with(std::cell::Cell::get),
        1,
        "the login file's opens"
    );
}

/// The guard's line, said once: that the owner's Pi folder was as it was.
const AS_IT_WAS: &str = "pi: the guard found the owner's Pi folder as it was";

/// The lines of `said` the guard's own.
fn guard_lines(said: &[String]) -> Vec<&String> {
    said.iter()
        .filter(|line| {
            line.starts_with("pi: ") && line.to_ascii_lowercase().contains("the guard found")
        })
        .collect()
}

/// T-2462 finding 16: once the guard took its first look, its end look and its line run on every
/// way out. An install that fails at its version read leaves the run before any home of Pi's is
/// made, with the first look alone held.
#[test]
fn a_run_that_ends_before_its_pi_home_is_made_still_says_the_guards_line() {
    let owner = Owner::new();
    let ((), said) = crate::live::capturing(|| {
        let before = owner.pi_before("openrouter/x", hours(1));
        drop(before);
    });
    let lines = guard_lines(&said);
    assert_eq!(lines.len(), 1, "{said:?}");
    assert!(lines[0].starts_with(AS_IT_WAS), "{said:?}");
}

/// T-2462 finding 16: a first look whose seed is refused ends on the guard's line too.
#[test]
fn a_refused_seed_ends_on_the_guards_line() {
    let owner = Owner::new();
    // No login of the run's provider is kept: the one read of the login file refuses.
    crate::door::write(owner.path(".pi/agent/auth.json"), "{}").unwrap();
    let ((), said) = crate::live::capturing(|| {
        assert!(Isolation::pi_before_on(
            owner.home.path(),
            owner.path(".pi/agent"),
            &["openrouter/x".to_owned()],
            hours(1),
        )
        .is_err());
    });
    assert_eq!(guard_lines(&said).len(), 1, "{said:?}");
}

/// T-2466, seen live: a login with no time left is refused at the seed's time check, after the
/// first look and before anything is installed, and that way out ends on the guard's line too.
#[test]
fn a_login_that_has_run_short_ends_on_the_guards_line() {
    let owner = Owner::new();
    let now = jiff::Timestamp::now().as_millisecond();
    crate::door::write(
        owner.path(".pi/agent/auth.json"),
        json!({ "openai": { "type": "oauth", "access": ACCESS, "refresh": REFRESH, "expires": now } })
            .to_string(),
    )
    .unwrap();
    let (refused, said) = crate::live::capturing(|| {
        Isolation::pi_before_on(
            owner.home.path(),
            owner.path(".pi/agent"),
            &["openai/gpt".to_owned()],
            Duration::from_secs(10 * 60),
        )
        .map(|_| ())
        .unwrap_err()
        .to_string()
    });
    assert!(
        refused.contains("Pi's login for openai has 0 min left, and the run needs 20 min"),
        "{refused}"
    );
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0], PI_FOLDER_AS_IT_WAS);
}

/// T-2462 finding 16: a home of the windows' that cannot be made (its folder's place is a file)
/// ends on the guard's line, said once, though no home was made to compare.
#[test]
fn a_windows_home_that_cannot_be_made_ends_on_the_guards_line() {
    let owner = Owner::new();
    let (ended, said) = crate::live::capturing(|| {
        let before = owner.pi_before("openrouter/x", hours(1));
        let mut isolation = owner.pi_seen(before, "openrouter/x", hours(1));
        let in_the_way = owner.parent.path().join("a-file");
        crate::door::write(&in_the_way, "").unwrap();
        isolation.parent = in_the_way;
        assert!(isolation.vars().is_err(), "the home was made");
        let ended = isolation.finish();
        drop(isolation);
        ended
    });
    assert!(ended.is_ok(), "{ended:?}");
    let lines = guard_lines(&said);
    assert_eq!(lines.len(), 1, "{said:?}");
    assert!(lines[0].starts_with(AS_IT_WAS), "{said:?}");
}

/// T-2462 finding 16: a run whose home could not be made still fails on a change the guard finds:
/// [`Isolation::finish`] says it and ends in an error naming it.
#[test]
fn a_change_found_where_no_home_was_made_fails_the_run() {
    let owner = Owner::new();
    let before = owner.pi_before("openrouter/x", hours(1));
    let mut isolation = owner.pi_seen(before, "openrouter/x", hours(1));
    let in_the_way = owner.parent.path().join("a-file");
    crate::door::write(&in_the_way, "").unwrap();
    isolation.parent = in_the_way;
    assert!(isolation.vars().is_err(), "the home was made");
    crate::door::write(owner.path(".pi/agent/settings.json"), "written meanwhile").unwrap();
    let said = isolation.finish().unwrap_err().to_string();
    assert!(said.contains("settings.json is not as it was"), "{said}");
}

/// T-2462 finding 16: a panic between the first look and the run's end says the guard's line as it
/// unwinds, and a change made meanwhile is in it.
#[test]
fn a_panic_after_the_first_look_still_says_what_the_guard_found() {
    let owner = Owner::new();
    let (caught, said) = crate::live::capturing(|| {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _before = owner.pi_before("openrouter/x", hours(1));
            crate::door::write(owner.path(".pi/agent/settings.json"), "written meanwhile").unwrap();
            panic!("a case that panics");
        }))
    });
    assert!(caught.is_err());
    let lines = guard_lines(&said);
    assert_eq!(lines.len(), 1, "{said:?}");
    assert!(
        lines[0].contains("settings.json is not as it was"),
        "{said:?}"
    );
}

/// T-2462 finding 16: a run that ends on [`Isolation::finish`] says the guard's line once: its
/// drop adds none.
#[test]
fn a_finished_pi_home_says_the_guards_line_once() {
    let owner = Owner::new();
    let ((), said) = crate::live::capturing(|| {
        let before = owner.pi_before("openrouter/x", hours(1));
        let isolation = owner.pi_seen(before, "openrouter/x", hours(1));
        isolation.made_at(at(NOW)).unwrap();
        isolation.finish().unwrap();
        drop(isolation);
    });
    assert_eq!(said, [PI_AS_IT_WAS], "{said:?}");
}

/// T-2471 finding 4: the five entries are looked at as entries, so a new dangling link where
/// nothing was is a change.
#[test]
fn a_new_dangling_link_among_the_owners_pi_entries_is_a_change() {
    let owner = Owner::new();
    let models = owner.path(".pi/agent/models.json");
    crate::door::rename(&models, owner.path(".pi/agent/models.taken")).unwrap();
    let before = owner.pi_before("openrouter/x", hours(1));
    crate::door::symlink(owner.path("nowhere"), &models).unwrap();
    let isolation = owner.pi_seen(before, "openrouter/x", hours(1));
    let said = isolation.finish().unwrap_err().to_string();
    assert!(said.contains("models.json was made"), "{said}");
}

/// The run's Pi and its windows' home with the login copy in it, as a case that seats Pi has
/// them: the Pi, the isolation and the copy's path.
fn a_seated_pi(owner: &Owner) -> (crate::live::own_pi::tests::Recording, Isolation, PathBuf) {
    let recording = crate::live::own_pi::tests::Recording::new();
    let before = owner.pi_before("openrouter/x", hours(1));
    let isolation = Isolation::of_own_pi(
        std::sync::Arc::clone(&recording.own),
        owner.home.path(),
        before,
        &["openrouter/x".to_owned()],
        hours(1),
    );
    let home = isolation.made_at(at(NOW)).unwrap();
    let copy = home.join("pi/agent/auth.json");
    assert!(copy.is_file());
    (recording, isolation, copy)
}

fn permit(path: &Path, mode: u32) {
    let _ = crate::door::set_permissions(path, fs::Permissions::from_mode(mode));
}

/// T-2473: the login copy is removed by its path first, whether or not any folder of the run's
/// can be listed: the root and the windows' own home denied listing through teardown.
#[test]
fn a_login_copy_goes_by_its_path_where_no_folder_can_be_listed() {
    let owner = Owner::new();
    let (recording, isolation, copy) = a_seated_pi(&owner);
    let root = recording.own.root().path().to_path_buf();
    let home = copy.ancestors().nth(3).unwrap().to_path_buf();
    // The install's own login too, which the root takes with it.
    let installs = root.join("agent/auth.json");
    crate::door::write(&installs, "{}").unwrap();
    permit(&home, 0o300);
    permit(&root, 0o300);
    drop(isolation);
    drop(recording);
    let there: Vec<&PathBuf> = [&copy, &installs]
        .into_iter()
        .filter(|path| fs::symlink_metadata(path).is_ok())
        .collect();
    permit(&root, 0o700);
    permit(&home, 0o700);
    assert!(there.is_empty(), "still there: {there:?}");
}

/// T-2473: a keep that is refused has removed the login copy by its path first.
#[test]
fn a_refused_keep_has_removed_the_login_copy_by_its_path() {
    let owner = Owner::new();
    let (recording, _isolation, copy) = a_seated_pi(&owner);
    let root = recording.own.root().path().to_path_buf();
    permit(&root, 0o300);
    let kept = recording.own.root().keep_without_logins();
    let there = fs::symlink_metadata(&copy).is_ok();
    permit(&root, 0o700);
    assert_eq!(kept, None);
    assert!(!there, "the login copy is still there: {}", copy.display());
}

/// T-2473: a login copy that cannot be removed fails the run, naming where it still is: the
/// destructor does not swallow it.
#[test]
fn a_login_copy_that_cannot_be_removed_fails_the_run_naming_it() {
    let owner = Owner::new();
    let (_recording, isolation, copy) = a_seated_pi(&owner);
    let agent = copy.parent().unwrap().to_path_buf();
    // No write in its folder: the file cannot be unlinked.
    permit(&agent, 0o500);
    let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(isolation)));
    permit(&agent, 0o700);
    let said = ended
        .expect_err("a copy left behind said nothing")
        .downcast::<String>()
        .map_or_else(|_| String::new(), |said| *said);
    assert!(
        said.contains(&copy.display().to_string()) && said.contains("still holds a login"),
        "{said}"
    );
}

#[test]
fn t1744_codex_guard_names_changed_tables_and_compares_the_runs_config_without_values() {
    let owner = Owner::new();
    let config = owner.path(".codex/config.toml");
    write(
        &config,
        "[removed]\nkey = 'before-secret'\n[unchanged]\nkey = 'old-secret'\n",
    );
    let isolation = owner.codex();
    let home = isolation.made_at(at(NOW)).unwrap();
    isolation
        .write(
            "CODEX_HOME",
            "config.toml",
            "[projects.\"run-folder\"]\ntrust = 'run-secret'\n",
        )
        .unwrap();
    write(
        &config,
        "[projects.\"run-folder\"]\ntrust = 'owner-secret'\n[unchanged]\nkey = 'new-secret'\n",
    );
    let said = isolation.finish().unwrap_err().to_string();
    assert!(
        home.join("codex/config.toml").is_file(),
        "the run's config was removed before comparison"
    );
    assert!(
        said.contains("removed") && said.contains("projects") && said.contains("run-folder"),
        "{said}"
    );
    assert!(
        said.contains("run's") && said.contains("config.toml"),
        "{said}"
    );
    for secret in [
        "before-secret",
        "old-secret",
        "run-secret",
        "owner-secret",
        "new-secret",
    ] {
        assert!(!said.contains(secret), "config value was disclosed");
    }
}

#[test]
fn a_file_the_run_makes_in_the_owners_folder_is_named_too() {
    let owner = Owner::new();
    crate::door::remove(owner.path(".pi/agent/models.json")).unwrap();
    let isolation = owner.pi("openrouter/x", hours(1));
    isolation.made_at(at(NOW)).unwrap();
    write(&owner.path(".pi/agent/models.json"), "{}");
    let said = isolation.finish().unwrap_err().to_string();
    assert!(said.contains("models.json was made"), "{said}");
    assert!(!said.contains(".pi/agent"), "{said}");
}

#[test]
fn a_login_the_run_wrote_again_is_said_and_one_written_the_same_is_not() {
    let owner = Owner::new();
    let isolation = owner.pi("openrouter/x", hours(1));
    let home = isolation.made_at(at(NOW)).unwrap();
    let login = home.join("pi/agent/auth.json");
    // Written again with nothing in it changed (another layout of the same JSON).
    let same: Value = serde_json::from_str(&fs::read_to_string(&login).unwrap()).unwrap();
    crate::door::write(&login, serde_json::to_string_pretty(&same).unwrap()).unwrap();
    assert!(isolation.finish().is_ok());
    // A token refreshed in the run's copy.
    crate::door::write(
        &login,
        json!({ "openrouter": { "type": "api_key", "key": "refreshed-ZZZ" } }).to_string(),
    )
    .unwrap();
    let said = isolation.finish().unwrap_err().to_string();
    assert!(
        said.contains("THE RUN'S PI WROTE ITS COPY OF THE LOGIN AGAIN in its home"),
        "{said}"
    );
    assert!(
        !said.contains("refreshed-ZZZ") && !said_anywhere(&said),
        "{said}"
    );
    // The owner's own was not touched by it.
    crate::door::write(&login, "gone").unwrap();
    assert!(isolation.finish().is_err());
    crate::door::remove(&login).unwrap();
    let said = isolation.finish().unwrap_err().to_string();
    assert!(said.contains("WROTE ITS COPY OF THE LOGIN AGAIN"), "{said}");
}

#[test]
fn a_run_that_left_the_owners_setup_as_it_was_says_which_files_it_checked_by_a_hash_and_none_of_what_they_hold(
) {
    let owner = Owner::new();
    let isolation = owner.codex();
    assert_eq!(isolation.evidence(), None, "no run used it");
    isolation.made_at(at(NOW)).unwrap();
    let said = isolation.evidence().unwrap();
    assert!(
        said.contains("the owner's Codex setup is as it was"),
        "{said}"
    );
    assert!(said.contains("~/.codex/auth.json metadata"), "{said}");
    // Twelve digits of a hash after the config's name: another once it changed.
    let hash = |said: &str| {
        let after = said.split("~/.codex/config.toml ").nth(1).unwrap();
        after.chars().take(12).collect::<String>()
    };
    let before = hash(&said);
    assert!(
        before.chars().all(|digit| digit.is_ascii_hexdigit()),
        "{said}"
    );
    crate::door::write(owner.path(".codex/config.toml"), "changed").unwrap();
    assert_ne!(hash(&isolation.evidence().unwrap()), before);
    for secret in [ACCESS, REFRESH, KEY, OTHER, SENTINEL] {
        assert!(!said.contains(secret), "{said}");
    }
    // Pi's is the one fixed line, which names no file's path and no hash.
    let pi = owner.pi("openrouter/x", hours(1));
    pi.made_at(at(NOW)).unwrap();
    assert_eq!(pi.evidence().as_deref(), Some(PI_AS_IT_WAS));
}

#[test]
fn a_home_never_made_has_nothing_to_say_and_the_words_never_hold_a_login() {
    let owner = Owner::new();
    let unmade = owner.codex();
    assert!(unmade.finish().is_ok(), "no run used it");
    assert_eq!(owner.made(), 0);
    let made = owner.pi("openrouter/x", hours(1));
    made.made_at(at(NOW)).unwrap();
    let debug = format!("{made:?}");
    assert!(
        debug.contains("Isolation") && debug.contains("Pi"),
        "{debug}"
    );
    assert!(
        !said_anywhere(&debug) && !debug.contains(SENTINEL),
        "{debug}"
    );
}

#[test]
fn a_home_a_killed_run_left_is_left_by_the_next_that_is_made_and_no_run_takes_it() {
    let owner = Owner::new();
    // A process id nothing has: a child that ended and was waited for.
    let mut child = Run::new("/usr/bin/true").spawn().unwrap();
    let gone = child.id();
    child.wait(Duration::from_secs(10)).unwrap();
    let left = owner.parent.path().join(format!("{PREFIX}{gone}-abc123"));
    write(&left.join("pi/agent/auth.json"), "{}");
    let running = owner
        .parent
        .path()
        .join(format!("{PREFIX}{}-xyz789", std::process::id()));
    write(&running.join("codex/auth.json"), "{}");
    owner.codex().made_at(at(NOW)).unwrap();
    // A home that looks left may be a person's to look at: a start takes none (T-1592), and
    // `live sweep` lists it.
    assert!(
        left.join("pi/agent/auth.json").is_file(),
        "the home of a run that is gone is left where it is"
    );
    assert!(running.exists(), "a process that is there keeps its own");
}

#[test]
fn a_harness_with_no_home_of_its_own_to_make_has_none() {
    let home = Path::new("/home/me");
    assert!(
        Isolation::of_machine_lasting(Harness::Claude, home, hours(1))
            .unwrap()
            .is_none()
    );
    for harness in [Harness::Codex, Harness::Devin] {
        assert!(
            Isolation::of_machine_lasting(harness, home, hours(1))
                .unwrap()
                .is_some(),
            "{harness:?}"
        );
    }
}

/// Every harness the kit can launch runs on a home of the run's own, or is named here with why
/// it has none. T-724's test named the harnesses of its day, and `of_machine_lasting` took any
/// other for one with no home, in silence: Muse Code, which came after, ran the live pacing run's
/// chief on the owner's own `~/.config/muse` and `~/.local/share/muse` (T-946).
#[test]
fn every_harness_the_kit_can_launch_has_a_home_of_the_runs_own_or_a_reason_it_has_none() {
    let home = Path::new("/home/me");
    // Claude Code's config folder is the kit's copy of the login (`super::login`).
    let elsewhere = [Harness::Claude];
    for harness in Harness::ALL {
        if harness == Harness::Pi {
            // Pi's home needs the run's model, which this test does not ask.
            continue;
        }
        let made = Isolation::of_machine_lasting(harness, home, hours(1)).unwrap();
        assert_eq!(made.is_some(), !elsewhere.contains(&harness), "{harness:?}");
    }
}

use super::super::PLANNED;

#[test]
fn a_login_must_last_the_cases_planned_length_and_the_margin_whatever_the_harness() {
    assert_eq!(lasting(PLANNED), Duration::from_secs(20 * 60));
    assert_eq!(lasting(hours(1)), Duration::from_secs(70 * 60));
    assert_eq!(
        lasting(Duration::from_secs(90 * 60)),
        Duration::from_secs(100 * 60)
    );
}

/// K4 section 3: the seed is of one provider: a run whose Pi models are on two, or on one Pi's
/// own catalog does not have, is refused before anything is made, in fixed words.
#[test]
fn a_pi_run_on_two_providers_or_one_not_in_the_catalog_is_refused_before_anything_is_made() {
    let owner = Owner::new();
    write(&owner.path(".pi/agent/auth.json"), &auth(hours(2)));
    let two = owner.pi_on(
        &["openrouter/meta/muse-spark-1.3", "openai/gpt-6-luna"],
        hours(1),
    );
    assert_eq!(
        two.made_at(at(NOW)).unwrap_err().to_string(),
        PiSaid::OneProvider.to_string()
    );
    let stranger = owner.pi("someones-own/model", hours(1));
    let said = stranger.made_at(at(NOW)).unwrap_err().to_string();
    assert_eq!(said, PiSaid::ModelNotInCatalog.to_string());
    assert!(!said.contains("someones-own"), "{said}");
}

/// K4 row 8: a login that runs short is refused in the fixed words, on any machine (the kit renews
/// no Pi login, on a marked test machine either): no Pi starts, no home is made, and a `commands`
/// file a start of Pi's migrations would move is where it was.
#[test]
fn a_short_pi_login_is_refused_in_the_fixed_words_and_no_pi_starts() {
    let owner = Owner::new();
    write(
        &owner.path(".pi/agent/auth.json"),
        &auth_ending(ends(Duration::from_secs(30 * 60)), ACCESS),
    );
    let legacy = owner.path(".pi/agent/commands/legacy.md");
    write(&legacy, "a prompt a migration would move");
    let log = owner.path("pi-started.log");
    let pi = owner.path(".local/bin/pi");
    write(
        &pi,
        &format!("#!/bin/sh\necho started >> '{}'\n", log.display()),
    );
    crate::door::set_permissions(&pi, fs::Permissions::from_mode(0o755)).unwrap();
    let said = owner
        .pi("openai/gpt-6-luna", hours(1))
        .made_at(at(NOW))
        .unwrap_err()
        .to_string();
    assert!(
        said.contains("has 30 min left") && said.contains("send one message on openai in pi"),
        "{said}"
    );
    assert!(!log.exists(), "a Pi was started");
    assert_eq!(
        fs::read_to_string(&legacy).unwrap(),
        "a prompt a migration would move"
    );
    assert!(!owner.path(".pi/agent/prompts").exists());
}

/// The owner's `auth.json` with an `openai` entry (`access`) that ends at `expires`.
fn auth_ending(expires: i64, access: &str) -> String {
    json!({
        "openrouter": { "type": "api_key", "key": KEY },
        "openai": { "type": "oauth", "access": access, "refresh": REFRESH, "expires": expires },
        "anthropic": oauth(OTHER, hours(9)),
    })
    .to_string()
}

#[test]
fn a_pi_login_with_forty_two_minutes_left_runs_a_case_of_ten_minutes_and_not_one_of_an_hour() {
    // T-1066: Pi's `openai` login was refused at 42 minutes left, about an hour after the owner
    // used it, while the kit asked every case for two hours.
    let owner = Owner::new();
    write(
        &owner.path(".pi/agent/auth.json"),
        &auth_ending(ends(Duration::from_secs(42 * 60)), ACCESS),
    );
    let case = owner.pi("openai/gpt-6-luna", PLANNED);
    assert!(case.made_at(at(NOW)).is_ok());
    let longer = owner.pi("openai/gpt-6-luna", hours(1));
    let said = longer.made_at(at(NOW)).unwrap_err().to_string();
    // K4: the fixed sentence of a login that runs short, and that the person renews it by
    // sending one message on that provider in pi (the kit renews no Pi login).
    assert!(said.contains("has 42 min left"), "{said}");
    assert!(said.contains("the run needs 1 h 10 min"), "{said}");
    assert!(said.contains("send one message on openai in pi"), "{said}");
    assert!(!said_anywhere(&said), "{said}");
}

// ---------------------------------------------------------------------- a copy that cannot renew (T-1067)

#[test]
fn a_pi_run_is_given_the_access_token_and_no_refresh_token_and_the_owners_file_is_held_to_all_of_it(
) {
    // Measured on zeewin2 (Pi 1.4.0): a copy with no refresh token runs; where less than five
    // minutes of its access token are left, Pi tries to renew it, is refused (`invalid_grant`) and
    // the run fails loudly, the owner's file untouched.
    let owner = Owner::new();
    let isolation = owner.pi("openai/gpt-6-luna", hours(1));
    let home = isolation.made_at(at(NOW)).unwrap();
    let held: Value =
        serde_json::from_str(&fs::read_to_string(home.join("pi/agent/auth.json")).unwrap())
            .unwrap();
    assert_eq!(held["openai"]["access"], ACCESS);
    assert_eq!(held["openai"]["type"], "oauth");
    assert!(held["openai"].get("refresh").is_none(), "{held}");
    assert!(!held.to_string().contains(REFRESH));
    // The owner's file is as it was, refresh token and all.
    isolation.finish().unwrap();
    assert!(fs::read_to_string(owner.path(".pi/agent/auth.json"))
        .unwrap()
        .contains(REFRESH));
    // A Pi that failed to renew what it could not, and wrote its copy: said, without the old fear.
    crate::door::write(
        home.join("pi/agent/auth.json"),
        json!({ "openai": { "type": "oauth", "access": ACCESS, "expires": 1 } }).to_string(),
    )
    .unwrap();
    let said = isolation.finish().unwrap_err().to_string();
    assert!(said.contains("WROTE ITS COPY OF THE LOGIN AGAIN"), "{said}");
    assert!(said.contains("The copy holds no refresh token"), "{said}");
    assert!(!said.contains("may now be stale"), "{said}");
    assert!(!said_anywhere(&said), "{said}");
}

#[test]
fn a_codex_copy_does_not_claim_to_have_used_up_the_machines_refresh_token() {
    let said = said(
        Harness::Codex,
        &[],
        &["the run's Codex wrote a different login".to_owned()],
    );
    assert!(!said.contains("may now be stale"), "{said}");
    assert!(said.contains("holds no refresh token"), "{said}");
}

#[test]
fn a_devin_copy_does_not_claim_to_have_used_up_the_machines_refresh_token() {
    let said = said(
        Harness::Devin,
        &[],
        &["the run's Devin wrote a different login".to_owned()],
    );
    assert!(!said.contains("may now be stale"), "{said}");
    assert!(said.contains("holds no refresh token"), "{said}");
}

#[test]
fn a_pi_entry_with_twenty_five_minutes_left_runs_a_case_of_ten_minutes_and_one_with_fifteen_does_not(
) {
    let owner = Owner::new();
    for (left, runs) in [(25, true), (15, false)] {
        write(
            &owner.path(".pi/agent/auth.json"),
            &auth_ending(ends(Duration::from_secs(left * 60)), ACCESS),
        );
        let made = owner.pi("openai/gpt-6-luna", PLANNED).made_at(at(NOW));
        assert_eq!(made.is_ok(), runs, "{left} min left: {made:?}");
    }
}

#[test]
fn t1744_review_guard_does_not_open_any_owner_login_file() {
    const CHILD: &str = "CF_T1744_GUARD_OWNER";
    if let Some(root) = crate::process::own_var(CHILD) {
        let root = PathBuf::from(root);
        let pi = root.join("pi");
        let codex = root.join("codex");
        let config = root.join("config");
        let data = root.join("data");
        let roaming = root.join("roaming");
        for guard in [
            Isolation::new(Harness::Codex, &root, Plan::codex(&codex)),
            Isolation::new(
                Harness::Pi,
                &root,
                Plan::pi(&pi, Some("openrouter".to_owned()), Duration::ZERO),
            ),
            Isolation::new(Harness::Muse, &root, Plan::muse(&config, &data)),
            Isolation::new(Harness::Devin, &root, Plan::devin(&config, &data)),
            Isolation::new(Harness::Devin, &root, Plan::devin_on_windows(&roaming)),
        ] {
            let before = guard.look();
            let after = guard.look();
            assert!(before.changes_to(&after, &Owned::from(&root)).is_empty());
        }
        let matrix = crate::matrix::evidence::Owner::of_machine().unwrap();
        assert!(matrix.unchanged(&matrix.again()).ok);
        return;
    }
    let root = crate::door::made("cf-guard-no-login-open-").unwrap();
    let home = root.path().join("home");
    let temp = root.path().join("temp");
    crate::door::make_dir(&home).unwrap();
    crate::door::make_dir(&temp).unwrap();
    for file in [
        "codex/auth.json",
        "pi/auth.json",
        "pi/mcp-auth.json",
        "pi/models.json",
        "pi/cliproxyapi.json",
        "config/muse/auth.json",
        ".config/muse/auth.json",
        "data/devin/credentials.toml",
        "roaming/devin/credentials.toml",
    ] {
        let path = home.join(file);
        crate::door::make_dir(path.parent().unwrap()).unwrap();
        nix::unistd::mkfifo(&path, nix::sys::stat::Mode::S_IRUSR).unwrap();
    }
    let ran = crate::process::case_of(
        std::env::current_exe().unwrap(),
        "live::isolation::tests::t1744_review_guard_does_not_open_any_owner_login_file",
        Duration::from_secs(5),
    )
    .var(CHILD, &home)
    .var("HOME", &home)
    .var("USERPROFILE", &home)
    .var(crate::standin_process::FIXTURE_HOME, &home)
    .var("TMPDIR", &temp)
    .var("TMP", &temp)
    .var("TEMP", &temp)
    .run()
    .unwrap();
    assert_eq!(
        ran.code,
        Some(0),
        "guard opened a login file or failed: {}",
        ran.output()
    );
}

/// A kept home for agy with one earlier conversation in it (`brain/old`) and a login marker.
fn agy_kept_home() -> (crate::door::Made, std::path::PathBuf) {
    let root = crate::door::made("cf-agy-kept-").unwrap();
    let kept = root.path().join("agy-mac");
    let app = kept.join(".gemini/antigravity-cli");
    crate::door::make_dir(app.join("brain/old/logs")).unwrap();
    crate::door::make_dir(app.join("conversations")).unwrap();
    crate::door::write(app.join("antigravity-oauth-token"), "login").unwrap();
    crate::door::write(app.join("brain/old/logs/t.jsonl"), "{}").unwrap();
    crate::door::write(app.join("conversations/old.db"), "old").unwrap();
    (root, kept)
}

/// T-1885 finding 14: a baseline that cannot be listed is no empty baseline. The brain folder
/// allows traversal but not listing; the run is refused, and what was there before it stays.
#[test]
fn an_agy_home_whose_conversations_cannot_be_listed_refuses_the_run_and_loses_nothing() {
    let (root, kept) = agy_kept_home();
    let brain = kept.join(".gemini/antigravity-cli/brain");
    crate::door::set_permissions(&brain, fs::Permissions::from_mode(0o111)).unwrap();
    let isolation = Isolation::agy(root.path(), &kept);
    let started = isolation.vars();
    // The listing itself refuses too: a baseline that is not whole is never an empty one.
    let listed = crate::live::agy_home::conversations(&kept);
    crate::door::set_permissions(&brain, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(listed.is_err(), "an unlisted baseline was read as one");
    let _ = isolation.finish();
    assert!(
        brain.join("old/logs/t.jsonl").is_file(),
        "an earlier conversation was deleted by a run that never listed it"
    );
    assert!(started.is_err(), "the run started on an unlisted baseline");
}

/// T-1885 finding 14: two runs on one kept home at once. The second is refused, so that the
/// first's clean-up can never take the second's conversations.
#[test]
fn a_kept_agy_home_is_one_runs_at_a_time_and_one_runs_end_takes_only_its_own() {
    let (root, kept) = agy_kept_home();
    let first = Isolation::agy(root.path(), &kept);
    let second = Isolation::agy(root.path(), &kept);
    first.vars().unwrap();
    let refused = second.vars();
    assert!(refused.is_err(), "two runs shared one kept home");
    let app = kept.join(".gemini/antigravity-cli");
    crate::door::write(app.join("conversations/mine.db"), "mine").unwrap();
    first.finish().unwrap();
    assert!(!app.join("conversations/mine.db").exists());
    assert!(app.join("conversations/old.db").is_file());
    assert!(app.join("antigravity-oauth-token").is_file());
    // Once the first is gone the home is free to the next.
    drop(first);
    Isolation::agy(root.path(), &kept).vars().unwrap();
}

/// B15, B23: a change of the owner's config during a run is a failure that says how sure the kit
/// is of who wrote it, and never what the file holds.
#[test]
fn a_changed_owner_config_is_a_failure_that_says_who_could_have_written_it() {
    let owner = Owner::new();
    let isolation = owner.codex();
    isolation.made_at(at(NOW)).unwrap();
    let config = owner.path(".codex/config.toml");
    crate::door::write(
        &config,
        "[tables_of_someone_else]\nkey = \"VALUE-NEVER-SAID\"\n",
    )
    .unwrap();
    let said = isolation.finish().unwrap_err().to_string();
    assert!(
        said.contains("config.toml") && said.contains("attribution:"),
        "{said}"
    );
    assert!(!said.contains("VALUE-NEVER-SAID"), "{said}");
}

/// K3 section 1: every store a plan names (a seed's source, a file watched, a records folder) is
/// inside a row of the table of stores, for an account whose only home is the one the plan was
/// made for: a plan that names a store the table does not know fails here.
#[test]
fn every_store_a_plan_names_is_a_row_of_the_table() {
    let home = PathBuf::from("/the/account");
    let lookup = |name: &str| (name == "HOME").then(|| home.clone().into_os_string());
    let plans = [
        Plan::codex(home.join(".codex")),
        Plan::pi(home.join(".pi/agent"), None, Duration::from_secs(60)),
        Plan::muse(home.join(".config"), home.join(".local/share")),
        Plan::devin(home.join(".config"), home.join(".local/share")),
        Plan::devin_on_windows(home.join("AppData/Roaming")),
    ];
    for plan in &plans {
        let mut named: Vec<PathBuf> = Vec::new();
        for seed in &plan.seeds {
            match seed {
                Seed::Copy { from, .. } | Seed::PiLogin { from, .. } => {
                    named.push(PathBuf::from(from.to_argument()))
                }
                Seed::Fixed { .. } => {}
            }
        }
        for held in plan.watched.iter().chain(&plan.login_watched) {
            named.push(PathBuf::from(held.to_argument()));
        }
        for path in named {
            assert!(
                crate::live::stores::in_a_row(&path, &lookup).is_some(),
                "{} is in no row of the table ({})",
                path.display(),
                plan.described
            );
        }
    }
}

// A Pi window's project folder has nothing of the owner's above it (T-2408): Pi reads the context
// files and `.agents/skills` of every folder above its own, to the root.

#[test]
fn the_other_harnesses_name_no_such_folder() {
    let owner = Owner::new();
    let isolation = Isolation::codex(owner.home.path(), owner.path(".codex"));
    assert_eq!(HarnessHome::project_home(&isolation).unwrap(), None);
}
