//! Starting a rig: the home it runs on, the daemon (held to being the native one
//! by the start line in its log), the pane host, and the routers between them.

use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::process::ChildStdout;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, MutexGuard, OnceLock};
use std::time::Duration;

use regex::Regex;
use serde_json::Value;

use super::homes::Homes;
use super::install::{environment, own_commands, var, write_fake_install, write_stand_ins};
use super::route::Shared;
use super::stranger::Stranger;
use super::{Config, Rig};
use crate::bundle;
use crate::daemon::Daemon;
use crate::daemon_log::{self, errors_with_cause, lines_of, StartLine};
use crate::outcome::Verdict;
use crate::process::{Run, Spawned};
use crate::wire::{self, First};
use crate::{cf, checkout, files, pattern, serial, Error, Result};

/// How long the daemon and the pane host have to say they are ready: they are
/// started for the first time on a cold machine, and Node, whose time this was,
/// was given none.
pub(super) const READY: Duration = Duration::from_secs(60);

/// What the pane host says first of all.
const HOST_KIND: &str = "consensflow-bridge";

/// An address on loopback, with a port.
static URL: OnceLock<Regex> = OnceLock::new();

impl Rig {
    /// Starts a rig. Takes its turn first ([`serial`]); builds the `cf` and the
    /// pane host under test if they are not built; refuses a daemon whose start
    /// line says it is not the native one.
    pub fn start(config: Config) -> Result<Self> {
        Self::start_in_turn(config, None)
    }

