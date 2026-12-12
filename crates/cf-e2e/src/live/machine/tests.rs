//! What the machine's harnesses are held to: where each logs in, which folders
//! its windows need, and the rig that gives them to the windows.

use std::fs;
use std::time::Duration;

use super::*;
use crate::files;

#[test]
fn standin_isolation_muse_launcher_refuses_an_inherited_harness_home() {
    const CHILD: &str = "CF_T1647_MUSE_LAUNCHER_HOME";
    if let Some(folder) = crate::process::own_var(CHILD) {
        let launcher = if cfg!(windows) { "muse.cmd" } else { "muse" };
        let install = Installed::at(
            Harness::Muse,
            std::path::Path::new(&folder).join(launcher),
            std::env::temp_dir(),
        );
        let _ = rig(&[install], "synthetic-stand-in");
        panic!("the Muse launcher lookup returned without refusing the harness home");
    }

    let root = crate::door::made("muse-launcher-home-").unwrap();
    let codex = root.path().join("pretend-owner-codex");
    crate::door::make_dir(&codex).unwrap();
    let launcher = if cfg!(windows) { "muse.cmd" } else { "muse" };
    let binary = if cfg!(windows) {
        "muse-bin-test-version.exe"
    } else {
        "muse-bin-test-version"
    };
    crate::door::write(codex.join(launcher), "synthetic launcher").unwrap();
    crate::door::write(codex.join(".muse-version"), "test-version\n").unwrap();
    crate::door::write(codex.join(binary), "synthetic binary").unwrap();
    let output = crate::process::case_of(
        std::env::current_exe().unwrap(),
        "live::machine::tests::standin_isolation_muse_launcher_refuses_an_inherited_harness_home",
        std::time::Duration::from_secs(120),
    )
    .arg("--nocapture")
    .var("CODEX_HOME", &codex)
    .var(CHILD, &codex)
    .run()
    .unwrap();
    assert_ne!(output.code, Some(0), "the child did not refuse");
    assert!(
        format!("{}{}", output.stdout, output.stderr).contains("Muse launcher lookup: "),
        "the Muse launcher lookup did not fail closed: {}{}",
        output.stdout,
        output.stderr
    );
}

// Each test names a decoy home outside the run, never the person's actual home.
// A lookup that would reach that home must refuse it, rather than fall back.
fn standin_isolation_refuses_home(harness: Harness) {
    assert_eq!(
        crate::process::own_var("CF_E2E_STAND_IN").as_deref(),
        Some("1")
    );
    let temp = std::env::temp_dir();
    let owner = temp
        .parent()
        .unwrap()
        .join(format!("cf-foreign-home-{}", std::process::id()))
        .to_string_lossy()
        .into_owned();
    let error = std::panic::catch_unwind(|| home_of(harness, Some(owner.clone()), Some(owner)))
        .expect_err("home lookup did not fail closed");
    let text = error
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| error.downcast_ref::<&str>().copied())
        .unwrap_or("");
    assert!(
        text.contains(harness.name()) && text.contains("lookup"),
        "{text}"
    );
}

#[test]
fn standin_isolation_claude_home_refuses_the_owner() {
    standin_isolation_refuses_home(Harness::Claude);
}
#[test]
fn standin_isolation_codex_home_refuses_the_owner() {
    standin_isolation_refuses_home(Harness::Codex);
}
#[test]
fn standin_isolation_pi_home_refuses_the_owner() {
    standin_isolation_refuses_home(Harness::Pi);
}
#[test]
fn standin_isolation_devin_home_refuses_the_owner() {
    standin_isolation_refuses_home(Harness::Devin);
}
#[test]
fn standin_isolation_muse_home_refuses_the_owner() {
    standin_isolation_refuses_home(Harness::Muse);
}

#[test]
fn codex_logs_in_at_its_home_when_named_and_in_the_dot_codex_of_the_users_otherwise() {
    let home = |codex: Option<&str>, user: Option<&str>| {
        home_of_unchecked(
            Harness::Codex,
            codex.map(str::to_owned),
            user.map(str::to_owned),
        )
    };
    let given = std::env::temp_dir().join("elsewhere");
    let user = std::env::temp_dir().join("user");
    let (given_text, user_text) = (given.to_string_lossy(), user.to_string_lossy());
    assert_eq!(home(Some(&given_text), Some(&user_text)), Some(given));
    assert_eq!(home(None, Some(&user_text)), Some(user.join(".codex")));
    // A variable that is set to nothing is not set.
    assert_eq!(home(Some(""), Some(&user_text)), Some(user.join(".codex")));
    assert_eq!(home(None, None), None);
    assert_eq!(home(None, Some("")), None);
}

#[test]
fn every_other_harness_logs_in_at_the_users_home_whatever_codex_home_says() {
    let user = std::env::temp_dir().join("user");
    let user_text = user.to_string_lossy().into_owned();
    for harness in Harness::ALL.into_iter().filter(|h| *h != Harness::Codex) {
        let home = |codex: Option<&str>, user: Option<&str>| {
            home_of_unchecked(harness, codex.map(str::to_owned), user.map(str::to_owned))
        };
        assert_eq!(
            home(Some("elsewhere"), Some(&user_text)),
            Some(user.clone())
        );
        assert_eq!(home(None, Some(&user_text)), Some(user.clone()));
        assert_eq!(home(Some("elsewhere"), None), None, "{harness:?}");
        assert_eq!(home(None, Some("")), None, "{harness:?}");
    }
}

#[test]
fn a_home_named_by_a_relative_path_is_made_whole_against_the_folder_of_the_run() {
    let home = home_of_unchecked(Harness::Codex, Some("login".to_owned()), None).unwrap();
    assert!(home.is_absolute(), "{}", home.display());
    assert!(home.ends_with("login"));
}

#[test]
fn an_installed_harness_is_its_command_and_the_home_it_logs_in_at() {
    let command = Path::new("bin").join(if cfg!(windows) { "codex.cmd" } else { "codex" });
    let codex = Installed::at(Harness::Codex, &command, "login");
    assert_eq!(codex.harness(), Harness::Codex);
    assert_eq!(codex.command(), command);
    assert_eq!(codex.home(), Path::new("login"));
}

#[cfg(unix)]
#[test]
fn t1700_login_only_needs_no_owner_configuration_mark() {
    const CHILD: &str = "CF_T1700_NO_CONFIG_MARK";
    if crate::process::own_var(CHILD).is_some() {
        let root = crate::door::made("cf-parity-fake-claude-").unwrap();
        let program = root.path().join("claude");
        crate::door::write_executable(&program, "#!/bin/sh\nexit 0\n").unwrap();
        let _fake = path::fake::Claude::new(program.clone());
        let home = super::home().unwrap();
        assert!(Harness::Claude
            .login_marks()
            .iter()
            .all(|mark| !home.join(mark).exists()));
        assert!(installed_for(Harness::Claude, Duration::from_secs(60)).is_err());
        let installed = installed_for_claude_parity(Duration::from_secs(60)).unwrap();
        assert_eq!(installed.command(), program);
        assert!(installed.claude_config().is_some());
        return;
    }
    let root = crate::door::made("cf-parity-no-mark-").unwrap();
    let home = root.path().join("owner");
    crate::door::make_dir(&home).unwrap();
    let output = crate::process::case_of(
        std::env::current_exe().unwrap(),
        "live::machine::tests::t1700_login_only_needs_no_owner_configuration_mark",
        Duration::from_secs(30),
    )
    .var(CHILD, "1")
    .var("HOME", &home)
    .var("USERPROFILE", &home)
    .var("PATH", "")
    .var("CONSENSFLOW_LIVE_CLAUDE_CONFIG", "")
    .var("CONSENSFLOW_TEST_MACHINE", "")
    .run()
    .unwrap();
    assert!(output.code == Some(0), "{}", output.output());
}

