//! This machine, as a live run meets it: the harnesses it has (Claude Code, Pi,
//! Devin, Codex and Muse Code), found as a shell finds them with the home
//! each reads its login from, and the rig whose windows run them.
//!
//! A window never reads its login where the person keeps it, or writes its sessions
//! there (T-724, after T-696: a live run on Pi refreshed the person's own login). Each
//! harness found has a home of the run's own, which holds a copy of the machine's login
//! and is removed with the run: Claude Code's is a config folder ([`login`]), Codex's,
//! Pi's and Devin's are made by [`isolation`], and the rig sets their variables last,
//! over its own and the case's. A run given a Claude config folder (`--claude-config`)
//! takes the login from the folder its caller copied one into, which is read and never
//! written: the windows still run on a config folder of the run's own ([`Login::of_folder`]).
//! What a window is given of the machine is what
//! [`rig`] says: the person's home, for the project folders below it, and the variables
//! the harness reads its login by where it has no home of its own, the folders it and
//! Node are in, a locale that draws its screen, and the user's name, which a harness
//! may ask the system's keychain by.
//!
//! Claude Code has two programs of ours in front of it: [`isolated_claude`] adds
//! the flags that shut the human's MCP servers and browser out, and
//! [`shimmed_claude`] also plays the windows of the agents the rig stands in for
//! ([`shimmed_claude_with_servers`] gives the real ones the MCP servers a file
//! names, and no others). On Windows each is a `.cmd` and a Node script
//! ([`windows_wrapper`]).

mod path;
#[cfg(test)]
mod tests;
mod wrapper;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use super::isolation::{lasting, Isolation};
use super::launcher::Guard;
use super::login::Login;
use super::PLANNED;
use crate::door::source::{Account, Purpose, Source as Owned};
use crate::process::{own_var, Run};
use crate::rig::{ClaudeConfig, Config, HarnessHome};
use crate::{checkout, Error, Result};

pub use path::{command, working_command};
pub(crate) use path::{find_muse_install, find_outside, pi_places};
pub use wrapper::{
    isolated_claude, shimmed_claude, shimmed_claude_for, shimmed_claude_with_servers,
    windows_wrapper, ISOLATION,
};

/// What the `.cmd` of a command a window opens on says on Windows, which opens a
/// window only on the shape of an npm shim (`"<program>" "<script>" %*`): the
/// program that starts a harness through a wrapper of the run's own is named in it
/// as both.
pub use crate::stand_in::window_shim;

/// A harness the live tests run: the five of ConsensFlow's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Harness {
    Claude,
    Pi,
    Devin,
    Codex,
    Muse,
    /// Google's Antigravity CLI, run in the kit's kept home (`agy_home`): not in [`Harness::ALL`],
    /// which a suite runs where its run names none, so that no suite spends its quota unasked.
    Agy,
}

impl Harness {
    /// Every harness a run can name, and the ones a suite runs where its run
    /// names none. In the order the live approval test rotates them through its
    /// positions: each is the chief of one project and the one after it is that
    /// project's worker.
    pub const ALL: [Harness; 5] = [
        Harness::Claude,
        Harness::Pi,
        Harness::Devin,
        Harness::Codex,
        Harness::Muse,
    ];

    /// What it is called on a command line, and what its command is called.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Pi => "pi",
            Self::Devin => "devin",
            Self::Codex => "codex",
            Self::Muse => "muse",
            Self::Agy => "agy",
        }
    }

    /// The harness a word on a command line names.
    pub fn from_name(word: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .chain([Self::Agy])
            .find(|harness| harness.name() == word)
    }

    /// What the roster calls its kind.
    pub const fn kind(self) -> &'static str {
        match self {
            Self::Claude => "claude-code",
            other => other.name(),
        }
    }

    /// Where its login is, below the home it reads it from: the first that is
    /// there says the machine has been set up for it. Codex's home is its own
    /// folder, which is all there is to look for. Devin's are the places of the
    /// XDG layout; on Windows it keeps its login elsewhere ([`login_places`]).
    fn login_marks(self) -> Vec<String> {
        match self {
            Self::Codex => vec![String::new()],
            harness => super::stores::login_marks(harness.store()),
        }
    }

    /// Whose its stores are, in the table of every store ([`super::stores`]).
    pub const fn store(self) -> super::stores::Whose {
        use super::stores::Whose;
        match self {
            Self::Claude => Whose::Claude,
            Self::Pi => Whose::Pi,
            Self::Devin => Whose::Devin,
            Self::Codex => Whose::Codex,
            Self::Muse => Whose::Muse,
            Self::Agy => Whose::Agy,
        }
    }

    /// What to do about a machine that has no login for it.
    pub(super) const fn log_in(self) -> &'static str {
        match self {
            Self::Claude => "log in by running `claude` once",
            Self::Pi => "log in by running `pi` once",
            Self::Devin => "log in with `devin auth login`",
            Self::Codex => "log in with `codex login`, or name its home in CODEX_HOME",
            Self::Muse => "log in with `muse login`",
            Self::Agy => "sign in with `agy` in its kept home (CF_AGY_HOME names it)",
        }
    }
}

/// What a version read of an installed CLI is given: the machine's search path and system
/// variables as `lookup` has them, and the kit's own folders (`scratch`) for every variable that
/// says where a home, a login or a setting is, `CLAUDE_CONFIG_DIR` being `config` where a run has
/// one of its own. Never the machine's `HOME`, `APPDATA`, a harness's home or the XDG folders.
fn probe_vars(
    lookup: &dyn Fn(&str) -> Option<String>,
    scratch: &Path,
    config: Option<&Path>,
) -> Vec<(String, String)> {
    let mut vars: Vec<(String, String)> = [
        "PATH",
        "PATHEXT",
        "SystemRoot",
        "WINDIR",
        "ComSpec",
        "SYSTEMDRIVE",
        "LANG",
        "USER",
        "LOGNAME",
        "USERNAME",
        "TEMP",
        "TMP",
        "TMPDIR",
    ]
    .into_iter()
    .filter_map(|name| Some((name.to_owned(), lookup(name)?)))
    .collect();
    let home = scratch.join("home");
    let text = |path: &Path| path.to_string_lossy().into_owned();
    // Every variable a program finds a home by, below the kit's: the same list a stand-in test
    // process and the Admin daemon are given, so that no variable of it is the machine's
    // (`CFFIXED_USER_HOME` and the Windows profile's two halves included).
    for (name, value) in crate::standin_process::home_vars(&home) {
        if name != "CLAUDE_CONFIG_DIR" {
            vars.push((name.to_owned(), text(&value)));
        }
    }
    vars.push(("XDG_RUNTIME_DIR".to_owned(), text(&home.join(".run"))));
    vars.push((
        "CLAUDE_CONFIG_DIR".to_owned(),
        text(&config.map_or_else(|| home.join(".claude"), Path::to_path_buf)),
    ));
    vars
}

/// A harness installed on this machine, as its windows run it: its command,
/// the home its login is read from, and the folder of Node, which one that npm
/// installed needs on the `PATH` to start (on Windows its command is a shim
/// that starts Node).
///
/// A window reads its login by variables of its environment, which the rig
/// sets to a home of its own: Codex's is `CODEX_HOME`, and its `home` is that
/// folder; every other one's is the user's own home (`HOME`, with the folders
/// of the XDG layout below it), and its `home` is that.
#[derive(Debug, Clone)]
pub struct Installed {
    harness: Harness,
    command: PathBuf,
    home: PathBuf,
    node: Option<PathBuf>,
    /// The config folder its windows run on, where they are not on the person's own
    /// ([`Installed::claude_config`]).
    claude_config: Option<Arc<dyn ClaudeConfig>>,
    /// The home of the run's own its windows run on in place of the person's, with a copy
    /// of the login ([`Installed::isolation`]).
    isolation: Option<Arc<Isolation>>,
    /// The run's own Pi, where this is Pi ([`installed_pi`]): its command is that Pi's launcher.
    own_pi: Option<Arc<super::own_pi::OwnPi>>,
    /// agy: the owner's program and home, which the run watches and never runs (`command` is a
    /// copy of it in a folder of the run's own, held here so that it lasts as long as this).
    owner_program: Option<Arc<OwnProgram>>,
    /// The guard of the owner's Pi folder, owed from its first look until the rig is torn down
    /// ([`OwnerGuard`]): set by the install alone, and nothing takes it away, so that no case can
    /// end it early (T-2471 finding 3).
    pi_guard: Option<Arc<Isolation>>,
}

