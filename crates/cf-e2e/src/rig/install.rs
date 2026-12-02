//! What a rig is given to run on: the environment of the daemon, the pane host
//! and so every window; the stand-in `claude` the windows find on their `PATH`;
//! and the roster a fresh rig starts with.

use std::path::{Path, PathBuf};

use serde_json::json;

use super::Config;
use crate::process::own_var;
use crate::standin_process::same_environment_name;
use crate::{files, stand_in, Error, Result};

/// The value of `name` in `env`, the last one given.
pub(super) fn var<'e>(env: &'e [(String, String)], name: &str) -> &'e str {
    env.iter()
        .rev()
        .find(|(given, _)| given == name)
        .map_or("", |(_, value)| value.as_str())
}

/// The machine's own folder of programs as the rig has it, the one Homebrew's
/// are in on a Mac (`/opt/homebrew/bin`), which the daemon is told is the
/// system's (`CONSENSFLOW_TOOL_FOLDERS`): a daemon of the rig finds nothing of
/// the machine's there, and a stand-in only where a case puts one
/// ([`Config::as_the_finder_starts_it`]).
pub(super) fn tool_folder(root: &Path) -> PathBuf {
    root.join("system-bin")
}

/// A say-only run's rig says only too: the stand-ins and what the kit's own programs ask the door
/// say into the run's audit file, whatever a case sets or unsets; and every program of the rig is
/// told the folders the run made (`handed` is the door's [`crate::door::Door::child_vars`]: no
/// audit where the run acts, and no folder where it made none).
fn as_the_run_does(env: &mut Vec<(String, String)>, handed: Vec<(String, String)>) {
    // The folders a rig writes below are the run's own, as the registry holds them, and none a case
    // names: a run that made none hands none.
    env.retain(|(name, _)| name != crate::door::MADE_ROOTS);
    for (name, value) in handed {
        env.retain(|(held, _)| *held != name);
        env.push((name, value));
    }
}

/// What the daemon, the pane host and so every window is given, and nothing
/// else of the machine's: a home of its own, a `PATH` that finds the stand-in
/// `claude` first, the rig's own folder of programs for the system's, and the
/// stand-in's settings. `config`'s variables come next, but for the ones it
/// unsets, which are not there at all. The variables of the homes the case runs
/// real harnesses on (`homes`: [`Config::claude_config`], [`Config::isolated`]) come
/// last and win over all of them: the Claude config folder is the rig's own, in its
/// home, unless the case has one of its own.
pub(super) fn environment(
    root: &Path,
    fake_bin: &Path,
    config: &Config,
    homes: &[(String, String)],
    sentinel: Option<&crate::live::own_pi::Sentinel>,
) -> Vec<(String, String)> {
    let text = |path: &Path| path.to_string_lossy().into_owned();
    let home = root.join("home");
    let mut env = vec![
        ("HOME".to_owned(), text(&home)),
        (
            "CONSENSFLOW_HOME".to_owned(),
            text(&root.join("consensflow")),
        ),
        (
            "CONSENSFLOW_BIN_DIR".to_owned(),
            text(&root.join("consensflow").join("bin")),
        ),
        ("CLAUDE_CONFIG_DIR".to_owned(), text(&home.join(".claude"))),
        ("CODEX_HOME".to_owned(), text(&home.join(".codex"))),
        ("XDG_CONFIG_HOME".to_owned(), text(&home.join(".config"))),
        ("PATH".to_owned(), path(fake_bin, config, sentinel)),
        (
            "CONSENSFLOW_TOOL_FOLDERS".to_owned(),
            text(&tool_folder(root)),
        ),
    ];
    if cfg!(windows) {
        // What Windows itself needs to start a process, and the home it reads there.
        for name in ["SystemRoot", "ComSpec", "PATHEXT"] {
            if let Some(value) = own_var(name) {
                env.push((name.to_owned(), value));
            }
        }
        let temp = text(&std::env::temp_dir());
        env.push(("TEMP".to_owned(), temp.clone()));
        env.push(("TMP".to_owned(), temp));
        env.push(("USERPROFILE".to_owned(), text(&home)));
    } else {
        // The same on Unix, where the programs of a rig would else find `/tmp`: the temp
        // folder of the test that runs the rig, a plant run's own for a plant run, which
        // then holds everything its rigs write.
        env.push(("TMPDIR".to_owned(), text(&std::env::temp_dir())));
    }
    if config.muse.is_some() {
        // Muse takes a data folder reached through a link for unsafe (`/tmp` on a Mac, where
        // a plant run makes its rigs: Muse 1.4.14 then writes no `route_facts`, and a fresh
        // window never learns its session, T-829): the same folder, by its real path.
        let real = files::real_path(root);
        let data = real.join("home").join(".local").join("share");
        env.push(("XDG_DATA_HOME".to_owned(), text(&data)));
    } else if cfg!(unix) && config.devin.is_some() {
        // The stand-in Devin uses the same XDG default, made explicit so record readers can
        // verify its home before asking the harness adapter.
        env.push(("XDG_DATA_HOME".to_owned(), text(&home.join(".local/share"))));
    }
    env.push(("CF_TEST_HARNESS".to_owned(), text(&config.stand_in)));
    if let Some(codex) = &config.codex {
        // The stand-in Codex's own: what it runs, what it writes down, how its
        // windows go (each on a thread of its own, the TUI waiting to be ended).
        env.extend([
            ("CF_TEST_CODEX".to_owned(), text(codex)),
            (
                "CF_TEST_CODEX_LOG".to_owned(),
                text(&root.join("codex.jsonl")),
            ),
            ("CF_TEST_CODEX_TUI".to_owned(), "wait".to_owned()),
            ("CF_TEST_CODEX_THREADS".to_owned(), "unique".to_owned()),
        ]);
    }
    if let Some(agy) = &config.agy {
        env.push(("CF_TEST_AGY".to_owned(), text(agy)));
    }
    if let Some(devin) = &config.devin {
        env.push(("CF_TEST_DEVIN".to_owned(), text(devin)));
        // A run of the suite on another Devin's wire log (T-1417): the shape the test's own
        // environment names (`FAKE_DEVIN_STAMPS=3000.12`), under what a case sets itself.
        if let Some(shape) = crate::process::own_var("FAKE_DEVIN_STAMPS") {
            env.push(("FAKE_DEVIN_STAMPS".to_owned(), shape));
        }
    }
    env.push(("TERM".to_owned(), "xterm-256color".to_owned()));
    // No harness updates itself in a window of a rig: a live run keeps the owner's `HOME`, so a
    // native updater would write the owner's `~/.local/bin` (T-1082). A case may still say
    // otherwise below, or unset them, as the case that proves the switches are read does.
    env.extend(
        crate::live::launcher::updates_off()
            .map(|(name, value)| (name.to_owned(), value.to_owned())),
    );
    env.extend(config.vars.iter().cloned());
    env.retain(|(name, _)| !config.unset.contains(name));
    as_the_run_does(&mut env, crate::door::Door::child_vars());
    // A stand-in Devin keeps its store and settings in the rig's own home, whatever folders of
    // the machine's a caller passed: Devin's are under `APPDATA` on Windows, and the live kit
    // gives the machine's own, which put the stand-in's store in the machine owner's (zeewin2,
    // T-1207: its writes failed on the real store's foreign keys, and nothing was kept).
    if config.devin.is_some() {
        env.retain(|(name, _)| name != "APPDATA" && name != "LOCALAPPDATA");
        env.push((
            "APPDATA".to_owned(),
            text(&home.join("AppData").join("Roaming")),
        ));
        env.push((
            "LOCALAPPDATA".to_owned(),
            text(&home.join("AppData").join("Local")),
        ));
    }
    // A harness's home of the run's own is where its windows run, whatever else was set.
    for (name, value) in homes {
        env.retain(|(held, _)| held != name);
        env.push((name.clone(), value.clone()));
    }
    env
}