#[cfg(unix)]
#[test]
fn a_harness_says_its_version_by_the_word_it_is_asked_with_and_unknown_when_it_says_none() {
    // GNU echo interprets `--version` itself; this stand-in prints the actual argument.
    let folder = crate::door::made("cf-version-probe-").unwrap();
    let program = folder.path().join("probe");
    crate::door::write_executable(&program, "#!/bin/sh\nprintf '%s\\n' \"$1\"\n").unwrap();
    let codex = Installed::at(Harness::Codex, &program, "home");
    assert_eq!(codex.version(), "--version");
    // Devin's is a command of its own, not a flag.
    let devin = Installed::at(Harness::Devin, &program, "home");
    assert_eq!(devin.version(), "version");
    let failing = Installed::at(Harness::Codex, "/usr/bin/false", "home");
    assert_eq!(failing.version(), "unknown");
    let gone = Installed::at(Harness::Codex, "/no/such/program", "home");
    assert_eq!(gone.version(), "unknown");
}

#[cfg(unix)]
#[test]
fn a_harness_whose_version_leaves_a_process_holding_its_output_says_it_and_holds_nothing() {
    use std::os::unix::fs::PermissionsExt;
    // A wrapper that says its version and leaves an updater in the background, which
    // holds its output for twenty seconds.
    let folder = crate::door::made("cf-test-").unwrap();
    let wrapper = folder.path().join("codex");
    crate::door::write(&wrapper, "#!/bin/sh\necho 0.71.2\nsleep 20 &\n").unwrap();
    crate::door::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let started = std::time::Instant::now();
    let said = Installed::at(Harness::Codex, &wrapper, "home").version();
    assert!(started.elapsed() < std::time::Duration::from_secs(15));
    assert_eq!(said, "0.71.2 (a process it left held its output open)");
}

#[test]
fn the_harnesses_are_named_as_a_command_line_and_the_roster_name_them() {
    assert_eq!(
        Harness::ALL.map(Harness::name),
        ["claude", "pi", "devin", "codex", "muse"]
    );
    for harness in Harness::ALL {
        assert_eq!(Harness::from_name(harness.name()), Some(harness));
    }
    assert_eq!(Harness::from_name("Claude"), None);
    assert_eq!(Harness::from_name("claude-code"), None);
    assert_eq!(Harness::from_name(""), None);
    assert_eq!(Harness::Claude.kind(), "claude-code");
    assert_eq!(Harness::Pi.kind(), "pi");
    assert_eq!(Harness::Codex.kind(), "codex");
}

/// Whether `harness` has a login in `home`, on a machine that is Windows or is not,
/// whose `%APPDATA%` is `appdata`.
fn held(harness: Harness, home: &Path, appdata: Option<&str>, windows: bool) -> bool {
    has_login(&login_places(harness, home, appdata, windows))
}

#[test]
fn a_home_holds_a_login_when_it_holds_the_place_the_harness_keeps_it() {
    let home = crate::door::made("cf-test-").unwrap();
    let held = |harness, home: &Path| held(harness, home, None, false);
    for harness in Harness::ALL.into_iter().filter(|h| *h != Harness::Codex) {
        assert!(!held(harness, home.path()), "{harness:?}");
    }
    crate::door::write(home.path().join(".claude.json"), "{}").unwrap();
    assert!(held(Harness::Claude, home.path()));
    assert!(!held(Harness::Pi, home.path()));
    crate::door::make_dir(home.path().join(".config").join("devin")).unwrap();
    assert!(held(Harness::Devin, home.path()));
    // Codex's home is the folder itself: any folder that is there.
    assert!(held(Harness::Codex, home.path()));
    assert!(!held(Harness::Codex, &home.path().join("missing")));
}

#[test]
fn devin_keeps_its_login_in_devin_under_appdata_on_windows_and_in_the_xdg_places_elsewhere() {
    // A Windows profile as a test machine had it: Devin's login, config and sessions are in
    // `AppData\Roaming\devin`, and `.config` and `.local` are not there at all.
    let windows = crate::door::made("cf-test-").unwrap();
    crate::door::make_dir(windows.path().join("AppData/Roaming/devin/cli")).unwrap();
    assert!(held(Harness::Devin, windows.path(), None, true));
    assert!(!held(Harness::Devin, windows.path(), None, false));
    // A Mac's or Linux's: the XDG places, either of them.
    for place in [".config/devin", ".local/share/devin"] {
        let unix = crate::door::made("cf-test-").unwrap();
        assert!(!held(Harness::Devin, unix.path(), None, false), "{place}");
        crate::door::make_dir(unix.path().join(place)).unwrap();
        assert!(held(Harness::Devin, unix.path(), None, false), "{place}");
        assert!(!held(Harness::Devin, unix.path(), None, true), "{place}");
    }
}

#[test]
fn where_windows_names_its_appdata_devin_is_looked_for_there_and_not_in_the_profile() {
    let profile = crate::door::made("cf-test-").unwrap();
    let redirected = crate::door::made("cf-test-").unwrap();
    let appdata = redirected.path().to_string_lossy().into_owned();
    let own = profile.path().join("AppData").join("Roaming").join("devin");
    crate::door::make_dir(&own).unwrap();
    let places =
        |appdata: Option<&str>| login_places(Harness::Devin, profile.path(), appdata, true);
    assert_eq!(places(Some(&appdata)), [redirected.path().join("devin")]);
    assert!(!held(Harness::Devin, profile.path(), Some(&appdata), true));
    crate::door::make_dir(redirected.path().join("devin")).unwrap();
    assert!(held(Harness::Devin, profile.path(), Some(&appdata), true));
    // A machine that names none, or names it empty, has it in the profile's own.
    assert_eq!(places(None), std::slice::from_ref(&own));
    assert_eq!(places(Some("")), std::slice::from_ref(&own));
}

#[test]
fn every_other_harness_keeps_its_login_in_the_same_places_on_windows_as_anywhere() {
    let home = Path::new("home");
    for harness in Harness::ALL.into_iter().filter(|h| *h != Harness::Devin) {
        assert_eq!(
            login_places(harness, home, Some("appdata"), true),
            login_places(harness, home, None, false),
            "{harness:?}"
        );
    }
}

#[test]
fn a_machine_with_no_login_is_told_where_the_harness_keeps_it_and_what_to_do() {
    let home = Path::new("profile");
    let said = |harness, windows| {
        no_login(harness, &login_places(harness, home, None, windows)).to_string()
    };
    // The folder Devin keeps its login in, and not the profile that holds it.
    let roaming = home.join("AppData").join("Roaming").join("devin");
    assert_eq!(
        said(Harness::Devin, true),
        format!(
            "could not find {}: devin keeps its login there: log in with `devin auth login`",
            roaming.display()
        )
    );
    // Where there are two places, the first is named, and the other after it.
    assert_eq!(
        said(Harness::Claude, false),
        format!(
            "could not find {}: claude keeps its login there (or in {}): log in by running `claude` once",
            home.join(".claude.json").display(),
            home.join(".claude").display()
        )
    );
}

