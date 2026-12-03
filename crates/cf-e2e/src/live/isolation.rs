//! The homes the real harnesses of a live run start on, and what keeps the run out of the
//! owner's own: a folder of the run's own that holds a copy of the login and nothing else
//! of the owner's, the variables that make a harness read and write there, and a look at
//! the owner's setup before and after, which fails the run if it differs.
//!
//! A rig clears the environment, and a harness reads its login by what the rig sets: Pi
//! reads `~/.pi/agent` unless `PI_CODING_AGENT_DIR` says another, and no case set it, so a
//! live run on Pi used the owner's folder, and Pi refreshed their expired `openai` entry
//! (T-696, 2026-10-26). The kit does it, not the case: [`Isolation`] is made for every
//! harness [`installed`](super::installed) finds, and the rig sets its variables **last**
//! ([`HarnessHome`], [`crate::rig::Config::isolated`]), over everything else it set and over
//! every variable a case gave it.
//!
//! | Harness | Variables | Copied from the owner's | Watched in the owner's |
//! |---|---|---|---|
//! | Claude Code | `CLAUDE_CONFIG_DIR` ([`super::login`]) | the Keychain's login, without its refresh token, that lasts the case's planned length and the margin | `settings.json`, `.claude.json`'s projects, `history.jsonl`, `projects/`, the Keychain's items; parity watches only the login and Keychain items, never the other Claude configuration |
//! | Codex | `CODEX_HOME` | `auth.json`, without refresh-named keys except an empty `tokens.refresh_token` and a copy-time `last_refresh` for token-backed logins | `auth.json`, `config.toml` |
//! | Pi | `PI_CODING_AGENT_DIR`, in the run's own Pi root ([`super::own_pi`]) | the one provider's entry of `auth.json` the run's model needs, with only a table's fields ([`pi::seed`]), that lasts the run and a margin | `auth.json`, `settings.json`, `models.json`, `mcp-auth.json`, `sessions/` |
//! | Devin | `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_STATE_HOME`, `XDG_CACHE_HOME`, `GIT_CONFIG_GLOBAL` | `credentials.toml` if it has no refresh-named key, `config.json` | those two and `trusted_workspaces.json` |
//! | Devin, on Windows | `USERPROFILE`, `APPDATA`, `LOCALAPPDATA`, `GIT_CONFIG_GLOBAL` ([`Plan::devin_on_windows`]) | `credentials.toml` if it has no refresh-named key, `config.json` | those two and `trusted_workspaces.json`, in the owner's `%APPDATA%\devin` |
//!
//! **Muse Code** sets none of these: its windows run through the rig's own launcher
//! ([`crate::muse::write_live_stand_in`], given by [`super::machine::rig`] to every rig that
//! seats Muse), which gives each `XDG_CONFIG_HOME` and `XDG_DATA_HOME` in the rig's home, fresh
//! settings and a copy of the login's metadata there, and the person's home for its keychain
//! alone; so Devin's XDG folders and Muse's never meet. Its row watches the owner's
//! `~/.config/muse` (`auth.json`, `settings.json`, `trust.json`) and the index of their
//! sessions (T-946: the members kit's live pacing run wrote the owner's `~/.config/muse`).
//! On Windows (T-1084) the row is the same, below the owner's profile: Muse honours
//! `XDG_CONFIG_HOME` and `XDG_DATA_HOME` there, and its login is `auth.json` itself
//! (`credential_backend: file`) with an access token and an API key in it and no refresh token, so
//! the launcher's copy of it can use up nothing of the owner's (a run of `muse usage` on copies
//! left the owner's three files as they were, and the copies worked after one another's runs).
//!
//! **Devin on Windows** (T-1084) has no XDG folders: it finds its config and data in
//! `AppData\Roaming\devin` and its cache in `AppData\Local\devin` by the system's known-folder
//! call, which ignores `APPDATA` (T-727) and expands `%USERPROFILE%` from the window's
//! environment. The run's home holds a profile of its own with both folders made, `USERPROFILE`
//! names it, and `APPDATA` and `LOCALAPPDATA` follow it so that the daemon, which reads Devin's
//! sessions by `APPDATA`, looks where Devin writes. `HOME` stays the person's; Git gets a
//! generated global config. `~/.agents/skills` is read where the system's profile folder is.
//!
//! Every harness says its row, or why it has none, in [`Isolation::of_machine_lasting`], with
//! no arm for "any other": one added later is a decision, not a silence.
//!
//! **A login that refreshes.** A refresh token is used once, so a copy that refreshes leaves
//! the owner's file with a token that no longer works. So Pi's seed holds the access token and no
//! refresh token ([`pi::seed`]): it cannot renew, so it cannot use up the owner's. The run is given
//! an entry only if it lasts the run's length and [`MARGIN`]; one that does not is a refusal, in
//! fixed words, before anything is installed, on every machine: the kit starts no Pi on an
//! account's own folder to renew it (K4 section 3). Claude Code's login on a test machine is renewed
//! first ([`super::renew`],
//! T-1067). Codex's copied JSON keeps the empty token field and copy-time timestamp it needs to
//! load, but no refresh token; Devin's TOML is copied only when
//! it parses and has no such key. What Codex rewrote is said when the run ends. At the end the copies are compared with what was
//! copied, and the owner's login files by metadata and other files by content hashes: a difference fails the run, naming the file, and
//! nothing a login holds is said anywhere.
//!
//! **`HOME` stays the person's.** The windows are given the person's home all the same, and none
//! of the variables above is derived from it: their project folders are below it
//! (`~/.consensflow-candidate/live/…`, where a harness's question about trusting a folder is asked
//! once and kept), and a rig's own home would put them under the temporary folder, which macOS
//! spells through the link `/var` (`/private/var`). T-724 (2026-10-27, Devin 3000.11.92 and
//! 3000.11.205) saw `live paste devin` fail three times on such a home and its folders, its
//! screen on "Typing", and pass once both were the person's. The spelling of the run's own
//! folders is not that cause on Devin 3000.11.228: `live linked-folder` makes Devin's home in
//! the temporary folder through `/var` and as `/private/var`, and both drew every answer while
//! the window was kept open (16 of 16, T-1038); a window closed once its result is taken keeps
//! "Typing" on either. A `HOME` spelled through `/var` is the one variable it does not try. A
//! harness that wrote in `HOME` anyway is found by the hashes.
//! The launchers are among them: a harness that installs itself writes the person's `~/.local/bin`,
//! so every window is told to update nothing and the launcher of every harness the rig seats is hashed
//! around the run ([`super::launcher`], T-1082).
//!
//! **A case that is its own home.** A case that gives its windows a `HOME` of its own, with
//! the harness's folder in it ([`Installed::on_own_home`]), is none of this kit's: it reads
//! and writes nothing of the owner's.

mod attribution;
mod pi;
pub use pi::provider_of;
mod watch;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod windows;

use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use serde_json::Value;

use super::login::{private_folder, write_private_bytes};
use super::machine::Harness;
use super::own_pi::OwnPi;
use super::pi_said::PiSaid;
use crate::door::source::{Account, Purpose, Source as Owned};
use crate::rig::HarnessHome;
use crate::{Error, Result};
use watch::Seen;