/// The profile half `wanted` as `env` gives it, or as the rig's own home says it.
fn other_half(env: &[(String, String)], defaults: &[(&str, PathBuf)], wanted: &str) -> String {
    env.iter()
        .rev()
        .find(|(key, _)| same_environment_name(key, wanted))
        .map(|(_, value)| value.clone())
        .or_else(|| {
            defaults
                .iter()
                .find(|(name, _)| *name == wanted)
                .map(|(_, value)| value.to_string_lossy().into_owned())
        })
        .unwrap_or_default()
}

/// Bound every home variable the harnesses can consult in a stand-in rig.
/// This is applied after the case's variables and harness homes have won.
pub(super) fn bound_standin_homes(env: &mut Vec<(String, String)>, root: &Path, subject: &str) {
    if own_var("CF_E2E_STAND_IN").as_deref() != Some("1") {
        return;
    }
    let defaults = crate::standin_process::home_vars(&root.join("home"));
    for (name, default) in defaults.clone() {
        let value = env
            .iter()
            .rev()
            .find(|(key, _)| same_environment_name(key, name))
            .map(|(_, value)| value.clone());
        let value = if let Some(value) = value {
            assert!(
                !value.is_empty(),
                "stand-in {subject} {name} lookup: empty path"
            );
            // The profile's two halves (`C:`, `\Users\x`) name no folder each: each is held
            // joined with the other, as the seal holds them (T-2007 round 3: every rig on
            // Windows stopped here).
            let judged = match name {
                "HOMEDRIVE" => format!("{value}{}", other_half(env, &defaults, "HOMEPATH")),
                "HOMEPATH" => format!("{}{value}", other_half(env, &defaults, "HOMEDRIVE")),
                _ => value.clone(),
            };
            crate::standin_process::require_home(
                Path::new(&judged),
                &format!("stand-in {subject} {name} lookup"),
            );
            value
        } else {
            default.to_string_lossy().into_owned()
        };
        env.retain(|(key, _)| !same_environment_name(key, name));
        env.push((name.to_owned(), value));
    }
    if let Some((_, path)) = env
        .iter()
        .rev()
        .find(|(key, _)| same_environment_name(key, "PATH"))
    {
        crate::standin_process::require_search_path(
            path,
            &format!("stand-in {subject} PATH lookup"),
        );
    }
    env.retain(|(name, _)| !same_environment_name(name, "CF_E2E_STAND_IN"));
    env.push(("CF_E2E_STAND_IN".to_owned(), "1".to_owned()));
}

/// The `PATH` of the rig: the folder of the stand-in `claude` first, then the
/// folders a case wants found before the rest ([`Config::first_on_path`]) and the
/// ones it added ([`Config::also_on_path`]), then the system's own and no folder a
/// package manager installs into (`/usr/local/bin` is Homebrew's on an Intel Mac,
/// whose harnesses a daemon of the rig found there); as the Finder starts it, no
/// stand-in's folder, and the system's as the Finder gives it.
fn path(
    fake_bin: &Path,
    config: &Config,
    sentinel: Option<&crate::live::own_pi::Sentinel>,
) -> String {
    let system = system_folders(
        cfg!(windows),
        config.finder,
        own_var("SystemRoot").as_deref(),
    );
    let sentinel = sentinel.map(crate::live::own_pi::Sentinel::folder);
    sentinel
        .as_deref()
        .into_iter()
        .chain((!config.finder).then_some(fake_bin))
        .chain(config.first.iter().map(PathBuf::as_path))
        .chain(config.path.iter().map(PathBuf::as_path))
        .map(|dir| dir.to_string_lossy().into_owned())
        .chain(system)
        .collect::<Vec<_>>()
        .join(if cfg!(windows) { ";" } else { ":" })
}

/// The system's own folders at the end of a rig's `PATH`: where `windows`, the ones every
/// Windows install puts on it under its `system_root` (`System32`, the root itself,
/// `Wbem`, and Windows PowerShell's folder, which no package manager adds and which an
/// agent's shell finds `powershell` in: one that runs a command by cmd.exe starts
/// anything past cmd's own as "not recognized" without it, T-379);
/// as the Finder starts a program (`finder`) or not elsewhere.
fn system_folders(windows: bool, finder: bool, system_root: Option<&str>) -> Vec<String> {
    if windows {
        let root = system_root.unwrap_or("C:\\Windows");
        return [
            format!("{root}\\System32"),
            root.to_owned(),
            format!("{root}\\System32\\Wbem"),
            format!("{root}\\System32\\WindowsPowerShell\\v1.0"),
        ]
        .into();
    }
    if finder {
        ["/usr/bin", "/bin", "/usr/sbin", "/sbin"]
            .map(str::to_owned)
            .into()
    } else {
        ["/usr/bin", "/bin"].map(str::to_owned).into()
    }
}