/// The kit's copy of a harness's program, kept by a rig's configuration so that it is there as
/// long as the configuration is: no variable of its own, and nothing to say at the end.
#[derive(Debug)]
struct KeptCopy(Arc<OwnProgram>);

impl HarnessHome for KeptCopy {
    fn vars(&self) -> Result<Vec<(String, String)>> {
        Ok(Vec::new())
    }

    fn described(&self) -> String {
        format!("the kit's copy of {}", self.0.owner_command.display())
    }

    fn finish(&self) -> Result {
        Ok(())
    }
}

/// The owner's program of a harness the kit runs a copy of ([`super::agy_home`]), and where it
/// is looked at: its launcher's link and its folder, by the owner's home.
#[derive(Debug)]
pub struct OwnProgram {
    owner_command: PathBuf,
    owner_home: PathBuf,
    /// The folder the copy is in, taken away with the run.
    _copy: crate::door::Made,
}

impl Installed {
    /// A `harness` whose command is `command` and whose login is read from `home`.
    pub fn at(harness: Harness, command: impl Into<PathBuf>, home: impl Into<PathBuf>) -> Self {
        Self {
            harness,
            command: command.into(),
            home: home.into(),
            node: None,
            claude_config: None,
            isolation: None,
            own_pi: None,
            owner_program: None,
            pi_guard: None,
        }
    }

    /// This harness, run from `copy`, a copy of the owner's program `owner` made for the run
    /// (kept in `folder`, which goes with the run); the owner's launcher is what a run watches.
    #[must_use]
    pub fn running_a_copy_of(
        mut self,
        owner: PathBuf,
        owner_home: PathBuf,
        folder: crate::door::Made,
    ) -> Self {
        self.owner_program = Some(Arc::new(OwnProgram {
            owner_command: owner,
            owner_home,
            _copy: folder,
        }));
        self
    }

    /// The program and the home whose launcher the run's guard looks at: the owner's, where the
    /// run runs a copy of it, else this harness's own.
    fn watched_launcher(&self) -> (&Path, Owned) {
        match &self.owner_program {
            Some(own) => (
                &own.owner_command,
                Account::this().named(&own.owner_home, Purpose::Guard),
            ),
            None => (&self.command, self.owner()),
        }
    }

    /// The run's own Pi, where this is Pi ([`installed_pi`]).
    pub fn own_pi(&self) -> Option<&Arc<super::own_pi::OwnPi>> {
        self.own_pi.as_ref()
    }

