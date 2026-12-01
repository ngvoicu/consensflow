//! What the opt-in live tests share. A live test runs real harnesses on the
//! machine's own logins and spends real quota, so it is ignored unless asked
//! for (`cargo xtask live <name>`, which runs `tests/live_<name>.rs`), and it
//! needs the machine to be set up for it: the harnesses installed and logged in.
//! The rest is as the rig's cases: the `cf` and the pane host built from this
//! checkout, in a home of the case's own that is never `~/.consensflow`.
//!
//! The support is a module for each thing it does, and a live test is made of
//! them as the shape of `tests/live_paste.rs` shows:
//!
//! - [`machine`] is this machine: the harnesses it has, found as a shell finds
//!   them with the home each reads its login from, and the rig whose windows run
//!   them; the programs Claude Code is started through; the folders a live test
//!   works in. [`who`] says which of them a check runs, a harness or the
//!   stand-in agent.
//! - [`login`] is what keeps a run's Claude Code out of the person's `~/.claude`:
//!   the config folder its windows run on, with a copy of the machine's login,
//!   removed with the run, and the check that the run left the person's own
//!   setup as it was (see **Claude Code and the person's `~/.claude`**, below).
//! - [`isolation`] is the same for Codex, Pi and Devin: the home each one's windows run on
//!   (`CODEX_HOME`, `PI_CODING_AGENT_DIR`, the XDG folders), with a copy of the login and
//!   nothing else of the person's, set by the rig over everything it and a case set, and
//!   the check that the run left the person's own files as they were.
//! - [`agents`] says which model each harness runs on in a live test, and what
//!   its roster row is.
//! - [`window`] opens a real harness's window as the app opens one, trusts its
//!   folder for Claude Code, and has it take a paste and answer.
//! - [`claude`] reads what Claude Code keeps of a session (its status, its
//!   transcript), and the processes of the machine.
//! - [`codex`] shuts Codex's MCP servers out of a run, and drives its app-server.
//! - [`trace`] reads what the daemon wrote as it went (its event file).
//! - [`ask`] asks the harness code of the product what a test needs of it (its
//!   own record of a conversation, a window's command line, the text a window
//!   takes, a member's Devin launch whole), through the test binary `harness-ask`.
//! - [`calls`] is the stand-in `cf` of a window that has no daemon to reach, and
//!   what it wrote down of the calls it was given.
//! - [`members`] is the rig of the checks that play the chief with its token and
//!   run real members.
//! - [`tree`] says what a worker's turn left running: the processes its window's
//!   tree started in it, as the pane host lists them.
//! - [`human`] plays the human at a project whose chief is a real harness (the
//!   page's calls, and the keys typed into the chief's window).
//! - [`wire`] says Devin's wire log in runs of what its records are, and how it ends.
//! - [`renew`] runs Claude Code once as the owner, on a test machine only, when its login has
//!   run short, so that it renews its own token before [`login`] copies it (T-1067). Pi's login
//!   is never renewed: [`isolation`] refuses one that runs short (K4).
//! - [`report`] says what each check of a run came to, and ends the run with
//!   them ([`report::conclude`]).
//!
//! **Claude Code and the person's `~/.claude`.** A live run never starts Claude Code
//! on the person's own config: a Claude Code that starts there rewrites its
//! `settings.json`, keeps every prompt it is typed in `history.jsonl`, and the folder
//! it works in in `~/.claude.json` (T-249, 2026-10-22). On a Mac its login is in the
//! Keychain alone, and a throwaway `CLAUDE_CONFIG_DIR` opens on "Not logged in", so
//! [`login::Login`] copies the login (`claudeAiOauth` only, never the MCP servers'
//! tokens) from the Keychain item `Claude Code-credentials` of the user's own account
//! (`-a $USER`: the item of the account `unknown` is a dead one), or, on Linux and on
//! Windows, from `~/.claude/.credentials.json` (T-835), into a folder of the
//! run's own, mode 600, with the first-run dialogs answered, and removes the whole
//! folder when the run is over, however it ends. A suite does nothing for it: the
//! `Installed` that [`machine::installed`] (and so [`Log::found`]) gives for Claude
//! Code carries the folder, [`rig`] and [`rig_with_stand_ins`] hand it to the rig,
//! which starts the daemon and every window on it and, when it ends, asks what the run
//! came to. A suite never sets or unsets `CLAUDE_CONFIG_DIR` (a test holds it to that),
//! and ends its rigs by closing them, so that what the run did to the person's setup
//! fails it. The rest is in [`login`]: the run refuses to start on a login that expires
//! within the case's planned length and ten minutes, and copies the login without its refresh
//! token (a copy that cannot renew its access token cannot use up the Keychain's refresh token, and
//! fails loudly where the access token ends), says it loudly if the copy was changed all the same, and fails if the person's
//! `settings.json` changed, or `~/.claude.json`, `history.jsonl` or `projects` gained
//! anything of the run's folders. Claude parity reads none of those owner files, and therefore
//! cannot check them for changes; it still checks the login and its copy, and does not renew.
//! A run with no home to look for the login in has none to copy, and is as it was. On Windows
//! each Claude window starts through a `.cmd` and a Node script ([`machine::windows_wrapper`]),
//! where the shell scripts of the other machines are.
//! `--keep` never keeps the folder, which holds a login: it copies the
//! conversations and sessions Claude Code kept there into the kept home first
//! ([`login::Login`], `<kept home>/home/.claude`: the rig's root, where `--keep` says the home stays).
//!
//! What a run is asked to do is in variables that `cargo xtask live` sets from
//! its flags ([`option`], [`list`], and the shared [`KEEP`], [`HARNESS`],
//! [`STEPS`], [`MODELS`] and [`CLAUDE_MODEL`]); what a live run says as it goes,
//! and how it waits, is here too: [`Log`] says what the run is doing with the
//! seconds since it began (a run on the models of [`agents`] [`Log::begin`]s,
//! which says what each harness runs on; with [`Log::found`], which harness it
//! found and where), [`version_of`] names
//! a harness's version, [`wait`] and [`until`] say what they wait for and for how
//! long, and [`text`], [`cut`] and [`last_lines`] make what the product answered,
//! or what a window showed, fit a line.

