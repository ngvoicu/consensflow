//! The run's own Pi in a rig (K4, `live-kit-pi-of-its-own.md` section 9, rows 3, 4 and 9), over
//! the daemon under test and a recording program registered as the run's Pi: the daemon's model
//! read starts that Pi in its ground, the product's refresh is counted and refused at the rig's
//! close, and a rig with no Pi seat answers the daemon's start of `pi` with the kit's `pi` that
//! only exits, never a decoy's on a folder of the machine's.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cf_e2e::live::ask;
use cf_e2e::live::ground::{Base, Looks, Root};
use cf_e2e::live::machine::Installed;
use cf_e2e::live::own_pi::{pin, OwnPi, OwnPiHome};
use cf_e2e::live::window::{Member, Open};
use cf_e2e::live::{Harness, Log};
use cf_e2e::rig::Rig;
use serde_json::json;

use crate::{config, Outcome};

/// A recording program's script: its folder and its words, a line each, in `log`.
fn recording(log: &Path) -> String {
    format!(
        "printf '%s|%s\\n' \"$(pwd -P)\" \"$*\" >> '{}'\nexit 0\n",
        log.display()
    )
}

/// The run's Pi of the case's own: a root in a base of its own, whose launcher starts the shell on
/// a recording script.
fn run_pi() -> cf_e2e::Result<(cf_e2e::door::Made, Arc<OwnPi>, PathBuf)> {
    let made = cf_e2e::door::made("t-rig-pi-")
        .map_err(|failed| cf_e2e::Error::Daemon(failed.to_string()))?;
    let base = Base::chosen(
        Some(made.path()),
        &std::env::temp_dir(),
        Path::new("/no-such-home-of-the-case"),
        &Looks::door(),
    )?;
    let root = Root::made_in(&base, "t-rig-pi")?;
    let log = root.path().join("recorded.log");
    let script = root.folder("program")?.join("recording.sh");
    cf_e2e::door::write(&script, recording(&log))?;
    let own = OwnPi::with_launcher(pin(), root, Path::new("/bin/sh"), &script)?;
    Ok((made, own, log))
}

fn lines(log: &Path) -> Vec<String> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Rows 3 and 4: in a rig of the run's Pi, the daemon runs in its ground, so its model read starts
/// the run's Pi there; the product's refresh starts the launcher on `update --models`, which ends
/// it with 64 before any Pi code (no line), then the model read (one line); the refresh asked is
/// counted, and the rig's close says a kit run asked one.
#[test]
fn the_daemons_model_read_and_its_refresh_start_the_runs_pi_in_its_ground() -> Outcome {
    let (_made, own, log) = run_pi()?;
    let rig = Rig::start(
        config()
            .isolated(Arc::new(OwnPiHome(Arc::clone(&own))))
            .also_on_path(own.bin())
            .var("PI_OFFLINE", "1"),
    )?;
    let real = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let ground = real(own.ground()?.path());
    assert_eq!(real(rig.daemon_cwd()), ground);
    let _ = rig.page("models.get", json!({ "harness": "pi" }));
    let read = lines(&log);
    assert!(!read.is_empty(), "the daemon started no Pi for its read");
    for line in &read {
        let (folder, words) = line.split_once('|').unwrap_or_default();
        assert_eq!(Path::new(folder), ground.as_path(), "{line}");
        assert!(words.contains("--mode rpc"), "{line}");
    }
    let _ = rig.page("models.get", json!({ "harness": "pi", "refresh": true }));
    let after = lines(&log);
    assert!(
        after.len() > read.len(),
        "the refresh's model read started no Pi"
    );
    assert!(
        after.iter().all(|line| !line.contains("|update")),
        "Pi's code was started on an update: {after:?}"
    );
    let closed = rig
        .close()
        .err()
        .map(|said| said.to_string())
        .unwrap_or_default();
    assert!(
        closed.contains("A refresh of Pi's catalogs was asked in a kit run"),
        "{closed}"
    );
    Ok(())
}

/// Row 12, the rig's own call (T-2463's note): a rig of the run's Pi whose daemon is given a
/// variable that configures npm or preloads code into Node is refused before the daemon starts, so
/// no Pi is started either.
#[test]
fn a_pi_rig_whose_daemon_is_given_npm_config_or_a_node_preload_is_refused() -> Outcome {
    let (_made, own, log) = run_pi()?;
    for (name, words) in [
        (
            "npm_config_prefix",
            "a variable that configures npm is given",
        ),
        (
            "NODE_OPTIONS",
            "a variable that preloads code into Node is given",
        ),
    ] {
        let Err(refused) = Rig::start(
            config()
                .isolated(Arc::new(OwnPiHome(Arc::clone(&own))))
                .also_on_path(own.bin())
                .var("PI_OFFLINE", "1")
                .daemon_var(name, "/somewhere"),
        ) else {
            panic!("a rig started whose daemon was given {name}");
        };
        let refused = refused.to_string();
        assert!(
            refused.contains("the daemon of a run with a Pi is not started")
                && refused.contains(words),
            "{name}: {refused:?}"
        );
        assert!(!refused.contains("somewhere"), "{refused}");
    }
    assert_eq!(lines(&log), Vec::<String>::new());
    Ok(())
}