    /// This Pi, whose agent folder is given the case's own extension `source`, a file of the
    /// checkout (`crates/cf-e2e/tests/pi-extensions/<name>.js`, or `.ts`: Pi 1.7.0 finds only those
    /// two in the folder, `core/extensions/loader.js`), copied through the write door into
    /// `<agent>/extensions/`, where Pi finds extensions of its folder by itself (K4 section 7). A source that resolves outside the checkout, or inside a store, is refused. The name it
    /// is copied by is its file's name in the repository.
    pub fn with_pi_extension(self, source: &str) -> Result<Self> {
        use super::pi_said::PiSaid;
        let isolation = self
            .isolation
            .as_ref()
            .filter(|_| self.own_pi.is_some())
            .ok_or(PiSaid::NoRunsPi)?;
        let checkout = crate::door::reads::canonicalize(checkout::root())
            .map_err(|_| PiSaid::ExtensionOutside)?;
        let real = crate::door::reads::canonicalize(checkout::path(source))
            .map_err(|_| PiSaid::ExtensionOutside)?;
        let name = real
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".js") || name.ends_with(".ts"))
            .ok_or(PiSaid::ExtensionOutside)?;
        if !real.starts_with(&checkout)
            || crate::door::inside_protected(&real)
            || !crate::door::reads::is_file(&real)
        {
            return Err(PiSaid::ExtensionOutside.into());
        }
        let text =
            crate::door::reads::read_to_string(&real).map_err(|_| PiSaid::ExtensionOutside)?;
        isolation.write("PI_CODING_AGENT_DIR", &format!("extensions/{name}"), &text)?;
        Ok(self)
    }

    /// This harness, whose windows also find Node in the folder `node`.
    #[must_use]
    pub fn with_node(mut self, node: impl Into<PathBuf>) -> Self {
        self.node = Some(node.into());
        self
    }

    /// This harness, whose windows run on the config folder `claude_config` gives
    /// them: Claude Code's, on a copy of the machine's login ([`login`]).
    #[must_use]
    pub fn with_claude_config(mut self, claude_config: Arc<dyn ClaudeConfig>) -> Self {
        self.claude_config = Some(claude_config);
        self
    }

    /// The config folder its windows run on, if it is not the person's own.
    pub fn claude_config(&self) -> Option<&Arc<dyn ClaudeConfig>> {
        self.claude_config.as_ref()
    }

    /// This harness, whose windows run on `isolation`, a home of the run's own with a copy of
    /// the person's login, and none of the person's variables for it ([`isolation`](super::isolation)).
    #[must_use]
    pub fn with_isolation(mut self, isolation: Arc<Isolation>) -> Self {
        self.isolation = Some(isolation);
        self
    }

    /// The home of the run's own its windows run on, if they are not on the person's.
    pub fn isolation(&self) -> Option<&Arc<Isolation>> {
        self.isolation.as_ref()
    }

    /// This harness, whose home of the run's own, if it has one, is made in `folder` as
    /// `folder` spells it ([`Isolation::made_in`]), for a run that takes `planned`.
    pub fn with_homes_in(mut self, folder: &Path, planned: Duration) -> Result<Self> {
        // The run's Pi has its home in its own root, and nowhere else (K4).
        if self.own_pi.is_some() {
            return Err(super::pi_said::PiSaid::NotGround {
                why: super::pi_said::NotGround::Outside,
            }
            .into());
        }
        // agy runs in its kept home as it stands, wherever the case would put a home.
        if self.isolation.is_some() && self.harness != Harness::Agy {
            self.isolation = Isolation::of_machine_lasting(self.harness, self.owner(), planned)?
                .map(|isolation| Arc::new(isolation.made_in(folder)));
        }
        Ok(self)
    }

    /// The variables a program of this harness that a case starts itself, outside a rig, is
    /// given (a server it speaks to), so that it runs on the run's own home as the rig's windows
    /// do ([`Isolation`], which a rig gives its windows itself) and never on the person's:
    /// started on the case's own environment, Codex's app-server ran on `~/.codex` (T-1039).
    /// One with no home of the run's own is refused: a case that is its own home gives its
    /// program that home itself.
    pub fn home_outside_a_rig(&self) -> Result<Vec<(String, String)>> {
        match &self.isolation {
            Some(isolation) => {
                let vars = isolation.standalone_vars()?;
                if vars.is_empty() {
                    return Err(Error::Daemon(format!(
                        "{}'s isolation names no variable of the run's own: a program of it outside a rig would run on the caller's home",
                        self.harness.name()
                    )));
                }
                Ok(vars)
            }
            None => Err(Error::Daemon(format!(
                "{} has no home of the run's own to start a program of it on outside a rig",
                self.harness.name()
            ))),
        }
    }

    /// The variables the kit gives its windows (its Claude Code config folder, its home of the
    /// run's own), for a read of it with no rig and no window: `harness-ask`'s (CHF-03's model
    /// lists). [`Installed::finish_homes`] is the look at the person's setup after it.
    pub fn home_vars(&self) -> Result<Vec<(String, String)>> {
        let mut vars = Vec::new();
        if let Some(config) = &self.claude_config {
            let folder = config.folder()?;
            vars.push((
                "CLAUDE_CONFIG_DIR".to_owned(),
                folder.to_string_lossy().into_owned(),
            ));
        }
        if let Some(isolation) = &self.isolation {
            vars.extend(isolation.standalone_vars()?);
        }
        // A read of the run's Pi finds its launcher, and no other `pi` (K4 section 2).
        if let Some(own) = &self.own_pi {
            vars.retain(|(name, _)| name != "PATH");
            vars.push(("PATH".to_owned(), own.search_path()));
        }
        // An empty list reads as "nothing to set", and a program started on it runs on the
        // person's own home: refused, for every harness and both platforms.
        if vars.is_empty() {
            return Err(Error::Daemon(format!(
                "{} has no variables that isolate it (its isolation is the rig's own launcher, or none): a read of its own program outside a rig would run on the person's own home; use the kit's rig or a copied home",
                self.harness.name()
            )));
        }
        Ok(vars)
    }

    /// What a read on [`Installed::home_vars`] came to: an error that names what it changed
    /// of the person's setup or login, as a rig's end says it.
    pub fn finish_homes(&self) -> Result {
        let config = self
            .claude_config
            .as_ref()
            .map_or(Ok(()), |config| config.finish());
        let home = self
            .isolation
            .as_ref()
            .or(self.pi_guard.as_ref())
            .map_or(Ok(()), |isolation| isolation.finish());
        config.and(home)
    }

    /// This harness, whose windows are given no home of the run's own: for a case that is
    /// its own home, whose rig is given a `HOME` with the harness's folder in it, made for the
    /// case, and none of the person's is read or written. The case says why it is its own.
    #[must_use]
    pub fn on_own_home(mut self) -> Self {
        self.isolation = None;
        self
    }

    /// Which harness it is.
    pub fn harness(&self) -> Harness {
        self.harness
    }

    /// Where its command is.
    pub fn command(&self) -> &Path {
        &self.command
    }

    /// The home its login is read from, as a name: what is read of it is read as a source.
    pub fn home(&self) -> &Path {
        &self.home
    }

    /// The home its login is read from, as the owner's files are read: a source, for the
    /// copies and the guards the run makes of it.
    pub fn owner(&self) -> Owned {
        Account::this().named(&self.home, Purpose::Guard)
    }

    /// The version it says it is, as its first line says it; `unknown` when it
    /// says none.
    pub fn version(&self) -> String {
        self.version_with_config(None)
    }

    /// Probe Claude using the config of the run's own, including for the version command.
    pub fn version_in_claude_config(&self, config: &Path) -> String {
        self.version_with_config(Some(config))
    }

    fn version_with_config(&self, config: Option<&Path>) -> String {
        // The run's Pi's version is its checked release file's: no Pi is started for it (K4).
        if let Some(own) = &self.own_pi {
            return own.version().to_owned();
        }
        // Muse's version is the file beside its launcher, as the product reads it: no Muse is
        // started for it, for a start outside its file sandbox reaches the owner's stores
        // (T-1997 finding 4).
        if self.harness == Harness::Muse {
            return Account::this()
                .program(&self.command, Purpose::Guard)
                .parent()
                .and_then(|folder| folder.join(".muse-version").read_to_string().ok())
                .map(|said| said.trim().to_owned())
                .filter(|said| !said.is_empty())
                .unwrap_or_else(|| "unknown".to_owned());
        }
        let word = if self.harness == Harness::Devin {
            "version"
        } else {
            "--version"
        };
        // The program is asked on the kit's own folders, never the machine's: a version read of
        // an installed CLI may read or write its settings and its home (T-1957). The machine's
        // search path and system variables are all it is given of the machine.
        let scratch = crate::door::made("consensflow-live-version-").ok();
        let Some(scratch) = scratch else {
            return "unknown".to_owned();
        };
        let mut probe = Run::harness(self.harness.name(), &self.command)
            .arg(word)
            .vars(
                probe_vars(&own_var, scratch.path(), config)
                    .into_iter()
                    .chain(
                        super::launcher::updates_off_of(self.harness)
                            .iter()
                            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
                    ),
            );
        // agy is asked on its kept home, never the owner's: it makes its folders in the home it
        // is run in.
        if self.harness == Harness::Agy {
            probe = probe.vars(super::agy_home::home_vars(&self.home));
        }
        let ran = probe.run().ok().filter(|ran| ran.code == Some(0));
        let line = ran
            .as_ref()
            .and_then(|ran| ran.stdout.lines().next().map(|line| line.trim().to_owned()))
            .filter(|line| !line.is_empty())
            .unwrap_or_else(|| "unknown".to_owned());
        // A process it left held its output open: what it said is all that was read.
        if ran.is_some_and(|ran| ran.held) {
            format!("{line} (a process it left held its output open)")
        } else {
            line
        }
    }

    /// The folders its windows need on their `PATH`: its command's, and Node's
    /// where that is another.
    fn folders(&self) -> Vec<&Path> {
        let folder = self.command.parent().unwrap_or_else(|| Path::new(""));
        let mut folders = vec![folder];
        if let Some(node) = self.node.as_deref().filter(|node| *node != folder) {
            folders.push(node);
        }
        folders
    }

    /// The person's home, where the project folders of a window of this harness are made below:
    /// a field of the rig ([`crate::rig::Config::project_home`]) and in no environment. The
    /// window's own `HOME`, `USERPROFILE`, XDG folders and harness folder are the run's (the
    /// rig's private home, and the isolation the rig sets last, [`Installed::isolation`]): a
    /// home-relative lookup of a harness, or of a program it starts, never reaches the person's
    /// `.claude.json`, `.codex`, `.config`, Keychain files or login (K3 review T-1978, 2; T-2000
    /// finding 1: `CF_KIT_PROJECT_HOME` was in every window's environment).
    fn project_home(&self) -> PathBuf {
        match &self.isolation {
            Some(isolation) => PathBuf::from(isolation.owner_home().to_argument()),
            None => self.home.clone(),
        }
    }

    /// A rig whose windows run the stand-in `stand_in` for Claude and find this
    /// harness, logged in as the machine is.
    pub fn rig(&self, stand_in: impl Into<PathBuf>) -> Config {
        rig(std::slice::from_ref(self), stand_in)
    }
}

/// What a Windows window reads of the machine besides what every program of a
/// rig is given already (the system's own folders, the user's name, `TEMP` and
/// the command interpreter, which the rig and `process` pass): the folders the
/// user's settings and the programs are in, and what Node describes the machine
/// by. Devin keeps its settings and sessions under `APPDATA`.
const WINDOWS: [&str; 7] = [
    "ProgramData",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "CommonProgramFiles",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
    "OS",
];

/// The variables of [`WINDOWS`] that `machine` has, in the order they are listed,
/// where `windows` says the run is on Windows; on another machine there are none.
fn windows_environment(
    machine: &dyn Fn(&str) -> Option<String>,
    windows: bool,
) -> Vec<(String, String)> {
    if !windows {
        return Vec::new();
    }
    WINDOWS
        .into_iter()
        .filter_map(|name| Some((name.to_owned(), machine(name)?)))
        .collect()
}

/// Where the report of a rig built for the real harnesses is kept, from the checkout's
/// root: under its build folder, not in the machine's temp folder. The windows of such a
/// rig show what a real harness drew with the person's login, which no masker is sure to
/// hide, and the temp folder would keep it for good; a clean of the build folder takes
/// this away. CI uploads it for a failed job (ten cases of the rig suite build on this
/// rig with the stand-in, and hold no real harness's output there).
const REPORTS: &str = "app/src-tauri/target/live-reports";