/// T-2000 finding 1: the person's home is where the project folders are below, and in no
/// environment: no install gives its window a variable of the person's, the kit's own
/// `CF_KIT_PROJECT_HOME` among them.
#[test]
fn no_install_gives_its_window_a_profile_variable_of_the_persons() {
    for harness in Harness::ALL {
        let install = Installed::at(harness, "bin/x", "/the/persons/home");
        assert_eq!(
            install.project_home(),
            Path::new("/the/persons/home"),
            "{harness:?}"
        );
        // A rig of Muse makes its launcher's folders, which a stand-in process holds to its own.
        if harness == Harness::Muse {
            continue;
        }
        let debug = format!("{:?}", rig(&[install], "/the/stand-in"));
        assert!(!debug.contains("CF_KIT_PROJECT_HOME"), "{debug}");
        assert!(!debug.contains("(\"HOME\", \"/the/persons/home"), "{debug}");
    }
}

#[test]
fn a_harness_needs_its_commands_folder_and_nodes_where_that_is_another() {
    let pi = Installed::at(Harness::Pi, "/opt/bin/pi", "home");
    assert_eq!(pi.folders(), [Path::new("/opt/bin")]);
    let with_node = pi.clone().with_node("/node/bin");
    assert_eq!(
        with_node.folders(),
        [Path::new("/opt/bin"), Path::new("/node/bin")]
    );
    let together = pi.with_node("/opt/bin");
    assert_eq!(together.folders(), [Path::new("/opt/bin")]);
}

#[test]
fn a_rig_given_a_claude_config_of_its_own_keeps_its_claude_windows_there() {
    let claude = Installed::at(Harness::Claude, "/opt/bin/claude", "/machine");
    let debug = format!(
        "{:?}",
        rig_keeping_claude_in(
            &[claude],
            "/the/stand-in",
            Some("/scratch/throwaway".to_owned())
        )
    );
    assert!(
        debug.contains("(\"CLAUDE_CONFIG_DIR\", \"/scratch/throwaway\")"),
        "{debug}"
    );
    assert!(!debug.contains("unset: [\"CLAUDE_CONFIG_DIR\"]"), "{debug}");
}

#[test]
fn every_harness_found_runs_on_a_home_of_the_runs_own_but_for_the_two_that_are_not_ours_to_give() {
    // The windows of Codex and Devin (where it is known how) run on a home with a copy of the
    // login: not a case's to remember to make. Pi's is the run's own Pi's, made by
    // `installed_pi` alone (K4): a home of the machine's Pi is refused.
    assert!(with_homes(
        Installed::at(Harness::Pi, "/opt/bin/h", "/home/me"),
        PLANNED,
        true
    )
    .is_err());
    let mut isolated = vec![Harness::Codex];
    if cfg!(unix) {
        isolated.push(Harness::Devin);
    }
    for harness in isolated {
        let found = with_homes(
            Installed::at(harness, "/opt/bin/h", "/home/me"),
            PLANNED,
            true,
        )
        .unwrap();
        assert!(found.isolation().is_some(), "{harness:?}");
    }
    // Claude Code's is a config folder ([`Login`]).
    let found = with_homes(
        Installed::at(Harness::Claude, "/opt/bin/h", "/home/me"),
        PLANNED,
        true,
    )
    .unwrap();
    assert!(found.isolation().is_none());
}

#[test]
fn an_install_on_a_home_of_the_runs_own_is_given_the_persons_home_and_none_of_the_variables_it_reads_a_login_by(
) {
    let codex = Installed::at(Harness::Codex, "/codex/bin/codex", "/home/me/.codex")
        .with_isolation(Arc::new(Isolation::codex(
            Path::new("/home/me"),
            Path::new("/home/me/.codex"),
        )));
    // A second rig of Pi's own home alone: the run's Pi is seated beside no other real harness
    // (K4 section 5).
    let pi = Installed::at(Harness::Pi, "/opt/bin/pi", "/home/me").with_isolation(Arc::new(
        Isolation::pi(
            Path::new("/home/me"),
            Path::new("/home/me/.pi/agent"),
            "openrouter/x",
            Duration::from_secs(60),
        ),
    ));
    let debug = format!("{:?}", rig(&[codex], "/the/stand-in"))
        + &format!("{:?}", rig(&[pi], "/the/stand-in"));
    // None of the variables the person's login is read by: not Codex's, the XDG folder or Pi's.
    for owners in ["CODEX_HOME", "XDG_CONFIG_HOME", "PI_CODING_AGENT_DIR"] {
        assert!(
            !debug.contains(&format!("(\"{owners}\"")),
            "{owners}: {debug}"
        );
    }
    // The person's home is where the project folders are below, as before (Devin's window,
    // opened below a folder of the rig's own, which macOS spells through the `/var` link of its
    // temporary folder, showed no answer: 2026-10-27), and the windows' own home is not it.
    assert!(
        debug.contains("project_home: Some(\"/home/me\")"),
        "{debug}"
    );
    assert!(!debug.contains("CF_KIT_PROJECT_HOME"), "{debug}");
    assert!(!debug.contains("(\"HOME\", \"/home/me"), "{debug}");
    // What the rig has instead of the rest: a home for each, asked for its variables when it starts.
    assert_eq!(debug.matches("Isolation {").count(), 2, "{debug}");
}

#[test]
fn a_window_is_given_the_persons_home_only_as_where_its_project_is_never_as_its_own_home() {
    let codex = Installed::at(Harness::Codex, "/codex/bin/codex", "/home/me/.codex")
        .with_isolation(Arc::new(Isolation::codex(
            Path::new("/home/me"),
            Path::new("/home/me/.codex"),
        )));
    let debug = format!("{:?}", rig(&[codex], "/the/stand-in"));
    assert!(
        debug.contains("project_home: Some(\"/home/me\")"),
        "{debug}"
    );
    assert!(!debug.contains("CF_KIT_PROJECT_HOME"), "{debug}");
    for name in [
        "HOME",
        "USERPROFILE",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "CODEX_HOME",
    ] {
        assert!(
            !debug.contains(&format!("(\"{name}\", \"/home/me")),
            "{name} is the person's: {debug}"
        );
    }
}

#[test]
fn a_rig_for_several_harnesses_has_each_ones_folders_once_and_claude_without_its_config_dir() {
    let claude = Installed::at(Harness::Claude, "/opt/bin/claude", "/machine");
    // Devin stands for a harness Node runs: the run's Pi is seated beside no other (K4).
    let devin = Installed::at(Harness::Devin, "/opt/bin/devin", "/machine").with_node("/node/bin");
    let codex = Installed::at(Harness::Codex, "/codex/bin/codex", "/machine/.codex");
    let debug = format!("{:?}", rig(&[claude, devin, codex], "/the/stand-in"));
    // The folders the rig puts on the PATH, in order, none twice.
    let on_path = debug
        .split("path: [")
        .nth(1)
        .and_then(|rest| rest.split(']').next())
        .unwrap();
    assert_eq!(
        on_path.replace(['"', ' '], ""),
        "/opt/bin,/node/bin,/codex/bin"
    );
    assert!(debug.contains("unset: [\"CLAUDE_CONFIG_DIR\"]"), "{debug}");
    assert!(
        !debug.contains("(\"CODEX_HOME\", \"/machine/.codex\")"),
        "{debug}"
    );
    // A locale that draws the windows' screens, which no harness's own setup gives them.
    assert!(debug.contains("(\"LANG\", \"en_US.UTF-8\")"), "{debug}");
    // A rig that has no Claude leaves the variable the stand-in uses.
    let plain = format!(
        "{:?}",
        rig(
            &[Installed::at(Harness::Pi, "/p/pi", "/m")],
            "/the/stand-in"
        )
    );
    assert!(plain.contains("unset: []"), "{plain}");
    assert!(plain.contains("claude_config: None"), "{plain}");
}

/// A Claude config folder a case keeps for the real Claude Code's windows.
#[derive(Debug)]
struct Kept;