pub mod agents;
pub mod agy_home;
pub mod ask;
pub mod calls;
pub mod claude;
pub mod codex;
pub mod copies;
pub mod folders;
pub mod ground;
pub mod guard;
pub mod human;
pub mod isolation;
pub mod keychain;
pub mod launcher;
pub mod layout;
pub mod login;
pub mod machine;
pub mod mcp_server;
pub mod members;
pub mod own_pi;
pub mod pi_kept;
pub mod pi_said;
pub mod renew;
pub mod report;
pub mod seats;
pub mod stores;
pub mod trace;
pub mod tree;
pub mod who;
pub mod window;
pub mod wire;

#[cfg(test)]
mod tests;

use std::fmt::Display;
use std::io::{self, Write};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::process::{own_var, Run};
use crate::rig::{HarnessHome, Rig};
use crate::{Error, Result};

pub use machine::{
    claude_project_key, codex, command, installed, installed_for, installed_for_claude_parity,
    isolated_claude, lacks, rig, rig_with_claude_config, rig_with_stand_in_seats,
    rig_with_stand_ins, seated, seated_without, shimmed_claude, shimmed_claude_with_servers,
    windows_wrapper, without, working_command, Harness, Installed, ISOLATION,
};
pub use who::{between, Who};

/// What every variable a live run reads its options by begins with: `cargo xtask
/// live <name> --some-flag value` sets `CONSENSFLOW_LIVE_SOME_FLAG` to `value`
/// (see [`variable`]), and the flag given more than once sets it to all its values
/// with commas between them.
pub const PREFIX: &str = "CONSENSFLOW_LIVE_";

/// The variable that leaves a live run's home and project where they are, for a
/// person to look at (the flag `--keep`, which takes no value). A rig that starts
/// takes away the homes left so that are older than a day and worked in by no process.
pub const KEEP: &str = "CONSENSFLOW_LIVE_KEEP";

/// How long a live case is planned to take where it says nothing of its own ([`Log::lasting`]):
/// the logins its harnesses run on must last that much and [`isolation::MARGIN`] when the run
/// starts, or the run is refused (and, on a test machine, the login renewed first,
/// [`renew`]). A case is minutes long (T-1066: about ten); one that is longer states its length.
pub const PLANNED: Duration = Duration::from_secs(10 * 60);

/// The variable that limits a live run to some harnesses, `claude,pi` (the flag
/// `--harness`, and the words that name harnesses with no flag in front of them).
pub const HARNESS: &str = "CONSENSFLOW_LIVE_HARNESS";