/// A rig whose windows run the stand-in `stand_in` for Claude and find every
/// harness of `installs`, logged in as the machine is: each one's command's
/// folder, and Node's where it is another, are on their `PATH` (in the order
/// given, none twice), and the variables they read their logins by are the
/// machine's. The windows of the machine's Claude Code run on a config folder of
/// the run's own, with a copy of its login ([`Installed::claude_config`]), which is
/// the one the daemon reads Claude's records in as well: a copy of the machine's login,
/// or of the one a run's caller copied into a folder it named (`--claude-config`, read in
/// [`installed_for`] and nowhere else; that folder is read and never written). A Claude
/// that has none (a stand-in, or a machine's whose login is none the kit can copy) reads its
/// config where `CLAUDE_CONFIG_DIR` does not point, so a rig that has it has the variable
/// unset. The windows have a locale that draws their screens, and the user's name, which a
/// harness may ask the system's keychain by; on Windows they also have the machine's own
/// folders for settings and programs ([`WINDOWS`]).
///
/// The kit's own copy of the login is seeded with the trust a person's own has for the run's
/// folders ([`seed_claude_trust`]).
pub fn rig(installs: &[Installed], stand_in: impl Into<PathBuf>) -> Config {
    rig_keeping_claude_in(installs, stand_in, None)
}

/// The folder below `home` that a run's live folders are made in ([`live_folder_in`]).
pub fn live_root(home: &Path) -> PathBuf {
    home.join(".consensflow-candidate").join("live")
}

/// Seeds the Claude config folder `config`, the kit's copy of the login ([`super::login::Login`],
/// a folder this run made through the door) with what a person's own config holds of the folders
/// a run's windows open in: they are below a folder the person said yes to (the owner's
/// `~/.claude.json` keeps `projects["<home>"].hasTrustDialogAccepted`, T-629), so Claude Code
/// asks in a new repository there and not in a plain folder. A config made fresh trusts nothing,
/// and asked even in a plain folder (`live folder-trust`'s fresh case, T-523). Its `.claude.json`
/// is given the live folders' root as trusted, merged into what it holds.
///
/// It writes only in a folder this run made, and never through a link at the file: the owner's
/// own config, a folder another run made and one a person made are refused, and so is a
/// `.claude.json` that is a link.
pub fn seed_claude_trust(config: &Path, home: impl Into<Owned>) -> Result {
    seed_claude_trust_checked(config, &home.into(), true)
}

/// Seed a login-only parity config without looking up the owner's Claude folder.
pub(super) fn seed_claude_trust_login_only(config: &Path, home: impl Into<Owned>) -> Result {
    seed_claude_trust_checked(config, &home.into(), false)
}

fn seed_claude_trust_checked(config: &Path, home: &Owned, check_owner: bool) -> Result {
    let real =
        |path: &Path| crate::door::reads::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let config = real(config);
    if check_owner {
        let owners = home.join(".claude");
        let owners = owners.real().unwrap_or(owners);
        let home_real = home.real().unwrap_or_else(|_| home.clone());
        if home_real.is_path(&config) || owners.holds(&config) {
            return Err(Error::Daemon(format!(
                "{} is the owner's own Claude config, which a run never writes",
                config.display()
            )));
        }
    }
    if !crate::door::is_made_or_below(&config) {
        return Err(Error::Daemon(format!(
            "{} is no folder this run made, so its trust is not written",
            config.display()
        )));
    }
    let file = config.join(".claude.json");
    if crate::door::reads::is_symlink(&file) {
        return Err(Error::Daemon(format!(
            "{} is a link, which a write would go through",
            file.display()
        )));
    }
    let mut held: serde_json::Value = crate::door::reads::read_to_string(&file)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}));
    if !held["projects"].is_object() {
        held["projects"] = serde_json::json!({});
    }
    let root = claude_project_key(&live_root(Path::new(&home.to_argument())).to_string_lossy());
    held["projects"][&root]["hasTrustDialogAccepted"] = serde_json::Value::Bool(true);
    crate::door::write(&file, held.to_string())
}

/// A folder as Claude Code keeps it in the record of its projects (the keys of `projects` in
/// its `.claude.json`): on Windows with `/` where the system writes `\` (its own
/// `normalizePathForConfigKey`, read in 2.1.312; on zeewin and zeewin2 a suite that looked for
/// a yes under the system's separator found none), as the system writes it elsewhere.
pub fn claude_project_key(folder: &str) -> String {
    project_key(folder, cfg!(windows))
}