impl ClaudeConfig for Kept {
    fn folder(&self) -> Result<PathBuf> {
        Ok(PathBuf::from("/kept/claude"))
    }

    fn described(&self) -> String {
        "the machine".to_owned()
    }

    fn finish(&self) -> Result {
        Ok(())
    }
}

#[test]
fn the_real_claudes_windows_run_on_the_config_folder_they_are_given_and_the_variable_is_not_cleared(
) {
    let claude = Installed::at(Harness::Claude, "/opt/bin/claude", "/machine")
        .with_claude_config(Arc::new(Kept));
    let debug = format!("{:?}", rig(&[claude], "/the/stand-in"));
    // The rig starts the daemon and the windows on that folder, and not on the person's own: the
    // variable is not unset (a rig that clears it leaves Claude on `~/.claude`).
    assert!(debug.contains("claude_config: Some(Kept)"), "{debug}");
    assert!(debug.contains("unset: []"), "{debug}");
}

#[test]
fn a_claude_config_the_run_was_given_wins_over_the_kits_own_copy_of_the_login() {
    // A folder the run's caller made, with the login copied into it, is where the windows keep
    // their config, and the kit makes no copy of its own beside it.
    let claude = Installed::at(Harness::Claude, "/opt/bin/claude", "/machine")
        .with_claude_config(Arc::new(Kept));
    let debug = format!(
        "{:?}",
        rig_keeping_claude_in(
            &[claude],
            "/the/stand-in",
            Some("/scratch/throwaway".to_owned())
        )
    );
    assert!(
        debug.contains("(\"CLAUDE_CONFIG_DIR\", \"/scratch/throwaway\")"),
        "{debug}"
    );
    assert!(debug.contains("claude_config: None"), "{debug}");
    assert!(!debug.contains("unset: [\"CLAUDE_CONFIG_DIR\"]"), "{debug}");
}

#[test]
fn the_user_whose_keychain_a_harness_asks_is_the_user_of_the_machine() {
    // The names are the machine's own, read where this run reads its variables.
    let expected: Vec<(String, String)> = ["USER", "LOGNAME"]
        .into_iter()
        .filter_map(|name| own_var(name).map(|value| (name.to_owned(), value)))
        .collect();
    let debug = format!("{:?}", rig(&[], "/the/stand-in"));
    for (name, value) in expected {
        assert!(debug.contains(&format!("({name:?}, {value:?})")), "{debug}");
    }
}

/// T-1997 finding 2: a Windows window has the machine's program folders and description, and
/// never the caller's `APPDATA` or `LOCALAPPDATA`: those are homes, which the door gives below the
/// rig's own home.
#[test]
fn a_windows_window_has_the_machines_folders_for_settings_and_programs_that_it_has_and_no_others() {
    let machine = |name: &str| match name {
        "APPDATA" => Some(r"C:\Users\tester\AppData\Roaming".to_owned()),
        "LOCALAPPDATA" => Some(r"C:\Users\tester\AppData\Local".to_owned()),
        "OS" => Some("Windows_NT".to_owned()),
        "ProgramFiles(x86)" => Some(r"C:\Program Files (x86)".to_owned()),
        "HOME" => Some("not a Windows variable".to_owned()),
        _ => None,
    };
    // In the order they are listed, and only the ones the machine has.
    assert_eq!(
        windows_environment(&machine, true),
        [
            (
                "ProgramFiles(x86)".to_owned(),
                r"C:\Program Files (x86)".to_owned()
            ),
            ("OS".to_owned(), "Windows_NT".to_owned()),
        ]
    );
    assert!(windows_environment(&|_: &str| None, true).is_empty());
    // Another machine's windows have none of them, whatever its environment holds.
    assert!(windows_environment(&machine, false).is_empty());
    // What the rig and `process` pass every program is not said again here, and no home is.
    for passed in [
        "SystemRoot",
        "ComSpec",
        "PATHEXT",
        "USERPROFILE",
        "USERNAME",
        "TEMP",
        "TMP",
        "APPDATA",
        "LOCALAPPDATA",
    ] {
        assert!(!WINDOWS.contains(&passed), "{passed}");
    }
    let debug = format!("{:?}", rig(&[], "/the/stand-in"));
    assert!(!debug.contains("(\"APPDATA\", "), "{debug}");
    assert!(!debug.contains("(\"LOCALAPPDATA\", "), "{debug}");
}

/// T-1997 finding 4, T-2000 finding 2: Muse's version is read from the file beside its launcher
/// (`.muse-version`), as the product reads it, and no Muse is started for it: a start outside its
/// file sandbox reaches the owner's stores.
#[cfg(unix)]
#[test]
fn a_muse_version_is_read_from_its_version_file_and_no_muse_starts_for_it() {
    let root = crate::door::made("muse-version-").unwrap();
    let started = root.path().join("started");
    let muse = root.path().join("muse");
    crate::door::write_executable(
        &muse,
        format!("#!/bin/sh\n: > '{}'\necho 9.9.9\n", started.display()),
    )
    .unwrap();
    crate::door::write(root.path().join(".muse-version"), "1.4.25-R9361.1\n").unwrap();
    let install = Installed::at(Harness::Muse, &muse, root.path());
    assert_eq!(install.version(), "1.4.25-R9361.1");
    assert!(!started.exists(), "Muse was started for its version");
    // With no version file there is no version, and still no start.
    crate::door::remove(root.path().join(".muse-version")).unwrap();
    assert_eq!(install.version(), "unknown");
    assert!(!started.exists(), "Muse was started for its version");
}

// Windows makes the shim as a `.cmd` and a Node script, by what the product's code says a
// window of the real program opens on (the wrapper's own tests; the live suites run it).
#[cfg(unix)]
#[test]
fn a_rig_of_stand_ins_and_the_real_claude_starts_claude_through_the_shim_and_has_them_write_where_the_real_one_does(
) {
    let folder = crate::door::made("cf-test-").unwrap();
    let claude = Installed::at(Harness::Claude, "/opt/bin/claude", "/machine")
        .with_claude_config(Arc::new(Kept));
    let made = rig_with_stand_ins(
        std::slice::from_ref(&claude),
        folder.path(),
        Path::new("/the/fake-agent"),
    );
    let debug = format!("{:?}", made.unwrap());
    let shim = folder.path().join("claude-shimmed");
    assert!(
        debug.contains(&format!("stand_in: {:?}", shim)),
        "the rig's `claude` is the shim: {debug}"
    );
    // The stand-ins write where the real Claude's windows do, in the config folder the rig gave
    // them all, and not in the machine's own.
    assert!(debug.contains("claude_config: Some(Kept)"), "{debug}");
    assert!(!debug.contains("/machine/.claude"), "{debug}");
    let script = fs::read_to_string(&shim).unwrap();
    assert!(script.contains("'/the/fake-agent'"), "{script}");
    assert!(script.contains("'/opt/bin/claude'"), "{script}");
}

#[test]
fn a_rig_of_stand_ins_and_the_real_claude_needs_the_real_claude() {
    let folder = crate::door::made("cf-test-").unwrap();
    let pi = Installed::at(Harness::Pi, "/opt/bin/pi", "/machine");
    let failed =
        rig_with_stand_ins(&[pi], folder.path(), Path::new("/the/fake-agent")).unwrap_err();
    assert!(
        failed.to_string().contains("needs Claude Code installed"),
        "{failed}"
    );
    assert!(!folder.path().join("claude-shimmed").exists());
}