/// What a login must last beyond the run, which a case plans the length of
/// ([`super::Log::lasting`]). A run's copy holds no refresh token, so it can never use up the
/// owner's ([`super::login`], [`pi`]); what is left to cover is the harness's own look at the end of
/// the access token: Pi tries to renew an entry with less than five minutes of it left, is refused
/// and fails the run loudly (measured on zeewin2, T-1067), and Claude Code's look is five minutes too.
/// So a run is to end five minutes before that, with five minutes more for the end of the run (the
/// last look, the app's close) and a case that overruns its plan a little.
pub const MARGIN: Duration = Duration::from_secs(10 * 60);

/// How long a login must last for a run that is planned to take `planned`, whatever the harness:
/// the run and [`MARGIN`]. The case states `planned` ([`super::Log::lasting`]); a login that
/// would end before that is refused when the run starts, and where it can be (Claude Code's, on a
/// test machine) renewed first ([`super::renew`]).
pub const fn lasting(planned: Duration) -> Duration {
    Duration::from_secs(planned.as_secs() + MARGIN.as_secs())
}

/// What the name of a run's home begins with, in the temporary folder: the id of the process
/// that made it follows, so that one a killed run left behind is known to be nobody's.
pub(crate) const PREFIX: &str = "consensflow-live-home-";

const DEVIN_GIT_CONFIG: &str =
    "[user]\n\tname = ConsensFlow Live\n\temail = live@consensflow.invalid\n";