/// [`claude_project_key`] for a system that is Windows (`windows`) or is not. A folder the
/// system canonicalized has Windows' verbatim prefix (`\\?\C:\Users\…`), which Claude Code never
/// sees in the folder it works in.
fn project_key(folder: &str, windows: bool) -> String {
    if windows {
        folder
            .strip_prefix(r"\\?\")
            .unwrap_or(folder)
            .replace('\\', "/")
    } else {
        folder.to_owned()
    }
}

/// [`rig`], whose Claude windows keep their config in the folder `claude_config`
/// (`CLAUDE_CONFIG_DIR`), a throwaway one that holds a copy of the login: none of
/// the owner's Claude files is read or written.
pub fn rig_with_claude_config(
    installs: &[Installed],
    stand_in: impl Into<PathBuf>,
    claude_config: &Path,
) -> Config {
    let folder = claude_config.to_string_lossy().into_owned();
    rig_keeping_claude_in(installs, stand_in, Some(folder))
}

/// The guard of the owner's Pi folder of a rig whose windows run on a case's own home: no
/// variable and no folder of its own, and its end look, with its line, when the rig's homes are
/// finished, which is after its windows are gone.
#[derive(Debug)]
struct OwnerGuard(Arc<Isolation>);

impl HarnessHome for OwnerGuard {
    fn vars(&self) -> Result<Vec<(String, String)>> {
        Ok(Vec::new())
    }

    fn described(&self) -> String {
        "the guard of the owner's Pi folder".to_owned()
    }

    fn finish(&self) -> Result {
        self.0.finish()
    }
}

/// [`rig`], whose Claude windows keep their config in `claude_config` where it names a
/// folder.
fn rig_keeping_claude_in(
    installs: &[Installed],
    stand_in: impl Into<PathBuf>,
    claude_config: Option<String>,
) -> Config {
    let machine = |name: &str| own_var(name);
    let mut config = Config::new(stand_in)
        .var("LANG", "en_US.UTF-8")
        .reports_in(checkout::path(REPORTS));
    for name in ["USER", "LOGNAME"] {
        if let Some(value) = machine(name) {
            config = config.var(name, value);
        }
    }
    for (name, value) in windows_environment(&machine, cfg!(windows)) {
        config = config.var(&name, value);
    }
    // One rig, one project base: the run's Pi beside another real harness is refused (K4 section
    // 5), here as when the seats were judged.
    let real: Vec<Harness> = installs.iter().map(|install| install.harness).collect();
    if let Err(mixed) = super::seats::judged(&real) {
        panic!("{mixed} (a rig's seats are judged before anything is installed: live::seats)");
    }
    let mut folders: Vec<&Path> = Vec::new();
    for install in installs {
        for folder in install.folders() {
            if !folders.contains(&folder) {
                folders.push(folder);
                config = config.also_on_path(folder);
            }
        }
        config = config.project_home(install.project_home());
        if let Some(isolation) = install.isolation() {
            config = config.isolated(Arc::clone(isolation) as Arc<dyn HarnessHome>);
        } else if let Some(own) = install.own_pi() {
            // A case that is its own home still runs the run's Pi, and its rig is held to it.
            config = config.isolated(Arc::new(super::own_pi::OwnPiHome(Arc::clone(own))));
        }
        // A case that is its own home still owes the owner the guard's end look, after the rig's
        // windows are gone.
        if let (None, Some(guard)) = (install.isolation(), &install.pi_guard) {
            config = config.isolated(Arc::new(OwnerGuard(Arc::clone(guard))));
        }
        // The owner's launcher of every harness the rig seats is looked at when the rig starts
        // and when it ends, whatever home the harness runs on (T-1082).
        let (watched, watched_home) = install.watched_launcher();
        let guard = Guard::new(install.harness, watched, watched_home);
        let guard = if install
            .claude_config()
            .is_some_and(|config| config.keeps_its_findings())
        {
            guard.leaving_the_keychain_to_the_login()
        } else {
            guard
        };
        config = config.isolated(Arc::new(guard));
        // agy is held on Windows by the product until its live check passes there: the kit's own
        // launcher for its copy (the rig's `agy` shim, run by the copy) is what lifts that gate
        // for this run, never a variable alone (T-1903 finding 16); on the Mac it is no gate.
        if install.harness == Harness::Agy {
            config = config.agy(&install.command);
        }
        // The kit's copy of a program lasts as long as the rig's configuration does, however
        // many times the configuration is cloned or the `Installed` it came from is dropped
        // (T-1885 finding 2: the copy went at the end of `Members::start`).
        if let Some(own) = &install.owner_program {
            config = config.isolated(Arc::new(KeptCopy(Arc::clone(own))));
        }
        if install.harness == Harness::Muse {
            config = config.muse_live(muse_of(install), &install.home);
        }
        if install.harness == Harness::Claude {
            // A folder the run was given wins: its caller made it and copied the login
            // into it. Otherwise the kit's own copy of the login, where it has one.
            config = match (&claude_config, install.claude_config()) {
                (Some(folder), _) => config.var("CLAUDE_CONFIG_DIR", folder.clone()),
                (None, Some(kept)) => config.claude_config(Arc::clone(kept)),
                (None, None) => config.unset("CLAUDE_CONFIG_DIR"),
            };
        }
    }
    config
}

/// The machine's Muse that `install` names, as its rig's own launcher runs it: a rig that seats
/// Muse runs it through that launcher, which gives its windows the rig's folders and the
/// run's home and a Mac sandbox ([`crate::muse::write_live_stand_in`]), and never on
/// the person's own `~/.config/muse` and `~/.local/share/muse` (T-946: the members kit's live
/// pacing run wrote them). A Muse the launcher cannot be made for stops the run before anything
/// is spent.
///
/// On Windows, which has no `exec`, the rig's Muse is the `muse-stand-in` program of this crate
/// ([`crate::muse::Installed::through`]), found beside the test program that runs
/// ([`muse_stand_in_beside`]): it runs the machine's Muse in the rig's own folders on a copy of the
/// person's login (T-1084), where before this kit refused a rig that seats Muse there (T-985).
fn muse_of(install: &Installed) -> crate::muse::Installed {
    crate::standin_process::require_home(&install.home, "Muse home lookup");
    crate::standin_process::require_watch_path(&install.command, "Muse launcher lookup");
    let folder = install
        .command
        .parent()
        .map(|folder| folder.to_string_lossy().into_owned())
        .unwrap_or_default();
    let place = install.home.join(".local").join("bin");
    let found = crate::muse::installed_on(&folder, Some(&place)).unwrap_or_else(|why| {
        panic!("a rig that seats Muse runs it through its own launcher, and {why}")
    });
    if !cfg!(windows) {
        return found;
    }
    let program = std::env::current_exe().unwrap_or_else(|why| {
        panic!("a rig that seats Muse on Windows finds its stand-in beside the test program, and the test program is not known: {why}")
    });
    let stand_in = muse_stand_in_beside(&program);
    assert!(
        stand_in.is_file(),
        "a rig that seats Muse on Windows runs it through the `muse-stand-in` program of cf-e2e, which cargo builds beside the tests, and {} is not there",
        stand_in.display()
    );
    found.through(&stand_in.to_string_lossy())
}

/// Where the rig's Muse on Windows, the `muse-stand-in` program of this crate, is for the test
/// program `test_program`: one folder above the tests' own. Cargo puts a package's programs in
/// `target/debug` and its tests in `target/debug/deps`, and builds the programs before it runs a
/// test.
fn muse_stand_in_beside(test_program: &Path) -> PathBuf {
    let programs = test_program
        .parent()
        .and_then(Path::parent)
        .unwrap_or_else(|| Path::new("."));
    programs.join(format!("muse-stand-in{}", std::env::consts::EXE_SUFFIX))
}

/// A rig for `installs`, one of which is the machine's Claude Code, whose Claude
/// windows are the stand-in agent's (`stand_in`) where the agent's model is
/// `fake` or `fake-chief`, and the real Claude Code's otherwise, started through
/// [`shimmed_claude`] (made in `folder`). The stand-ins write their records where
/// the real Claude Code's windows write theirs, which is where the daemon reads
/// Claude's: the config folder of the run's own ([`rig`]).
pub fn rig_with_stand_ins(
    installs: &[Installed],
    folder: &Path,
    stand_in: &Path,
) -> Result<Config> {
    rig_with_stand_in_seats(installs, folder, stand_in, &[])
}

/// [`rig_with_stand_ins`], where the windows of the stand-in seats `names` (each seat's model is
/// its own name) are the stand-in's too: the run says which seats are stand-ins, and the shim
/// routes no other (B27).
pub fn rig_with_stand_in_seats(
    installs: &[Installed],
    folder: &Path,
    stand_in: &Path,
    names: &[String],
) -> Result<Config> {
    let claude = installs
        .iter()
        .find(|install| install.harness == Harness::Claude)
        .ok_or_else(|| Error::Program {
            action: "find",
            program: Harness::Claude.name().to_owned(),
            source: io::Error::new(
                io::ErrorKind::NotFound,
                "a rig whose Claude windows are the real Claude Code's and the stand-in's needs Claude Code installed",
            ),
        })?;
    let shim = shimmed_claude_for(folder, claude.command(), stand_in, names)?;
    Ok(rig(installs, shim))
}

/// The machine's `harness`, found as a person's shell finds it, with the home
/// its login is read from. A machine without it, or without the home it logs
/// in at, is an error that says what to do. The logins it runs on must last a case
/// of the length [`PLANNED`] and its margin; a case that is longer says so
/// ([`installed_for`], [`Log::lasting`](super::Log::lasting)).
pub fn installed(harness: Harness) -> Result<Installed> {
    installed_for(harness, PLANNED)
}

/// [`installed`], for a case planned to take `planned`: the logins its windows run on must
/// last that much and [`super::isolation::MARGIN`] when the home is made, or the run is refused.
pub fn installed_for(harness: Harness, planned: Duration) -> Result<Installed> {
    installed_with_owner_check(harness, planned, true)
}

/// Claude parity reads only the login; it cannot inspect the owner's Claude configuration
/// to watch that configuration before and after the case.
pub fn installed_for_claude_parity(planned: Duration) -> Result<Installed> {
    installed_with_owner_check(Harness::Claude, planned, false)
}

fn installed_with_owner_check(
    harness: Harness,
    planned: Duration,
    watch_owner: bool,
) -> Result<Installed> {
    // Pi is the run's own, never the machine's (K4): a case that asks for Pi alone is seated so.
    if harness == Harness::Pi {
        return installed_pi(&super::seats::seated(&[Harness::Pi])?, planned);
    }
    let name = harness.name();
    let command = command(name)?;
    if harness == Harness::Agy {
        return agy_installed(command, &self::home()?);
    }
    let home = home_of(
        harness,
        own_var("CODEX_HOME"),
        own_var("HOME").or_else(|| own_var("USERPROFILE")),
    )
    .ok_or_else(|| Error::Program {
        action: "find the home of",
        program: name.to_owned(),
        source: io::Error::new(
            io::ErrorKind::NotFound,
            "this run has neither a home nor CODEX_HOME to look for its login in",
        ),
    })?;
    let places = login_places(harness, &home, own_var("APPDATA").as_deref(), cfg!(windows));
    // Claude parity will check the login itself when it creates the run's config.
    // Do not even probe the owner's other Claude configuration for a login mark.
    if (harness != Harness::Claude || watch_owner) && !has_login(&places) {
        return Err(no_login(harness, &places));
    }
    let installed = with_homes(Installed::at(harness, command, home), planned, watch_owner)?;
    // A machine with no Node has a harness that needs none (a native one).
    Ok(match command_folder("node") {
        Some(node) => installed.with_node(node),
        None => installed,
    })
}

/// Whether agy's kept home `kept` is there: a look through a source.
fn is_a_folder(kept: &Path) -> bool {
    Account::this().named(kept, Purpose::Guard).is_a_folder()
}

/// agy, as the kit runs it: from a copy of the owner's program made before anything is asked of
/// it, in the kept home as it stands, which agy itself says is signed in (`agy models` there). The
/// owner's home and the owner's `~/.gemini` are never looked in, and no login is copied.
fn agy_installed(owner: PathBuf, user: &Path) -> Result<Installed> {
    let kept = super::agy_home::kept(user)?;
    let (folder, copy) = super::agy_home::own_copy(&owner)?;
    // The copy itself is asked, never the launcher that confines it.
    let program = folder.path().join(super::agy_home::PROGRAM);
    if !super::agy_home::knows_file_login(&program)? {
        return Err(Error::Daemon(super::agy_home::without_file_login(&program)));
    }
    if !is_a_folder(&kept) || !super::agy_home::signed_in(&copy, &kept)? {
        return Err(no_agy_login(&owner, kept));
    }
    let isolation = Isolation::agy(Account::this().named(user, Purpose::Guard), &kept);
    Ok(Installed::at(Harness::Agy, copy, kept)
        .running_a_copy_of(owner, user.to_path_buf(), folder)
        .with_isolation(Arc::new(isolation)))
}

/// `installed`, whose windows run on a home of the run's own: Claude Code's on a config
/// folder with a login copied from the machine's, the others' (Codex, Pi, Devin) on a home
/// with a copy of the login and none of the person's other files, and the person's setup
/// checked when the run is over. Claude parity asks for no owner-configuration reads,
/// so it checks its login but cannot check the owner's other Claude files. Every harness
/// found goes through here, so that no live case has to make its login copy.
fn with_homes(mut installed: Installed, planned: Duration, watch_owner: bool) -> Result<Installed> {
    let harness = installed.harness;
    if harness == Harness::Claude {
        // The one place the flag is read: a folder the run's caller copied a login into is the
        // login's source, in place of the machine's, and is never written.
        let login = match super::option("claude-config") {
            Some(folder) => Some(Login::of_folder(Path::new(&folder), lasting(planned))?),
            None => Login::of_machine_lasting(lasting(planned)),
        };
        if let Some(login) = login {
            let login = if watch_owner {
                login
            } else {
                login.without_owner_config_reads()
            };
            installed = installed.with_claude_config(Arc::new(login));
        }
    }
    if let Some(isolation) = Isolation::of_machine_lasting(harness, installed.owner(), planned)? {
        installed = installed.with_isolation(Arc::new(isolation));
    }
    Ok(installed)
}

/// The run's own Pi, for a rig whose real seats `seated` judged (K4 sections 1 and 3): the seed
/// first (the one provider's login of the run's model, which must last `planned` and its margin,
/// refused in fixed words before anything is installed), then the pinned Pi installed into a new
/// root in the run's base and checked, then the run's Pi home in that root with the seed. The
/// account's own Pi is never started, and no `pi` is looked for on the search path: what it needs
/// of the machine is a stored Pi login, Node and npm.
pub fn installed_pi(seated: &super::seats::Seated, planned: Duration) -> Result<Installed> {
    use super::own_pi::{pin, OwnPi, Tools};
    use super::pi_said::PiSaid;
    if !seated.has_pi() {
        return Err(PiSaid::NoRunsPi.into());
    }
    let pin = pin();
    pin.proved_here()?;
    let asked = super::option("pi");
    // A release's check (`--release-check`) refuses a pin that is behind the newest published.
    let release_check = super::option("release-check").is_some();
    let newest = if asked.as_deref() == Some("newest") || release_check {
        super::own_pi::newest_published()
    } else {
        None
    };
    pin.asked(asked.as_deref(), newest.as_deref())?;
    pin.current(release_check, newest.as_deref())?;
    let home = home_of(
        Harness::Pi,
        None,
        own_var("HOME").or_else(|| own_var("USERPROFILE")),
    )
    .ok_or(PiSaid::NoLogin {
        providers: Vec::new(),
        others: 0,
    })?;
    let owner = Account::this().named(&home, Purpose::Guard);
    let models = super::agents::asked_for(Harness::Pi)?;
    let model = models.of(Harness::Pi).name.clone();
    // Before anything of Pi is installed or started: the guard's first look at the owner's Pi
    // folder, by metadata alone, and the seed, from the one read of the login file. A login that
    // is missing, of a shape the kit does not take, or that runs short refuses the run here.
    let before = Isolation::pi_before(&owner, std::slice::from_ref(&model), planned)?;
    let kind = before.kind();
    let provider = super::isolation::provider_of(&model)
        .as_deref()
        .and_then(|provider| pin.catalog.provider(provider))
        .ok_or(PiSaid::ModelNotInCatalog)?;
    super::said(&login_of_the_run(provider, kind, models.named().contains(&Harness::Pi))?.render());
    // One install a run: while the run holds its Pi, a later ask takes the same one, its three
    // files compared again (K4 section 1; a version question reads the release file and installs
    // nothing). Held weakly, so the root still goes with the last case that holds it.
    static INSTALLED: std::sync::Mutex<std::sync::Weak<OwnPi>> =
        std::sync::Mutex::new(std::sync::Weak::new());
    installed_with(
        || {
            let mut held = INSTALLED
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let reused = held
                .upgrade()
                .filter(|own| own.version() == pin.version && own.verify().is_ok());
            if let Some(own) = reused {
                return Ok(own);
            }
            let base = super::ground::Base::of_run()?;
            let root = super::ground::Root::made_in(
                &base,
                &format!("{}{}", super::ground::PREFIX, std::process::id()),
            )?;
            let engines = serde_json::from_str::<serde_json::Value>(&pin.package)
                .ok()
                .and_then(|package| package["engines"]["node"].as_str().map(str::to_owned))
                .unwrap_or_else(|| ">=22.19.0".to_owned());
            let tools = Tools::found(&own_var("PATH").unwrap_or_default(), &engines, &pin.version)?;
            let own = OwnPi::install(pin, root, &tools)?;
            *held = Arc::downgrade(&own);
            Ok(own)
        },
        before,
        &home,
        owner,
        model,
        planned,
    )
}

/// The run's Pi `own` and its windows' home, given the seed `before` took of the owner's Pi folder.
fn installed_as(
    own: Arc<super::own_pi::OwnPi>,
    before: super::isolation::PiBefore,
    home: &Path,
    owner: Owned,
    model: String,
    planned: Duration,
) -> Installed {
    let isolation = Arc::new(Isolation::of_own_pi(
        Arc::clone(&own),
        owner,
        before,
        &[model],
        planned,
    ));
    let mut installed =
        Installed::at(Harness::Pi, own.launcher(), home).with_isolation(Arc::clone(&isolation));
    installed.pi_guard = Some(isolation);
    installed.own_pi = Some(own);
    installed
}

/// The run's Pi installed by `install` after the guard's first look at the owner's Pi folder
/// (`before`), then made the run's: a way out of this that did not make it drops `before`, which
/// says what the guard found (T-2462 finding 16).
pub(crate) fn installed_with(
    install: impl FnOnce() -> Result<Arc<super::own_pi::OwnPi>>,
    before: super::isolation::PiBefore,
    home: &Path,
    owner: Owned,
    model: String,
    planned: Duration,
) -> Result<Installed> {
    let own = install()?;
    Ok(installed_as(own, before, home, owner, model, planned))
}

/// The sentence that says which of Pi's logins a run is on (`provider`'s, of `kind`), said
/// before anything is installed: a login charged by use (an API key) is taken only where the case
/// `named` the run's Pi model (`--models pi=…`), and is refused else (K4 section 3).
pub fn login_of_the_run(
    provider: &'static str,
    kind: super::pi_said::LoginKind,
    named: bool,
) -> std::result::Result<super::pi_said::PiSaid, super::pi_said::PiSaid> {
    use super::pi_said::{LoginKind, PiSaid};
    if kind == LoginKind::Key && !named {
        return Err(PiSaid::ChargedNotNamed { provider });
    }
    Ok(PiSaid::RunsOn { provider, kind })
}

/// Why this machine cannot run `harness`'s windows, in words: its program is in no
/// folder of the `PATH`, or it keeps no login where it reads one (for Pi: Node or npm is not
/// there, and its login is judged by [`installed`]). None where it can ([`installed`] finds it
/// then).
pub fn lacks(harness: Harness) -> Option<String> {
    // The model a Pi seat of the run would run: its provider's login is what Pi needs.
    let pi_model = match super::agents::asked_for(Harness::Pi) {
        Ok(models) => models.of(Harness::Pi).name.clone(),
        Err(wrong) => return Some(wrong.to_string()),
    };
    lacks_with(
        harness,
        &|program| command(program).err().map(|missing| missing.to_string()),
        &own_var,
        cfg!(windows),
        &pi_model,
    )
}

/// [`lacks`], on the machine as `missing` finds a program on it (why it is not there; none where
/// it is) and as `var` reads this process's environment.
fn lacks_with(
    harness: Harness,
    missing: &dyn Fn(&str) -> Option<String>,
    var: &dyn Fn(&str) -> Option<String>,
    windows: bool,
    pi_model: &str,
) -> Option<String> {
    // The run's Pi is installed by the kit: a machine needs Node and npm, never a `pi` (K4), and
    // no login of its Pi's is looked for here: a run reads the one entry it takes before it
    // installs, and nothing else of `~/.pi` is touched (T-2462 finding 15).
    if harness == Harness::Pi {
        return ["node", "npm"]
            .into_iter()
            .find(|program| missing(program).is_some())
            .map(|program| super::pi_said::PiSaid::NoProgram { program }.to_string())
            .or_else(|| pi_login_lacks(var, pi_model));
    }
    if let Some(missing) = missing(harness.name()) {
        return Some(missing);
    }
    if harness == Harness::Agy {
        // Asked of agy itself, on a copy that goes with this call, in the kept home.
        let signed = command(harness.name()).and_then(|found| {
            let kept = super::agy_home::kept(&self::home()?)?;
            let (copy_folder, copy) = super::agy_home::own_copy(&found)?;
            let program = copy_folder.path().join(super::agy_home::PROGRAM);
            if !super::agy_home::knows_file_login(&program)? {
                return Err(Error::Daemon(super::agy_home::without_file_login(&program)));
            }
            let signed = is_a_folder(&kept) && super::agy_home::signed_in(&copy, &kept)?;
            Ok((signed, kept))
        });
        return match signed {
            Ok((true, _)) => None,
            Ok((false, kept)) => {
                Some(no_agy_login(&command(harness.name()).unwrap_or_default(), kept).to_string())
            }
            Err(why) => Some(why.to_string()),
        };
    }
    let home = home_of(
        harness,
        var("CODEX_HOME"),
        var("HOME").or_else(|| var("USERPROFILE")),
    );
    login_lacks(harness, home, var("APPDATA").as_deref(), windows)
}

/// Why Pi cannot be seated for want of a login: the owner's login file keeps no entry for the
/// provider of `pi_model`. The one read of it is the run's, which the install takes
/// ([`super::isolation::look_for_login`]); an entry's shape and how long it lasts are the install's
/// to judge.
fn pi_login_lacks(var: &dyn Fn(&str) -> Option<String>, pi_model: &str) -> Option<String> {
    use super::pi_said::PiSaid;
    let provider = super::isolation::provider_of(pi_model)?;
    let none = || {
        PiSaid::NoLogin {
            providers: Vec::new(),
            others: 0,
        }
        .to_string()
    };
    let Some(home) = home_of(
        Harness::Pi,
        None,
        var("HOME").or_else(|| var("USERPROFILE")),
    ) else {
        return Some(none());
    };
    let agent = var("PI_CODING_AGENT_DIR")
        .filter(|folder| !folder.is_empty())
        .map_or_else(|| home.join(".pi/agent"), PathBuf::from);
    let file = Account::this().named(agent.join("auth.json"), Purpose::Seed);
    let Some(text) = super::isolation::look_for_login(&file) else {
        return Some(none());
    };
    let Ok(serde_json::Value::Object(held)) = serde_json::from_str(&text) else {
        return Some(PiSaid::LoginShape.to_string());
    };
    if held.contains_key(&provider) {
        return None;
    }
    let catalog = &super::own_pi::pin().catalog;
    let mut providers: Vec<&'static str> = held
        .keys()
        .filter_map(|name| catalog.provider(name))
        .collect();
    providers.sort_unstable();
    Some(
        PiSaid::NoLogin {
            others: held.len() - providers.len(),
            providers,
        }
        .to_string(),
    )
}

/// Why `harness` cannot run for want of a login, its home `home` (none where the run has
/// none to look in), as [`installed`] would refuse it.
fn login_lacks(
    harness: Harness,
    home: Option<PathBuf>,
    appdata: Option<&str>,
    windows: bool,
) -> Option<String> {
    let Some(home) = home else {
        return Some(
            "this run has neither a home nor CODEX_HOME to look for its login in".to_owned(),
        );
    };
    let places = login_places(harness, &home, appdata, windows);
    (!has_login(&places)).then(|| no_login(harness, &places).to_string())
}

/// The harnesses a live run that rotates its seats over every harness seats: each of
/// [`Harness::ALL`] the machine has, in that order, and the words that say why each one
/// it lacks (`lacks`) is left out of every seat (Muse Code on a machine with none, as
/// the Windows machines are today: T-824's P2-3). One the run was limited to by name
/// (`named`) that the machine lacks is the error, in the same words: it was asked for.
pub fn seated(
    named: &[Harness],
    lacks: impl Fn(Harness) -> Option<String>,
) -> std::result::Result<(Vec<Harness>, Vec<String>), String> {
    seated_without(named, &[], lacks)
}

/// [`seated`], where the run was also told `--without` the harnesses `without` (a rotating run
/// over every harness, one of which is not there to run: CLN-22): each is left out of every seat
/// and said, whether or not the machine has it; one both named and left out is the error.
pub fn seated_without(
    named: &[Harness],
    without: &[Harness],
    lacks: impl Fn(Harness) -> Option<String>,
) -> std::result::Result<(Vec<Harness>, Vec<String>), String> {
    if let Some(both) = named.iter().find(|harness| without.contains(harness)) {
        return Err(format!(
            "{} was both asked for and left out with --without",
            both.name()
        ));
    }
    let mut seated = Vec::new();
    let mut left_out = Vec::new();
    for harness in Harness::ALL {
        if without.contains(&harness) {
            left_out.push(format!(
                "{} is left out of every seat: the run was told --without {}",
                harness.name(),
                harness.name()
            ));
            continue;
        }
        match lacks(harness) {
            None => seated.push(harness),
            Some(why) if named.contains(&harness) => {
                return Err(format!(
                    "{} was asked for, and this machine cannot run it: {why}",
                    harness.name()
                ));
            }
            Some(why) => left_out.push(format!(
                "{} is left out of every seat: this machine cannot run it ({why})",
                harness.name()
            )),
        }
    }
    Ok((seated, left_out))
}

/// The harnesses the run was told to leave out (`--without pi,muse`): none where it named none; a
/// word that names no harness is the error.
pub fn without() -> std::result::Result<Vec<Harness>, String> {
    super::list("without")
        .iter()
        .map(|word| {
            Harness::ALL
                .into_iter()
                .find(|harness| harness.name() == word)
                .ok_or_else(|| {
                    format!(
                        "--without names no harness that a rotation seats: {word} (one of {})",
                        Harness::ALL.map(Harness::name).join(", ")
                    )
                })
        })
        .collect()
}

/// The machine's Codex: [`installed`] for the harness the image designer runs on.
pub fn codex() -> Result<Installed> {
    installed(Harness::Codex)
}

/// Where `harness` keeps its login on a machine whose home is `home`: the places
/// of its marks below it, but for Devin on Windows (`windows`), which keeps its
/// login, its config and its sessions in the one folder `devin` in `%APPDATA%`
/// (`appdata`; `AppData\Roaming` in the home where the machine names none), as
/// the product's own lookup has it.
fn login_places(
    harness: Harness,
    home: &Path,
    appdata: Option<&str>,
    windows: bool,
) -> Vec<PathBuf> {
    if harness == Harness::Devin && windows {
        let roaming = match appdata.filter(|folder| !folder.is_empty()) {
            Some(folder) => PathBuf::from(folder),
            None => home.join("AppData").join("Roaming"),
        };
        return vec![roaming.join("devin")];
    }
    harness
        .login_marks()
        .iter()
        .map(|mark| home.join(mark))
        .collect()
}

/// Whether one of `places` is there: the machine has been set up for the harness.
fn has_login(places: &[PathBuf]) -> bool {
    places
        .iter()
        .any(|place| Account::this().named(place, Purpose::Guard).present())
}

/// A machine that has no login for `harness`: the places it keeps one in, the
/// first named and the others after it, and what to do.
/// agy is not signed in on `kept`: the words name the owner's program `owner` by its whole path.
fn no_agy_login(owner: &Path, kept: PathBuf) -> Error {
    Error::Daemon(super::agy_home::missing(&kept, Some(owner)))
}

fn no_login(harness: Harness, places: &[PathBuf]) -> Error {
    // agy's login is in a home the person makes: the words say how.
    if harness == Harness::Agy {
        let program = command(harness.name()).ok();
        return Error::Daemon(super::agy_home::missing(
            places.first().map_or(Path::new(""), PathBuf::as_path),
            program.as_deref(),
        ));
    }
    let others: Vec<String> = places
        .iter()
        .skip(1)
        .map(|place| place.display().to_string())
        .collect();
    let also = if others.is_empty() {
        String::new()
    } else {
        format!(" (or in {})", others.join(", "))
    };
    Error::File {
        action: "find",
        path: places.first().cloned().unwrap_or_default(),
        source: io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "{} keeps its login there{also}: {}",
                harness.name(),
                harness.log_in()
            ),
        ),
    }
}