#[test]
fn the_machines_home_is_the_one_this_run_has_and_a_run_that_has_none_is_an_error_that_says_so() {
    let named = own_var("HOME")
        .or_else(|| own_var("USERPROFILE"))
        .filter(|home| !home.is_empty());
    match (home(), named) {
        (Ok(home), Some(named)) => assert_eq!(home, Path::new(&named)),
        (Err(failed), None) => assert!(failed.to_string().contains("neither HOME nor USERPROFILE")),
        (found, named) => panic!("{found:?} is not the home this run has: {named:?}"),
    }
}

#[test]
fn a_live_test_has_a_folder_of_its_own_below_the_candidates_live_folder_one_name_one_folder_in_a_process(
) {
    let home = crate::door::made("cf-test-").unwrap();
    // Another run's folder of the name the case asks for: it is not this case's.
    let live = live_root(home.path());
    crate::door::make_dir(live.join("paste")).unwrap();
    crate::door::write(live.join("paste").join("README.md"), "another run's").unwrap();

    let folder = live_folder_in(home.path(), "paste").unwrap();
    assert_eq!(folder.parent(), Some(live.as_path()));
    assert!(
        folder
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("paste-")),
        "{}",
        folder.display()
    );
    assert_ne!(folder, live.join("paste"));
    assert!(folder.is_dir());
    assert_eq!(
        fs::read_to_string(live.join("paste").join("README.md")).unwrap(),
        "another run's"
    );
    // Asked for again in this process, it is the same folder and what was in it stays: a case
    // that asks in two steps keeps one folder.
    files::write(&folder.join("README.md"), "kept").unwrap();
    assert_eq!(live_folder_in(home.path(), "paste").unwrap(), folder);
    assert_eq!(
        fs::read_to_string(folder.join("README.md")).unwrap(),
        "kept"
    );
    // The names after the first are inside it, and the path alone is the same one.
    let inner = live_folder_in(home.path(), "paste/codex").unwrap();
    assert_eq!(inner, folder.join("codex"));
    assert!(inner.is_dir());
    assert_eq!(
        live_path_in(home.path(), "paste/other").unwrap(),
        folder.join("other")
    );
    assert!(!folder.join("other").exists());
    // Another name is another folder; another home is another live folder.
    assert_ne!(live_folder_in(home.path(), "other").unwrap(), folder);
    let elsewhere = crate::door::made("cf-test-").unwrap();
    assert!(live_folder_in(elsewhere.path(), "paste")
        .unwrap()
        .starts_with(live_root(elsewhere.path())));
    // A name that leads out is refused.
    for name in ["", "..", "a/../../b", "/"] {
        assert!(live_folder_in(home.path(), name).is_err(), "{name:?}");
    }
}

#[test]
fn a_claude_config_of_the_runs_own_is_seeded_with_the_live_folders_trusted_and_keeps_what_it_held()
{
    let home = crate::door::made("cf-test-").unwrap();
    let config = crate::door::made("consensflow-seed-test-").unwrap();
    crate::door::write(
        config.path().join(".claude.json"),
        r#"{"hasCompletedOnboarding":true,"projects":{"/elsewhere":{"hasTrustDialogAccepted":false}}}"#,
    )
    .unwrap();
    seed_claude_trust(config.path(), home.path()).unwrap();
    let held: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(config.path().join(".claude.json")).unwrap())
            .unwrap();
    let root = home.path().join(".consensflow-candidate").join("live");
    // As Claude Code keeps a folder: on Windows with `/` for `\`.
    assert_eq!(
        held["projects"][claude_project_key(&root.to_string_lossy()).as_str()]
            ["hasTrustDialogAccepted"],
        true,
        "{held}"
    );
    assert_eq!(held["hasCompletedOnboarding"], true);
    assert_eq!(
        held["projects"]["/elsewhere"]["hasTrustDialogAccepted"],
        false
    );
    // The folder a run's live folder is made in is that root's.
    assert!(live_folder_in(home.path(), "a-run")
        .unwrap()
        .starts_with(&root));
}

#[test]
fn a_claude_config_this_run_did_not_make_is_not_written_through_the_trust_seed() {
    const FOREIGN: &str = "CF_STANDIN_FOREIGN_TRUST_CONFIG";
    if let Some(path) = crate::process::own_var(FOREIGN) {
        let home = crate::door::made("cf-test-").unwrap();
        let given = Path::new(&path);
        assert!(seed_claude_trust(given, home.path()).is_err());
        assert_eq!(
            fs::read_to_string(given.join(".claude.json")).unwrap(),
            r#"{"projects":{}}"#
        );
        return;
    }
    // A synthetic folder outside the run's handed roots stays foreign to the
    // child, including when this test runs again under a say-only audit.
    let given = crate::standin_process::unowned_tempdir();
    crate::standin_process::foreign_write(given.path().join(".claude.json"), r#"{"projects":{}}"#);
    let child = crate::process::case_of(
        std::env::current_exe().unwrap(),
        "live::machine::tests::a_claude_config_this_run_did_not_make_is_not_written_through_the_trust_seed",
        std::time::Duration::from_secs(120),
    )
    .var(FOREIGN, given.path())
    .run()
    .unwrap();
    assert_eq!(child.code, Some(0), "{}{}", child.stdout, child.stderr);
    // A folder this run made, whose .claude.json is a link, is not written through.
    #[cfg(unix)]
    {
        let home = crate::door::made("cf-test-").unwrap();
        let made = crate::door::made("consensflow-seed-test-").unwrap();
        let target = given.path().join("elsewhere.json");
        crate::standin_process::foreign_write(&target, "{}");
        crate::door::symlink(&target, made.path().join(".claude.json")).unwrap();
        assert!(seed_claude_trust(made.path(), home.path()).is_err());
        assert_eq!(fs::read_to_string(&target).unwrap(), "{}");
    }
    crate::door::again_under_audit("live::machine::tests::a_claude_config_this_run_did_not_make_is_not_written_through_the_trust_seed").unwrap();
}

#[test]
fn a_config_seeded_in_an_empty_folder_holds_the_trust_alone() {
    let home = crate::door::made("cf-test-").unwrap();
    let config = crate::door::made("consensflow-seed-test-").unwrap();
    seed_claude_trust(config.path(), home.path()).unwrap();
    let held: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(config.path().join(".claude.json")).unwrap())
            .unwrap();
    assert_eq!(
        held["projects"].as_object().map(|projects| projects.len()),
        Some(1)
    );
}

#[test]
fn claude_code_keeps_a_folder_on_windows_with_forward_slashes_and_elsewhere_as_it_is() {
    let folder = r"C:\Users\AGV\.consensflow-candidate\live";
    assert_eq!(
        project_key(folder, true),
        "C:/Users/AGV/.consensflow-candidate/live"
    );
    // The verbatim prefix a canonical path has on Windows is not part of the folder.
    assert_eq!(
        project_key(r"\\?\C:\Users\AGV\live", true),
        "C:/Users/AGV/live"
    );
    // A backslash is a character of a name on the other systems.
    assert_eq!(project_key(folder, false), folder);
    assert_eq!(project_key("/home/me/live", true), "/home/me/live");
    assert_eq!(claude_project_key("/home/me/live"), "/home/me/live");
}

#[cfg(windows)]
#[test]
fn the_live_root_is_trusted_on_windows_by_the_key_claude_code_looks_it_up_by() {
    let config = crate::door::made("consensflow-seed-test-").unwrap();
    seed_claude_trust(config.path(), Path::new(r"C:\Users\AGV")).unwrap();
    let held: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(config.path().join(".claude.json")).unwrap())
            .unwrap();
    let projects = held["projects"].as_object().unwrap();
    assert_eq!(
        projects.keys().collect::<Vec<_>>(),
        ["C:/Users/AGV/.consensflow-candidate/live"],
        "{held}"
    );
    assert_eq!(
        projects["C:/Users/AGV/.consensflow-candidate/live"]["hasTrustDialogAccepted"],
        true
    );
}