/// What the run's home is given.
#[derive(Debug, Clone)]
enum Seed {
    /// A file of the owner's, copied: a login if `login` (then it must be there, and a
    /// change in the copy is a refresh), a config otherwise (copied if there).
    Copy {
        from: Owned,
        to: PathBuf,
        login: bool,
    },
    /// The seed of the run's own Pi (K4 section 3): of the owner's `auth.json`, the entry of the
    /// one provider of the run's model, with only the fields of a table, that lasts `left`.
    PiLogin {
        from: Owned,
        to: PathBuf,
        provider: Option<String>,
        left: Duration,
    },
    /// A file made from the kit's own fixed contents, not the owner's configuration.
    Fixed { to: PathBuf, text: &'static str },
}

/// What a harness's home is made of, and what is watched of the owner's.
#[derive(Debug, Clone)]
struct Plan {
    /// The folders below the run's home made empty.
    folders: Vec<PathBuf>,
    /// The variables the windows are given, each the folder below the run's home it names.
    vars: Vec<(&'static str, PathBuf)>,
    /// The variables the windows are given, each with its value as it is.
    set: Vec<(&'static str, &'static str)>,
    seeds: Vec<Seed>,
    /// The owner's files compared before and after.
    watched: Vec<Owned>,
    /// Watched files and folders compared by their metadata alone (size, modification time and
    /// identity), never read or listed by the guard: the login-bearing ones, and all of Pi's.
    login_watched: Vec<Owned>,
    /// What a run says each watched file is, where it says no path of the owner's (Pi's, K4
    /// section 6): a closed list of names.
    roles: Vec<(Owned, &'static str)>,
    /// Where the login is copied from, as a run says it.
    described: String,
    /// A home the windows run in as it stands, with nothing copied into it and nothing of it
    /// removed with the run: agy's kept home (`super::agy_home`). The run's own conversations
    /// in it are cleared when the run ends.
    in_place: Option<PathBuf>,
}

/// What the guard watches of the owner's Pi folder, each by its metadata alone, and what a run
/// calls it (K4 sections 3 and 6: a run names none of the owner's paths).
const PI_WATCHED: [(&str, &str); 5] = [
    ("auth.json", "the login file (auth.json)"),
    ("settings.json", "settings.json"),
    ("models.json", "models.json"),
    ("mcp-auth.json", "mcp-auth.json"),
    ("sessions", "the sessions folder"),
];

impl Plan {
    /// Codex: `CODEX_HOME`, holding a copy of `auth.json` and nothing else of the owner's,
    /// which a check writes its own configuration into. A run on the owner's saves a trust
    /// table for its folder in their `config.toml` and its threads among theirs.
    fn codex(owner: impl Into<Owned>) -> Self {
        let owner = &owner.into();
        Self {
            folders: Vec::new(),
            vars: vec![("CODEX_HOME", "codex".into())],
            set: Vec::new(),
            seeds: vec![Seed::Copy {
                from: owner.join("auth.json").for_why(Purpose::Seed),
                to: "codex/auth.json".into(),
                login: true,
            }],
            watched: vec![owner.join("auth.json"), owner.join("config.toml")],
            login_watched: vec![owner.join("auth.json")],
            roles: Vec::new(),
            described: owner.join("auth.json").name(),
            in_place: None,
        }
    }

    /// Pi: `PI_CODING_AGENT_DIR`, holding the seed of the one provider of the run's model
    /// (`provider`; none where the models name no one provider, which is refused) that lasts
    /// `left`, and nothing else of the owner's. Pi writes its sessions, its settings and its MCP
    /// logins there. The guard looks at the owner's `auth.json`, `settings.json`, `models.json`,
    /// `mcp-auth.json` and the `sessions` folder itself by their metadata alone (K4 section 3): it
    /// reads no file's bytes and lists no folder, so the one read of the owner's Pi folder is the
    /// seed's.
    fn pi(owner: impl Into<Owned>, provider: Option<String>, left: Duration) -> Self {
        let owner = &owner.into();
        let seeds = vec![Seed::PiLogin {
            from: owner.join("auth.json").for_why(Purpose::Seed),
            to: "pi/agent/auth.json".into(),
            provider,
            left,
        }];
        let roles: Vec<(Owned, &'static str)> = PI_WATCHED
            .iter()
            .map(|(name, role)| (owner.join(name), *role))
            .collect();
        let watched: Vec<Owned> = roles.iter().map(|(file, _)| file.clone()).collect();
        Self {
            folders: vec!["pi/agent/sessions".into(), "pi/agent/extensions".into()],
            vars: vec![
                ("PI_CODING_AGENT_DIR", "pi/agent".into()),
                ("PI_CODING_AGENT_SESSION_DIR", "pi/agent/sessions".into()),
            ],
            // Pi installs a package its settings name and it has not got, and updates and
            // downloads, at its start unless told not to; it also refreshes its built-in model
            // catalogs from the network, and checks for an update: `PI_OFFLINE` keeps it from all
            // of them, so a kit run uses the pinned Pi's packaged catalog.
            set: vec![("PI_OFFLINE", "1"), ("PI_TELEMETRY", "0")],
            seeds,
            login_watched: watched.clone(),
            watched,
            roles,
            described: "Pi's login file".to_owned(),
            in_place: None,
        }
    }

    /// Devin on Windows (T-1084): a profile of the run's own, below its home, that the system's
    /// known folders send Devin to. Devin ignores the XDG variables and `APPDATA` (T-727: a
    /// throwaway `APPDATA` left it on the owner's sessions) and finds its config and data in
    /// `AppData\Roaming\devin` and its cache in `AppData\Local\devin` by the known-folder call,
    /// which expands `%USERPROFILE%` from the window's environment (and fails with "path not
    /// found" where the folders below it are missing: they are made first). So `USERPROFILE`
    /// moves it. `APPDATA` and `LOCALAPPDATA` move with it, for the daemon, which reads Devin's
    /// sessions by `APPDATA` first (`cf_harness::devin::paths`): with the owner's passed through,
    /// it would look in the owner's Roaming for what Devin wrote in the run's (T-1081's class).
    /// The profile holds a copy of `credentials.toml` (an API key: there is no refresh token to
    /// strip) and `config.json` from the owner's Roaming folder `owner_roaming`, and nothing else
    /// of the owner's. `HOME` stays the person's, and Git gets the generated global config.
    /// (Devin reads `~/.agents/skills` by the system's profile folder, not the variable, so the
    /// owner's skills are read there, never written.)
    fn devin_on_windows(owner_roaming: impl Into<Owned>) -> Self {
        let owner_roaming = &owner_roaming.into();
        let profile = PathBuf::from("profile");
        let roaming = profile.join("AppData").join("Roaming");
        let local = profile.join("AppData").join("Local");
        let owner = owner_roaming.join("devin");
        Self {
            folders: vec![roaming.clone(), local.clone()],
            vars: vec![
                ("USERPROFILE", profile),
                ("APPDATA", roaming.clone()),
                ("LOCALAPPDATA", local),
                ("GIT_CONFIG_GLOBAL", "profile/git/config".into()),
            ],
            set: Vec::new(),
            seeds: vec![
                Seed::Copy {
                    from: owner.join("credentials.toml").for_why(Purpose::Seed),
                    to: roaming.join("devin").join("credentials.toml"),
                    login: true,
                },
                Seed::Copy {
                    from: owner.join("config.json").for_why(Purpose::Seed),
                    to: roaming.join("devin").join("config.json"),
                    login: false,
                },
                Seed::Fixed {
                    to: "profile/git/config".into(),
                    text: DEVIN_GIT_CONFIG,
                },
            ],
            watched: vec![
                owner.join("credentials.toml"),
                owner.join("config.json"),
                owner.join("cli/trusted_workspaces.json"),
            ],
            login_watched: vec![owner.join("credentials.toml")],
            roles: Vec::new(),
            described: owner.join("credentials.toml").name(),
            in_place: None,
        }
    }

    /// Muse Code: nothing of the run's own, for the rig's launcher gives its windows their
    /// folders; the owner's login metadata, settings and trust, and the index of their
    /// sessions, which a session of the run's would be written into, are watched.
    fn muse(config: impl Into<Owned>, data: impl Into<Owned>) -> Self {
        let (config, data) = (&config.into(), &data.into());
        let config = config.join("muse");
        Self {
            folders: Vec::new(),
            vars: Vec::new(),
            set: Vec::new(),
            seeds: Vec::new(),
            watched: vec![
                config.join("auth.json"),
                config.join("settings.json"),
                config.join("trust.json"),
                data.join("muse/session-index.db"),
            ],
            login_watched: vec![config.join("auth.json")],
            roles: Vec::new(),
            described: config.join("auth.json").name(),
            in_place: None,
        }
    }

    /// agy: its windows run in the kept home `kept` as it stands, `HOME` pointed at it. Nothing
    /// is copied or read of its login, and nothing of the owner's `~/.gemini` is watched or
    /// touched: the kept home is the run's. What the run leaves of its own conversations in it is
    /// cleared when it ends ([`super::agy_home::clear_since`]).
    fn agy(kept: &Path) -> Self {
        // On Windows agy finds its home by the profile (`USERPROFILE`, and its halves, which
        // `vars_in` gives from it); `HOME` is what it is told on the Mac.
        let mut vars = vec![("HOME", kept.to_path_buf())];
        if cfg!(windows) {
            vars.push(("USERPROFILE", kept.to_path_buf()));
        }
        Self {
            folders: Vec::new(),
            vars,
            set: Vec::new(),
            seeds: Vec::new(),
            watched: Vec::new(),
            login_watched: Vec::new(),
            roles: Vec::new(),
            in_place: Some(kept.to_path_buf()),
            described: format!("{} (kept home, run in place)", kept.display()),
        }
    }

    /// Devin: the four folders of the XDG layout, where it keeps its login and config (and its
    /// sessions, logs and cache); the login (`credentials.toml`, an API key) and `config.json`
    /// are copied. Git gets a run-owned config; no owner Git folder or credentials are carried.
    #[cfg(unix)]
    fn devin(config: impl Into<Owned>, data: impl Into<Owned>) -> Self {
        let (config, data) = (&config.into(), &data.into());
        Self {
            folders: ["config", "data", "state", "cache"]
                .map(PathBuf::from)
                .into(),
            vars: vec![
                ("XDG_CONFIG_HOME", "config".into()),
                ("XDG_DATA_HOME", "data".into()),
                ("XDG_STATE_HOME", "state".into()),
                ("XDG_CACHE_HOME", "cache".into()),
                ("GIT_CONFIG_GLOBAL", "config/git/config".into()),
            ],
            set: Vec::new(),
            seeds: vec![
                Seed::Copy {
                    from: data.join("devin/credentials.toml").for_why(Purpose::Seed),
                    to: "data/devin/credentials.toml".into(),
                    login: true,
                },
                Seed::Copy {
                    from: config.join("devin/config.json").for_why(Purpose::Seed),
                    to: "config/devin/config.json".into(),
                    login: false,
                },
                Seed::Fixed {
                    to: "config/git/config".into(),
                    text: DEVIN_GIT_CONFIG,
                },
            ],
            watched: vec![
                data.join("devin/credentials.toml"),
                config.join("devin/config.json"),
                data.join("devin/cli/trusted_workspaces.json"),
            ],
            login_watched: vec![data.join("devin/credentials.toml")],
            roles: Vec::new(),
            described: data.join("devin/credentials.toml").name(),
            in_place: None,
        }
    }
}

/// The owner's folder `variable` names, or `below` in their `home` where it names none.
fn xdg(home: &Owned, variable: &str, below: &[&str]) -> Owned {
    Account::this()
        .variable(variable, Purpose::Guard)
        .unwrap_or_else(|| home.join(&below.join("/")))
}

/// A file of the run's home that holds a login, as it was copied.
struct Copied {
    file: PathBuf,
    was: Vec<u8>,
}

impl Copied {
    /// Whether the file is as it was copied: the same bytes, or the same JSON (a harness may
    /// write a login again, with nothing in it changed).
    fn unchanged(&self) -> bool {
        let Ok(now) = crate::door::reads::read(&self.file) else {
            return false;
        };
        if now == self.was {
            return true;
        }
        match (
            serde_json::from_slice::<Value>(&now),
            serde_json::from_slice::<Value>(&self.was),
        ) {
            (Ok(now), Ok(was)) => now == was,
            _ => false,
        }
    }
}

/// The home of a run, once it is made.
struct Made {
    /// The logins in it, as they were copied.
    copied: Vec<Copied>,
    /// The owner's setup when it was made.
    owner: Seen,
    /// The folder, removed when this is dropped: with the run, however it ends.
    folder: Folder,
    /// agy's kept home: its conversation entries when the run began, to clear what the run made.
    before: BTreeSet<String>,
    /// agy's kept home: when the run began, the evidence that an entry is the run's.
    since: std::time::SystemTime,
    /// agy's kept home: the run's hold on it, one run's at a time.
    _hold: Option<super::agy_home::Hold>,
    /// The processes of this harness outside the run when it began ([`attribution`]).
    independent: Vec<super::members::Identity>,
}

/// The home of a run: a folder of its own the door made, or a kept home it runs in as it stands.
enum Folder {
    Own(crate::door::Made),
    Kept(PathBuf),
}

impl Folder {
    fn path(&self) -> &Path {
        match self {
            Self::Own(made) => made.path(),
            Self::Kept(kept) => kept,
        }
    }
}

impl Drop for Made {
    /// The login copies go first, each by its path, and the folder after them (T-2473).
    fn drop(&mut self) {
        let copies: Vec<PathBuf> = self.copied.iter().map(|login| login.file.clone()).collect();
        super::copies::end(&copies);
    }
}

/// The home a harness's windows run on for a run: made when the rig first asks for it, with a
/// copy of the owner's login, and removed when the last holder of this is dropped.
pub struct Isolation {
    harness: Harness,
    /// The owner's home, which a run says its paths below as `~`.
    owner_home: Owned,
    plan: Plan,
    /// Where the home is made.
    parent: PathBuf,
    /// The run's own Pi, where this is Pi's home: the home is made in its root, and its windows
    /// are held to it (K4).
    own_pi: Option<std::sync::Arc<OwnPi>>,
    made: Mutex<Option<Made>>,
    /// What making the home said of what it copied ([`Isolation::said`]).
    said: Mutex<Vec<String>>,
    /// The guard's first look and the processes of the harness outside the run, where they were
    /// taken before anything of the harness was installed or started ([`PiBefore`]); else they
    /// are taken when the home is made.
    first_look: Mutex<Option<(Seen, Vec<super::members::Identity>)>>,
    /// The seed as it was read and judged before the install, held in memory ([`PiBefore`]):
    /// the home is given it, judged again, and the owner's login file is not opened again.
    held_seed: Option<String>,
    /// The end look owed to a first look taken before the install ([`PiEnd`]).
    end: Option<PiEnd>,
}

/// The guard's end look at the owner's Pi folder, owed from the first one: the first look and the
/// Pi processes outside the run then, held until the end look has been taken and its line said.
/// That is on every way out of a run once the first look was taken (T-2462 finding 16): by
/// [`Isolation::finish`] where the run ends on it, else when this is dropped, a refused seed, a
/// failed install, a home that cannot be made and an unwinding panic included.
struct PiEnd {
    owner_home: Owned,
    watched: Vec<Owned>,
    login_watched: Vec<Owned>,
    roles: Vec<(Owned, &'static str)>,
    first: Seen,
    independent: Vec<super::members::Identity>,
    said: std::sync::atomic::AtomicBool,
}

impl PiEnd {
    /// The first look at the files `plan` watches, of the owner whose home is `owner_home`.
    fn first_look_at(owner_home: &Owned, plan: &Plan) -> Self {
        let first = Seen::look(&plan.watched, None, &plan.login_watched);
        let independent = attribution::now(&super::members::ThisMachine, Harness::Pi.name());
        Self {
            owner_home: owner_home.clone(),
            watched: plan.watched.clone(),
            login_watched: plan.login_watched.clone(),
            roles: plan.roles.clone(),
            first,
            independent,
            said: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// The end look where no home of the run's was made to compare as well: its line, said, and
    /// an error naming what changed.
    fn look_and_say(&self) -> Result {
        // Marked before the look, not after: a panic of the look itself is the run's failure as
        // it is, and the drop that unwinding runs must not look again, for a panic while
        // unwinding ends the process with neither the case's words nor the guard's.
        self.said.store(true, std::sync::atomic::Ordering::SeqCst);
        let now = Seen::look(&self.watched, None, &self.login_watched);
        let mut touched = self
            .first
            .changes_named(&now, &|file| named_by(&self.roles, &self.owner_home, file));
        if touched.is_empty() {
            super::said(PI_FOLDER_AS_IT_WAS);
            return Ok(());
        }
        touched.push(attribution::say(
            Harness::Pi.name(),
            &self.independent,
            &attribution::now(&super::members::ThisMachine, Harness::Pi.name()),
        ));
        let said = pi_changed(&touched, &[]);
        super::said(&said);
        Err(Error::Daemon(said))
    }
}

impl Drop for PiEnd {
    fn drop(&mut self) {
        if !self.said.load(std::sync::atomic::Ordering::SeqCst) {
            // A drop fails nothing: the line is what a run that is already ending says.
            let _ = self.look_and_say();
        }
    }
}

/// What a run calls the watched `file`: its role where `roles` names one (Pi's), else its path
/// below `~`.
fn named_by(roles: &[(Owned, &'static str)], owner_home: &Owned, file: &Owned) -> String {
    roles
        .iter()
        .find(|(watched, _)| watched == file)
        .map_or_else(
            || watch::shown(file, owner_home),
            |(_, role)| (*role).to_owned(),
        )
}

/// What a run takes of the account's Pi before anything of Pi is installed or started (K4
/// section 3): the guard's first look at the account's Pi folder, by metadata alone; the Pi
/// processes outside the run; and the seed, from the one read of the login file, held in memory.
pub struct PiBefore {
    end: PiEnd,
    seed: String,
    kind: super::pi_said::LoginKind,
}

impl PiBefore {
    /// The kind of the login the seed is.
    pub fn kind(&self) -> super::pi_said::LoginKind {
        self.kind
    }
}

impl fmt::Debug for PiBefore {
    /// Its kind, never what the seed holds.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PiBefore")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl Isolation {
    /// The home of `harness` for a run that takes `run` (a live case states its planned length,
    /// [`super::Log::lasting`]), copying the login of the owner whose
    /// home is `home` (Codex's: its own folder, `CODEX_HOME`); none for Claude Code, whose config
    /// folder is [`super::login`]'s, and where the platform's layout is not known (Devin's on
    /// Windows). A login that would end before the run and [`MARGIN`] is refused when the home is made.
    /// Pi's home is no part of this: it is the run's own Pi's ([`Isolation::of_own_pi`]), made
    /// by [`super::machine::installed_pi`] and nowhere else.
    pub fn of_machine_lasting(
        harness: Harness,
        home: impl Into<Owned>,
        run: Duration,
    ) -> Result<Option<Self>> {
        let home = home.into();
        let home = &home;
        // Codex's home is its own folder; the owner's home, which a run says its paths below as
        // `~`, is the user's.
        let user = super::machine::owner_home().unwrap_or_else(|_| home.clone());
        let machine = |name: &str| Account::this().variable(name, Purpose::Guard);
        let _ = run;
        Ok(match harness {
            Harness::Codex => Some(Self::codex(&user, home)),
            Harness::Pi => return Err(PiSaid::NotTheRunsPi.into()),
            #[cfg(unix)]
            Harness::Devin => Some(Self::devin(
                home,
                xdg(home, "XDG_CONFIG_HOME", &[".config"]),
                xdg(home, "XDG_DATA_HOME", &[".local", "share"]),
            )),
            // Muse honours `XDG_CONFIG_HOME` and `XDG_DATA_HOME` on Windows too, and keeps its
            // login in `auth.json` there: the same row, below the owner's profile (T-1084).
            Harness::Muse => Some(Self::muse(
                home,
                xdg(home, "XDG_CONFIG_HOME", &[".config"]),
                xdg(home, "XDG_DATA_HOME", &[".local", "share"]),
            )),
            // Devin on Windows keeps its folders where the system's known folders put them,
            // below the profile (T-1084): the owner's Roaming folder is `APPDATA`, else below
            // the profile.
            #[cfg(not(unix))]
            Harness::Devin => {
                let roaming = machine("APPDATA").unwrap_or_else(|| home.join("AppData/Roaming"));
                Some(Self::devin_on_windows(home, &roaming))
            }
            // Every harness says its home here, so that one added later is a decision and
            // not a silence (T-946: Muse came after T-724's list and ran on the owner's):
            // Claude Code's config folder is the kit's copy of its login (`super::login`).
            Harness::Claude => {
                let _ = machine;
                None
            }
            // agy runs in its kept home, which the kit keeps ([`super::agy_home`]), and is
            // installed by [`super::machine`]'s own way, which names that home: nothing of the
            // owner's is copied into it.
            Harness::Agy => {
                return Err(Error::Daemon(
                    "agy runs in its kept home, which only its own install names".to_owned(),
                ))
            }
        })
    }

    /// Whether the windows run in a kept home as it stands, with no login copied.
    pub fn runs_in_place(&self) -> bool {
        self.plan.in_place.is_some()
    }

    /// agy's: its windows run in the kept home `kept`, in place ([`Plan::agy`]), with nothing
    /// copied.
    pub fn agy(user: impl Into<Owned>, kept: &Path) -> Self {
        Self::new(Harness::Agy, user, Plan::agy(kept))
    }

    /// What a run on the Pi models `models` that takes `run` takes of the owner's Pi folder (the
    /// owner's home is `home`) before anything of Pi is installed or started: the guard's first look,
    /// then the seed, read once in memory and judged, nothing made (K4 section 3). A login that is
    /// missing, of a shape the kit does not take, or that runs short refuses the run here.
    pub fn pi_before(home: impl Into<Owned>, models: &[String], run: Duration) -> Result<PiBefore> {
        let home = home.into();
        let agent = Account::this()
            .variable("PI_CODING_AGENT_DIR", Purpose::Guard)
            .unwrap_or_else(|| home.join(".pi/agent"));
        Self::pi_before_on(&home, &agent, models, run)
    }

    /// [`Isolation::pi_before`], of the owner's Pi folder `agent`.
    pub fn pi_before_on(
        home: impl Into<Owned>,
        agent: impl Into<Owned>,
        models: &[String],
        run: Duration,
    ) -> Result<PiBefore> {
        let made = Self::pi_on(home, agent, models, run);
        // The first look, before the read: nothing of Pi has been installed or started yet. From
        // here every way out says what the guard found, a refusal of the seed's among them.
        let end = PiEnd::first_look_at(&made.owner_home, &made.plan);
        let now = jiff::Timestamp::now().as_millisecond();
        let mut seed = None;
        for each in &made.plan.seeds {
            for placed in made.read(each, now)? {
                let Placed::File { bytes, login, .. } = placed;
                if login {
                    seed = String::from_utf8(bytes).ok();
                }
            }
        }
        let seed = seed.ok_or(PiSaid::LoginShape)?;
        let kind = seeded_kind().ok_or(PiSaid::LoginShape)?;
        // Its values are taken out of every text a failed step keeps (K4 section 6).
        if let Ok(Value::Object(held)) = serde_json::from_str::<Value>(&seed) {
            for entry in held.values() {
                for field in ["key", "access"] {
                    if let Some(value) = entry[field].as_str() {
                        super::pi_kept::hold(value);
                    }
                }
            }
        }
        Ok(PiBefore { end, seed, kind })
    }

    /// The home of the run's own Pi `own`, in its root, given what the run took of the owner's Pi
    /// folder before the install (`before`, [`Isolation::pi_before`]) for the Pi models `models`
    /// and a run of `run`: the owner's folder is `PI_CODING_AGENT_DIR`, else `.pi/agent` below
    /// the home.
    pub fn of_own_pi(
        own: std::sync::Arc<OwnPi>,
        home: impl Into<Owned>,
        before: PiBefore,
        models: &[String],
        run: Duration,
    ) -> Self {
        let home = home.into();
        let agent = Account::this()
            .variable("PI_CODING_AGENT_DIR", Purpose::Guard)
            .unwrap_or_else(|| home.join(".pi/agent"));
        let mut made = Self::pi_seen(&home, &agent, before, models, run);
        made.parent = own.root().path().to_path_buf();
        made.own_pi = Some(own);
        made
    }

    /// [`Isolation::pi_on`], given what the run took of the owner's Pi folder `agent` before the
    /// install (`before`): the guard compares the end with that first look, and the home is given
    /// the seed held from it, the owner's login file not opened again.
    pub fn pi_seen(
        home: impl Into<Owned>,
        agent: impl Into<Owned>,
        before: PiBefore,
        models: &[String],
        run: Duration,
    ) -> Self {
        let mut made = Self::pi_on(home, agent, models, run);
        *made
            .first_look
            .lock()
            .unwrap_or_else(PoisonError::into_inner) =
            Some((before.end.first.clone(), before.end.independent.clone()));
        made.held_seed = Some(before.seed);
        made.end = Some(before.end);
        made
    }

    /// Muse Code's: its windows run through the rig's own launcher, which gives each the
    /// rig's folders and a copy of the login's metadata (`crate::muse::write_live_stand_in`,
    /// [`super::machine::rig`]), so this home holds nothing and sets nothing; it watches the
    /// owner's Muse files in `config` and `data` (the XDG folders of the owner whose home is
    /// `home`), and fails a run that changed them.
    pub fn muse(home: impl Into<Owned>, config: impl Into<Owned>, data: impl Into<Owned>) -> Self {
        Self::new(Harness::Muse, home, Plan::muse(config, data))
    }

    /// Codex's home, copying the login in `codex_home`, the owner's `CODEX_HOME` (in the home
    /// `home`).
    pub fn codex(home: impl Into<Owned>, codex_home: impl Into<Owned>) -> Self {
        Self::new(Harness::Codex, home, Plan::codex(codex_home))
    }

    /// Pi's home, copying the login in `agent`, the owner's Pi folder (in the home `home`), that
    /// the Pi model `model` needs, if it lasts a run of `run` and [`MARGIN`].
    pub fn pi(home: impl Into<Owned>, agent: impl Into<Owned>, model: &str, run: Duration) -> Self {
        Self::pi_on(home, agent, &[model.to_owned()], run)
    }

    /// [`Isolation::pi`], for a run whose Pi windows are on the models `models`: the logins
    /// of each one's provider, or every login that is fit where one of them names none.
    pub fn pi_on(
        home: impl Into<Owned>,
        agent: impl Into<Owned>,
        models: &[String],
        run: Duration,
    ) -> Self {
        let (home, agent) = (home.into(), agent.into());
        // The one provider of the run's models: none where a model names none, or two name
        // different ones, which the seed refuses.
        let providers: Vec<Option<String>> =
            models.iter().map(|model| pi::provider_of(model)).collect();
        let provider = match providers.first() {
            Some(Some(first)) if providers.iter().all(|other| other.as_ref() == Some(first)) => {
                Some(first.clone())
            }
            _ => None,
        };
        Self::new(Harness::Pi, home, Plan::pi(agent, provider, lasting(run)))
    }

    /// Devin's home, copying the login in the owner's data folder `data` and the config in `config`
    /// (the XDG folders of the owner whose home is `home`).
    #[cfg(unix)]
    pub fn devin(home: impl Into<Owned>, config: impl Into<Owned>, data: impl Into<Owned>) -> Self {
        Self::new(Harness::Devin, home, Plan::devin(config, data))
    }

    /// Devin's home on Windows, copying the login in the owner's Roaming folder `roaming` (the
    /// owner whose profile is `home`).
    pub fn devin_on_windows(home: impl Into<Owned>, roaming: impl Into<Owned>) -> Self {
        Self::new(Harness::Devin, home, Plan::devin_on_windows(roaming))
    }

    fn new(harness: Harness, owner_home: impl Into<Owned>, plan: Plan) -> Self {
        Self {
            harness,
            owner_home: owner_home.into(),
            plan,
            parent: std::env::temp_dir(),
            own_pi: None,
            made: Mutex::new(None),
            said: Mutex::new(Vec::new()),
            first_look: Mutex::new(None),
            held_seed: None,
            end: None,
        }
    }

    /// This home, made in `folder` as `folder` spells it, in place of the temporary folder:
    /// `live linked-folder`'s two spellings of a Mac's temporary folder, through its link
    /// `/var` and as `/private/var` (T-1038), each a folder the windows' variables name.
    #[must_use]
    pub fn made_in(mut self, folder: &Path) -> Self {
        self.parent = folder.to_path_buf();
        self
    }

    /// The owner's home: the person's, whatever folder of it the harness reads its login from
    /// (Codex's is `~/.codex`).
    pub fn owner_home(&self) -> &Owned {
        &self.owner_home
    }

    /// What making the home said of what it copied, a line each (the version or the commit of a
    /// package of Pi's), as the run's log has it.
    pub fn said(&self) -> Vec<String> {
        self.said
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The harness whose home this is.
    pub fn harness(&self) -> Harness {
        self.harness
    }

    /// The home, made as the clock says `now` is (milliseconds since the epoch): its path.
    fn made_at(&self, now: i64) -> Result<PathBuf> {
        let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(made) = made.as_ref() {
            return Ok(made.folder.path().to_path_buf());
        }
        // A kept home is run in as it stands: nothing is made, copied or read.
        if let Some(kept) = &self.plan.in_place {
            // The home is taken first, and its conversations listed whole: a run that cannot
            // have both starts nothing.
            let hold = super::agy_home::hold(kept)?;
            let before = super::agy_home::conversations(kept)?;
            *made = Some(Made {
                folder: Folder::Kept(kept.clone()),
                copied: Vec::new(),
                owner: self.look(),
                before,
                since: std::time::SystemTime::from(jiff::Timestamp::now()),
                _hold: Some(hold),
                independent: Vec::new(),
            });
            return Ok(kept.clone());
        }
        // Nothing is made before the login is known to be one that can be used.
        let seeds = self
            .plan
            .seeds
            .iter()
            .map(|seed| self.read(seed, now))
            .collect::<Result<Vec<_>>>()?;
        crate::rig::sweep::say_copies(&self.parent);
        let folder =
            crate::door::made_in(&self.parent, &format!("{PREFIX}{}-", std::process::id()))
                .map_err(|source| Error::File {
                    action: "make a folder in",
                    path: self.parent.clone(),
                    source,
                })?;
        private_folder(folder.path())?;
        for relative in &self.plan.folders {
            crate::door::make_dir(folder.path().join(relative))?;
        }
        // The run's Pi root is the account's alone before a login is written in it (K4).
        if let Some(own) = &self.own_pi {
            own.root()
                .check_private(&super::ground::Looks::door())
                .map_err(Error::from)?;
        }
        let mut copied = Vec::new();
        for seed in seeds.into_iter().flatten() {
            if let Some(login) = seed.place(folder.path())? {
                copied.push(login);
            }
        }
        let path = folder.path().to_path_buf();
        // The first look taken before the install, where it was; else now.
        let (owner, independent) = self
            .first_look
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .unwrap_or_else(|| {
                (
                    self.look(),
                    attribution::now(&super::members::ThisMachine, self.harness.name()),
                )
            });
        *made = Some(Made {
            folder: Folder::Own(folder),
            copied,
            owner,
            independent,
            before: BTreeSet::new(),
            since: std::time::SystemTime::from(jiff::Timestamp::now()),
            _hold: None,
        });
        Ok(path)
    }

    /// What `seed` puts in the home, read from the owner's: nothing where there is nothing
    /// to put.
    fn read(&self, seed: &Seed, now: i64) -> Result<Vec<Placed>> {
        let source = match seed {
            Seed::Copy { from, .. } | Seed::PiLogin { from, .. } => Some(from),
            Seed::Fixed { .. } => None,
        };
        if let Some(source) = source {
            source.require_home(&format!("{} isolation lookup", self.harness.name()));
        }
        match seed {
            Seed::Copy { from, to, login } => match from.read() {
                Ok(bytes) => {
                    let bytes = if *login {
                        let text = std::str::from_utf8(&bytes).map_err(|_| {
                            Error::Daemon(format!(
                                "{}'s login is not text, so it is not copied",
                                self.harness.name()
                            ))
                        })?;
                        match self.harness {
                            Harness::Codex => super::login::codex_copy(text, now)?,
                            Harness::Devin => super::login::toml_copy(text, "Devin")?,
                            _ => {
                                return Err(Error::Daemon(
                                    "the login format is not known, so it is not copied".to_owned(),
                                ))
                            }
                        }
                        .into_bytes()
                    } else {
                        bytes
                    };
                    Ok(vec![Placed::File {
                        to: to.clone(),
                        bytes,
                        login: *login,
                    }])
                }
                Err(_) if !login => Ok(Vec::new()),
                Err(failed) => Err(Error::Daemon(format!(
                    "{}'s login is not in {} ({failed}): {}",
                    self.harness.name(),
                    from,
                    self.harness.log_in()
                ))),
            },
            Seed::PiLogin {
                from,
                to,
                provider,
                left,
            } => {
                let catalog = self.own_pi.as_ref().map_or_else(
                    || super::own_pi::pin().catalog.clone(),
                    |own| own.catalog().clone(),
                );
                let provider = provider.as_deref().ok_or(PiSaid::OneProvider)?;
                let provider = catalog
                    .provider(provider)
                    .ok_or(PiSaid::ModelNotInCatalog)?;
                // The by-design read: the owner's file, held in memory only while its one entry
                // is taken; once, where the seed was taken before the install and is held.
                let text = match &self.held_seed {
                    Some(held) => held.clone(),
                    None => login_seen_or_opened(from).ok_or_else(|| PiSaid::NoLogin {
                        providers: Vec::new(),
                        others: 0,
                    })?,
                };
                let seed = pi::seed(&text, provider, now, *left, &catalog)?;
                let kind = if seed[provider]["type"] == "oauth" {
                    super::pi_said::LoginKind::OAuth
                } else {
                    super::pi_said::LoginKind::Key
                };
                *SEEDED.lock().unwrap_or_else(PoisonError::into_inner) = Some(kind);
                Ok(vec![Placed::File {
                    to: to.clone(),
                    bytes: seed.to_string().into_bytes(),
                    login: true,
                }])
            }
            Seed::Fixed { to, text } => Ok(vec![Placed::File {
                to: to.clone(),
                bytes: text.as_bytes().to_vec(),
                login: false,
            }]),
        }
    }

    /// The file `name` below the folder the variable `variable` names (`CODEX_HOME`,
    /// `XDG_CONFIG_HOME`: where the harness reads what it is configured by), made with the
    /// folders it is in and the home if it is not, holding `text`: how a case that configures
    /// the harness does it, in the run's home and never in the owner's.
    pub fn write(&self, variable: &str, name: &str, text: &str) -> Result {
        let home = self.made_at(jiff::Timestamp::now().as_millisecond())?;
        let below = self
            .plan
            .vars
            .iter()
            .find(|(held, _)| *held == variable)
            .map(|(_, below)| below)
            .ok_or_else(|| {
                Error::Daemon(format!(
                    "{}'s windows run on no home for {variable}",
                    self.harness.name()
                ))
            })?;
        crate::door::write(home.join(below).join(name), text)
    }

    /// What a run that left the owner's setup as it was says it checked: the files, each with the
    /// first twelve digits of its hash; none where the home was never made (no run used it).
    fn evidence(&self) -> Option<String> {
        let made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        made.as_ref()?;
        if self.plan.in_place.is_some() {
            return Some(format!(
                "{} ran in its kept home as it stands: no login was copied, read or printed, and the owner's own {} folders were not looked at",
                proper(self.harness),
                proper(self.harness)
            ));
        }
        if self.harness == Harness::Pi {
            return Some(PI_AS_IT_WAS.to_owned());
        }
        let now = self.look();
        Some(format!(
            "the owner's {} setup is as it was: {}; the copy of the login in the run's home is as it was copied",
            proper(self.harness),
            now.summary(&self.owner_home)
        ))
    }

    /// What the run did to the owner's setup, and what became of the copies of the login.
    fn findings(&self) -> (Vec<String>, Vec<String>) {
        let made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(made) = made.as_ref() else {
            return (Vec::new(), Vec::new());
        };
        let now = self.look();
        let mut touched = made.owner.changes_named(&now, &|file| self.named(file));
        if self.harness == Harness::Codex {
            if let Some(config) = self.plan.watched.get(1) {
                if let Some(tables) = made.owner.codex_tables_to(
                    &now,
                    config,
                    &made.folder.path().join("codex/config.toml"),
                ) {
                    touched.push(tables);
                }
            }
        }
        // Said without opening the owner's files: who else could have written what changed.
        if !touched.is_empty() && self.plan.in_place.is_none() {
            touched.push(attribution::say(
                self.harness.name(),
                &made.independent,
                &attribution::now(&super::members::ThisMachine, self.harness.name()),
            ));
        }
        let refreshed = made
            .copied
            .iter()
            .filter(|login| !login.unchanged())
            .map(|login| {
                format!(
                    "the run's {} wrote a different login in the home's {}",
                    proper(self.harness),
                    login
                        .file
                        .strip_prefix(made.folder.path())
                        .unwrap_or(&login.file)
                        .display()
                )
            })
            .collect();
        (touched, refreshed)
    }

    /// What a run calls the watched `file`: its role where the plan names one (Pi's), else its
    /// path below `~`.
    fn named(&self, file: &Owned) -> String {
        named_by(&self.plan.roles, &self.owner_home, file)
    }

    fn look(&self) -> Seen {
        let codex_config = (self.harness == Harness::Codex)
            .then(|| self.plan.watched.get(1))
            .flatten();
        Seen::look(&self.plan.watched, codex_config, &self.plan.login_watched)
    }
}

/// The owner's login files the availability check of a run read ([`look_for_login`]), each held
/// until the install takes it, so that a run opens its login file once.
static LOGINS_SEEN: Mutex<std::collections::BTreeMap<Owned, Option<String>>> =
    Mutex::new(std::collections::BTreeMap::new());

/// One open of an owner's Pi login file: none where it cannot be read.
fn open_login(file: &Owned) -> Option<String> {
    #[cfg(test)]
    LOGIN_OPENS.with(|opens| opens.set(opens.get() + 1));
    file.read_to_string().ok()
}

/// What `file`, an owner's Pi login file, holds: read once, and held for the install of the run
/// ([`login_seen_or_opened`]), so that asking again whether the run can seat Pi opens it no more.
pub(crate) fn look_for_login(file: &Owned) -> Option<String> {
    LOGINS_SEEN
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry(file.clone())
        .or_insert_with(|| open_login(file))
        .clone()
}

/// What `file` holds for the seed of an install: what the availability check read, taken (the
/// next run of this process reads again), else read now.
fn login_seen_or_opened(file: &Owned) -> Option<String> {
    let seen = LOGINS_SEEN
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(file);
    seen.unwrap_or_else(|| open_login(file))
}

// How many times this thread opened an owner's Pi login file for a seed, for a test's count.
#[cfg(test)]
std::thread_local! {
    pub(crate) static LOGIN_OPENS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The kind of the login the last Pi seed of this process copied, for the fixed sentence of a list
/// that has no model for its provider (K4 section 3).
static SEEDED: Mutex<Option<super::pi_said::LoginKind>> = Mutex::new(None);

/// [`SEEDED`].
pub fn seeded_kind() -> Option<super::pi_said::LoginKind> {
    *SEEDED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a seed puts in the home.
enum Placed {
    File {
        to: PathBuf,
        bytes: Vec<u8>,
        login: bool,
    },
}

impl Placed {
    /// Puts it in `home`; the login it is, if it is one.
    fn place(self, home: &Path) -> Result<Option<Copied>> {
        match self {
            Self::File { to, bytes, login } => {
                let file = home.join(to);
                if let Some(folder) = file.parent() {
                    crate::door::make_dir(folder)?;
                }
                write_bytes(&file, &bytes)?;
                if login {
                    super::copies::made(&file);
                }
                Ok(login.then_some(Copied { file, was: bytes }))
            }
        }
    }
}

/// `bytes` in `file`, readable by its owner alone.
fn write_bytes(file: &Path, bytes: &[u8]) -> Result {
    write_private_bytes(file, bytes)
}

impl fmt::Debug for Isolation {
    /// Which harness, where it is copied from and where, never what it holds.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        formatter
            .debug_struct("Isolation")
            .field("harness", &self.harness)
            .field("from", &self.plan.described)
            .field("home", &made.as_ref().map(|made| made.folder.path()))
            .finish_non_exhaustive()
    }
}

impl Isolation {
    /// The variables of the harness's windows, below the home `home`.
    fn vars_in(&self, home: &Path) -> Vec<(String, String)> {
        // A kept home run in place is the profile on Windows, in its two halves too: the seal
        // judges them joined against `USERPROFILE`.
        let halves = self
            .plan
            .in_place
            .as_deref()
            .filter(|_| cfg!(windows))
            .and_then(crate::standin_process::drive_and_path)
            .into_iter()
            .flat_map(|(drive, path)| {
                [
                    ("HOMEDRIVE".to_owned(), drive),
                    ("HOMEPATH".to_owned(), path),
                ]
            });
        self.plan
            .vars
            .iter()
            .map(|(name, below)| {
                (
                    (*name).to_owned(),
                    home.join(below).to_string_lossy().into_owned(),
                )
            })
            .chain(halves)
            .chain(
                self.plan
                    .set
                    .iter()
                    .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
            )
            .collect()
    }
}

impl Isolation {
    /// The variables of a program of this harness that a case starts itself, outside a rig: the
    /// plan's own, and for every other variable a program finds a home by (`HOME`, the profile
    /// and its drive and path, AppData, the XDG folders, the other harnesses' folders) a folder of
    /// the run's below the home. A plan names only what its harness reads (Codex's `CODEX_HOME`):
    /// without these the program would run on the caller's home for the rest (K3 review
    /// T-1978, 2). Never a variable the plan names itself.
    pub fn standalone_vars(&self) -> Result<Vec<(String, String)>> {
        let home = self.made_at(jiff::Timestamp::now().as_millisecond())?;
        let named = self.vars_in(&home);
        // A plan that names nothing isolates nothing: the program would run on the caller's
        // home for what it reads its login by (B16), whatever else it is given.
        if named.is_empty() {
            return Ok(Vec::new());
        }
        let profile = home.join("profile");
        crate::door::make_dir(&profile)?;
        let mut vars: Vec<(String, String)> = crate::standin_process::home_vars(&profile)
            .into_iter()
            .filter(|(name, _)| {
                !named
                    .iter()
                    .any(|(given, _)| given.eq_ignore_ascii_case(name))
            })
            .map(|(name, value)| (name.to_owned(), value.to_string_lossy().into_owned()))
            .collect();
        vars.extend(named);
        Ok(vars)
    }
}

impl HarnessHome for Isolation {
    fn vars(&self) -> Result<Vec<(String, String)>> {
        let home = self.made_at(jiff::Timestamp::now().as_millisecond())?;
        Ok(self.vars_in(&home))
    }

    fn described(&self) -> String {
        self.plan.described.clone()
    }

    /// A Pi window's folder is made in the run's own Pi ground (K4 section 4), never below the
    /// person's home: Pi reads the context files and the `.agents/skills` of every folder above its
    /// own and sends them to its model.
    fn project_home(&self) -> Result<Option<PathBuf>> {
        match &self.own_pi {
            Some(own) => Ok(Some(own.ground()?.path().to_path_buf())),
            None => Ok(None),
        }
    }

    fn own_pi(&self) -> Option<std::sync::Arc<OwnPi>> {
        self.own_pi.clone()
    }

    fn finish(&self) -> Result {
        if let Some(end) = &self.end {
            // No home was made: nothing to compare but the owner's Pi folder.
            if self
                .made
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_none()
            {
                return end.look_and_say();
            }
            end.said.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        if let Some(kept) = &self.plan.in_place {
            let began = self
                .made
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_ref()
                .map(|made| (made.before.clone(), made.since));
            if let Some((before, since)) = began {
                let cleared = super::agy_home::clear_since(kept, &before, since)?;
                super::said(&format!(
                    "agy's kept home: {} conversation file(s) of this run cleared",
                    cleared.len()
                ));
            }
        }
        let (touched, refreshed) = self.findings();
        if touched.is_empty() && refreshed.is_empty() {
            if let Some(evidence) = self.evidence() {
                super::said(&evidence);
            }
            return Ok(());
        }
        let said = if self.harness == Harness::Pi {
            pi_changed(&touched, &refreshed)
        } else {
            said(self.harness, &touched, &refreshed)
        };
        // The error is the case's to fail with; the banner is for whoever reads the output.
        super::said(&said);
        Err(Error::Daemon(said))
    }
}

/// The harness as its own words spell it.
const fn proper(harness: Harness) -> &'static str {
    match harness {
        Harness::Claude => "Claude Code",
        Harness::Pi => "Pi",
        Harness::Devin => "Devin",
        Harness::Codex => "Codex",
        Harness::Muse => "Muse Code",
        Harness::Agy => "agy",
    }
}

/// The first part of both lines of an unchanged folder.
macro_rules! pi_folder_as_it_was {
    () => {
        "pi: the guard found the owner's Pi folder as it was from before the install to the end, by the metadata alone of its login file (auth.json), settings.json, models.json, mcp-auth.json and the sessions folder, none of them read or listed"
    };
}
/// The guard's one line of a run that left the owner's Pi folder as it was (K4 sections 3 and 6):
/// fixed words, naming no path.
pub const PI_AS_IT_WAS: &str = concat!(
    pi_folder_as_it_was!(),
    "; the copy of the login in the run's home is as it was copied"
);

/// [`PI_AS_IT_WAS`] of a run that made no home to compare a copy of the login in.
pub const PI_FOLDER_AS_IT_WAS: &str = pi_folder_as_it_was!();

/// The guard's one line of a run that changed the owner's Pi folder, or whose Pi wrote its copy of
/// the login again: fixed words, each change a role of the closed list ([`PI_WATCHED`]) with how
/// it changed, and the processes' count; no path.
fn pi_changed(touched: &[String], refreshed: &[String]) -> String {
    let mut said = if touched.is_empty() {
        "pi: the guard found the owner's Pi folder as it was, by the metadata alone of its files (none read)".to_owned()
    } else {
        format!(
            "pi: THE GUARD FOUND THE OWNER'S PI FOLDER CHANGED DURING THE RUN, by the metadata alone of its files (none read): {}; a live run on its own login is never to touch it, and the owner's own Pi could also have changed it",
            touched.join("; ")
        )
    };
    if !refreshed.is_empty() {
        said.push_str("; THE RUN'S PI WROTE ITS COPY OF THE LOGIN AGAIN in its home. The copy holds no refresh token, so it cannot have used up the owner's");
    }
    said
}

/// What `finish` says when the run touched the owner's setup (`touched`) or its copy of the
/// login was written again (`refreshed`): loud, and with what to do. Never what a login holds.
fn said(harness: Harness, touched: &[String], refreshed: &[String]) -> String {
    let (name, bar) = (proper(harness), "!".repeat(78));
    let mut said = format!("\n{bar}\n");
    if !touched.is_empty() || !refreshed.is_empty() {
        said.push_str(
            "Login files were compared by size, modification time and file identity only.\n",
        );
    }
    if !touched.is_empty() {
        said.push_str(&format!(
            "THE OWNER'S {} SETUP CHANGED DURING THE RUN. A live run on its own login is never to touch it; \
             the owner's own {name} could also have changed it:\n",
            name.to_uppercase()
        ));
        for change in touched {
            said.push_str(&format!("  - {change}\n"));
        }
    }
    if !refreshed.is_empty() {
        // These copies hold no refresh-token value, so they cannot use the owner's token.
        let hazard = if matches!(harness, Harness::Pi | Harness::Codex | Harness::Devin) {
            "The copy holds no refresh token, so it cannot have used up the one the owner's file keeps \
             (that file is checked above), but it was given a login and wrote another"
                .to_owned()
        } else {
            format!(
                "A refresh token is used once, so the login this machine keeps may now be stale, and {name} \
                 may ask the owner to log in again"
            )
        };
        said.push_str(&format!(
            "THE RUN'S {} WROTE ITS COPY OF THE LOGIN AGAIN. {hazard}:\n",
            name.to_uppercase()
        ));
        for change in refreshed {
            said.push_str(&format!("  - {change}\n"));
        }
    }
    said.push_str(&bar);
    said
}
