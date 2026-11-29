//! The npm door (K4, `live-kit-pi-of-its-own.md` section 1): the one operation that installs a
//! published Pi into a root of the run's, its program and words fixed here as `door::cargo`'s are.
//! Its only caller is `live::own_pi` (the audit holds that, `door/rule.rs`).
//!
//! `npm ci --ignore-scripts --omit=dev --include=optional --no-audit --no-fund`, the words Pi's own
//! installer uses, run by the checked Node on the checked npm by their whole paths, in the root's
//! `program` folder on the lock the kit made whole there. npm's own state is the run's: its home,
//! an empty user and an empty global configuration, the cache, the logs and the temp folder are all
//! below `<Pi root>/npm`, named to npm by its own switches. The environment is the machine's fixed
//! list ([`crate::process::machine_vars`]) and those: no `npm_config_*` variable of the caller's, no
//! `NODE_OPTIONS`, `NODE_PATH` or other Node preload. What npm writes on its streams is handed back
//! and never printed: the kit says only its code, and a failed install keeps those words, masked,
//! in the run's report folder ([`crate::live::pi_kept`]).

use std::path::{Path, PathBuf};

use crate::process::{machine_vars, Run};
use crate::Result;

/// The folders of npm's own state below a root's `npm` folder.
#[derive(Debug, Clone)]
pub struct State {
    /// npm's home (`HOME`).
    pub home: PathBuf,
    /// An empty user configuration.
    pub user_config: PathBuf,
    /// An empty global configuration.
    pub global_config: PathBuf,
    /// The cache, the run's own: each run fetches the tree.
    pub cache: PathBuf,
    /// The logs.
    pub logs: PathBuf,
    /// The temp folder.
    pub temp: PathBuf,
}

impl State {
    /// npm's state below `npm`, a folder of the run's root, made.
    pub fn made_in(npm: &Path) -> Result<State> {
        let state = State {
            home: npm.join("home"),
            user_config: npm.join("userconfig"),
            global_config: npm.join("globalconfig"),
            cache: npm.join("cache"),
            logs: npm.join("logs"),
            temp: npm.join("tmp"),
        };
        for folder in [&state.home, &state.cache, &state.logs, &state.temp] {
            super::make_dir(folder)?;
        }
        super::write(&state.user_config, "")?;
        super::write(&state.global_config, "")?;
        Ok(state)
    }
}

/// The words npm is given, fixed: `ci` with Pi's installer's switches, and npm's state named by
/// its own switches.
pub fn words(npm_cli: &Path, state: &State) -> Vec<std::ffi::OsString> {
    let mut words: Vec<std::ffi::OsString> = vec![npm_cli.into()];
    for word in [
        "ci",
        "--ignore-scripts",
        "--omit=dev",
        "--include=optional",
        "--no-audit",
        "--no-fund",
        "--no-update-notifier",
    ] {
        words.push(word.into());
    }
    for (switch, path) in [
        ("--cache", &state.cache),
        ("--logs-dir", &state.logs),
        ("--userconfig", &state.user_config),
        ("--globalconfig", &state.global_config),
    ] {
        words.push(switch.into());
        words.push(path.into());
    }
    words
}

/// The environment npm is given: the machine's fixed list from `machine` (the run's first
/// process's), with its home and temp folder the run's.
pub fn environment(
    machine: impl IntoIterator<Item = (std::ffi::OsString, std::ffi::OsString)>,
    state: &State,
) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    let mut env: Vec<_> = machine_vars(machine)
        .into_iter()
        .filter(|(name, _)| {
            let upper = name.to_string_lossy().to_ascii_uppercase();
            !matches!(upper.as_str(), "HOME" | "TMPDIR" | "TEMP" | "TMP")
        })
        .collect();
    env.push(("HOME".into(), state.home.clone().into()));
    for name in ["TMPDIR", "TEMP", "TMP"] {
        env.push((name.into(), state.temp.clone().into()));
    }
    env
}

/// What `npm ci` came to: its code, and what it wrote on its two streams.
#[derive(Debug)]
pub struct Installed {
    /// npm's code.
    pub code: Option<i32>,
    /// What npm wrote on its output.
    pub stdout: String,
    /// What npm wrote on its error stream.
    pub stderr: String,
}

/// Runs `npm ci` by `node` on `npm_cli` in `program`, on npm's `state`: the one start of npm the
/// kit makes. What npm said is handed back, and never printed.
pub(crate) fn install(
    node: &Path,
    npm_cli: &Path,
    program: &Path,
    state: &State,
) -> Result<Installed> {
    #[allow(clippy::disallowed_methods)]
    let machine = std::env::vars_os();
    // A plain start, sealed as every start is: its homes are below the root, and the seal refuses
    // any variable that configures npm or preloads into Node.
    let ran = Run::new(node)
        .args(words(npm_cli, state))
        .vars(environment(machine, state))
        .cwd(program)
        .limit(std::time::Duration::from_secs(600))
        .closed_input()
        .run()?;
    Ok(Installed {
        code: ran.code,
        stdout: ran.stdout,
        stderr: ran.stderr,
    })
}