#[test]
fn the_owners_own_claude_config_is_never_seeded() {
    let home = crate::door::made("cf-test-").unwrap();
    let owners = home.path().join(".claude");
    crate::door::make_dir(&owners).unwrap();
    for config in [home.path().to_path_buf(), owners.clone()] {
        assert!(
            seed_claude_trust(&config, home.path()).is_err(),
            "{}",
            config.display()
        );
    }
    assert!(!home.path().join(".claude.json").exists());
    assert!(!owners.join(".claude.json").exists());
}

/// T-824's P2-3: a harness the machine lacks is left out of every seat and said, and
/// one asked for by name that it lacks is the error.
#[test]
fn a_harness_the_machine_lacks_is_left_out_of_every_seat_with_why_unless_it_was_asked_for() {
    let no_muse = |harness: Harness| {
        (harness == Harness::Muse).then(|| "muse is in no folder of the PATH".to_owned())
    };
    let (kept, said) = seated(&[], no_muse).unwrap();
    assert_eq!(
        kept,
        [Harness::Claude, Harness::Pi, Harness::Devin, Harness::Codex]
    );
    assert_eq!(
        said,
        ["muse is left out of every seat: this machine cannot run it (muse is in no folder of the PATH)"]
    );
    assert_eq!(
        seated(&[], |_| None).unwrap(),
        (Harness::ALL.to_vec(), Vec::new())
    );
    let asked = seated(&[Harness::Pi, Harness::Muse], no_muse).unwrap_err();
    assert_eq!(
        asked,
        "muse was asked for, and this machine cannot run it: muse is in no folder of the PATH"
    );
}

/// CLN-22: `--without` leaves a harness out of every seat, said, though the machine has it, and
/// naming it too is the error; the rest are seated as before.
#[test]
fn a_harness_the_run_is_told_to_do_without_is_left_out_of_every_seat_though_the_machine_has_it() {
    let (kept, said) = seated_without(&[], &[Harness::Pi, Harness::Muse], |_| None).unwrap();
    assert_eq!(kept, [Harness::Claude, Harness::Devin, Harness::Codex]);
    assert_eq!(
        said,
        [
            "pi is left out of every seat: the run was told --without pi",
            "muse is left out of every seat: the run was told --without muse"
        ]
    );
    let both = seated_without(&[Harness::Pi], &[Harness::Pi], |_| None).unwrap_err();
    assert!(both.contains("both asked for and left out"), "{both}");
}

/// T-931 P2-2: a run with no home to look for a login in cannot run a harness, as
/// `installed` refuses it; it is not taken for one that can.
/// T-2462 finding 15 and T-2471: a machine lacks Pi where Node or npm is not there, with nothing
/// of the home looked at then, or where its login file keeps no entry for the provider of the run's
/// Pi model, so that a rotating-seat run leaves Pi out. That read of the login file is the run's
/// one: the install takes it and opens it no more.
#[cfg(unix)]
#[test]
fn whether_a_machine_lacks_pi_asks_for_node_npm_and_the_providers_login() {
    const OPENAI: &str = "openai/gpt-5.6-luna";
    let all_there = |_: &str| None;
    let no_environment = |name: &str| -> Option<String> {
        panic!("{name} was asked of the environment for Pi");
    };
    let no_npm = |program: &str| (program == "npm").then(|| "no npm".to_owned());
    assert_eq!(
        lacks_with(Harness::Pi, &no_npm, &no_environment, false, OPENAI),
        Some(crate::live::pi_said::PiSaid::NoProgram { program: "npm" }.to_string())
    );
    // A decoy home whose login file holds `auth`, where one is given: one home a run, for a run
    // reads its login file once.
    let decoy = |auth: Option<&str>| {
        let home = crate::door::made("t-pi-owner-").unwrap();
        if let Some(auth) = auth {
            crate::door::write(home.path().join(".pi/agent/auth.json"), auth).unwrap();
        }
        home
    };
    let lacks = |home: &crate::door::Made, model: &str| {
        let var = |name: &str| (name == "HOME").then(|| home.path().display().to_string());
        lacks_with(Harness::Pi, &all_there, &var, false, model)
    };
    let none = lacks(&decoy(None), OPENAI).expect("no login at all");
    assert!(none.starts_with("Pi keeps no login"), "{none}");
    let anothers = r#"{"openrouter":{"type":"api_key","key":"sk-or-decoy-key"}}"#;
    assert!(lacks(&decoy(Some(anothers)), OPENAI)
        .expect("another's")
        .starts_with("Pi keeps no login"));
    assert_eq!(lacks(&decoy(Some(anothers)), "openrouter/x"), None);
    // Found, asked again, then installed: one open of the login file in all.
    let home = decoy(Some(
        r#"{"openai":{"type":"api_key","key":"sk-decoy-openai-key"}}"#,
    ));
    super::super::isolation::LOGIN_OPENS.with(|opens| opens.set(0));
    assert_eq!(lacks(&home, OPENAI), None);
    assert_eq!(lacks(&home, OPENAI), None);
    Isolation::pi_before_on(
        home.path(),
        home.path().join(".pi/agent"),
        &[OPENAI.to_owned()],
        Duration::from_secs(3600),
    )
    .unwrap();
    assert_eq!(
        super::super::isolation::LOGIN_OPENS.with(std::cell::Cell::get),
        1
    );
}

#[test]
fn a_harness_with_no_home_to_log_in_at_is_one_the_machine_lacks() {
    let why = login_lacks(Harness::Muse, None, None, false).expect("lacking");
    assert!(why.contains("home"), "{why}");
    let home = crate::door::made("cf-test-").unwrap();
    crate::door::make_dir(home.path().join(".config").join("muse")).unwrap();
    assert_eq!(
        login_lacks(Harness::Muse, Some(home.path().to_path_buf()), None, false),
        None
    );
}

/// T-946: the members kit launched the machine's Muse with the owner's home and folders, and
/// its run wrote the owner's `~/.config/muse`. A rig that seats Muse runs it through the rig's
/// own live launcher, which gives it the rig's folders (`crate::muse::write_live_stand_in`).
#[cfg(unix)]
#[test]
fn a_rig_that_seats_muse_runs_it_through_the_rigs_own_launcher() {
    let bin = crate::door::made("cf-test-").unwrap();
    crate::files::write_executable(&bin.path().join("muse"), "#!/bin/sh\n").unwrap();
    crate::files::write(&bin.path().join(".muse-version"), "1.4.14-R7309.1\n").unwrap();
    crate::files::write_executable(&bin.path().join("muse-bin-1.4.14-R7309.1"), "#!/bin/sh\n")
        .unwrap();
    let home = crate::door::made("cf-test-home-").unwrap();
    let muse = Installed::at(Harness::Muse, bin.path().join("muse"), home.path());
    let config = rig(&[muse], "/the/stand-in");
    assert_eq!(config.muse_live_home(), Some(home.path()));
    // A rig that seats no Muse runs none.
    let codex = Installed::at(Harness::Codex, "/bin/echo", home.path());
    assert_eq!(rig(&[codex], "/the/stand-in").muse_live_home(), None);
}