/// The variable that limits a live run to some of its steps or cases,
/// `worker,question` (the flag `--steps`).
pub const STEPS: &str = "CONSENSFLOW_LIVE_STEPS";

/// The variable that names the models some harnesses run on,
/// `pi=openai/gpt-6-luna,codex=gpt-6.1-sol:high` (the flag `--models`: [`agents`]).
pub const MODELS: &str = "CONSENSFLOW_LIVE_MODELS";

/// The variable that names Claude's model, as `--models claude=…` does (the flag
/// `--claude-model`); `--models` wins where both name Claude.
pub const CLAUDE_MODEL: &str = "CONSENSFLOW_LIVE_CLAUDE_MODEL";

/// The variable the flag `flag` sets: `PREFIX`, then the flag in capitals with
/// its dashes as underscores (`--input-box` is `CONSENSFLOW_LIVE_INPUT_BOX`).
pub fn variable(flag: &str) -> String {
    format!("{PREFIX}{}", flag.to_ascii_uppercase().replace('-', "_"))
}

/// What the variable `name` is set to, when it is set to something.
pub fn requested(name: &str) -> Option<String> {
    own_var(name).filter(|value| !value.trim().is_empty())
}

/// What the flag `flag` of the run was given (`--hold 90` is `Some("90")`), when
/// it was given any.
pub fn option(flag: &str) -> Option<String> {
    requested(&variable(flag))
}

/// What the flag `flag` was given as a list, in the order given: `--harness a
/// --harness b`, and `--harness a,b`, are both `["a", "b"]`; none when it was
/// given none.
pub fn list(flag: &str) -> Vec<String> {
    words(option(flag).as_deref().unwrap_or_default())
}

/// The words of a list a flag was given: the pieces between commas, trimmed,
/// without the empty ones, each once (a harness named twice is one run of it).
fn words(value: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for word in value
        .split(',')
        .map(str::trim)
        .filter(|word| !word.is_empty())
    {
        if !found.iter().any(|held| held == word) {
            found.push(word.to_owned());
        }
    }
    found
}

/// Whether the run is to leave what it made: [`KEEP`] is set to something that
/// is not empty or `0`.
pub fn keep_requested() -> bool {
    kept(own_var(KEEP).as_deref())
}

fn kept(value: Option<&str>) -> bool {
    value.is_some_and(|value| !value.is_empty() && value != "0")
}

/// The folder a run copies what a person is to have into (a case's `--transcripts`, the evidence
/// a compaction case copies out), where its caller named a folder `named`: the caller's folder
/// is where the run's own is made, a new child called `<stem>-<pid>-<ms>-<n>` of it
/// ([`crate::door::made_dir`]), so that nothing of the caller's is written into, and a second run
/// into the same folder has a child of its own. `None` where the caller named none (or an empty
/// word). The folder it is in is made empty where it is not there.
pub fn export_folder(named: Option<&str>, stem: &str) -> Result<Option<std::path::PathBuf>> {
    let Some(named) = named.filter(|named| !named.is_empty()) else {
        return Ok(None);
    };
    let child = Path::new(named).join(crate::door::own_stem(stem));
    // What a run keeps there are its windows' records: the account's alone, from its making.
    crate::door::made_dir_private(&child)?;
    Ok(Some(child))
}

/// What a live run says as it goes, on the error output (which a test's
/// capture does not hold back), with the seconds since it began.
pub struct Log {
    name: String,
    started: Instant,
    /// Whether the run [`Log::begin`]s: its report says what its windows were
    /// launched on, or that none was.
    begun: bool,
    /// What each window of the run was launched on, in the order they first were,
    /// once each: the run and every scope of it share them ([`Log::launched`]).
    launches: Arc<Mutex<Vec<agents::Model>>>,
    /// What the run left out, each harness with why ([`seated`]): its report says it,
    /// where a green run is read.
    left_out: Arc<Mutex<Vec<String>>>,
    /// How long the run is planned to take: what the logins of the harnesses it finds
    /// ([`Log::found`]) must last, with [`isolation::MARGIN`].
    planned: Duration,
    /// The run's hold on the project folders its cases make in the live folder
    /// ([`folders`]): the run and every scope of it share it, and the folders go, or stay,
    /// when the last of them ends.
    lease: Arc<folders::Lease>,
}