/// A Pi member's window opens on the run's Pi: asking how a harness reads a paste starts nothing,
/// and needs no launcher (T-2471, on main since the kit's own Pi: the question carries no
/// environment and was refused as a start of Pi's).
#[test]
fn a_pi_members_window_opens_on_the_runs_pi() -> Outcome {
    ask::prepare()?;
    let (_made, own, log) = run_pi()?;
    let rig = Rig::start(
        config()
            .isolated(Arc::new(OwnPiHome(Arc::clone(&own))))
            .also_on_path(own.bin())
            .var("PI_OFFLINE", "1"),
    )?;
    let home = rig.var("HOME").unwrap_or_default().to_owned();
    let install = Installed::at(Harness::Pi, own.launcher(), &home);
    let window = Open::new(&rig, &install, "member", "member-pi")
        .agent(json!({ "kind": "pi" }))
        .member(Member::new("worker", "# ConsensFlow worker\nSay hello."))
        .open(&Log::new("live member"))?;
    let argv = window.argv().to_vec();
    assert!(argv[0].ends_with("pi"), "{argv:?}");
    // The run's Pi was started in its window, by the product's own launch.
    rig.wait_for("the run's Pi to start", Duration::from_secs(30), || {
        Ok(!lines(&log).is_empty())
    })?;
    window.kill();
    drop(window);
    rig.close()?;
    Ok(())
}

/// T-2473: a question that reads a screen or a snapshot of Pi's starts nothing and looks for no
/// launcher: what a screen asks of folder trust, what its input box holds and what an unsent look
/// licenses, each asked with no environment.
#[test]
fn a_question_that_reads_a_screen_of_pis_needs_no_pi() -> Outcome {
    ask::prepare()?;
    let screen = json!(["", "> "]);
    let snapshot = json!({
        "ok": true, "unsent": true, "typed": 4, "bottom": screen, "seen": "00000000000000aa",
        "cursor": { "row": 1, "col": 2 },
    });
    for body in [
        json!({ "op": "trust", "kind": "pi", "screen": screen }),
        json!({ "op": "input_box", "kind": "pi", "screen": screen, "cursor": null }),
        json!({ "op": "unsent", "kind": "pi", "snapshot": snapshot }),
    ] {
        ask::question(&body)
            .map_err(|refused| cf_e2e::Error::Daemon(format!("{}: {refused}", body["op"])))?;
    }
    Ok(())
}

/// Row 9: a stand-in rig whose search path holds a decoy `.local/bin` of the machine's (with a
/// `pi` that records): the daemon's start of `pi` reaches the kit's `pi` that only exits, and no
/// decoy runs.
#[test]
fn a_rig_with_no_pi_seat_answers_the_daemons_pi_with_the_kits_pi_that_only_exits() -> Outcome {
    // The decoy is written through the door, then forgotten as the run's: a folder of the
    // machine's, as the account's `.local/bin` is.
    let beside = std::env::temp_dir()
        .parent()
        .map_or_else(std::env::temp_dir, Path::to_path_buf);
    let made = cf_e2e::door::made_in(&beside, "t-rig-decoy-")
        .map_err(|failed| cf_e2e::Error::Daemon(failed.to_string()))?;
    let local_bin = made.path().join(".local/bin");
    let log = made.path().join("decoy-pi.log");
    cf_e2e::door::write_executable(
        local_bin.join("pi"),
        format!("#!/bin/sh\n{}", recording(&log)),
    )?;
    let decoy = cf_e2e::door::Forgotten::of(made);
    assert!(!cf_e2e::door::is_made_or_below(decoy.path()));
    let rig = Rig::start(config().also_on_path(&local_bin))?;
    let path = rig.var("PATH").unwrap_or_default();
    let first = path.split(':').next().unwrap_or_default().to_owned();
    assert!(
        first.ends_with("no-pi"),
        "the kit's pi is not first: {path}"
    );
    let _ = rig.page("models.get", json!({ "harness": "pi" }));
    rig.close()?;
    assert!(!log.exists(), "a decoy pi was started");
    Ok(())
}