/// A program a case starts itself, outside a rig (Codex's app-server), is given the run's own
/// home, a copy of the login in it, and never the person's (T-1039); a harness with no such
/// home is refused it.
#[test]
fn a_program_started_outside_a_rig_is_given_the_runs_own_home_and_never_the_persons() {
    let person = crate::door::made("cf-test-").unwrap();
    let theirs = person.path().join(".codex");
    crate::door::make_dir(&theirs).unwrap();
    crate::door::write(theirs.join("auth.json"), "{\"OPENAI_API_KEY\":\"a key\"}\n").unwrap();
    let codex = Installed::at(Harness::Codex, "codex", &theirs).with_isolation(Arc::new(
        super::super::isolation::Isolation::codex(person.path(), &theirs),
    ));
    let vars = codex.home_outside_a_rig().unwrap();
    let home = vars
        .iter()
        .find(|(name, _)| name == "CODEX_HOME")
        .map(|(_, value)| PathBuf::from(value))
        .unwrap_or_else(|| panic!("no CODEX_HOME in {vars:?}"));
    assert_ne!(home, theirs);
    assert!(!home.starts_with(&theirs), "{}", home.display());
    assert!(home.join("auth.json").is_file(), "{}", home.display());
    let bare = Installed::at(Harness::Codex, "codex", &theirs);
    assert!(bare.home_outside_a_rig().is_err());
}

/// A direct read of a harness's own CLI on `home_vars` (B16): a harness whose isolation is not
/// made of variables (Muse's is the rig's own launcher; a bare install has none) gets no empty
/// list that reads as "nothing to set" but a refusal that says why, before any program starts.
#[test]
fn a_direct_read_on_home_vars_is_refused_where_the_isolation_is_no_variables() {
    let person = crate::door::made("cf-test-").unwrap();
    let muse_home = person.path().join(".config");
    let muse = Installed::at(Harness::Muse, "muse", person.path()).with_isolation(Arc::new(
        super::super::isolation::Isolation::muse(person.path(), &muse_home, &muse_home),
    ));
    for bare in [
        muse,
        Installed::at(Harness::Muse, "muse", person.path()),
        Installed::at(Harness::Claude, "claude", person.path()),
        Installed::at(Harness::Pi, "pi", person.path()),
    ] {
        let harness = bare.harness().name();
        let refusal = bare
            .home_vars()
            .expect_err(&format!(
                "{harness}: an empty list read as 'nothing to set'"
            ))
            .to_string();
        assert!(
            refusal.contains(harness) && refusal.contains("no variables"),
            "{harness}: {refusal}"
        );
    }
    // One whose isolation is variables still answers with them.
    let theirs = person.path().join(".codex");
    crate::door::make_dir(&theirs).unwrap();
    crate::door::write(theirs.join("auth.json"), "{\"OPENAI_API_KEY\":\"a key\"}\n").unwrap();
    let codex = Installed::at(Harness::Codex, "codex", &theirs).with_isolation(Arc::new(
        super::super::isolation::Isolation::codex(person.path(), &theirs),
    ));
    assert!(codex
        .home_vars()
        .unwrap()
        .iter()
        .any(|(name, _)| name == "CODEX_HOME"));
}

/// On Windows the rig's Muse is the stand-in program cargo builds beside the tests, one folder
/// above the test program's own (T-1084).
#[test]
fn the_rig_s_muse_on_windows_is_the_stand_in_cargo_built_beside_the_tests() {
    let exe = std::env::consts::EXE_SUFFIX;
    let test =
        Path::new("/t/target/debug/deps").join(format!("live_paste_enter-4234f6de7b1954fd{exe}"));
    assert_eq!(
        muse_stand_in_beside(&test),
        Path::new("/t/target/debug").join(format!("muse-stand-in{exe}"))
    );
}

/// T-1957: a version read is given the machine's search path and system variables and the kit's
/// own folders for every home, login and settings variable; the owner's are never its own.
#[test]
fn a_version_read_is_given_the_kits_folders_and_never_the_machines_homes() {
    let machine = |name: &str| match name {
        "PATH" => Some("/usr/bin".to_owned()),
        "SystemRoot" => Some(r"C:\Windows".to_owned()),
        "HOME"
        | "USERPROFILE"
        | "APPDATA"
        | "LOCALAPPDATA"
        | "CODEX_HOME"
        | "XDG_DATA_HOME"
        | "PI_CODING_AGENT_DIR"
        | "CLAUDE_CONFIG_DIR" => Some(format!("/the-owners/{name}")),
        _ => None,
    };
    let scratch = Path::new("/scratch/run");
    let vars = probe_vars(&machine, scratch, None);
    let get = |name: &str| {
        vars.iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| Path::new(v))
    };
    assert_eq!(get("PATH"), Some(Path::new("/usr/bin")));
    assert_eq!(get("SystemRoot"), Some(Path::new(r"C:\Windows")));
    for name in [
        "HOME",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "CODEX_HOME",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_STATE_HOME",
        "XDG_CACHE_HOME",
        "PI_CODING_AGENT_DIR",
        "PI_CODING_AGENT_SESSION_DIR",
        "CFFIXED_USER_HOME",
        "XDG_RUNTIME_DIR",
        "CLAUDE_CONFIG_DIR",
    ] {
        let value = get(name).unwrap_or_else(|| panic!("{name} is not given: {vars:?}"));
        assert!(value.starts_with(scratch), "{name} = {}", value.display());
    }
    // A run's own Claude config is the one it names.
    let own = Path::new("/run/claude-config");
    let with = probe_vars(&machine, scratch, Some(own));
    assert!(with
        .iter()
        .any(|(k, v)| k == "CLAUDE_CONFIG_DIR" && Path::new(v) == own));
}

/// K4 round 2: no kit run falls to a login charged by use by itself: an API key is taken only
/// where the case named the run's Pi model, and the run says which login it is on.
#[test]
fn a_pi_key_charged_by_use_is_taken_only_where_the_case_named_its_model() {
    use crate::live::pi_said::{LoginKind, PiSaid};
    assert_eq!(
        login_of_the_run("openrouter", LoginKind::Key, false),
        Err(PiSaid::ChargedNotNamed {
            provider: "openrouter"
        })
    );
    let named = login_of_the_run("openrouter", LoginKind::Key, true).unwrap();
    assert_eq!(
        named.to_string(),
        "The kit's Pi runs on Pi's own `openrouter` login, an API key, charged by use"
    );
    let own = login_of_the_run("openai", LoginKind::OAuth, false).unwrap();
    assert_eq!(
        own.to_string(),
        "The kit's Pi runs on Pi's own `openai` login, an OAuth login"
    );
}

/// T-2489 4: with no `CF_AGY_HOME`, agy's kept home is a folder of the user's own, in no
/// layout of any one person's; where it is missing the refusal says which folder, that the kit
/// does not make it, the command that signs agy in there and the variable that names another.
#[cfg(unix)]
#[test]
fn a_missing_kept_home_is_said_with_how_to_make_it_and_how_to_name_another() {
    let user = crate::door::made("cf-agy-user-").unwrap();
    let programs = crate::door::made("cf-agy-programs-").unwrap();
    let owner = crate::live::agy_home::tests::stand_in(programs.path());
    let said = agy_installed(owner, user.path()).unwrap_err().to_string();
    let kept = user.path().join("consensflow-kit-homes").join("agy-mac");
    let kept = kept.display().to_string();
    for needed in [
        kept.clone(),
        "which the kit does not make".to_owned(),
        format!("mkdir -p '{kept}' && HOME='{kept}' AGY_CLI_FORCE_FILE_TOKEN_STORAGE=1 "),
        "CF_AGY_HOME".to_owned(),
    ] {
        assert!(said.contains(&needed), "{needed:?} is not said: {said}");
    }
    assert!(!user.path().join("consensflow-kit-homes").exists());
}