impl Log {
    /// A run called `name` (`live designer`), beginning now.
    pub fn new(name: &str) -> Self {
        // A say-only run whose audit file cannot be used stops here, before it does anything.
        crate::door::Door::init();
        Self {
            name: name.to_owned(),
            started: Instant::now(),
            begun: false,
            launches: Arc::default(),
            left_out: Arc::default(),
            planned: PLANNED,
            lease: Arc::new(machine::POOL.lease()),
        }
    }

    /// Says that the run came to a pass: the project folders its cases made in the live folder
    /// are taken away when the last run of the process is done, and stay where one did not pass
    /// or `--keep` is given ([`folders`]). A run that ends by [`report::conclude`] says it there.
    pub fn passed(&self) {
        self.lease.passed();
    }

    /// Whether this run said that it came to a pass, as a test reads it.
    #[cfg(test)]
    pub fn lease_has_passed(&self) -> bool {
        self.lease.has_passed()
    }

    /// `result`, as it is, after [`Log::passed`] where it is `Ok`: how a case that ends with
    /// what it returns says that it came to a pass.
    pub fn passing<T, E>(&self, result: std::result::Result<T, E>) -> std::result::Result<T, E> {
        if result.is_ok() {
            self.passed();
        }
        result
    }

    /// The same run, planned to take `planned` (a case that is longer than [`PLANNED`] says
    /// so): the logins its harnesses run on must last that much and [`isolation::MARGIN`].
    #[must_use]
    pub fn lasting(self, planned: Duration) -> Self {
        Self { planned, ..self }
    }

    /// A run called `name` whose harnesses run on the models of [`agents`],
    /// beginning now: the flags that name them (`--models`, `--claude-model`) are
    /// read first, and are the error where no window could be asked for what they
    /// say, before anything is spent; its first line says what they give each
    /// harness, and its report what each window was launched on
    /// ([`report::conclude`]).
    pub fn begin(name: &str) -> Result<Self> {
        Self::begun(name, agents::asked())
    }

    /// A run called `name` whose windows run agents of its own, not the models of
    /// [`agents`] (the catalog's agents by name, the image designer): `instead`
    /// says how it is asked for another agent. `--models` and `--claude-model`
    /// would be read by nothing, so a run given either is the error, before
    /// anything is spent.
    pub fn own_agents(name: &str, instead: &str) -> Result<Self> {
        not_asked_for_models(
            name,
            instead,
            requested(MODELS).as_deref(),
            requested(CLAUDE_MODEL).as_deref(),
        )
        .map_err(Error::Daemon)?;
        Ok(Self::new(name))
    }

    /// The run `name` that reads each harness's list of models (`live models`): it runs no turn,
    /// so `--models` and `--claude-model` would be read by nothing but Pi's, whose model chooses
    /// the login its read runs on (K4 section 3): `--models pi=<provider>/<model>` is taken, as the
    /// other live commands take it, and anything else is the error, before anything is spent.
    pub fn models_read(name: &str, instead: &str) -> Result<Self> {
        only_pi_models(
            name,
            instead,
            requested(MODELS).as_deref(),
            requested(CLAUDE_MODEL).as_deref(),
        )
        .map_err(Error::Daemon)?;
        Ok(Self::new(name))
    }

    /// [`Log::begin`], with the models the run was `asked` for.
    fn begun(name: &str, asked: Result<agents::Models>) -> Result<Self> {
        let given = asked?.line();
        let log = Self {
            begun: true,
            ..Self::new(name)
        };
        log.say(given);
        Ok(log)
    }

    /// The same run, saying `scope` after its name: one project of it.
    #[must_use]
    pub fn scoped(&self, scope: impl Display) -> Self {
        Self {
            name: format!("{} {scope}", self.name),
            started: self.started,
            begun: self.begun,
            launches: Arc::clone(&self.launches),
            left_out: Arc::clone(&self.left_out),
            planned: self.planned,
            lease: Arc::clone(&self.lease),
        }
    }

    /// Notes that a window of the run is launched on `agent` (what a window is
    /// asked for, or the roster row the daemon opens a member's on), which its
    /// report says: the stand-in agent's are none ([`agents::launched_on`]).
    pub fn launched(&self, agent: &Value) {
        let Some(model) = agents::launched_on(agent) else {
            return;
        };
        let mut launches = self.launches.lock().unwrap_or_else(PoisonError::into_inner);
        if !launches.contains(&model) {
            launches.push(model);
        }
    }