/// The folder the program `name` is in, if it is on the `PATH`.
fn command_folder(name: &str) -> Option<PathBuf> {
    command(name).ok()?.parent().map(Path::to_path_buf)
}

/// The home `harness` reads its login from: Codex's is `CODEX_HOME` when it is
/// set, otherwise `.codex` in the user's home; every other one's is the user's
/// home. Made whole against the folder the run is in.
fn home_of(
    harness: Harness,
    codex_home: Option<String>,
    user_home: Option<String>,
) -> Option<PathBuf> {
    let home = home_of_unchecked(harness, codex_home, user_home)?;
    crate::standin_process::require_home(&home, &format!("{} home lookup", harness.name()));
    Some(home)
}

/// Resolve the spelling before a stand-in run checks whether it may be read.
fn home_of_unchecked(
    harness: Harness,
    codex_home: Option<String>,
    user_home: Option<String>,
) -> Option<PathBuf> {
    let named = |value: Option<String>| value.filter(|value| !value.is_empty());
    let home = match (harness, named(codex_home)) {
        (Harness::Codex, Some(home)) => PathBuf::from(home),
        (Harness::Codex, None) => Path::new(&named(user_home)?).join(".codex"),
        (_, _) => PathBuf::from(named(user_home)?),
    };
    Some(std::path::absolute(&home).unwrap_or(home))
}

