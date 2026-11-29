//! The daemon as a process: `cf ui --json --no-open`, as the app starts it,
//! on a home of a case's own. It says a handle line first (where it listens
//! and the token that opens its screens), then speaks the bridge's frames on
//! its standard streams until its input ends, and writes its log, `daemon.log`,
//! in its home.
//!
//! [`Daemon`] is the program and what is done to it; [`Home`] is the place it
//! runs in, with the turn it takes to run there ([`crate::serial`]).

use std::ffi::OsStr;
use std::io::BufReader;
use std::ops::Deref;
use std::process::ChildStdout;
use std::process::ExitStatus;
use std::sync::MutexGuard;
use std::time::Duration;

use serde_json::Value;

use crate::process::{Run, Signal, Sink, Spawned};
use crate::wire::{self, First};

use crate::{bundle, cf, checkout, files, serial, Error, Result, ScratchHome};

/// How long a daemon has to say it is ready.
pub const READY: Duration = Duration::from_secs(10);

/// How long a daemon is given to end when its input ends, before it is ended.
pub const STOP: Duration = Duration::from_secs(5);

/// A home for a daemon to run on: the folders of a [`ScratchHome`] and the
/// turn to run in. It goes, with everything in it, when it is dropped.
#[derive(Debug)]
pub struct Home {
    scratch: ScratchHome,
    _turn: MutexGuard<'static, ()>,
}

impl Home {
    /// A home, once it is its case's turn to run a daemon.
    pub fn new() -> Result<Self> {
        let turn = serial::turn();
        Ok(Self {
            scratch: ScratchHome::new()?,
            _turn: turn,
        })
    }

    /// The roster the stand-in harnesses of this home list their models from
    /// ([`crate::stand_in_lists`]): the members a case seats, which the daemon checks against
    /// what their harness lists. The case's own file beside the home, never the daemon's.
    pub fn stand_ins(&self, roster: &Value) -> Result<()> {
        crate::door::write(
            self.scratch.root().join(crate::stand_in_lists::ROSTER),
            format!("{roster}\n"),
        )
    }

    /// The folder a project's work is in.
    pub fn workspace(&self) -> std::path::PathBuf {
        self.scratch.root().join("workspace")
    }

    /// The daemon's log.
    pub fn log(&self) -> String {
        files::read_string(&self.scratch.consensflow().join("daemon.log")).unwrap_or_default()
    }

    /// The environment a daemon runs in: the home's, and on Windows the user
    /// profile, which is where a program there looks for its home.
    pub fn vars(&self) -> Vec<(&'static str, std::path::PathBuf)> {
        let mut vars = self.scratch.vars();
        if cfg!(windows) {
            vars.push(("USERPROFILE", self.scratch.root().join("home")));
        }
        vars
    }

    /// The daemon on this home.
    pub fn daemon(&self) -> Result<Daemon> {
        Daemon::start_in(self.scratch.root(), self.vars())
    }

    /// The daemon on this home, with `vars` for its environment: the home's, and what a
    /// case adds to them.
    pub fn daemon_with<I, K, V>(&self, vars: I) -> Result<Daemon>
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<OsStr>,
        V: AsRef<OsStr>,
    {
        Daemon::start_in(self.scratch.root(), vars)
    }
}

