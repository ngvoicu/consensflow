//! The daemon's start, in Node's order, and what it returns: a daemon that is
//! running, and says when it has stopped.
//!
//! The order matters, and is held: the home and the files with their start
//! line; the ledger, whose lock refuses a second daemon on the same home; the
//! launch folders swept and the projects that were open suspended, only once
//! this daemon holds the ledger; the app's settings file found; the UI token and the HTTP front; the stop armed; then the handle line,
//! the first thing on the standard output, the app reads it to find the daemon;
//! the bridge, the host, the engine, the pass loop and its throttles and the
//! page's operations, every handler on before the bridge is first polled and
//! the pass timer armed before the start's settling begins; and last the
//! settling of what was on its way into a window, and a kick. No project comes
//! back by itself: what was open waits, suspended, for the human's Resume.
//! The engine's work runs on one executor
//! ([`DaemonSpawn`]), whose driver is spawned once, and the daemon drains it
//! where Node's event loop went on to its next callback: after the frames of
//! one read of the bridge, the first part of an HTTP request, a timer of the
//! pass loop, and the end of the start.

use std::cell::{OnceCell, RefCell};
use std::future::Future;
use std::io::{self, Write};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use cf_base::env::Env;
use cf_base::file::{make_folder, Mkdir};
use cf_base::home::config_root;
use cf_engine::runtime::begin;
use cf_engine::seams::{EngineError, Limits, Seams};
use cf_engine::Dispatcher;
use cf_harness::admin::feed::Feed;
use cf_harness::admin::HarnessAdmin;
use cf_harness::records::{self, Thread};
use cf_harness::seams::{
    Bundle, Entropy, LoopbackPorts, Probes, Services, SystemEntropy, SystemLoopback,
    SystemProcesses,
};
use cf_ledger::{LedgerError, Options as LedgerOptions};
use cf_proto::page::HandleLine;
use serde_json::json;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::watch;

use crate::api;
use crate::api::context::Context;
use crate::api::credentials::{random_hex, Credentials};
use crate::app_settings::{settings_path, SettingsFile};
use crate::computer_use::{system_opener, MachineComputerUse};
use crate::console::Console;
use crate::errors::{contain, Errors};
use crate::files::{Log, Trace, SETTLE};
use crate::host::{daemon_bridge, watch_exits, watch_privacy, BridgeHost, PrivacyEvent};
use crate::machine;
use crate::models::ModelLists;
use crate::page::{self, Page};
use crate::pass::{throttle, PassLoop};
use crate::screens::network::HttpsFeed;
use crate::screens::Screens;
use crate::seams::{
    DaemonCopies, DaemonRecords, DaemonSpawn, DaemonTime, HarnessAdapters, LaunchFolders,
    RandomLaunchIds, RoleTexts, WindowEnv,
};
use crate::stop::{arm, Latch, Stopping};

/// This build's version, which the start line says in the place Node said its
/// runtime's.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// How soon after a change the page is told the board moved: the first change
/// begins the wait, and the rest are the same telling.
const STATE_EVENT: Duration = Duration::from_millis(100);

/// What says the handle line.
pub type OnOut = Box<dyn Fn(&HandleLine) -> io::Result<()>>;

/// What the daemon runs on, and where it says what it says.
pub struct Options {
    /// What the bridge reads: the daemon's standard input.
    pub input: Box<dyn AsyncRead + Unpin>,
    /// What the bridge writes, nothing but frames: the standard output.
    pub output: Box<dyn AsyncWrite + Unpin>,
    /// The error output, for what Node said with `console.error`.
    pub stderr: Box<dyn Write + Send>,
    /// Says the handle line before anything else is written to the output:
    /// the app reads it as JSON, a person gets the address in words. A reader
    /// that has gone from it stops the daemon.
    pub on_out: OnOut,
    /// How the process ends, given its code: the daemon's own exit.
    pub exit: Rc<dyn Fn(i32)>,
    /// What the daemon ships beside itself.
    pub bundle: Bundle,
    /// Whether SIGTERM and SIGINT (on Windows Ctrl-C) stop the daemon.
    pub signals: bool,
}

impl Options {
    /// The daemon of this process: its standard streams, its own exit, the
    /// bundle beside its binary, and the signals that end it.
    pub fn process(on_out: OnOut) -> io::Result<Self> {
        Self::process_reading(on_out, io::stdin())
    }