/// The user's own home on this machine as the owner's files are read: a source (`HOME`, else
/// `USERPROFILE`).
pub fn owner_home() -> Result<Owned> {
    Ok(Account::this().named(home()?, Purpose::Guard))
}

/// The user's own home on this machine: `HOME`, else `USERPROFILE`.
pub fn home() -> Result<PathBuf> {
    let home = own_var("HOME")
        .or_else(|| own_var("USERPROFILE"))
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| Error::Program {
            action: "find the home of",
            program: "the user".to_owned(),
            source: io::Error::new(
                io::ErrorKind::NotFound,
                "this run has neither HOME nor USERPROFILE",
            ),
        })?;
    crate::standin_process::require_home(&home, "user home lookup");
    Ok(home)
}

/// A live test's own folder, `~/.consensflow-candidate/live/<name>-<random>/...`, made: where
/// a harness's window runs, so that what Claude Code asks of a folder (its trust) is asked once
/// and kept. See [`live_folder_in`].
pub fn live_folder(name: &str) -> Result<PathBuf> {
    live_folder_in(&home()?, name)
}

/// What this process's runs share of the live folder: the folders allocated in it, and who still
/// works in them ([`super::folders`]).
pub(super) static POOL: super::folders::Pool = super::folders::Pool::new();