/// What npm reports of the setting `key`, run as the install is (the checked Node on the checked
/// npm, npm's state the run's), on the environment a caller holding `caller` would give it: the
/// offline proof's look that a configuration of the caller's changes nothing (K4 row 12).
#[cfg(all(test, unix))]
pub(crate) fn config_get(
    tools: &crate::live::own_pi::Tools,
    state: &State,
    caller: impl IntoIterator<Item = (std::ffi::OsString, std::ffi::OsString)>,
    key: &str,
) -> Result<String> {
    let mut words = words(&tools.npm_cli, state);
    // `ci` and its switches out, `config get` in: npm's state is named as for the install.
    words.retain(|word| {
        !matches!(
            word.to_str(),
            Some(
                "ci" | "--ignore-scripts"
                    | "--omit=dev"
                    | "--include=optional"
                    | "--no-audit"
                    | "--no-fund"
            )
        )
    });
    words.insert(1, "config".into());
    words.insert(2, "get".into());
    words.insert(3, key.into());
    let ran = Run::new(&tools.node)
        .args(words)
        .vars(environment(caller, state))
        .closed_input()
        .run()?;
    Ok(ran.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The words are Pi's installer's, and every place npm keeps its state is named, below the
    /// root's `npm` folder.
    #[test]
    fn npm_is_given_the_installers_words_and_its_state_below_the_root() {
        let npm = Path::new("/r/npm");
        let state = State {
            home: npm.join("home"),
            user_config: npm.join("userconfig"),
            global_config: npm.join("globalconfig"),
            cache: npm.join("cache"),
            logs: npm.join("logs"),
            temp: npm.join("tmp"),
        };
        let words: Vec<String> = words(Path::new("/n/npm-cli.js"), &state)
            .into_iter()
            .map(|word| word.to_string_lossy().into_owned())
            .collect();
        for word in [
            "ci",
            "--ignore-scripts",
            "--omit=dev",
            "--include=optional",
            "--no-audit",
            "--no-fund",
        ] {
            assert!(words.iter().any(|given| given == word), "{word}: {words:?}");
        }
        for (switch, name) in [
            ("--cache", "cache"),
            ("--logs-dir", "logs"),
            ("--userconfig", "userconfig"),
            ("--globalconfig", "globalconfig"),
        ] {
            let at = words.iter().position(|given| given == switch).unwrap();
            assert_eq!(Path::new(&words[at + 1]), npm.join(name));
        }
    }

    /// No variable of the caller's that configures npm or preloads into Node reaches npm: only the
    /// machine's fixed list, and its home and temp folder are the run's.
    #[test]
    fn npm_gets_no_npm_config_and_no_node_preload_of_the_callers() {
        let state = State {
            home: "/r/npm/home".into(),
            user_config: "/r/npm/userconfig".into(),
            global_config: "/r/npm/globalconfig".into(),
            cache: "/r/npm/cache".into(),
            logs: "/r/npm/logs".into(),
            temp: "/r/npm/tmp".into(),
        };
        let caller = [
            ("PATH", "/usr/bin"),
            ("HOME", "/Users/decoy"),
            ("npm_config_cache", "/Users/decoy/.npm"),
            ("NPM_CONFIG_PREFIX", "/Users/decoy/prefix"),
            ("NODE_OPTIONS", "--require /Users/decoy/x.js"),
            ("NODE_PATH", "/Users/decoy/lib"),
            ("TMPDIR", "/Users/decoy/tmp"),
        ]
        .map(|(name, value)| (name.into(), value.into()));
        let env = environment(caller, &state);
        let get = |wanted: &str| {
            env.iter()
                .find(|(name, _)| name == wanted)
                .map(|(_, value)| value.to_string_lossy().into_owned())
        };
        assert_eq!(get("HOME").as_deref(), Some("/r/npm/home"));
        assert_eq!(get("TMPDIR").as_deref(), Some("/r/npm/tmp"));
        assert_eq!(get("PATH").as_deref(), Some("/usr/bin"));
        for name in [
            "npm_config_cache",
            "NPM_CONFIG_PREFIX",
            "NODE_OPTIONS",
            "NODE_PATH",
        ] {
            assert_eq!(get(name), None, "{name}");
        }
        assert_eq!(env.iter().filter(|(name, _)| name == "HOME").count(), 1);
    }
}