/// What the Admin page's daemon is held to of Pi (K4 section 2, row 2): the run's own Pi, or, where
/// the look seats none, the kit's `pi` that only exits.
#[derive(Clone, Copy)]
pub enum AdminPi<'a> {
    /// The run's own Pi: the daemon runs in its ground and finds no other `pi`.
    Own(&'a std::sync::Arc<crate::live::own_pi::OwnPi>),
    /// No Pi: the sentinel is the first `pi` wherever the path holds a folder of the machine's.
    NoSeat(Option<&'a crate::live::own_pi::Sentinel>),
}

/// The Admin daemon's own final environment, as the spawn door would give it from `vars`, held to
/// the path rule for `pi`: refused before the daemon's first start where it could find a `pi`
/// that is not the run's (or, with no Pi, the sentinel).
pub fn admin_holds<K: AsRef<OsStr>, V: AsRef<OsStr>>(
    vars: &[(K, V)],
    pi: AdminPi<'_>,
) -> Result<()> {
    admin_holds_with(vars, pi, &|env| {
        crate::live::own_pi::found_by_the_product(env)
    })
}

/// [`admin_holds`], the product's own lookup of `pi` (`found`) asked of `found`: the product's in
/// a run, a test's own where it needs one that disagrees with the kit's.
pub fn admin_holds_with<K: AsRef<OsStr>, V: AsRef<OsStr>>(
    vars: &[(K, V)],
    pi: AdminPi<'_>,
    found: crate::live::own_pi::Lookup<'_, String, String>,
) -> Result<()> {
    let run = Run::new("cf").vars(vars.iter().map(|(name, value)| (name, value)));
    let env: Vec<(String, String)> = run
        .environment()?
        .into_iter()
        .map(|(name, value)| {
            (
                name.to_string_lossy().into_owned(),
                value.to_string_lossy().into_owned(),
            )
        })
        .collect();
    let (own, sentinel) = match pi {
        AdminPi::Own(own) => (Some(&**own), None),
        AdminPi::NoSeat(sentinel) => (None, sentinel),
    };
    crate::live::own_pi::daemon_takes(&env, own)?;
    crate::live::own_pi::path_holds(&env, own, sentinel, crate::live::pi_said::Starter::Admin)?;
    if let Some(own) = own {
        crate::live::own_pi::found_holds(&env, own, crate::live::pi_said::Starter::Admin, found)?;
    }
    Ok(())
}

impl Home {
    /// The Admin page's daemon on this home with `vars`, held to [`admin_holds`] first, and run in
    /// the run's Pi ground where the look seats the run's Pi.
    pub fn admin_daemon(&self, vars: Vec<(String, String)>, pi: AdminPi<'_>) -> Result<Daemon> {
        admin_holds(&vars, pi)?;
        let cwd = match pi {
            AdminPi::Own(own) => own.ground()?.path().to_path_buf(),
            AdminPi::NoSeat(_) => checkout::root(),
        };
        let own = bundle::copy_of(cf::binary()?, &bundle::folder(self.scratch.root()))?;
        Daemon::run_in(own, ["ui", "--json", "--no-open"], vars, cwd)
    }
}

impl Deref for Home {
    type Target = ScratchHome;

    fn deref(&self) -> &ScratchHome {
        &self.scratch
    }
}

/// A daemon that is running.
#[derive(Debug)]
pub struct Daemon {
    process: Spawned,
    output: Option<BufReader<ChildStdout>>,
}

impl Daemon {
    /// Starts `cf ui --json --no-open` with the variables `vars` and no others
    /// (on Windows the few the system needs to start a program, and to find
    /// one), in the checkout, from a copy of the `cf` under test in the home
    /// `root`. Its handle line is not read yet.
    pub fn start_in<I, K, V>(root: &std::path::Path, vars: I) -> Result<Self>
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<OsStr>,
        V: AsRef<OsStr>,
    {
        Self::start_from(cf::binary()?, root, vars)
    }

    /// [`Daemon::start_in`], the copy made of `program`. The daemon runs from a copy that
    /// no build touches (`crate::bundle`): its windows find the `cf` in the folder it runs
    /// from, a program a `cargo build` takes away and puts back for a moment.
    pub fn start_from<I, K, V>(
        program: &std::path::Path,
        root: &std::path::Path,
        vars: I,
    ) -> Result<Self>
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<OsStr>,
        V: AsRef<OsStr>,
    {
        let own = bundle::copy_of(program, &bundle::folder(root))?;
        Self::run(own, ["ui", "--json", "--no-open"], vars)
    }

    /// Starts `program` with `args` where the daemon is, in the same way: for
    /// the `cf` under test ([`Daemon::start`]), and for the stand-in that a case
    /// holds the rig's refusal of a daemon that is not the native one to.
    pub fn run<I, K, V, A, S>(program: impl AsRef<OsStr>, args: A, vars: I) -> Result<Self>
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<OsStr>,
        V: AsRef<OsStr>,
        A: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        Self::run_in(program, args, vars, checkout::root())
    }

    /// [`Daemon::run`] in the folder `cwd`.
    pub fn run_in<I, K, V, A, S>(
        program: impl AsRef<OsStr>,
        args: A,
        vars: I,
        cwd: impl AsRef<std::path::Path>,
    ) -> Result<Self>
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<OsStr>,
        V: AsRef<OsStr>,
        A: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut process = Run::new(program)
            .args(args)
            .vars(vars)
            .cwd(cwd.as_ref())
            .spawn()?;
        let output = process.take_output();
        Ok(Self { process, output })
    }

    /// Its process id.
    pub fn id(&self) -> u32 {
        self.process.id()
    }

    /// Everything it has said on its error output so far: all of it once
    /// [`Daemon::wait`] (or [`Daemon::exit_code`]) has seen it end.
    pub fn errors(&self) -> String {
        self.process.errors()
    }

    /// The handle line it says when it is ready, read as JSON: `url`, where it
    /// listens, and `token`. It is waited for up to `within`; a daemon that
    /// ends first, or says none in time, is an error that says what it wrote
    /// to its error output.
    pub fn handle(&mut self, within: Duration) -> Result<Value> {
        let Some(output) = self.output.take() else {
            return Err(Error::Daemon("the handle line is read once".to_owned()));
        };
        let (first, rest) = wire::first_line(output, within);
        self.output = rest;
        match first {
            First::Line(line) => serde_json::from_str(&line).map_err(|source| {
                Error::Daemon(format!(
                    "the daemon's first line is no handle ({source}): {line}"
                ))
            }),
            First::Ended => Err(Error::Daemon(format!(
                "the daemon ended before it said it was ready: {}",
                self.errors()
            ))),
            First::TimedOut => Err(Error::Daemon(format!(
                "the daemon never said it was ready: {}",
                self.errors()
            ))),
        }
    }

    /// Calls `on_line` with each line the daemon goes on to say, on a thread of
    /// its own, and `done` once its output is over, or `on_line` has said to
    /// leave (by answering false), which closes the daemon's output: its next
    /// write finds nobody there. The lines after the handle are frames; they are
    /// read from here on or not at all.
    pub fn read_each(
        &mut self,
        on_line: impl FnMut(String) -> bool + Send + 'static,
        done: impl FnOnce() + Send + 'static,
    ) {
        if let Some(output) = self.output.take() {
            wire::read_each(output, on_line, done);
        }
    }

    /// Where its input is written from.
    pub fn sink(&self) -> Option<Sink> {
        self.process.sink()
    }

    /// Queues `line` (which ends with its newline) for its input.
    pub fn send(&self, line: &str) {
        self.process.send(line);
    }

    /// Ends its input once what is queued is written: the app's way to ask it
    /// to stop.
    pub fn end_input(&self) {
        self.process.end_input();
    }

    /// Sends it SIGTERM, with its input left open. Windows has none to send.
    pub fn terminate(&self) {
        self.process.signal(Signal::Terminate);
    }

    /// Sends it SIGKILL.
    pub fn kill(&mut self) {
        self.process.kill();
    }

    /// Stops it where it is and lets it go on after `span`, through the door: whether it was
    /// stopped.
    #[cfg(unix)]
    pub fn stall(&self, span: Duration) -> bool {
        self.process.stall(span)
    }

    /// Whether it has ended.
    pub fn has_exited(&mut self) -> bool {
        self.process.has_exited()
    }

    /// Waits up to `within` for it to end: how it ended, or none if it did not.
    /// What it said on its error output is all kept when it did.
    pub fn wait(&mut self, within: Duration) -> Result<Option<ExitStatus>> {
        self.process.wait(within)
    }

    /// Waits up to `within` for it to end: the code it exited with, or none if
    /// it did not end (or was ended by a signal, which has no code).
    pub fn exit_code(&mut self, within: Duration) -> Result<Option<i32>> {
        Ok(self.wait(within)?.and_then(|status| status.code()))
    }

    /// Ends it as the app ends it, by its input, and waits [`STOP`] for it to
    /// go; a daemon that stays is killed, so that a case never leaves one
    /// running.
    pub fn stop(&mut self) -> Result<()> {
        self.end_input();
        if self.wait(STOP)?.is_none() {
            self.kill();
        }
        Ok(())
    }
}