    /// [`Options::process`] over `input` as its standard input, which is read
    /// on a thread of its own as it comes ([`cf_bridge::local::read_ahead`]):
    /// the daemon runs on one thread, and one that a pass holds for seconds
    /// must not leave the pane host's frames unread in a pipe that holds 64 KiB.
    pub(crate) fn process_reading(
        on_out: OnOut,
        input: impl io::Read + Send + 'static,
    ) -> io::Result<Self> {
        let exe = std::env::current_exe()?;
        Ok(Self {
            input: Box::new(cf_bridge::local::read_ahead(input)),
            output: Box::new(tokio::io::stdout()),
            stderr: Box::new(io::stderr()),
            on_out,
            exit: Rc::new(|code| std::process::exit(code)),
            bundle: machine::bundle_of(&exe),
            signals: true,
        })
    }
}

/// Why a daemon did not start: what it says, as the CLI prints it.
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("ConsensFlow has no folder to keep its things in: set CONSENSFLOW_HOME, or HOME")]
    NoHome,
    /// The home could not be made, a launch folder not swept, the output not
    /// written, a thread not started: the system's words.
    #[error("{0}")]
    System(String),
    /// The ledger's own refusals (`another ConsensFlow has <file> open`) and
    /// failures.
    #[error("{0}")]
    Ledger(#[from] LedgerError),
    /// The ledger cannot be saved to, or a home that was used has none: said in the words
    /// the person is shown ([`crate::broken::words`]), and the process ends with
    /// [`crate::broken::EXIT`], which the app does not start again.
    #[error("{0}")]
    CannotSave(String),
}

impl StartError {
    /// The status the process ends with.
    pub fn exit_code(&self) -> i32 {
        match self {
            StartError::CannotSave(_) => crate::broken::EXIT,
            _ => 1,
        }
    }
}

/// A failure of the ledger at the start, as it is told: the words of a ledger that cannot
/// be saved to, or the ledger's own.
fn at_start(file: &std::path::Path, failed: LedgerError) -> StartError {
    if failed.cannot_save() {
        StartError::CannotSave(crate::broken::words(file))
    } else {
        StartError::Ledger(failed)
    }
}

/// [`at_start`] for the look at a ledger that is there: one that is no ledger of ConsensFlow's
/// (`ledger-unreadable`), or that went and is not there any more, is a ledger lost, said as
/// one, with how to start anew. A ledger that is there whole and can't be looked at or
/// written (the folder's permission, a disk that is gone) is one that cannot be saved to, and
/// is said so: moving the home away is not advice for it.
fn at_start_of_used(file: &std::path::Path, failed: LedgerError) -> StartError {
    let whole = crate::broken::ledger_file(file) == crate::broken::Ledgerfile::Held;
    if failed.code() == Some("ledger-unreadable") || (failed.cannot_save() && !whole) {
        StartError::CannotSave(crate::broken::lost_words(file))
    } else {
        at_start(file, failed)
    }
}

/// A daemon that is running.
pub struct Daemon {
    latch: Rc<Latch>,
    handle: HandleLine,
    stopped: watch::Receiver<bool>,
    #[cfg(test)]
    pub(crate) parts: Parts,
}

/// What a test reaches into.
#[cfg(test)]
pub(crate) struct Parts {
    pub(crate) ledger: Rc<RefCell<cf_ledger::Ledger>>,
    pub(crate) engine: Rc<dyn crate::page::Engine>,
    pub(crate) api_kick: Rc<dyn Fn()>,
    pub(crate) home: std::path::PathBuf,
    pub(crate) spawn: Rc<DaemonSpawn>,
    pub(crate) log: Rc<Log>,
}

impl Daemon {
    /// What the handle line said.
    pub fn handle(&self) -> &HandleLine {
        &self.handle
    }

    /// Asks it to stop, for `why` (`stop(why)`); one that is stopping already
    /// is not asked again.
    pub fn stop(&self, why: &str) {
        self.latch.trip(why);
    }

    /// Ends once the stop has run to its end: for a daemon whose `exit` returns
    /// (a test's). The process's own never returns from its exit.
    pub async fn finished(&self) {
        let mut stopped = self.stopped.clone();
        let _ = stopped.wait_for(|stopped| *stopped).await;
    }
}