/// Where a case's folder `name` is in the live folder of `home`, the folder made: the first name
/// of `name` is allocated in the live folder as a folder of a random name this process made
/// through the door ([`crate::door::made_in`], `<first>-<random>`), once for this process, so
/// that every step of the case that asks for the same name again, a restart, a resumed window
/// or a second step, is given the same path; the names after it (`a/b`) are made inside it.
///
/// The live folder is shared by every run on the machine and by every harness's trust of it (the
/// owner's Claude trusts the folder above, and a folder below is asked of no more), so a folder of
/// a name another run used is another run's: nothing is made or written there, and a second
/// invocation of the same case, beside the first or after it, has a folder of its own
/// ([`crate::files::guard`] holds every write to that). A run that came to a pass takes the folder
/// away when it is done, and one that did not, or `--keep`, leaves it, marked kept, for a person to
/// look at ([`super::folders`]); `cargo xtask live sweep` lists what is left.
pub fn live_folder_in(home: &Path, name: &str) -> Result<PathBuf> {
    let (first, rest) = split_name(name)?;
    let root = allocate_in(home, &first)?;
    let folder = rest.iter().fold(root, |folder, part| folder.join(part));
    crate::door::make_dir(&folder)?;
    Ok(folder)
}

/// [`live_folder_in`]'s path, where the folder is not to be made: a case that needs the path of
/// a folder inside the one it asked for (a worktree git makes) says it by this, and makes it
/// itself.
pub fn live_path_in(home: &Path, name: &str) -> Result<PathBuf> {
    let (first, rest) = split_name(name)?;
    let root = allocate_in(home, &first)?;
    Ok(rest.iter().fold(root, |folder, part| folder.join(part)))
}

/// The first name of a case's folder `name`, and the names after it. A name that is empty, leads
/// up (`..`) or is a drive or a root has no place in the live folder.
fn split_name(name: &str) -> Result<(String, Vec<String>)> {
    let mut parts = name.split(['/', '\\']).filter(|part| !part.is_empty());
    let wrong = |why: &str| Error::Daemon(format!("the live folder {name:?} {why}"));
    let first = parts.next().ok_or_else(|| wrong("has no name"))?.to_owned();
    let rest: Vec<String> = parts.map(str::to_owned).collect();
    for part in std::iter::once(&first).chain(&rest) {
        if part == "." || part == ".." || part.contains(':') {
            return Err(wrong("leads out of the live folder"));
        }
    }
    Ok((first, rest))
}

/// The folder of this process for `first` in the live folder of `home`, made at the first ask.
/// One in the live folder of the machine's own home is taken or kept with the run that made it
/// ([`super::folders`]).
fn allocate_in(home: &Path, first: &str) -> Result<PathBuf> {
    let root = live_root(home);
    // The shared folder itself is made empty, if it is not there: the one place a case's live
    // folder makes anything that is not its own, and a person's own `mkdir` makes the same.
    crate::door::allocation_place(&root).map_err(Error::file("make", &root))?;
    let own = self::home().is_ok_and(|own| same_place(&live_root(&own), &root));
    POOL.folder(&root, first, own, || {
        crate::door::made_in(&root, &format!("{first}-"))
            .map(crate::door::Made::hand_on)
            .map_err(Error::file("make a folder in", &root))
    })
}

/// Whether `a` and `b` are one place, by their real paths.
fn same_place(a: &Path, b: &Path) -> bool {
    match (
        crate::door::reads::canonicalize(a),
        crate::door::reads::canonicalize(b),
    ) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}