    /// What the run's windows were launched on, where it [`Log::begin`]s: each
    /// harness with the model and the effort it was given, or that none was.
    pub fn ran_on(&self) -> Option<String> {
        if !self.begun {
            return None;
        }
        let launches = self.launches.lock().unwrap_or_else(PoisonError::into_inner);
        Some(if launches.is_empty() {
            "no window was launched".to_owned()
        } else {
            let each: Vec<String> = launches.iter().map(ToString::to_string).collect();
            format!("the windows ran on: {}", each.join("; "))
        })
    }

    /// Says `text`, with the seconds since the run began.
    pub fn say(&self, text: impl Display) {
        let seconds = self.started.elapsed().as_secs_f64();
        said(&format!("[{seconds:>6.1} s] {}: {text}", self.name));
    }

    /// The time since the run began, which a check notes what it saw at.
    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// `title`, then `body` a line at a time, indented.
    pub fn block(&self, title: &str, body: &str) {
        let indented: Vec<String> = body.lines().map(|line| format!("    {line}")).collect();
        self.say(format!("{title}:\n{}", indented.join("\n")));
    }

    /// The run's report under `title`: `table`, what each check or step came to,
    /// then what its windows were launched on where the run [`Log::begin`]s.
    pub fn report(&self, title: &str, table: &str) {
        self.block(&self.titled(title), &self.reported(table));
    }

    /// Says each of the harnesses `lines` leave out of the run ([`seated`]), and keeps
    /// them for its report.
    pub fn leave_out(&self, lines: Vec<String>) {
        for line in &lines {
            self.say(line);
        }
        self.left_out
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(lines);
    }

    /// The title of the run's report, with the harnesses it left out after it.
    fn titled(&self, title: &str) -> String {
        let left_out = self.left_out.lock().unwrap_or_else(PoisonError::into_inner);
        let names: Vec<&str> = left_out
            .iter()
            .filter_map(|line| line.split_whitespace().next())
            .collect();
        if names.is_empty() {
            title.to_owned()
        } else {
            format!("{title} ({} left out)", names.join(", "))
        }
    }

    /// What [`Log::report`] says under its title.
    fn reported(&self, table: &str) -> String {
        let mut said = match self.ran_on() {
            Some(ran_on) => format!("{table}\n{ran_on}"),
            None => table.to_owned(),
        };
        for line in self
            .left_out
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
        {
            said.push('\n');
            said.push_str(line);
        }
        said
    }

    /// Finds `harness` on the machine as a person's shell does ([`installed`]: one
    /// that is not there, or not logged in, is the error, before anything is
    /// spent) and says what was found.
    pub fn found(&self, harness: Harness) -> Result<Installed> {
        let install = installed_for(harness, self.planned)?;
        self.say(found_line(&install, &install.version()));
        Ok(install)
    }
}

/// Writes `line` on the error output, where a live run says what it does; a test that captures
/// the run's sink ([`capturing`]) holds it too.
pub fn said(line: &str) {
    // What a run says as it goes is masked: a line can quote a failed step (K4 section 6).
    let line = &pi_kept::masked_report(line);
    #[cfg(any(test, feature = "test-support"))]
    CAPTURED.with(|held| {
        if let Some(lines) = held.borrow_mut().as_mut() {
            lines.push(line.to_owned());
        }
    });
    let _ = writeln!(io::stderr(), "{line}");
}

#[cfg(any(test, feature = "test-support"))]
std::thread_local! {
    static CAPTURED: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
}

/// What `run` makes the kit say ([`said`]) on this thread, besides its result: how a test reads
/// a run's real sink.
#[cfg(any(test, feature = "test-support"))]
pub fn capturing<R>(run: impl FnOnce() -> R) -> (R, Vec<String>) {
    CAPTURED.with(|held| *held.borrow_mut() = Some(Vec::new()));
    let result = run();
    let lines = CAPTURED
        .with(|held| held.borrow_mut().take())
        .unwrap_or_default();
    (result, lines)
}