/// Starts a daemon on the local set the caller is in, over the home `env`
/// names. A start that fails after its first line is in the log (the ledger
/// is held by another daemon, say) is a process that ends with 1, and the log
/// says so under that line, as Node's exit logger did: it was installed right
/// after it. Everything it runs, every window first, runs with the system's
/// folders of programs after its PATH; a harness is still looked for on the
/// PATH it was given, then in the home, then in them.
pub async fn start(env: Env, options: Options) -> Result<Daemon, StartError> {
    let env = env.with_tool_folders_on_path();
    // The home, and the files in it: every event and every change of a window
    // goes to events.jsonl as it happens, and what is worth knowing afterwards
    // to daemon.log, the start first.
    let (env, home) = whole_home(env)?;
    // The home is judged before anything is written in it: used (a witness is there), unused,
    // or unknown (a look failed, and no witness was found). A used home whose ledger is
    // missing, empty, a link to nothing or no file is not a first use: it is refused in the
    // words of a ledger that cannot be saved to, with how to start anew on purpose, and never
    // started as an empty board. An unused home makes its first ledger all or nothing, which
    // writes nothing the next judging counts until the ledger is at its name.
    let ledger_file = home.join(crate::broken::LEDGER);
    match crate::broken::judge(&home) {
        crate::broken::Home::Unknown(..) => {
            return Err(StartError::CannotSave(cf_base::home::unread_home_words(
                &home,
            )));
        }
        crate::broken::Home::Used => {
            make_folder(&home, 0o777, Mkdir::Sync)
                .map_err(|failed| StartError::System(failed.to_string()))?;
            if crate::broken::ledger_file(&ledger_file) != crate::broken::Ledgerfile::Held {
                return Err(StartError::CannotSave(crate::broken::lost_words(
                    &ledger_file,
                )));
            }
        }
        crate::broken::Home::Unused => {
            let first_failed =
                || StartError::CannotSave(cf_base::home::first_ledger_words(&ledger_file));
            make_folder(&home, 0o777, Mkdir::Sync).map_err(|_| first_failed())?;
            crate::broken::first_ledger(&home, &crate::broken::steps())
                .map_err(|_| first_failed())?;
        }
    }
    let trace = Rc::new(Trace::new(&home));
    trace
        .started()
        .map_err(|failed| StartError::System(failed.to_string()))?;
    let log = Rc::new(Log::off_thread(&home));
    let errors = Rc::new(Errors::new(Rc::clone(&log), Rc::clone(&trace)));
    // The start's first line is said once the ledger is open and the home marked; a start that
    // is refused before says it with its exit, within the bound of a write of a stop.
    let announced = Rc::new(std::cell::Cell::new(false));
    let announce: Rc<dyn Fn(bool)> = {
        let (log, announced, home) = (Rc::clone(&log), Rc::clone(&announced), home.clone());
        Rc::new(move |within| {
            if !announced.replace(true) {
                let line = format!(
                    "start pid {} rust {VERSION} home {}",
                    std::process::id(),
                    home.display()
                );
                if within {
                    log.info_within(&line, SETTLE);
                } else {
                    log.info(&line);
                }
            }
        })
    };
    let started = run(
        env,
        options,
        home,
        trace,
        Rc::clone(&log),
        errors,
        Opening {
            announce: Rc::clone(&announce),
        },
    )
    .await;
    if let Err(failed) = &started {
        announce(true);
        log.info_within(&format!("exit {}", failed.exit_code()), SETTLE);
    }
    // What the start said is in the log before the start is over, if the file lets it in time:
    // a start that failed ends the process.
    let _ = log.written(SETTLE);
    started
}

/// What the start knows of the ledger it is about to open: how it says its first line.
struct Opening {
    announce: Rc<dyn Fn(bool)>,
}

/// The home `env` names, made whole once, here, against the daemon's own folder, and `env` with
/// `CONSENSFLOW_HOME` naming it so where it was relative: everything the daemon gives on
/// (every adapter, which reads the home from the environment, and every window, which starts
/// in its project's folder) names the daemon's home and no other place (the issue
/// `a-relative-consensflow-home-reaches-windows-as-relative-paths`). Nothing is made: a home
/// that is not there yet is made whole all the same. A home that is whole already leaves `env`
/// as it was.
fn whole_home(env: Env) -> Result<(Env, PathBuf), StartError> {
    let home = config_root(&env).ok_or(StartError::NoHome)?;
    if home.is_absolute() {
        return Ok((env, home));
    }
    let whole = std::path::absolute(&home).map_err(|failed| {
        StartError::System(format!(
            "the home {} could not be made whole: {failed}",
            home.display()
        ))
    })?;
    let env = env.with_var("CONSENSFLOW_HOME", &whole.to_string_lossy());
    Ok((env, whole))
}