/// The stand-in `claude` the windows find on their `PATH`, and the folder the
/// stand-in agent writes its conversations in. On Windows it has the shape of an
/// npm shim ([`stand_in::window_shim`]), which is how a window opens on it: it
/// names the stand-in as both program and script, and the stand-in knows its own
/// file when it is given it first; a stand-in that is a `.cmd` of that shape already
/// (a live run's wrapper) is the shim itself ([`stand_in::window_command`]). The stand-in `devin` beside it, where the rig
/// has one likewise, and the stand-in `codex`. The folder they are in, which the `PATH` names.
/// As the Finder starts it, they are where each harness installs itself instead
/// (see [`Config::as_the_finder_starts_it`]), and that folder holds none.
pub(super) fn write_fake_install(
    root: &Path,
    config: &Config,
    env: &[(String, String)],
) -> Result<PathBuf> {
    let fake_bin = root.join("fake-bin");
    let home = root.join("home");
    let selected = var(env, "XDG_DATA_HOME");
    let data = if selected.is_empty() {
        home.join(".local/share")
    } else {
        PathBuf::from(selected)
    };
    if config.muse.is_some() && (!data.is_absolute() || !crate::door::is_made_or_below(&data)) {
        return Err(Error::Daemon(
            "Muse's data folder is not owned by this run".to_owned(),
        ));
    }
    let data = files::real_path(&data);
    let projects = home.join(".claude").join("projects").join("integration");
    crate::door::make_dir(&projects)?;
    let own = own_commands(root, config);
    let system = if config.finder {
        // There, as Homebrew's is on a Mac, for what a case puts in it.
        crate::door::make_dir(tool_folder(root))?;
        tool_folder(root)
    } else {
        fake_bin.clone()
    };
    write_shim(&own, "claude", "CF_TEST_HARNESS", &config.stand_in)?;
    if let Some(devin) = &config.devin {
        write_shim(&own, "devin", "CF_TEST_DEVIN", devin)?;
    }
    if let Some(agy) = &config.agy {
        // The daemon's own reads of agy go through the shim too, past the window's door: a
        // real agy of the kit's must be the confined one (T-2495).
        crate::door::confinement_held(&crate::door::program_in(agy, &[]), agy, &[])
            .map_err(Error::Daemon)?;
        if cfg!(windows) {
            // agy is a native program, which no stand-in's own-file-first shim fits: the daemon
            // starts the program alone, as it reads a shim that quotes one (`cf_process`).
            let shim = own.join(stand_in::program_name("agy"));
            crate::door::write_executable(
                &shim,
                format!("@echo off\r\n\"{}\" %*\r\n", agy.display()),
            )?;
            crate::door::register_shim(&shim, None, agy);
        } else {
            write_shim(&own, "agy", "CF_TEST_AGY", agy)?;
        }
        // The mark that says this launcher is the rig's, which alone lifts agy's gate
        // (`cf_proto::agents::stand_in_mark`).
        let launcher = own.join(stand_in::program_name("agy"));
        crate::door::write(stand_in_mark(&launcher), agy.to_string_lossy().into_owned())?;
    }
    if let Some(codex) = &config.codex {
        write_shim(&system, "codex", "CF_TEST_CODEX", codex)?;
    }
    match &config.muse {
        Some((install, crate::muse::Run::Echo { turn_ms })) => {
            crate::muse::write_stand_in(
                &own,
                install,
                *turn_ms,
                &files::real_path(&home),
                &data,
                &root.join("muse-argv.log"),
            )?;
        }
        Some((install, crate::muse::Run::Live { real_home })) => {
            crate::muse::seed_live_home(&home, real_home)?;
            // Before any window can spend it: a live run never starts on a Muse
            // allowance that is used up, whatever case seats Muse (T-1076, T-1123).
            crate::muse::guard_allowance(install, real_home, &home.join(".config"))?;
            // By its real path, as `environment` gives the rig's Muse data folder.
            let rig_home = files::real_path(&home);
            crate::muse::write_live_stand_in(
                &own,
                install,
                real_home,
                &rig_home,
                &data,
                &root.join("muse-argv.log"),
            )?;
        }
        None => {}
    }
    Ok(fake_bin)
}

/// What follows a stand-in launcher's name for the file that marks it as the rig's own
/// (`cf_proto::agents::STAND_IN_MARK`, which a test of this file holds it to).
const STAND_IN_MARK: &str = ".cf-stand-in";

pub(crate) fn stand_in_mark(launcher: &Path) -> PathBuf {
    let mut mark = launcher.as_os_str().to_owned();
    mark.push(STAND_IN_MARK);
    PathBuf::from(mark)
}

/// The folder of the rig's own commands under `root`: its stand-ins, and the launcher of a
/// live Muse ([`Config::muse_live`]). The windows find it first on their `PATH`; as the
/// Finder starts it, it is where each harness installs itself, in the rig's home.
pub(super) fn own_commands(root: &Path, config: &Config) -> PathBuf {
    if config.finder {
        root.join("home").join(".local").join("bin")
    } else {
        root.join("fake-bin")
    }
}

/// The folders a Muse keeps under the XDG folders, each by the variable that moves it and
/// where it is below the home: its settings, and its sessions, which the daemon reads to
/// learn the session a window opened (`cf_harness::muse::paths`).
#[cfg(unix)]
const MUSE_FOLDERS: [(&str, &str); 2] = [
    ("XDG_CONFIG_HOME", ".config"),
    ("XDG_DATA_HOME", ".local/share"),
];

/// Gives the daemon the rig's Muse folders where a harness's home moved the XDG folders it
/// reads them under (`homes`: Devin's moves all four, and a home's variables are the rig's
/// last word): a link `muse` there to the rig's own (`<root>/home/.config/muse`, `…/.local/
/// share/muse`), where the rig's Muse, echo or live, keeps its settings and sessions. Two
/// harnesses on the XDG layout share its folders, each in its own folder below them. Without
/// it the daemon read Muse's sessions in Devin's data folder and never found the session a
/// window opened: the window read "starting" for good, its brief never pasted (T-1081). A
/// link the rig left there before (a home lasts the run, a rig starts again on it) is put
/// back; anything else of that name is the rig's to refuse, never to replace.
#[cfg(unix)]
pub(super) fn give_muse_its_folders(
    root: &Path,
    config: &Config,
    homes: &[(String, String)],
) -> Result {
    if config.muse.is_none() {
        return Ok(());
    }
    let own = files::real_path(&root.join("home"));
    for (variable, below) in MUSE_FOLDERS {
        let Some(moved) = homes
            .iter()
            .rev()
            .find(|(name, _)| name == variable)
            .map(|(_, value)| PathBuf::from(value))
        else {
            continue;
        };
        let target = own.join(below).join("muse");
        crate::door::make_dir(&target)?;
        if files::real_path(&moved) == own.join(below) {
            continue;
        }
        crate::door::make_dir(&moved)?;
        let link = moved.join("muse");
        match crate::door::reads::symlink_metadata(&link) {
            Ok(meta) if meta.file_type().is_symlink() => {
                let removed = crate::door::Door::of_run().remove_in_made(&link);
                if !removed.is_gone() {
                    return Err(Error::Daemon(format!("the Muse link of a harness's home: {removed}")));
                }
            }
            Ok(_) => {
                return Err(Error::Daemon(format!(
                    "{} holds a Muse folder of a harness's home: the rig's Muse keeps its own in {}, and the daemon would read the other",
                    link.display(),
                    target.display()
                )))
            }
            Err(_) => {}
        }
        crate::door::symlink(&target, &link)?;
    }
    Ok(())
}

/// The command `name` in `dir`, which starts `program`: a script that runs the
/// program the variable `var` names, or on Windows the shim of `program`.
/// The door is told what the shim starts, so that a window of it is judged by that program
/// (T-2086 C2).
fn write_shim(dir: &Path, name: &str, var: &str, program: &Path) -> Result {
    let shim = dir.join(stand_in::program_name(name));
    if cfg!(windows) {
        crate::door::write_executable(&shim, stand_in::window_command(program)?)?;
        crate::door::register_shim(&shim, None, program);
    } else {
        crate::door::write_executable(&shim, format!("#!/bin/sh\nexec \"${var}\" \"$@\"\n"))?;
        crate::door::register_shim(&shim, Some(var), program);
    }
    Ok(())
}

/// The file of the stand-ins a case seats, in the rig's folder beside the home: the case's
/// own, which the daemon never reads ([`super::Rig::stand_ins`]).
pub const STAND_INS: &str = "stand-ins.json";