/// Why the run `name`, which runs agents of its own, is not run where it was
/// given `--models` (`models`) or `--claude-model` (`claude`): `instead` says
/// how it is asked for another agent.
fn not_asked_for_models(
    name: &str,
    instead: &str,
    models: Option<&str>,
    claude: Option<&str>,
) -> std::result::Result<(), String> {
    // The flag is named, never its value: a caller's word is not printed as it came (K4 section 6).
    let given = [("--models", models), ("--claude-model", claude)]
        .into_iter()
        .find_map(|(flag, value)| value.map(|_| format!("{flag} was given and")));
    match given {
        None => Ok(()),
        Some(given) => Err(format!(
            "{name} runs agents of its own, each on the model and effort it has, and reads no \
             --models or --claude-model: {given} would be run on nothing; {instead}"
        )),
    }
}

/// Why the run `name`, which reads the harnesses' lists, is not run with what `--models`
/// (`models`) and `--claude-model` (`claude`) say: it takes a `--models` that names Pi's model
/// alone.
fn only_pi_models(
    name: &str,
    instead: &str,
    models: Option<&str>,
    claude: Option<&str>,
) -> std::result::Result<(), String> {
    not_asked_for_models(name, instead, None, claude)?;
    let Some(models) = models else {
        return Ok(());
    };
    // The piece is never echoed: `parse` says a malformed one by its place (K4 section 6).
    let parsed = agents::parse(Some(models), None).map_err(|why| format!("{name}: {why}"))?;
    if parsed.named() != [Harness::Pi] {
        return Err(format!(
            "{name} reads each harness's list whatever its model, and takes --models only for Pi's \
             (pi=<provider>/<model>), whose login its read runs on: --models named another \
             harness, which would be run on nothing; {instead}"
        ));
    }
    Ok(())
}

/// The version of `harness` as its program on this machine says it, or `unknown`
/// and why where it cannot be found or run. A harness may update itself while a
/// run goes, so a report names the version before and after.
pub fn version_of(harness: Harness) -> String {
    // The run's Pi says its version by its checked release file: no Pi is installed or started
    // to read it (K4 sections 1 and 8).
    if harness == Harness::Pi {
        return own_pi::pin().version.clone();
    }
    said_version(installed(harness))
}

/// The version of the harness `found` says it is, or why there is none.
fn said_version(found: Result<Installed>) -> String {
    found.map_or_else(
        |failed| format!("unknown ({failed})"),
        |install| install.version(),
    )
}

/// What a run says of a harness it found: where its program is, the version it
/// says it is, and where its login is read from (Claude Code's, where its windows run
/// on a config folder of the run's own: where it is copied from).
fn found_line(install: &Installed, version: &str) -> String {
    // The run's Pi says itself by its checked release file, and whether a newer one is published
    // where the release service answers (K4 section 1): a fixed line, no path outside its root.
    if let Some(own) = install.own_pi() {
        let newer = match own_pi::newest_published() {
            Some(newest) if newest == own.version() => "; it is the newest published",
            Some(_) => "; a newer Pi is published",
            None => "",
        };
        return format!("Pi {}, the kit's own{newer}", own.version());
    }
    let login = match (install.claude_config(), install.isolation()) {
        (Some(config), _) => format!(
            "its login is copied from {} into a config folder of the run's own",
            config.described()
        ),
        (None, Some(isolation)) if isolation.runs_in_place() => format!(
            "its login stays where agy wrote it, in {}: no login is copied, read or printed",
            isolation.described()
        ),
        (None, Some(isolation)) => format!(
            "its login is copied from {} into a home of the run's own",
            isolation.described()
        ),
        // The rig copies Muse's login into its own home whatever the platform
        // (`crate::muse::seed_live_home`), Windows' with no isolation row of the kit's yet.
        (None, None) if install.harness() == Harness::Muse => format!(
            "its login is copied from {} into the rig's own home, with no key named refresh",
            install
                .home()
                .join(".config")
                .join("muse")
                .join("auth.json")
                .display()
        ),
        (None, None) => format!("its login is read from {}", install.home().display()),
    };
    format!(
        "{} is {} ({version}); {login}",
        install.harness().name(),
        install.command().display(),
    )
}

