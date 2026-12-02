//! agy's launch: the folders it is given, and its plan, which leaves the engine's thread, as every harness's does (T-2203): finding its
//! program, writing the launch's folder and making the project's folder real each can wait with
//! no limit, and the daemon runs its engine, its API and its heartbeat on one thread.
//!
//! A file that is a named pipe stands for the slow one: opening it waits until the test opens
//! its other end. A plan that waits on it on its own thread keeps every timer of the engine
//! late by that much; a plan that waits for it off the thread keeps them.

use std::cell::Cell;
use std::fs;
use std::io::Read as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use cf_base::env::Env;
use cf_base::path;
use cf_harness::contract::{Launch, LaunchId};
use cf_harness::testing::{fake_executable, Fakes, FIRST_MESSAGE_MS};
use cf_proto::agents::{stand_in_mark, Harness};
use tokio::task::LocalSet;

/// How long the file is slow.
const HELD: Duration = Duration::from_millis(500);

/// How late a 10 ms timer may be while the plan waits.
const BUDGET: Duration = Duration::from_millis(150);

const LAUNCH: &str = "0a1b2c3d-4e5f-4061-8a7b-9c0d1e2f3a4b";

/// A home whose `agy` the product offers, and a project in it.
fn offered(dir: &Path) -> (Env, String, String) {
    let root = dir.to_string_lossy().into_owned();
    // agy is offered to the rig's stand-in alone: a launcher with the rig's mark beside it.
    let bin = path::join(&[&root, "bin"]);
    fs::create_dir_all(&bin).unwrap();
    let program = fake_executable(&Path::new(&root).join("stand-in-agy"));
    let launcher = Path::new(&bin).join("agy");
    fs::write(&launcher, "#!/bin/sh\nexec \"$CF_TEST_AGY\" \"$@\"\n").unwrap();
    fs::set_permissions(&launcher, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        stand_in_mark(&launcher),
        program.to_string_lossy().as_bytes(),
    )
    .unwrap();
    let env = Env::from_vars([
        ("HOME", root.as_str()),
        ("CONSENSFLOW_HOME", root.as_str()),
        ("PATH", bin.as_str()),
        ("CF_TEST_AGY", program.to_str().unwrap()),
    ]);
    let project = path::join(&[&root, "project"]);
    fs::create_dir_all(&project).unwrap();
    (env, root, project)
}

fn fresh<'a>(id: &'a LaunchId, project: &'a str) -> Launch<'a> {
    Launch {
        id,
        project: 1,
        handle: "zeus",
        role: "worker",
        directory: project,
        also: &[],
        resume: None,
        previous_gone: true,
        message: None,
        agent: None,
        instructions: "The role.",
        specs: None,
        compaction: None,
        advisor_off: false,
        suggestion_off: false,
        first_message_ms: FIRST_MESSAGE_MS,
        starts_given_up: 0,
    }
}

/// Seen live (agy 1.5.20, T-2495): on a first start in a folder, agy's working folder and
/// workspace were the one folder it was handed (`--add-dir`, the role's), and the project it was
/// opened in was neither. The project is handed to it too, and first.
#[test]
fn the_project_is_the_first_folder_agy_is_handed() {
    let dir = tempfile::tempdir().unwrap();
    let (env, _, project) = offered(dir.path());
    let adapter =
        cf_harness::launch::adapter(Harness::Agy, &Fakes::new(&env).services(&env, dir.path()));
    let id = LaunchId::new(LAUNCH).unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let argv = LocalSet::new()
        .block_on(&runtime, adapter.prepare(&fresh(&id, &project)))
        .unwrap()
        .argv;
    let handed: Vec<&str> = argv
        .windows(2)
        .filter(|pair| pair[0] == "--add-dir")
        .map(|pair| pair[1].as_str())
        .collect();
    assert_eq!(handed.len(), 2, "{argv:?}");
    assert_eq!(handed[0], project, "{argv:?}");
    assert!(handed[1].ends_with("role"), "{argv:?}");
}

#[test]
fn a_plan_whose_file_is_slow_to_write_leaves_the_thread_going() {
    let dir = tempfile::tempdir().unwrap();
    let (env, root, project) = offered(dir.path());
    // The launch's role rule: its open waits until the test reads the other end.
    let rules = path::join(&[
        &root,
        "integrations",
        "agy",
        LAUNCH,
        "role",
        ".agents",
        "rules",
    ]);
    fs::create_dir_all(&rules).unwrap();
    let gate = path::join(&[&rules, "consensflow-worker.md"]);
    nix::unistd::mkfifo(
        Path::new(&gate),
        nix::sys::stat::Mode::from_bits_truncate(0o600),
    )
    .unwrap();
    let reader = std::thread::spawn(move || {
        std::thread::sleep(HELD);
        let mut text = String::new();
        fs::File::open(&gate)
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        text
    });

    let adapter =
        cf_harness::launch::adapter(Harness::Agy, &Fakes::new(&env).services(&env, dir.path()));
    let id = LaunchId::new(LAUNCH).unwrap();
    let launch = fresh(&id, &project);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let (planned, still, took) = LocalSet::new().block_on(&runtime, async {
        let still = Rc::new(Cell::new(Duration::ZERO));
        let seen = Rc::clone(&still);
        let ticker = tokio::task::spawn_local(async move {
            let mut last = Instant::now();
            loop {
                tokio::time::sleep(Duration::from_millis(10)).await;
                let now = Instant::now();
                seen.set(
                    seen.get()
                        .max((now - last).saturating_sub(Duration::from_millis(10))),
                );
                last = now;
            }
        });
        // The ticker is running before the plan begins.
        tokio::time::sleep(Duration::from_millis(40)).await;
        let began = Instant::now();
        let planned = adapter.prepare(&launch).await.map(|_| ());
        let took = began.elapsed();
        tokio::time::sleep(Duration::from_millis(40)).await;
        ticker.abort();
        (planned, still.get(), took)
    });
    let written = reader.join().unwrap();
    planned.unwrap();
    assert!(written.contains("The role."), "{written}");
    assert!(took >= HELD / 2, "the plan waited for the file ({took:?})");
    assert!(
        still < BUDGET,
        "the thread stood still for {still:?} while the file was written"
    );
}