    /// [`Rig::start`] in `held`, the turn of a rig that has just ended, where there is one
    /// ([`Rig::restart_within`]); else the turn is waited for.
    pub(super) fn start_in_turn(
        config: Config,
        held: Option<MutexGuard<'static, ()>>,
    ) -> Result<Self> {
        crate::door::Door::init();
        // A real Muse window on a Mac runs only on a machine marked as a test machine (K3: Muse
        // on the Mac is its echo stand-in).
        if matches!(config.muse, Some((_, crate::muse::Run::Live { .. }))) {
            crate::muse::real_window_allowed("a rig of real Muse windows on a Mac")?;
        }
        // Before anything: what the case's thread has failed with so far is none of this
        // rig's, and the case it names is the one that starts it.
        let judged = config.judged.then(Verdict::start);
        let case = config.case.clone().unwrap_or_else(|| {
            std::thread::current()
                .name()
                .unwrap_or("an unnamed thread")
                .to_owned()
        });
        let turn = held.unwrap_or_else(serial::turn);
        // The homes of the real harnesses the case runs on (its Claude config folder, a
        // Pi's, a Codex's) are made (or refused) before anything else is: nothing is spent
        // on a login that cannot be used.
        let (homes, home_vars) = Homes::start(&config)?;
        // Where a harness that reads what is above its folder says the project folders are made,
        // that, and not the person's home.
        let project_home_of_homes = homes.project_home()?;
        // The run's own Pi, where a home of the run is Pi's: its windows, its daemon's folder and
        // the rig's root are held to it (K4).
        let own_pi = homes.own_pi();
        let project_home = project_home_of_homes
            .clone()
            .or_else(|| config.project_home.clone());
        // A home of its own, which goes if the rig never starts; or the one it is
        // to resume on. In the machine's temp folder, whatever the rig is built for: the
        // real harnesses' windows open in no git repository there, where a home under the
        // checkout would put them in ConsensFlow's own (the repository's settings and
        // instructions, a project by its root for trust, one project for every window).
        // The homes older runs left in the folder are counted, and none is taken (`sweep`).
        // The home is a folder the door made, which goes through the door with the rig.
        let (root, scratch) = match &config.existing_root {
            Some(root) => {
                crate::standin_process::require_home(root, "rig resumed home lookup");
                (root.clone(), None)
            }
            None => {
                // A rig that seats the run's Pi makes its own root below the Pi root (`rig`), so
                // nothing Pi reads lies above anything of the rig's.
                let folder = match &own_pi {
                    Some(own) => own.root().folder("rig")?,
                    None => config.homes.clone().unwrap_or_else(std::env::temp_dir),
                };
                crate::standin_process::require_home(&folder, "rig home allocation lookup");
                // The place the rig's own folder is made in is made where it is not there, and
                // is no folder of the run's: only the rig's root below it is.
                crate::door::allocation_place(&folder).map_err(Error::file("make", &folder))?;
                super::sweep::homes(&folder);
                let scratch =
                    crate::door::made_in(&folder, crate::door::RIG_PREFIX).map_err(|source| {
                        Error::File {
                            action: "make a folder in",
                            path: folder.clone(),
                            source,
                        }
                    })?;
                (scratch.path().to_path_buf(), Some(scratch))
            }
        };
        let workspace = root.join("workspace");
        crate::door::make_dir(&workspace)?;
        let fake_bin = root.join("fake-bin");
        // A rig with no Pi seat holds a `pi` that only exits, first on its search path wherever
        // that path holds a folder of the machine's (K4 section 2).
        let sentinel = match &own_pi {
            Some(_) => None,
            None => crate::live::own_pi::Sentinel::for_rig(&root, &config.search_folders())?,
        };
        let mut env = environment(&root, &fake_bin, &config, &home_vars, sentinel.as_ref());
        super::install::bound_standin_homes(&mut env, &root, "window");
        write_fake_install(&root, &config, &env)?;
        let muse_launcher = matches!(config.muse, Some((_, crate::muse::Run::Live { .. })))
            .then(|| own_commands(&root, &config).join("muse"));
        #[cfg(unix)]
        super::install::give_muse_its_folders(&root, &config, &home_vars)?;
        // A restart over the same home keeps the stand-ins a case wrote: they are still
        // the ones its chief and staff run on.
        if config.existing_root.is_none() {
            write_stand_ins(&root)?;
        }

        // Beside the pane host, before any window: none of theirs.
        let stranger = Stranger::start()?;
        let copies = bundle::folder(&root);
        let cf = bundle::copy_of(
            match &config.cf {
                Some(program) => program,
                None => cf::binary()?,
            },
            &copies,
        )?;
        let pane_host = bundle::copy_of(cf::pane_host()?, &copies)?;
        let daemon_in = daemon_cwd(own_pi.as_ref(), config.daemon_cwd.as_deref())?;
        // The daemon's own starts of Pi (the look, the model read, the catalogs' fetch) find no
        // `pi` but the run's, or, in a rig with no Pi seat, the kit's `pi` that only exits.
        let daemon_env = daemon_environment(&config, &env, &root);
        crate::live::own_pi::daemon_takes(&daemon_env, own_pi.as_deref())?;
        crate::live::own_pi::path_holds(
            &daemon_env,
            own_pi.as_deref(),
            sentinel.as_ref(),
            crate::live::pi_said::Starter::Daemon,
        )?;
        if let Some(own) = &own_pi {
            crate::live::own_pi::found_holds(
                &daemon_env,
                own,
                crate::live::pi_said::Starter::Daemon,
                &|env| crate::live::own_pi::found_by_the_product(env),
            )?;
        }
        let (mut daemon, start_line) = start_daemon(&config, &cf, &env, &root, &daemon_in)?;
        let (mut host, host_output, host_env) = start_host(&pane_host, &env)?;
        let shared = route(
            &mut daemon,
            &mut host,
            host_output,
            host_env,
            own_pi.clone(),
        )?;

        // The rig owns its home from here on: it goes with it.
        if let Some(scratch) = scratch {
            let _ = scratch.hand_on();
        }
        Ok(Self {
            root,
            workspace,
            env,
            start_line,
            shared,
            daemon,
            host,
            cf,
            muse_launcher,
            exit: super::exit_bound(config.muse.is_some()),
            stranger,
            homes,
            reports: config.reports,
            project_home,
            daemon_in,
            case,
            judged,
            keep_root: false,
            closed: false,
            close_failed: false,
            close_expected_to_fail: AtomicBool::new(false),
            dropped_on_purpose: false,
            turn: Some(turn),
        })
    }
}

/// The daemon under test, started and held to being the native one: its handle
/// line read, and its start line in its log, which says what runtime it is.
/// The folder the daemon runs in: the checkout, as it always did, in a rig that seats no Pi of
/// the run's (a case may name another, [`Config::daemon_cwd`]); in one that does, a ground of the
/// run's Pi root, whoever named it: the daemon's model read and look start Pi in this folder, and
/// Pi reads the context files and skills of every folder above its own (K4 section 4). A case's
/// own choice is checked like the default, the checkout included.
fn daemon_cwd(
    own: Option<&std::sync::Arc<crate::live::own_pi::OwnPi>>,
    case: Option<&Path>,
) -> Result<PathBuf> {
    match (own, case) {
        (Some(own), Some(case)) => Ok(own.root().ground(case)?.path().to_path_buf()),
        (Some(own), None) => Ok(own.ground()?.path().to_path_buf()),
        (None, Some(case)) => Ok(case.to_path_buf()),
        (None, None) => Ok(crate::checkout::root()),
    }
}