/// A JSON string as the text it is; anything else as JSON writes it.
pub fn text(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

/// `text` on one line, and no longer than `most` characters.
pub fn cut(text: &str, most: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > most {
        let head: String = line.chars().take(most).collect();
        format!("{head}…")
    } else {
        line
    }
}

/// The last lines of what a window printed, as a line: the last eight that
/// are not blank, trimmed and joined with `⏎`. Enough of its screen for a
/// report to say why a window did not open or did not answer.
pub fn last_lines(text: &str) -> String {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    lines[lines.len().saturating_sub(8)..].join(" ⏎ ")
}

/// A span of milliseconds as seconds with a decimal, `12.3`.
pub fn seconds(milliseconds: i64) -> String {
    format!("{:.1}", milliseconds as f64 / 1000.0)
}

/// A span of time as seconds with a decimal, `12.3`.
pub fn secs(span: Duration) -> String {
    format!("{:.1}", span.as_secs_f64())
}

/// A read of the daemon as indented JSON, or why it could not be made.
pub fn pretty(read: Result<Value>) -> String {
    match read {
        Ok(value) => serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string()),
        Err(failed) => format!("(could not be read: {failed})"),
    }
}

/// How many of the daemon's log's lines that are warnings or errors a report shows.
const WARNINGS: usize = 20;

/// The lines of the daemon's log that are warnings or errors, the first few.
pub fn warnings(log: &str) -> Vec<&str> {
    log.lines()
        .filter(|line| line.contains(" warn ") || line.contains(" error "))
        .take(WARNINGS)
        .collect()
}

/// How much of an item of a transcript a report shows, how many of a
/// transcript's last items, and how much of an item's id (which tells two
/// items that read alike apart).
const SHOWN: usize = 400;
const ITEMS: usize = 20;
const ID: usize = 14;

/// What the window that had the task `task` of the project `project` recorded of
/// it, as the page's drawer shows it: each item by its role, the last few.
pub fn transcript(rig: &Rig, project: i64, task: i64) -> String {
    let read = rig.page(
        "task.transcript",
        serde_json::json!({ "project": project, "task": task }),
    );
    let items = match read {
        Ok(answer) => answer["items"].as_array().cloned().unwrap_or_default(),
        Err(failed) => return format!("(could not be read: {failed})"),
    };
    if items.is_empty() {
        return "(nothing recorded)".to_owned();
    }
    let skipped = items.len().saturating_sub(ITEMS);
    let mut lines = Vec::new();
    if skipped > 0 {
        lines.push(format!("({skipped} earlier items not shown)"));
    }
    lines.extend(items.iter().skip(skipped).map(|item| {
        format!(
            "[{} {}] {}",
            text(&item["role"]),
            cut(&text(&item["id"]), ID),
            cut(&text(&item["text"]), SHOWN)
        )
    }));
    lines.join("\n")
}

/// How often the daemon is asked how it is getting on while a run waits.
const LOOK: Duration = Duration::from_secs(1);

/// `rig.wait_for`, looking once a second (each look asks the daemon), which
/// says what it waits for, and for how long, before it does.
pub fn wait(
    rig: &Rig,
    log: &Log,
    what: &str,
    within: Duration,
    mut check: impl FnMut() -> Result<bool>,
) -> Result {
    log.say(format!("waiting up to {} s for {what}", within.as_secs()));
    let mut looked: Option<Instant> = None;
    rig.wait_for(what, within, || {
        if looked.is_some_and(|at| at.elapsed() < LOOK) {
            return Ok(false);
        }
        looked = Some(Instant::now());
        check()
    })
}

/// What `look` first finds within `within`, looking again every `step`: none if
/// it finds nothing in that time. A wait that asks nothing of the daemon (a
/// window's record, a file) and ends with what it found, not with an error.
pub fn until<T>(
    within: Duration,
    step: Duration,
    mut look: impl FnMut() -> Option<T>,
) -> Option<T> {
    let started = Instant::now();
    loop {
        if let Some(found) = look() {
            return Some(found);
        }
        if started.elapsed() >= within {
            return None;
        }
        std::thread::sleep(step);
    }
}

/// Makes `folder` a git repository, as `git init` does, in the folders made for
/// it: what a live test's demo project begins as.
pub fn git_repository(folder: &Path) -> Result {
    crate::door::make_dir(folder)?;
    let ran = Run::new(command("git")?)
        .args(["init", "--quiet"])
        .cwd(folder)
        .run()?;
    if ran.code != Some(0) {
        return Err(Error::Program {
            action: "run",
            program: "git init".to_owned(),
            source: io::Error::other(ran.to_string()),
        });
    }
    Ok(())
}