/// The rest of the start, in Node's order, from the ledger on.
async fn run(
    env: Env,
    options: Options,
    home: PathBuf,
    trace: Rc<Trace>,
    log: Rc<Log>,
    errors: Rc<Errors>,
    Opening { announce }: Opening,
) -> Result<Daemon, StartError> {
    // The ledger, whose lock refuses a second daemon: nothing of the running
    // one is touched before it is held.
    let told = Rc::clone(&trace);
    let ledger_file = home.join("consensflow.db");
    let ledger_options = LedgerOptions {
        trace: Box::new(move |event| told.event(event)),
        ..LedgerOptions::default()
    };
    // The ledger is held, known to be ConsensFlow's, with nothing of it written: a file that is
    // not one is refused here (as lost, for the home is used), never migrated.
    let held = cf_ledger::hold_ledger(&ledger_file)
        .map_err(|failed| at_start_of_used(&ledger_file, failed))?;
    // The home says it has a board from now on, before the first write to the ledger: a marker
    // that cannot be written stops the start with nothing of the saved work changed, and a home
    // that would not be known to have a board is one that could open empty at the next start.
    if let Err(failed) = crate::broken::mark(&home) {
        announce(true);
        log.error_within(
            "the home could not be marked as having a board",
            Some(&failed.to_string()),
            SETTLE,
        );
        return Err(StartError::CannotSave(cf_base::home::marker_words(
            &home.join(crate::broken::MARKER),
        )));
    }
    announce(false);
    // The first writes to the ledger.
    let ledger = held
        .open(ledger_options)
        .map_err(|failed| at_start(&ledger_file, failed))?;
    // What an earlier first start that was cut left, by its name, is this one's to remove: it
    // holds the ledger.
    crate::broken::remove_leftovers(&home);
    let ledger = Rc::new(RefCell::new(ledger));
    // A wait the environment cut (a test's) is in the log: one left in a shell is seen there.
    let limits = Limits::of(&env);
    if let Some(cut) = limits.cut_by_the_environment() {
        log.info(&cut);
    }
    // No window survives a restart: what every launch left in the home goes.
    // What an agy launch's hooks said of its turns that could not be kept is written down, and
    // never stops the start (T-2628, 2).
    let swept = cf_harness::sweep_launches_noting(&home.to_string_lossy(), &mut |not_kept| {
        log.warn("an agy launch's turns were not kept", Some(&not_kept));
    })
    .map_err(|failed| StartError::System(failed.to_string()))?;
    if swept > 0 {
        log.info(&format!(
            "swept {swept} launch folder{}",
            if swept == 1 { "" } else { "s" }
        ));
    }
    // What agy's swept launches said of their turns stays for the conversations agy still
    // keeps (m-22656): one it keeps no transcript of any more goes.
    cf_harness::forget_agy_kept_of_gone_transcripts(&env);
    ledger
        .borrow_mut()
        .suspend_for_restart()
        .map_err(|failed| at_start(&ledger_file, failed))?;
    ledger
        .borrow_mut()
        .retire_idle_sessions(&[])
        .map_err(|failed| at_start(&ledger_file, failed))?;
    // What a harness listed in an earlier life of this daemon is no record of what it lists
    // now: a submission is checked against a list read in this one (A4-28).
    ledger
        .borrow_mut()
        .forget_model_listings()
        .map_err(|failed| at_start(&ledger_file, failed))?;
    // What the app says, which a chief's launch reads afresh: a file that cannot be read
    // stops no start, and says nothing.
    let settings = Rc::new(SettingsFile::new(
        settings_path(&env).ok_or(StartError::NoHome)?,
    ));

    // Where the engine's work runs, driven from here on.
    let spawn = Rc::new(DaemonSpawn::new(Rc::clone(&errors)));
    spawn.drive();

    // The stop's latch, and the bridge as far as building it goes: it hears
    // and says nothing until it is polled, after the handle line.
    let latch = Latch::new();
    // Every effect reads the one halt of the latch; the log has a thread of its own.
    trace.ends_with(latch.halt());
    let console = Rc::new(Console::to(options.stderr, {
        let latch = Rc::clone(&latch);
        // The drain of `cf ui`: no reader, no point.
        move || latch.trip("asked to stop")
    }));
    console.ends_with(latch.halt());
    let (bridge, connection) = daemon_bridge(&spawn)
        .on_fatal({
            let (log, latch) = (Rc::clone(&log), Rc::clone(&latch));
            move |cause| {
                // The latch first: the log is then written off the runtime, and a log that
                // is held cannot keep the stop from running.
                latch.trip("the bridge failed");
                log.error("the bridge failed", Some(&cause.to_string()));
            }
        })
        .connect(options.input, options.output);
    // The ledger can break in any operation; what is done then is done in one place.
    ledger.borrow_mut().on_broken(crate::broken::reaction(
        &ledger_file,
        &errors,
        &bridge,
        &latch,
    ));

    // One throttle for both the engine's changes and the agents' API writes:
    // neither source may send an extra core event during the other's wait.
    let board_changed = {
        let (bridge, halt) = (bridge.clone(), latch.halt());
        throttle(STATE_EVENT, move || {
            if !halt.broke() {
                bridge.event("state.changed", json!({ "reason": "core" }));
            }
        })
    };
    // The tokens, and the HTTP front the agents' and the human's requests come
    // to. The pass loop does not exist yet: a kick waits for it.
    let credentials = Rc::new(Credentials::new());
    let token = ui_token(&SystemEntropy)?;
    let passes: Rc<OnceCell<PassLoop>> = Rc::new(OnceCell::new());
    let kick: Rc<dyn Fn()> = {
        let passes = Rc::clone(&passes);
        Rc::new(move || {
            if let Some(passes) = passes.get() {
                passes.kick();
            }
        })
    };
    // The engine is built after the API, so what the API asks of it waits for it.
    let engine: Rc<OnceCell<Rc<Dispatcher>>> = Rc::new(OnceCell::new());
    let context = Rc::new(Context {
        ledger: Rc::clone(&ledger),
        credentials: Rc::clone(&credentials),
        kick: {
            let (kick, changed) = (Rc::clone(&kick), Rc::clone(&board_changed));
            Rc::new(move || {
                changed();
                kick();
            })
        },
        changed: Rc::clone(&board_changed),
        finish: finishing::of(&engine, &spawn),
        copies_because: finishing::copies_because(&engine, &spawn),
        opening: finishing::opening(&engine, &spawn),
        counting: finishing::counting(&engine, &spawn),
        accepting: finishing::accepting(&engine, &spawn),
        landing: finishing::landing(&engine, &spawn),
        checking: finishing::checking(&engine, &spawn),
        held: finishing::held(&engine),
        fact_window: finishing::fact_window(&engine),
        closing: crate::api::context::Closing::new(),
        log: Rc::clone(&log),
        trace: Rc::clone(&trace),
        cf: {
            let pane_cf = options.bundle.pane_cf.clone();
            Rc::new(move |participant| {
                crate::seams::cf_word_of(participant, &pane_cf, cfg!(windows))
            })
        },
        specs_folder: finishing::specs_folder(&engine),
        ordinary_specs: finishing::ordinary_specs(&engine),
        tooling_calls: crate::api::calls::switched_on(env.os(crate::api::calls::TOOLING_API_CALLS)),
    });
    // The programs the daemon runs and the time it reads: the engine's windows
    // are run with them, and so are the harness diagnostics of the screens, which
    // ask each CLI its version and each feed its latest release. What waits on a
    // timer ends as a callback of its own, which the executor is drained after
    // (`seams::boundary`).
    let processes = Rc::new(SystemProcesses::new(env.clone()));
    let time = Rc::new(DaemonTime::new(Rc::clone(&spawn)));
    // One map of probed answers for the Admin and for the launches: what a launch
    // asked of a CLI is what the page shows of it.
    let probes = Rc::new(Probes::default());
    let screens = Rc::new(Screens {
        token: token.clone(),
        admin: HarnessAdmin::new(
            env.clone(),
            Rc::clone(&time) as _,
            Rc::new(Feed::new(Rc::clone(&time) as _, Rc::new(HttpsFeed::new()))),
            Rc::clone(&processes) as _,
            Rc::clone(&probes),
            Rc::clone(&processes) as _,
        ),
    });
    let api = Rc::new(
        api::serve(Rc::clone(&context), screens, Rc::clone(&spawn))
            .await
            .map_err(|failed| StartError::System(failed.to_string()))?,
    );

    // What the engine runs windows with.
    let zone = records::machine_zone();
    let records = Rc::new(DaemonRecords::new(
        Rc::new(
            Thread::new(env.clone(), zone.clone(), Rc::clone(&time) as _, {
                // What a reader passes over, said on the records' own thread.
                let said = Log::new(&home);
                Box::new(move |line| said.warn(line, None))
            })
            .map_err(|failed| StartError::System(failed.to_string()))?,
        ),
        Rc::clone(&spawn),
    ));
    let services = Services {
        env: env.clone(),
        records: Rc::clone(&records) as _,
        time: Rc::clone(&time) as _,
        entropy: Rc::new(SystemEntropy),
        ports: Rc::new(LoopbackPorts),
        loopback: Rc::new(SystemLoopback),
        processes: Rc::clone(&processes) as _,
        probes,
        bundle: options.bundle.clone(),
        zone,
    };
    // The pane host opens, kills and tells of windows, and says what a window's
    // turn left running: one end of the bridge for the engine's every word to it.
    let opening = Duration::from_millis(u64::try_from(limits.open_ms).unwrap_or_default());
    let host = Rc::new(BridgeHost::new(bridge.clone(), env.clone()).opening_within(opening));
    let computer_use = Rc::new(MachineComputerUse::new(env.clone()));
    let adapters = Rc::new(HarnessAdapters::new(&services));
    let seams = Seams {
        ledger: Rc::clone(&ledger),
        host: Rc::clone(&host) as _,
        background: host as _,
        adapters: Rc::clone(&adapters) as _,
        records: Rc::clone(&records) as _,
        time: Rc::clone(&time) as _,
        launch_ids: Rc::new(RandomLaunchIds::new()),
        credentials: Rc::clone(&credentials) as _,
        pane_env: Rc::new(crate::member_guard::guard(
            WindowEnv::new(&env, api.url(), &options.bundle.bin.to_string_lossy())
                .with_cf(&options.bundle.pane_cf, cfg!(windows)),
            &home,
            &options.bundle.cf,
            &log,
        )),
        app_settings: Rc::clone(&settings) as _,
        roles: Rc::new(RoleTexts::new(env.clone(), options.bundle.pane_cf.clone())),
        trace: Rc::clone(&trace) as _,
        log: Rc::clone(&log) as _,
        launch_files: Rc::new(LaunchFolders::new(home.clone(), Rc::clone(&errors))),
        spawn: Rc::clone(&spawn) as _,
        computer_use: Rc::clone(&computer_use) as _,
        copies: Rc::new(DaemonCopies::new(&home, &env, Rc::clone(&processes))),
        limits,
    };
    let dispatcher = Dispatcher::new(seams);
    // Set once, here: nothing asked of the engine before this has been given it.
    let _ = engine.set(Rc::clone(&dispatcher));

    // The stop is armed before the handle line: whatever the app does once it
    // has read it finds a daemon that can stop. Every trigger trips the one
    // latch; the stop itself runs once, whichever comes first.
    let (stopped_tx, stopped) = watch::channel(false);
    let stopping = Rc::new(Stopping {
        errors: Rc::clone(&errors),
        passes: Rc::clone(&passes),
        api: Rc::clone(&api),
        ends_children: {
            let processes = Rc::clone(&processes);
            Rc::new(move || processes.end_all())
        },
        ledger: Rc::clone(&ledger),
        exit: Rc::clone(&options.exit),
        fence: {
            let bridge = bridge.clone();
            Rc::new(move || bridge.fence())
        },
        halt: latch.halt(),
    });
    arm(
        &latch,
        bridge.ended(),
        options.signals,
        &errors,
        stopping,
        stopped_tx,
    );

    // The handle line says the daemon is ready.
    let handle = HandleLine {
        url: format!("{}/", api.url()),
        token,
    };
    if let Err(failed) = (options.on_out)(&handle) {
        if failed.kind() == io::ErrorKind::BrokenPipe {
            latch.trip("asked to stop");
        } else {
            return Err(StartError::System(failed.to_string()));
        }
    }

    // The engine's pass on a timer, armed before the resume begins, and what
    // the page is told as the board moves, a hundred milliseconds after the
    // first change and not put off by the rest.
    let pass_dispatcher = Rc::clone(&dispatcher);
    let passes_running = PassLoop::start(
        Box::new(move || {
            let dispatcher = Rc::clone(&pass_dispatcher);
            Box::pin(async move { dispatcher.pass().await.map_err(|failed| failed.to_string()) })
        }),
        Rc::clone(&spawn),
        Rc::clone(&console),
    );
    // Set once: nothing between the stop's arming and here awaits.
    let _ = passes.set(passes_running);
    dispatcher.on_change(board_changed);
    {
        // A window that wrote more changes only a view of what it did: the
        // page reads that again, not the board.
        let (bridge, halt) = (bridge.clone(), latch.halt());
        dispatcher.on_transcript(throttle(STATE_EVENT, move || {
            if !halt.broke() {
                bridge.event("state.changed", json!({ "reason": "transcript" }));
            }
        }));
    }

    // The page's operations and the host's exits, every handler on before the
    // bridge is first polled.
    let page = Rc::new(Page {
        ledger: Rc::clone(&ledger),
        engine: Rc::new(Rc::clone(&dispatcher)),
        env: env.clone(),
        kick: Rc::clone(&kick),
        specs: page::Specs::new(),
        computer_use: page::ComputerUsePage {
            machine: computer_use,
            open: system_opener(env.clone()),
            grants_of: crate::computer_use::grants_of(&env),
        },
        models: Rc::new(ModelLists::new(adapters, env.clone())),
        halt: latch.halt(),
    });
    page::register(&bridge, &page, &spawn);
    let exiting = Rc::clone(&dispatcher);
    watch_exits(&bridge, Rc::clone(&spawn), move |pane| {
        exiting.pane_exited(pane)
    });
    // A macOS privacy dialog raised in the app's name for a window's process, which the host
    // reads from the system's log, is told to the human and to whoever gave the window's task.
    let privacy = Rc::clone(&dispatcher);
    watch_privacy(&bridge, Rc::clone(&spawn), move |event| match event {
        PrivacyEvent::Prompt(prompt) => privacy.privacy_prompt(prompt),
        PrivacyEvent::Unreadable(unreadable) => privacy.privacy_unreadable(unreadable),
    });
    errors.spawn("the bridge's task failed", connection);

    // What was on its way into a window is settled, and the loop is woken
    // either way. Nothing is opened: what was open waits, suspended, for the
    // human's Resume. It is begun here, where Node began its resume, and what
    // its first part woke is run to its end ([`settle`]).
    let (settling, settle_errors) = (Rc::clone(&dispatcher), Rc::clone(&errors));
    let settle_kick = Rc::clone(&kick);
    let settled_home = home.to_string_lossy().into_owned();
    let settled = begin(&*spawn, async move {
        settle(
            settling.settle_after_restart(),
            &settled_home,
            &settle_errors,
        )
        .await;
        settle_kick();
    })
    .await;
    drop(settled);
    spawn.drain();

    Ok(Daemon {
        latch,
        handle,
        stopped,
        #[cfg(test)]
        parts: Parts {
            ledger,
            engine: Rc::new(dispatcher),
            api_kick: Rc::clone(&context.kick),
            home,
            spawn,
            log,
        },
    })
}