fn start_daemon(
    config: &Config,
    cf: &Path,
    env: &[(String, String)],
    root: &Path,
    cwd: &Path,
) -> Result<(Daemon, StartLine)> {
    let env = daemon_environment(config, env, root);
    let env = env.as_slice();
    let mut daemon = match &config.daemon {
        Some(program) => Daemon::run_in(program, [] as [&str; 0], env.iter().cloned(), cwd)?,
        None => Daemon::run_in(cf, ["ui", "--json", "--no-open"], env.iter().cloned(), cwd)?,
    };
    let log = Path::new(var(env, "CONSENSFLOW_HOME")).join("daemon.log");
    let handle = daemon.handle(READY).map_err(|failed| {
        // A daemon that refuses its home says why on its standard error and in
        // its log.
        let logged = errors_with_cause(&lines_of(
            &files::read_string(&log).unwrap_or_default(),
            daemon.id(),
        ))
        .join(": ");
        if logged.is_empty() {
            failed
        } else {
            Error::Daemon(format!("{failed}: {logged}"))
        }
    })?;
    let start_line = daemon_log::assert_started_in(|| daemon_log::read_log(&log), daemon.id())?;
    let on_loopback = handle["url"]
        .as_str()
        .is_some_and(|url| pattern::once(&URL, r"^http://127\.0\.0\.1:\d+/$").is_match(url));
    if !on_loopback {
        return Err(Error::Daemon(format!(
            "the daemon's handle holds no address on loopback: {handle}"
        )));
    }
    Ok((daemon, start_line))
}

fn daemon_environment(
    config: &Config,
    env: &[(String, String)],
    root: &Path,
) -> Vec<(String, String)> {
    let mut env = env.to_vec();
    for (name, value) in &config.daemon_vars {
        env.retain(|(held, _)| !crate::standin_process::same_environment_name(held, name));
        env.push((name.clone(), value.clone()));
    }
    super::install::bound_standin_homes(&mut env, root, "daemon");
    env
}

/// The variable that has the pane host take the human's keys (`pane.typed`), as
/// the app's page types them: the rig's ([`Rig::types`]), never the bundled host's
/// (`cf_panes::headless::HUMAN_KEYS`).
const HUMAN_KEYS: &str = "CONSENSFLOW_TEST_HUMAN_KEYS";

/// The pane host, started: its handle line read, and what it goes on to say
/// kept for the routers.
/// The pane host, started, with the whole environment the door gave it, which every window it
/// opens is opened over.
fn start_host(
    pane_host: &Path,
    env: &[(String, String)],
) -> Result<(Spawned, BufReader<ChildStdout>, HostEnvironment)> {
    let (mut host, host_env) = Run::new(pane_host)
        .vars(env.iter().map(|(name, value)| (name, value)))
        .var(HUMAN_KEYS, "1")
        .cwd(checkout::root())
        .spawn_on()?;
    let output = host
        .take_output()
        .ok_or_else(|| Error::Daemon("the pane host has no output".to_owned()))?;
    let (first, rest) = wire::first_line(output, READY);
    let handle: Value = match first {
        First::Line(line) => serde_json::from_str(&line).map_err(|source| {
            Error::Daemon(format!(
                "the pane host's first line is no handle ({source}): {line}"
            ))
        })?,
        First::Ended => {
            return Err(Error::Daemon(format!(
                "the pane host ended before its handle: {}",
                host.errors()
            )))
        }
        First::TimedOut => {
            return Err(Error::Daemon(format!(
                "the pane host said nothing in {} s: {}",
                READY.as_secs(),
                host.errors()
            )))
        }
    };
    if handle["kind"] != HOST_KIND {
        return Err(Error::Daemon(format!(
            "the pane host's handle is not the bridge's: {handle}"
        )));
    }
    let rest = rest.ok_or_else(|| Error::Daemon("the pane host's output was lost".to_owned()))?;
    Ok((host, rest, host_env))
}

/// The pane host's whole environment, as the door gave it.
type HostEnvironment = Vec<(std::ffi::OsString, std::ffi::OsString)>;