/// The stand-ins a fresh rig starts with: a chief and a worker, on the stand-in.
pub(super) fn write_stand_ins(root: &Path) -> Result<()> {
    let roster = json!({
        "agents": [
            { "id": "chief", "kind": "claude-code", "model": "fake-chief" },
            { "id": "worker", "kind": "claude-code", "model": "fake" },
        ],
    });
    let text = serde_json::to_string_pretty(&roster).map_err(|source| Error::Json {
        text: roster.to_string(),
        source,
    })?;
    crate::door::write(root.join(STAND_INS), format!("{text}\n"))
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    #[test]
    fn the_stand_in_mark_is_the_one_the_product_looks_for() {
        let launcher = Path::new("/a/bin/agy");
        assert_eq!(
            stand_in_mark(launcher),
            cf_proto::agents::stand_in_mark(launcher)
        );
    }

    fn config() -> Config {
        Config::new("/the/stand-in").var("CF_TEST_QUOTA_OUT", "worker")
    }

    #[test]
    fn standin_isolation_window_path_refuses_a_foreign_harness_home() {
        const CHILD: &str = "CF_T1647_PATH_CHILD";
        const DECOY: &str = "CF_T1647_PATH_DECOY";
        if let Some(said) = crate::process::own_var(DECOY) {
            // Handed in a file of the run's: only `PATH` may name a store.
            let foreign = files::read_string(std::path::Path::new(&said)).unwrap();
            let root = crate::door::made("window-path-").unwrap();
            let mut env = vec![("PATH".to_owned(), foreign)];
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                bound_standin_homes(&mut env, root.path(), "window");
            }));
            let error = match result {
                Err(error) => error,
                Ok(_) => panic!("window PATH lookup did not fail closed"),
            };
            let said = error
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| error.downcast_ref::<&str>().copied())
                .unwrap_or("");
            assert!(said.contains("window PATH lookup"), "{said}");
            return;
        }
        let temp = std::env::temp_dir();
        let decoy = temp
            .parent()
            .unwrap()
            .join(format!("synthetic-foreign-harness-{}", std::process::id()));
        let held = crate::door::made("window-path-decoy-").unwrap();
        let said = held.path().join("decoy.txt");
        files::write(&said, decoy.to_string_lossy().as_bytes()).unwrap();
        // The decoy is one of the run's protected roots, which the child reads from the run's
        // file and never from its own environment.
        let protected = crate::door::account::TestRoot::add(&decoy);
        let output = crate::process::case_of(
            std::env::current_exe().unwrap(),
            "rig::install::tests::standin_isolation_window_path_refuses_a_foreign_harness_home",
            std::time::Duration::from_secs(120),
        )
        .var(CHILD, "1")
        .var(DECOY, &said)
        .run()
        .unwrap();
        drop(protected);
        assert_eq!(output.code, Some(0), "{}{}", output.stdout, output.stderr);
    }

    #[cfg(windows)]
    #[test]
    fn standin_isolation_windows_mixed_case_home_override_is_refused() {
        let root = crate::door::made("windows-home-").unwrap();
        let temp = std::env::temp_dir();
        let foreign = temp.parent().unwrap().join("synthetic-foreign-home");
        for (name, _) in crate::standin_process::home_vars(root.path()) {
            let mut env = vec![
                (name.to_owned(), root.path().to_string_lossy().into_owned()),
                (
                    name.to_ascii_lowercase(),
                    foreign.to_string_lossy().into_owned(),
                ),
            ];
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                bound_standin_homes(&mut env, root.path(), "window");
            }));
            let error = match result {
                Err(error) => error,
                Ok(_) => panic!("Windows {name} lookup did not fail closed"),
            };
            let said = error
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| error.downcast_ref::<&str>().copied())
                .unwrap_or("");
            assert!(said.contains(&format!("window {name} lookup")), "{said}");
        }
    }

    #[test]
    fn the_environment_is_a_home_of_its_own_a_path_that_finds_the_stand_in_first_and_the_cases_own()
    {
        let root = Path::new("root");
        let at = |parts: &[&str]| {
            parts
                .iter()
                .fold(root.to_path_buf(), |path, part| path.join(part))
                .to_string_lossy()
                .into_owned()
        };
        let env = environment(root, &root.join("fake-bin"), &config(), &[], None);
        let get = |name: &str| var(&env, name);
        assert_eq!(get("HOME"), at(&["home"]));
        assert_eq!(get("CONSENSFLOW_HOME"), at(&["consensflow"]));
        assert_eq!(get("CONSENSFLOW_BIN_DIR"), at(&["consensflow", "bin"]));
        assert_eq!(get("CLAUDE_CONFIG_DIR"), at(&["home", ".claude"]));
        assert_eq!(get("CODEX_HOME"), at(&["home", ".codex"]));
        assert_eq!(get("XDG_CONFIG_HOME"), at(&["home", ".config"]));
        assert!(
            get("PATH").starts_with(&at(&["fake-bin"])),
            "{}",
            get("PATH")
        );
        assert_eq!(get("CF_TEST_HARNESS"), "/the/stand-in");
        assert_eq!(get("TERM"), "xterm-256color");
        assert_eq!(get("CF_TEST_QUOTA_OUT"), "worker");
        assert_eq!(get("CF_TEST_NO_SUCH"), "");
        // Nothing of the machine's own gets in.
        assert!(!env.iter().any(|(name, _)| name == "CONSENSFLOW_URL"));
    }

    /// T-829: a rig made under `/tmp` (a plant run's folder) reaches it through the link
    /// `/tmp` is on a Mac, and Muse 1.4.14 takes a data folder reached so for unsafe: it
    /// writes no `route_facts`, and a fresh window never learns its session. A rig that runs
    /// Muse gives every program its data folder by its real path, the same folder.
    #[cfg(unix)]
    #[test]
    fn a_rig_that_runs_muse_names_its_data_folder_by_its_real_path() {
        let folder = crate::door::made("cf-test-").unwrap();
        let real = folder.path().join("real");
        crate::door::make_dir(real.join("home").join(".local").join("share")).unwrap();
        let linked = folder.path().join("linked");
        crate::door::symlink(&real, &linked).unwrap();
        let muse = crate::muse::Installed {
            binary: PathBuf::from("/bin/muse-bin-1.4.14"),
            version: "1.4.14".to_owned(),
            stand_in: None,
        };
        let with = config().muse(muse, 10);
        let env = environment(&linked, &linked.join("fake-bin"), &with, &[], None);
        let data = std::fs::canonicalize(real.join("home").join(".local").join("share")).unwrap();
        assert_eq!(var(&env, "XDG_DATA_HOME"), data.to_string_lossy());
        // A rig without Muse says nothing of it.
        let env = environment(&linked, &linked.join("fake-bin"), &config(), &[], None);
        assert_eq!(var(&env, "XDG_DATA_HOME"), "");
    }

    #[test]
    fn the_variables_of_a_harness_home_are_the_last_word_over_the_cases_own_and_over_what_it_unsets(
    ) {
        // A rig clears the environment and sets its own; a case sets more, and may unset. The
        // owner's Pi folder, reached by a variable the case set (or by none: Pi reads
        // `~/.pi/agent` when nothing names its folder), is what a live run rotated (T-696).
        let root = Path::new("root");
        let given = config()
            .var("CODEX_HOME", "/owner/.codex")
            .var("PI_CODING_AGENT_DIR", "/owner/.pi/agent")
            .var("XDG_DATA_HOME", "/owner/.local/share")
            .unset("PI_CODING_AGENT_DIR");
        let homes = [
            ("CODEX_HOME".to_owned(), "/run/codex".to_owned()),
            ("PI_CODING_AGENT_DIR".to_owned(), "/run/pi/agent".to_owned()),
            ("XDG_DATA_HOME".to_owned(), "/run/data".to_owned()),
        ];
        let env = environment(root, &root.join("fake-bin"), &given, &homes, None);
        for (name, value) in &homes {
            assert_eq!(var(&env, name), value, "{name}");
            // Once, and not the owner's beside it.
            assert_eq!(
                env.iter().filter(|(held, _)| held == name).count(),
                1,
                "{name}"
            );
        }
        // What no home names is as it was: the rig's own home and the case's variables.
        assert_eq!(var(&env, "HOME"), root.join("home").to_string_lossy());
        assert_eq!(var(&env, "CF_TEST_QUOTA_OUT"), "worker");
        // A rig with no home of a harness's own has the rig's own folders for them.
        let none = environment(root, &root.join("fake-bin"), &config(), &[], None);
        assert_eq!(
            var(&none, "CODEX_HOME"),
            root.join("home").join(".codex").to_string_lossy()
        );
        assert_eq!(var(&none, "PI_CODING_AGENT_DIR"), "");
    }

    #[test]
    fn the_programs_of_a_say_only_runs_rig_say_only_into_its_file_whatever_a_case_sets() {
        let root = Path::new("root");
        let given = config()
            .var("CF_LIVE_AUDIT", "0")
            .var("CF_LIVE_AUDIT_FILE", "/another/file")
            .unset("CF_LIVE_AUDIT_MADE");
        let mut env = environment(root, &root.join("fake-bin"), &given, &[], None);
        // A run that acts gives its rig none of the three.
        assert!(!env.iter().any(|(name, _)| name == "CF_LIVE_AUDIT_MADE"));
        as_the_run_does(
            &mut env,
            vec![
                ("CF_LIVE_AUDIT".to_owned(), "1".to_owned()),
                ("CF_LIVE_AUDIT_FILE".to_owned(), "/the/said.txt".to_owned()),
                ("CF_LIVE_AUDIT_MADE".to_owned(), "1".to_owned()),
            ],
        );
        assert_eq!(var(&env, "CF_LIVE_AUDIT"), "1");
        assert_eq!(var(&env, "CF_LIVE_AUDIT_FILE"), "/the/said.txt");
        assert_eq!(var(&env, "CF_LIVE_AUDIT_MADE"), "1");
        assert_eq!(
            env.iter()
                .filter(|(name, _)| name.starts_with("CF_LIVE_AUDIT"))
                .count(),
            3
        );
    }

    #[test]
    fn the_folders_a_run_made_are_what_its_rig_is_told_to_write_below_whatever_a_case_sets() {
        let root = Path::new("root");
        // A case that names folders of its own to write in (a person's, the owner's home) is
        // not believed: the run's own folders replace the value, and a run that made none leaves
        // the rig with the case's value taken out.
        let given = config().var(crate::door::MADE_ROOTS, "/the/owners/home");
        let mut env = environment(root, &root.join("fake-bin"), &given, &[], None);
        as_the_run_does(
            &mut env,
            vec![(
                crate::door::MADE_ROOTS.to_owned(),
                "/the/runs/folder".to_owned(),
            )],
        );
        assert_eq!(var(&env, crate::door::MADE_ROOTS), "/the/runs/folder");
        assert_eq!(
            env.iter()
                .filter(|(name, _)| name == crate::door::MADE_ROOTS)
                .count(),
            1
        );
        // A run that made none hands none, and the case's own value is not left in its place.
        as_the_run_does(&mut env, Vec::new());
        assert!(!env.iter().any(|(name, _)| name == crate::door::MADE_ROOTS));
    }

    #[test]
    fn the_programs_of_a_rig_are_told_the_temp_folder_of_the_test_that_runs_it() {
        // Whatever they write there (a socket's folder, a harness's scratch files) is in the
        // folder a plant run gave its test, with the homes and the reports, and goes with it.
        // A rig's folder of the run's own: the door starts nothing on another home.
        let made = crate::door::made("rig-comspec-").unwrap();
        let root = made.path();
        let env = environment(root, &root.join("fake-bin"), &config(), &[], None);
        let temp = std::env::temp_dir().to_string_lossy().into_owned();
        let names: &[&str] = if cfg!(windows) {
            &["TEMP", "TMP"]
        } else {
            &["TMPDIR"]
        };
        for name in names {
            assert_eq!(var(&env, name), temp, "{name}");
        }
        // A case that wants another says so, and it comes last.
        let own = environment(
            root,
            &root.join("fake-bin"),
            &config().var(names[0], "/mine"),
            &[],
            None,
        );
        assert_eq!(var(&own, names[0]), "/mine");
    }

    #[test]
    fn a_folder_a_case_adds_to_the_path_comes_after_the_stand_ins_and_before_the_systems() {
        let root = Path::new("root");
        let fake_bin = root.join("fake-bin");
        let delimiter = if cfg!(windows) { ';' } else { ':' };
        let added = config()
            .also_on_path("/real/codex")
            .also_on_path("/real/node");
        let env = environment(root, &fake_bin, &added, &[], None);
        let folders: Vec<&str> = var(&env, "PATH").split(delimiter).collect();
        assert_eq!(folders[0], fake_bin.to_string_lossy());
        assert_eq!(folders[1..3], ["/real/codex", "/real/node"]);
        // What follows is what a rig that adds none ends with.
        let plain = environment(root, &fake_bin, &config(), &[], None);
        let plain: Vec<&str> = var(&plain, "PATH").split(delimiter).collect();
        assert_eq!(plain.len(), folders.len() - 2);
        assert_eq!(folders[3..], plain[1..]);
    }

    #[test]
    fn a_folder_a_case_wants_found_first_comes_right_after_the_stand_in_claudes() {
        let root = Path::new("root");
        let fake_bin = root.join("fake-bin");
        let delimiter = if cfg!(windows) { ';' } else { ':' };
        // Added after the others, it is still ahead of them: the machine's own program
        // of its name is in one of the others' folders.
        let added = config()
            .also_on_path("/real/devin")
            .first_on_path("/stand-in/cf");
        let env = environment(root, &fake_bin, &added, &[], None);
        let folders: Vec<&str> = var(&env, "PATH").split(delimiter).collect();
        assert_eq!(folders[0], fake_bin.to_string_lossy());
        assert_eq!(folders[1..3], ["/stand-in/cf", "/real/devin"]);
    }

    #[test]
    fn the_system_folders_of_a_windows_rig_are_those_every_windows_install_has_powershell_among_them(
    ) {
        // An agent that runs a command by `%ComSpec% /c` (cmd.exe) has one that starts
        // anything past cmd's own (`powershell -Command Start-Process …`, the
        // brief of the live suite's second step) found on the `PATH` or "not recognized"
        // (T-379, zeewin, where the rig's `PATH` ended at `System32`).
        let expected = [
            r"C:\WINDOWS\System32",
            r"C:\WINDOWS",
            r"C:\WINDOWS\System32\Wbem",
            r"C:\WINDOWS\System32\WindowsPowerShell\v1.0",
        ];
        assert_eq!(system_folders(true, false, Some(r"C:\WINDOWS")), expected);
        // The Finder is a Mac's, and a Windows machine without `SystemRoot` has its usual.
        assert_eq!(system_folders(true, true, Some(r"C:\WINDOWS")), expected);
        assert_eq!(system_folders(true, false, None)[0], r"C:\Windows\System32");
    }

    /// The field shape (T-379, zeewin): a command interpreter started in the rig's
    /// environment, as an agent's shell tool starts one, finds `powershell`.
    #[cfg(windows)]
    #[test]
    fn a_command_interpreter_in_the_rigs_environment_finds_powershell() {
        use crate::process::Run;

        // A rig's folder of the run's own: the door starts nothing on another home.
        let made = crate::door::made("rig-comspec-").unwrap();
        let root = made.path();
        let env = environment(root, &root.join("fake-bin"), &config(), &[], None);
        let comspec = var(&env, "ComSpec");
        assert!(!comspec.is_empty(), "the rig passes ComSpec on Windows");
        let ran = Run::new(comspec)
            .args(["/d", "/s", "/c"])
            .raw_arg("\"powershell -NoProfile -Command exit 0\"")
            .vars(env.iter().map(|(name, value)| (name, value)))
            .run()
            .unwrap();
        assert_eq!(ran.code, Some(0), "{ran}");
    }

    #[test]
    fn the_system_folders_of_a_unix_rig_are_the_systems_and_the_finders_are_more() {
        assert_eq!(system_folders(false, false, None), ["/usr/bin", "/bin"]);
        assert_eq!(
            system_folders(false, true, Some(r"C:\WINDOWS")),
            ["/usr/bin", "/bin", "/usr/sbin", "/sbin"]
        );
    }

    #[test]
    fn a_variable_a_case_names_beats_the_one_the_rig_sets() {
        let root = Path::new("root");
        let config = config().var("TERM", "dumb");
        let env = environment(root, &root.join("fake-bin"), &config, &[], None);
        assert_eq!(var(&env, "TERM"), "dumb");
    }

    #[test]
    fn a_variable_a_case_unsets_is_not_in_the_environment_whoever_set_it() {
        let root = Path::new("root");
        let plain = environment(root, &root.join("fake-bin"), &config(), &[], None);
        assert!(plain.iter().any(|(name, _)| name == "CLAUDE_CONFIG_DIR"));
        // The rig's own, and one the case set: both go, and nothing else with them.
        let config = config()
            .var("CF_TEST_ONE", "1")
            .unset("CLAUDE_CONFIG_DIR")
            .unset("CF_TEST_ONE");
        let env = environment(root, &root.join("fake-bin"), &config, &[], None);
        assert!(!env
            .iter()
            .any(|(name, _)| name == "CLAUDE_CONFIG_DIR" || name == "CF_TEST_ONE"));
        assert_eq!(env.len(), plain.len() - 1);
        assert_eq!(var(&env, "CLAUDE_CONFIG_DIR"), "");
    }

    #[test]
    fn a_rig_given_a_devin_has_its_stand_in_found_as_devin_beside_claudes_and_named_in_the_environment(
    ) {
        let root = crate::door::made("cf-test-").unwrap();
        let devin = Path::new("/the/stand-in-devin");
        let given = Config::new("/the/stand-in").devin(devin);
        let fake_bin = write_fake_install(root.path(), &given, &[]).unwrap();
        let script = files::read_string(&fake_bin.join(stand_in::program_name("devin"))).unwrap();
        if cfg!(windows) {
            assert_eq!(
                script,
                "@echo off\r\n\"/the/stand-in-devin\" \"/the/stand-in-devin\" %*\r\n"
            );
        } else {
            assert_eq!(script, "#!/bin/sh\nexec \"$CF_TEST_DEVIN\" \"$@\"\n");
        }
        // Claude's is still there, and the environment names the one and the other.
        assert!(fake_bin.join(stand_in::program_name("claude")).is_file());
        let env = environment(root.path(), &fake_bin, &config().devin(devin), &[], None);
        assert_eq!(var(&env, "CF_TEST_DEVIN"), "/the/stand-in-devin");
        assert_eq!(var(&env, "CF_TEST_HARNESS"), "/the/stand-in");
        let plain = environment(root.path(), &fake_bin, &config(), &[], None);
        assert!(!plain.iter().any(|(name, _)| name == "CF_TEST_DEVIN"));
    }

    #[test]
    fn the_stand_in_claude_runs_the_program_the_environment_names_and_the_roster_has_two_agents() {
        let root = crate::door::made("cf-test-").unwrap();
        let fake_bin = write_fake_install(root.path(), &Config::new("/the/stand-in"), &[]).unwrap();
        assert_eq!(fake_bin, root.path().join("fake-bin"));
        assert!(
            !fake_bin.join("codex").exists(),
            "a rig that is given no stand-in Codex has none"
        );
        let claude = fake_bin.join(stand_in::program_name("claude"));
        let script = files::read_string(&claude).unwrap();
        if cfg!(windows) {
            assert_eq!(
                script,
                "@echo off\r\n\"/the/stand-in\" \"/the/stand-in\" %*\r\n"
            );
        } else {
            assert_eq!(script, "#!/bin/sh\nexec \"$CF_TEST_HARNESS\" \"$@\"\n");
        }
        // No Devin unless the rig is given one.
        assert!(!fake_bin.join(stand_in::program_name("devin")).exists());
        // The folder the agent writes its conversations in is there to write in.
        assert!(root
            .path()
            .join("home/.claude/projects/integration")
            .is_dir());
        write_stand_ins(root.path()).unwrap();
        let roster: Value =
            serde_json::from_str(&files::read_string(&root.path().join(STAND_INS)).unwrap())
                .unwrap();
        assert!(!root.path().join("consensflow/agents.json").exists());
        assert_eq!(roster["agents"][0]["id"], "chief");
        assert_eq!(roster["agents"][1]["model"], "fake");
    }

    /// The daemon of a rig reads agy through the rig's launcher, past the window's door: a rig
    /// given the kit's copy of agy outside its confinement is not made, one given the confined
    /// launcher is.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_rig_seating_agy_outside_its_confinement_is_not_made() {
        let folder = crate::door::made("cf-test-").unwrap();
        let owner = folder.path().join("agy-stand-in");
        crate::door::write_executable(&owner, "#!/bin/sh\n").unwrap();
        let (copy, started) = crate::live::agy_home::own_copy(&owner).unwrap();
        let rig = |agy: PathBuf| {
            let root = crate::door::made("cf-test-").unwrap();
            write_fake_install(root.path(), &Config::new("/the/stand-in").agy(agy), &[]).map(drop)
        };
        let bare = copy.path().join(crate::live::agy_home::PROGRAM);
        let said = rig(bare).unwrap_err().to_string();
        assert!(said.contains("only way the kit starts agy"), "{said}");
        rig(started).unwrap();
    }

    /// A rig with a stand-in Devin keeps Devin's folders in its own home, over the machine's a
    /// caller passed (the live kit passes `APPDATA`), and a rig without one keeps what it was
    /// given (T-1207).
    #[test]
    fn a_rig_given_a_stand_in_devin_keeps_its_folders_in_the_rigs_home_over_the_machines() {
        let root = Path::new("root");
        let owners = config()
            .var("APPDATA", "C:/Users/owner/AppData/Roaming")
            .var("LOCALAPPDATA", "C:/Users/owner/AppData/Local");
        let env = environment(
            root,
            &root.join("fake-bin"),
            &owners.clone().devin("/the/fake-devin"),
            &[],
            None,
        );
        assert_eq!(
            var(&env, "APPDATA"),
            root.join("home")
                .join("AppData")
                .join("Roaming")
                .to_string_lossy()
        );
        assert_eq!(
            var(&env, "LOCALAPPDATA"),
            root.join("home")
                .join("AppData")
                .join("Local")
                .to_string_lossy()
        );
        assert_eq!(env.iter().filter(|(name, _)| name == "APPDATA").count(), 1);
        let env = environment(root, &root.join("fake-bin"), &owners, &[], None);
        assert_eq!(var(&env, "APPDATA"), "C:/Users/owner/AppData/Roaming");
    }

    #[test]
    fn a_rig_given_a_stand_in_codex_has_it_on_its_path_and_its_windows_go_as_the_daemons_do() {
        let config = config().codex("/the/fake-codex");
        let root = Path::new("root");
        let env = environment(root, &root.join("fake-bin"), &config, &[], None);
        assert_eq!(var(&env, "CF_TEST_CODEX"), "/the/fake-codex");
        assert_eq!(
            var(&env, "CF_TEST_CODEX_LOG"),
            root.join("codex.jsonl").to_string_lossy()
        );
        assert_eq!(var(&env, "CF_TEST_CODEX_TUI"), "wait");
        assert_eq!(var(&env, "CF_TEST_CODEX_THREADS"), "unique");
        // A case's own word is still the last.
        let env = environment(
            root,
            &root.join("fake-bin"),
            &config.var("CF_TEST_CODEX_TUI", "x"),
            &[],
            None,
        );
        assert_eq!(var(&env, "CF_TEST_CODEX_TUI"), "x");
        // And none of it where the rig has no stand-in Codex.
        let plain = environment(root, &root.join("fake-bin"), &self::config(), &[], None);
        assert!(!plain
            .iter()
            .any(|(name, _)| name.starts_with("CF_TEST_CODEX")));
    }

    #[test]
    fn the_stand_in_codex_runs_the_program_the_environment_names() {
        let root = crate::door::made("cf-test-").unwrap();
        let fake_bin =
            write_fake_install(root.path(), &config().codex("/the/fake-codex"), &[]).unwrap();
        let script = files::read_string(&fake_bin.join(stand_in::program_name("codex"))).unwrap();
        if cfg!(windows) {
            assert_eq!(
                script,
                "@echo off\r\n\"/the/fake-codex\" \"/the/fake-codex\" %*\r\n"
            );
        } else {
            assert_eq!(script, "#!/bin/sh\nexec \"$CF_TEST_CODEX\" \"$@\"\n");
        }
    }

    /// The stand-ins' folder, then the system's own, and no folder a package
    /// manager installs into: `/usr/local/bin` is Homebrew's on an Intel Mac,
    /// where a daemon of the rig found the machine's harnesses (the reviews of
    /// 2026-10-16).
    #[cfg(unix)]
    #[test]
    fn the_path_is_the_stand_ins_folder_then_the_systems_own_and_no_package_managers() {
        // A rig's folder of the run's own: the door starts nothing on another home.
        let made = crate::door::made("rig-comspec-").unwrap();
        let root = made.path();
        let env = environment(root, &root.join("fake-bin"), &config(), &[], None);
        assert_eq!(
            var(&env, "PATH"),
            format!("{}:/usr/bin:/bin", root.join("fake-bin").display())
        );
    }

    #[test]
    fn every_rig_names_a_folder_of_its_own_for_the_systems_programs() {
        let root = Path::new("root");
        for config in [config(), config().as_the_finder_starts_it()] {
            let env = environment(root, &root.join("fake-bin"), &config, &[], None);
            assert_eq!(
                var(&env, "CONSENSFLOW_TOOL_FOLDERS"),
                root.join("system-bin").to_string_lossy()
            );
        }
    }

    /// The launcher of a live Muse is in the rig's own commands, where the rig says it is
    /// ([`own_commands`], which a Muse window opened by a live case starts on, T-1024), and the
    /// person's own Muse folder is read for its login's metadata and never written.
    #[cfg(unix)]
    #[test]
    fn a_live_muse_s_launcher_is_in_the_rigs_own_commands_and_the_persons_folder_is_only_read() {
        let person = crate::door::made("cf-test-").unwrap();
        let theirs = person.path().join(".config").join("muse");
        files::make_dir(&theirs).unwrap();
        files::write(&theirs.join("auth.json"), "{\"login\":\"metadata\"}\n").unwrap();
        // The rig asks a live Muse its allowance as it writes the launcher (T-1076): this
        // one answers it, at half the week.
        let bin = crate::door::made("cf-test-").unwrap();
        let install = muse_in(bin.path(), 50);
        for given in [
            config().muse_live(install.clone(), person.path()),
            config()
                .muse_live(install.clone(), person.path())
                .as_the_finder_starts_it(),
        ] {
            let root = crate::door::made("cf-test-").unwrap();
            write_fake_install(root.path(), &given, &[]).unwrap();
            let launcher = own_commands(root.path(), &given).join("muse");
            assert!(launcher.is_file(), "{}", launcher.display());
        }
        assert_eq!(
            files::read_string(&theirs.join("auth.json")).unwrap(),
            "{\"login\":\"metadata\"}\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn as_the_finder_starts_it_the_path_is_the_systems_and_each_stand_in_is_where_it_installs_itself(
    ) {
        let root = crate::door::made("cf-test-").unwrap();
        let given = config()
            .codex("/the/fake-codex")
            .devin("/the/fake-devin")
            .as_the_finder_starts_it();
        let fake_bin = write_fake_install(root.path(), &given, &[]).unwrap();
        let env = environment(root.path(), &fake_bin, &given, &[], None);
        assert_eq!(var(&env, "PATH"), "/usr/bin:/bin:/usr/sbin:/sbin");
        let own = root.path().join("home").join(".local").join("bin");
        assert!(own.join("claude").is_file() && own.join("devin").is_file());
        // The system's folder is there with no Codex in it too, as Homebrew's is.
        let bare = crate::door::made("cf-test-").unwrap();
        write_fake_install(bare.path(), &config().as_the_finder_starts_it(), &[]).unwrap();
        assert!(bare.path().join("system-bin").is_dir());
        let system = root.path().join("system-bin");
        assert_eq!(
            files::read_string(&system.join("codex")).unwrap(),
            "#!/bin/sh\nexec \"$CF_TEST_CODEX\" \"$@\"\n"
        );
        for name in ["claude", "devin", "codex"] {
            assert!(!fake_bin.join(name).exists(), "{name} is on no PATH");
        }
        assert!(!own.join("codex").exists() && !system.join("claude").exists());
        // A folder a case adds is still on it, before the system's.
        let env = environment(
            root.path(),
            &fake_bin,
            &given.also_on_path("/real/node"),
            &[],
            None,
        );
        assert_eq!(
            var(&env, "PATH"),
            "/real/node:/usr/bin:/bin:/usr/sbin:/sbin"
        );
    }

    /// A machine's Muse whose `usage --json` answers that `weekly` percent of the week is
    /// used: what a live rig asks before it seats Muse.
    #[cfg(unix)]
    fn muse_in(bin: &Path, weekly: u64) -> crate::muse::Installed {
        let binary = bin.join("muse-bin-1.4.14-R7309.1");
        let answer = format!(
            r#"{{"schemaVersion":1,"allowance":{{"window":{{"usedPercent":10,"resetsAtMs":1}},"weekly":{{"usedPercent":{weekly},"resetsAtMs":2}}}}}}"#
        );
        files::write_executable(
            &binary,
            format!("#!/bin/sh\n[ \"$1 $2\" = \"usage --json\" ] || exit 9\necho '{answer}'\n"),
        )
        .unwrap();
        crate::muse::Installed {
            binary,
            version: "1.4.14-R7309.1".to_owned(),
            stand_in: None,
        }
    }

    /// [`muse_in`], and a person's home in `real` with the metadata of a login: what a live
    /// rig seats.
    #[cfg(unix)]
    fn muse_at(bin: &Path, real: &Path, weekly: u64) -> crate::muse::Installed {
        files::write(&real.join(".config").join("muse").join("auth.json"), "{}\n").unwrap();
        muse_in(bin, weekly)
    }

    #[cfg(unix)]
    #[test]
    fn t1778_muse_refuses_a_data_folder_the_run_did_not_make() {
        let bin = crate::door::made("cf-test-").unwrap();
        let root = crate::door::made("cf-test-").unwrap();
        let foreign = crate::standin_process::unowned_tempdir();
        let config = Config::new("/the/stand-in").muse(muse_in(bin.path(), 0), 1);
        let env = [(
            "XDG_DATA_HOME".to_owned(),
            foreign.path().display().to_string(),
        )];
        let error = write_fake_install(root.path(), &config, &env)
            .unwrap_err()
            .to_string();
        assert!(error.contains("not owned by this run"), "{error}");
        assert!(!root.path().join("fake-bin/muse").exists());
    }

    /// T-1152 (the live matrix's board 0, 2026-11-03): one rig seats a live Muse and Devin. Devin's
    /// home of the run's own moves `XDG_DATA_HOME` for the whole rig, its daemon too, and the
    /// daemon finds a fresh Muse window's session in the data folder that variable names. The
    /// launcher gave Muse the rig's own folder whatever the window had, so the daemon read
    /// another folder (Devin's, whose `muse` was a link to the person's own), never found the
    /// window's session, and failed its task. Muse writes where the daemon reads, and neither
    /// is the person's.
    #[cfg(unix)]
    #[test]
    fn a_live_muse_beside_devin_writes_its_sessions_where_the_daemon_reads_them_and_not_in_the_persons(
    ) {
        use crate::rig::HarnessHome;
        let (bin, person, root) = (
            crate::door::made("cf-test-").unwrap(),
            crate::door::made("cf-test-").unwrap(),
            crate::door::made("cf-test-").unwrap(),
        );
        let (config_home, data_home) = (
            person.path().join(".config"),
            person.path().join(".local").join("share"),
        );
        files::write(
            &data_home.join("devin").join("credentials.toml"),
            "key = 1\n",
        )
        .unwrap();
        files::write(&config_home.join("devin").join("config.json"), "{}\n").unwrap();
        files::write(&data_home.join("muse").join("session-index.db"), "theirs").unwrap();
        files::write(&config_home.join("muse").join("settings.json"), "{}\n").unwrap();
        let install = muse_at(bin.path(), person.path(), 50);
        // The machine's Muse, as the launcher runs it: it notes the data folder it was given.
        let noted = root.path().join("noted");
        let answer = files::read_string(&install.binary).unwrap();
        files::write_executable(
            &install.binary,
            answer.replacen(
                "|| exit 9",
                &format!(
                    "|| {{ printf '%s' \"$XDG_DATA_HOME\" > '{}'; exit 0; }}",
                    noted.display()
                ),
                1,
            ),
        )
        .unwrap();
        let devin =
            crate::live::isolation::Isolation::devin(person.path(), &config_home, &data_home)
                .made_in(root.path());
        let given = Config::new("/the/stand-in").muse_live(install, person.path());
        let homes = devin.vars().unwrap();
        let fake_bin = root.path().join("fake-bin");
        let env = environment(root.path(), &fake_bin, &given, &homes, None);
        write_fake_install(root.path(), &given, &env).unwrap();
        // What the daemon reads a Muse window's sessions by, and what the product's launch adds
        // to the window (`XDG_DATA_HOME` by its real path, where it is reached through a link).
        let daemon = files::real_path(Path::new(var(&env, "XDG_DATA_HOME")));
        let mut window = env.clone();
        window.retain(|(name, _)| name != "XDG_DATA_HOME");
        window.push((
            "XDG_DATA_HOME".to_owned(),
            daemon.to_string_lossy().into_owned(),
        ));
        let ran = crate::process::Run::new(own_commands(root.path(), &given).join("muse"))
            .vars(window)
            .run()
            .unwrap();
        assert_eq!(ran.code, Some(0), "{ran}");
        let written = files::read_string(&noted).unwrap();
        assert_eq!(
            files::real_path(Path::new(&written)),
            daemon,
            "Muse writes its sessions where the daemon reads them"
        );
        let muse_data = daemon.join("muse");
        assert_ne!(
            files::real_path(&muse_data),
            files::real_path(&data_home.join("muse")),
            "the folder is not the person's own"
        );
        assert!(
            !muse_data.join("session-index.db").exists(),
            "nothing of the person's Muse is reached there"
        );
        devin.finish().unwrap();
    }

    /// T-1076, at T-1123's share: every rig that runs the machine's Muse live asks its
    /// allowance as it writes the launcher, so no case starts on an allowance that is used
    /// up: on a week at its end the rig is refused and its windows find no Muse to run;
    /// at 99% the launcher is written.
    #[cfg(unix)]
    #[test]
    fn a_live_rig_that_seats_muse_is_refused_on_an_allowance_used_up_and_runs_under_it() {
        for (weekly, runs) in [(100, false), (99, true)] {
            let (bin, real, root) = (
                crate::door::made("cf-test-").unwrap(),
                crate::door::made("cf-test-").unwrap(),
                crate::door::made("cf-test-").unwrap(),
            );
            let install = muse_at(bin.path(), real.path(), weekly);
            let config = Config::new("/the/stand-in").muse_live(install, real.path());
            let made = write_fake_install(root.path(), &config, &[]);
            let launcher = root.path().join("fake-bin").join("muse");
            if runs {
                made.unwrap();
                assert!(launcher.is_file(), "at {weekly}% the launcher is written");
            } else {
                let Err(Error::Daemon(refused)) = made else {
                    panic!("at {weekly}% the rig is refused: {made:?}");
                };
                assert!(refused.contains("100% of its week"), "{refused}");
                assert!(!launcher.exists(), "and its windows find no Muse to run");
            }
        }
    }
}