/// The start's settle of what was on its way into a window, `settling`, run to its end in
/// the daemon's `home`: what was kept of Devin's launches whose folders went (at this
/// start's sweep, or a window's close before it) goes once it is settled. A settle that
/// failed, or panicked, is written down and leaves it for the next start's
/// (`cf_harness::forget_kept`; Sol's P1 on B5's round 12, Calliope's P3 on T-697).
async fn settle(
    settling: impl Future<Output = Result<(), EngineError>>,
    home: &str,
    errors: &Errors,
) {
    match contain(settling).await {
        Ok(Ok(())) => {
            for stayed in cf_harness::forget_kept(home) {
                errors.log().error(
                    "what a start kept of a launch could not be removed",
                    Some(&stayed),
                );
            }
        }
        Ok(Err(failed)) => {
            errors.log().error(
                "settling what was on its way failed",
                Some(&failed.to_string()),
            );
        }
        Err(panicked) => errors.caught("settling what was on its way failed", &panicked),
    }
}

mod finishing;

/// The token the app opens the human's screens with: 24 random bytes in hex, or a start
/// that is refused in the words of why the system gave none.
fn ui_token(entropy: &dyn Entropy) -> Result<String, StartError> {
    random_hex(entropy, 24).map_err(StartError::System)
}

#[cfg(test)]
mod tests;