/// Both have spoken; from here every frame one writes is read, kept and passed
/// to the other. The daemon's input ends when the pane host's output does.
fn route(
    daemon: &mut Daemon,
    host: &mut Spawned,
    host_output: BufReader<ChildStdout>,
    host_env: HostEnvironment,
    own_pi: Option<Arc<crate::live::own_pi::OwnPi>>,
) -> Result<Arc<Shared>> {
    let (Some(to_daemon), Some(to_host)) = (daemon.sink(), host.sink()) else {
        return Err(Error::Daemon(
            "a program of the rig has no input".to_owned(),
        ));
    };
    let shared = Arc::new(Shared::over(host_env).seating(own_pi));
    {
        let (shared, to_host, to_daemon) =
            (Arc::clone(&shared), to_host.clone(), to_daemon.clone());
        daemon.read_each(
            move |line| {
                shared.route_daemon(&line, &to_host, &to_daemon);
                true
            },
            || {},
        );
    }
    let routed = Arc::clone(&shared);
    let ended = to_daemon.clone();
    wire::read_each(
        host_output,
        move |line| {
            routed.route_host(&line, &to_host, &to_daemon);
            true
        },
        // The pane host is gone, so the daemon's end of it is too.
        move || ended.end(),
    );
    Ok(shared)
}

#[cfg(test)]
mod tests {

    /// K4 row 3: in a rig of the run's Pi, the daemon runs in that Pi's ground by default.
    #[cfg(unix)]
    #[test]
    fn the_daemon_of_a_pi_rig_runs_in_its_ground() {
        let pi = crate::live::own_pi::tests::Recording::new();
        assert_eq!(
            super::daemon_cwd(Some(&pi.own), None).unwrap(),
            pi.own.ground().unwrap().path()
        );
    }

    /// K4 row 3: a case's own folder for the daemon of a rig of the run's Pi is checked like the
    /// default: the checkout is refused, and a ground of the root is taken.
    #[cfg(unix)]
    #[test]
    fn a_cases_daemon_folder_in_a_pi_rig_is_checked_and_the_checkout_refused() {
        let pi = crate::live::own_pi::tests::Recording::new();
        let refused = super::daemon_cwd(Some(&pi.own), Some(&crate::checkout::root()))
            .unwrap_err()
            .to_string();
        assert!(refused.contains("The run's Pi is not started"), "{refused}");
        let own = pi.own.root().folder("ground/case").unwrap();
        assert_eq!(super::daemon_cwd(Some(&pi.own), Some(&own)).unwrap(), own);
    }

    /// In a rig that seats no Pi of the run's, the daemon runs in the checkout unless a case
    /// names a folder (K4: with a Pi it runs in a ground, `live::own_pi::tests`).
    #[test]
    fn the_daemon_runs_in_the_checkout_or_the_cases_folder_in_a_rig_with_no_pi() {
        assert_eq!(
            super::daemon_cwd(None, Some(Path::new("/case/folder"))).unwrap(),
            PathBuf::from("/case/folder")
        );
        assert_eq!(
            super::daemon_cwd(None, None).unwrap(),
            crate::checkout::root()
        );
    }
    use super::*;

    #[test]
    fn standin_isolation_daemon_override_refuses_a_foreign_home() {
        let root = crate::door::made("daemon-home-").unwrap();
        let temp = std::env::temp_dir();
        let foreign = temp.parent().unwrap().join("synthetic-foreign-home");
        let env = vec![(
            "HOME".to_owned(),
            root.path().to_string_lossy().into_owned(),
        )];
        for (name, _) in crate::standin_process::home_vars(root.path()) {
            let config = Config::new("stand-in").daemon_var(name, foreign.to_string_lossy());
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                daemon_environment(&config, &env, root.path())
            }));
            let error = match result {
                Err(error) => error,
                Ok(_) => panic!("daemon {name} lookup did not fail closed"),
            };
            let said = error
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| error.downcast_ref::<&str>().copied())
                .unwrap_or("");
            assert!(said.contains(&format!("daemon {name} lookup")), "{said}");
        }
    }

    #[test]
    fn only_an_address_on_loopback_with_a_port_is_the_daemons() {
        let url = pattern::once(&URL, r"^http://127\.0\.0\.1:\d+/$");
        assert!(url.is_match("http://127.0.0.1:51234/"));
        for other in [
            "http://127.0.0.1/",
            "http://localhost:51234/",
            "https://127.0.0.1:51234/",
            "http://127.0.0.1:51234",
        ] {
            assert!(!url.is_match(other), "{other}");
        }
    }
}