/// T-2523: an agy that does not carry the word that keeps its login in a file (1.5.14 on Windows
/// has none) is refused, whatever the kept home holds: its login would be the Credential Manager's.
#[cfg(unix)]
#[test]
fn an_agy_without_the_word_that_keeps_its_login_in_a_file_is_refused() {
    let user = crate::door::made("cf-agy-").unwrap();
    let programs = crate::door::made("cf-agy-").unwrap();
    let owner = programs.path().join("agy");
    crate::door::write(&owner, "#!/bin/sh\necho 'gpt-oss-120b-medium'\n").unwrap();
    crate::door::set_permissions(&owner, std::os::unix::fs::PermissionsExt::from_mode(0o755))
        .unwrap();
    let kept = crate::live::agy_home::kept(user.path()).unwrap();
    let app = kept.join(".gemini/antigravity-cli");
    crate::door::make_dir(&app).unwrap();
    crate::door::write(app.join("antigravity-oauth-token"), "kept").unwrap();
    let said = agy_installed(owner, user.path()).unwrap_err().to_string();
    assert!(said.contains("AGY_CLI_FORCE_FILE_TOKEN_STORAGE"), "{said}");
}

/// Blocker 1 and 2 at the machine: agy is found signed in by asking agy in the kept home, whatever
/// the owner's home holds, and its program is a copy of the owner's.
#[cfg(unix)]
#[test]
fn agy_is_signed_in_by_the_kept_home_alone_and_runs_from_a_copy_of_the_program() {
    let user = crate::door::made("cf-agy-").unwrap();
    let owner_gemini = user.path().join(".gemini/antigravity-cli");
    crate::door::make_dir(&owner_gemini).unwrap();
    crate::door::write(owner_gemini.join("antigravity-oauth-token"), "owner").unwrap();
    let programs = crate::door::made("cf-agy-").unwrap();
    let owner = crate::live::agy_home::tests::stand_in(programs.path());
    let kept = crate::live::agy_home::kept(user.path()).unwrap();
    // The owner's home holds a login and the kept home none: agy is not signed in.
    let refused = agy_installed(owner.clone(), user.path());
    assert!(refused.is_err(), "the owner's login made agy signed in");
    let app = kept.join(".gemini/antigravity-cli");
    crate::door::make_dir(&app).unwrap();
    crate::door::write(app.join("antigravity-oauth-token"), "kept").unwrap();
    let found = agy_installed(owner.clone(), user.path()).unwrap();
    assert_ne!(
        found.command(),
        owner,
        "agy is run from the owner's program"
    );
    assert_eq!(found.home(), kept);
    assert_eq!(
        found.watched_launcher().0,
        owner,
        "the guard looks at the owner's launcher"
    );
    let isolation = found.isolation().expect("a home to run in");
    let vars = isolation.vars().unwrap();
    let home = vars
        .iter()
        .find(|(name, _)| name == "HOME")
        .expect("a HOME");
    assert_eq!(
        fs::canonicalize(&home.1).unwrap(),
        fs::canonicalize(&kept).unwrap(),
        "{vars:?}"
    );
    // Nothing was copied: the kept home holds what it held, and the owner's folder too.
    assert_eq!(
        fs::read_to_string(app.join("antigravity-oauth-token")).unwrap(),
        "kept"
    );
    assert_eq!(
        fs::read_to_string(owner_gemini.join("antigravity-oauth-token")).unwrap(),
        "owner"
    );
}

/// T-1885 finding 2: the kit's copy of agy lasts as long as the rig's configuration, however
/// many times it is cloned, and the rig's path holds the copy's folder and never the owner's.
#[cfg(unix)]
#[test]
fn the_copy_of_agy_outlasts_the_installs_it_was_made_with_and_the_owners_folder_is_not_on_the_path()
{
    let programs = crate::door::made("cf-agy-").unwrap();
    let owner = crate::live::agy_home::tests::stand_in(programs.path());
    let kept = crate::door::made("cf-agy-").unwrap();
    let (folder, copy) = crate::live::agy_home::own_copy(&owner).unwrap();
    let installed = Installed::at(Harness::Agy, &copy, kept.path()).running_a_copy_of(
        owner.clone(),
        kept.path().to_path_buf(),
        folder,
    );
    let config = rig(std::slice::from_ref(&installed), "stand-in");
    let again = config.clone();
    drop(installed);
    assert!(
        copy.is_file(),
        "the copy went with the install it was made with"
    );
    drop(config);
    assert!(
        copy.is_file(),
        "the copy went with a clone of the configuration"
    );
    // Its search path is the copy's folder alone: the owner's is only watched, never on it.
    let shown = format!("{again:?}");
    let path = format!("path: [{:?}]", copy.parent().unwrap());
    assert!(
        shown.contains(&path),
        "the rig's path is not the copy's folder alone: {shown}"
    );
    drop(again);
    assert!(
        !copy.exists(),
        "the copy stays after the last configuration"
    );
}

/// agy's direct reads (the model check, the version) are given the kept home as `HOME` and the
/// updater switch, never the caller's own home: the same variables the rig's windows are given.
#[cfg(unix)]
#[test]
fn a_direct_read_of_agy_is_given_the_kept_home_and_the_updater_switch() {
    let root = crate::door::made("cf-agy-direct-").unwrap();
    let kept = root.path().join("agy-mac");
    crate::door::make_dir(&kept).unwrap();
    let agy = Installed::at(Harness::Agy, "agy", &kept).with_isolation(Arc::new(
        super::super::isolation::Isolation::agy(root.path(), &kept),
    ));
    let vars = agy.home_vars().unwrap();
    assert!(
        vars.iter()
            .any(|(name, value)| name == "HOME" && Path::new(value) == kept),
        "{vars:?}"
    );
    assert!(super::super::launcher::updates_off()
        .any(|(name, _)| name == "AGY_CLI_DISABLE_AUTO_UPDATE"));
}

/// T-2471 finding 3: the owner's guard lives until the rig is torn down, a case that is its own
/// home included (`live_pi_parity`): its end look and its line come when the rig's homes are
/// finished, and a change made meanwhile is in it.
#[cfg(unix)]
#[test]
fn a_case_on_its_own_home_keeps_the_owners_guard_until_the_rig_ends() {
    let home = crate::door::made("t-pi-owner-").unwrap();
    crate::door::write(
        home.path().join(".pi/agent/auth.json"),
        r#"{"openrouter":{"type":"api_key","key":"sk-or-decoy-key"}}"#,
    )
    .unwrap();
    let model = "openrouter/x".to_owned();
    let lasting = std::time::Duration::from_secs(3600);
    let recording = crate::live::own_pi::tests::Recording::new();
    let (config, said) = crate::live::capturing(|| {
        let before = Isolation::pi_before_on(
            home.path(),
            home.path().join(".pi/agent"),
            std::slice::from_ref(&model),
            lasting,
        )
        .unwrap();
        let installed = installed_with(
            || Ok(std::sync::Arc::clone(&recording.own)),
            before,
            home.path(),
            crate::door::source::Source::from(home.path()),
            model.clone(),
            lasting,
        )
        .unwrap()
        .on_own_home();
        let config = rig(std::slice::from_ref(&installed), "stand-in");
        drop(installed);
        config
    });
    assert!(
        !said.iter().any(|line| line.contains("guard found")),
        "the guard's line came before the rig ended: {said:?}"
    );
    crate::door::write(home.path().join(".pi/agent/settings.json"), "meanwhile").unwrap();
    let ended: Vec<String> = config
        .isolated_homes()
        .iter()
        .filter_map(|home| home.finish().err())
        .map(|failed| failed.to_string())
        .collect();
    assert!(
        ended
            .iter()
            .any(|failed| failed.contains("settings.json was made")),
        "{ended:?}"
    );
}
