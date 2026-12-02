use std::fs;
use std::path::Path;

use super::*;

mod managed_pi;
mod muse;
mod npm_global;
mod tool_folders;

/// A file at `path` this user can start, holding `text`.
fn startable_with(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// A file at `path` this user can start.
fn startable(path: &Path) {
    startable_with(path, "");
}

#[test]
fn a_cli_on_path_comes_first_then_the_places_it_installs_itself() {
    let root = tempfile::tempdir().unwrap();
    let (home, bin) = (root.path().join("home"), root.path().join("bin"));
    let name = |command: &str| {
        if cfg!(windows) {
            format!("{command}.exe")
        } else {
            command.to_owned()
        }
    };
    let env = Env::from_vars([
        ("HOME", home.to_str().unwrap()),
        ("PATH", bin.to_str().unwrap()),
    ]);
    assert_eq!(harness_path(Harness::Claude, &env), None);
    let local = home.join(".claude").join("local").join(name("claude"));
    startable(&local);
    assert_eq!(harness_path(Harness::Claude, &env), Some(local.clone()));
    let common = home.join(".volta").join("bin").join(name("claude"));
    startable(&common);
    assert_eq!(
        harness_path(Harness::Claude, &env),
        Some(local),
        "the harness's own place before the common ones"
    );
    let on_path = bin.join(name("claude"));
    startable(&on_path);
    assert_eq!(harness_path(Harness::Claude, &env), Some(on_path));
    // Another harness's place is not this one's.
    startable(&home.join(".codex").join("bin").join(name("pi")));
    assert_eq!(harness_path(Harness::Pi, &env), None);
}

#[test]
fn every_harness_is_known_in_the_order_harnesses_js_lists_them_not_the_rosters() {
    assert_eq!(
        known_harnesses(),
        [
            Harness::Devin,
            Harness::Claude,
            Harness::Codex,
            Harness::Pi,
            Harness::Muse,
            Harness::Agy
        ]
    );
    let mut sorted = known_harnesses().map(Harness::as_str);
    sorted.sort_unstable();
    let mut all = Harness::ALL.map(Harness::as_str);
    all.sort_unstable();
    assert_eq!(sorted, all, "the same five harnesses, in another order");
}

#[test]
fn the_installed_and_the_missing_are_told_apart_each_in_the_order_of_the_list() {
    let root = tempfile::tempdir().unwrap();
    let (home, bin) = (root.path().join("home"), root.path().join("bin"));
    let name = |command: &str| {
        if cfg!(windows) {
            format!("{command}.exe")
        } else {
            command.to_owned()
        }
    };
    let env = Env::from_vars([
        ("HOME", home.to_str().unwrap()),
        ("PATH", bin.to_str().unwrap()),
    ]);
    assert_eq!(missing_harnesses(&env), known_harnesses());
    assert!(detect_harnesses(&env).is_empty());
    // Pi where it installs itself, Codex and Devin on PATH.
    startable(&home.join(".pi").join("bin").join(name("pi")));
    startable(&bin.join(name("codex")));
    startable(&bin.join(name("devin")));
    assert_eq!(
        missing_harnesses(&env),
        [Harness::Claude, Harness::Muse, Harness::Agy]
    );
    let detected = detect_harnesses(&env);
    assert_eq!(
        detected.iter().map(|each| each.id).collect::<Vec<_>>(),
        [Harness::Devin, Harness::Codex, Harness::Pi]
    );
    assert_eq!(
        serde_json::to_string(&detected).unwrap(),
        r#"[{"id":"devin","command":"devin"},{"id":"codex","command":"codex"},{"id":"pi","command":"pi"}]"#
    );
}

const HELD_ON_WINDOWS: &str =
    "agy is not offered on Windows yet: its Windows live check is pending";

/// The Mac's live check of agy has passed (T-2512): an installed agy is found like any harness's,
/// whatever the environment carries, and the gate has no row for it here.
#[cfg(not(windows))]
#[test]
fn agy_is_offered_on_the_mac_with_an_installed_unmarked_launcher() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    startable(&bin.join("agy"));
    let env = Env::from_vars([
        ("HOME", dir.path().to_str().unwrap()),
        ("PATH", bin.to_str().unwrap()),
    ]);
    assert_eq!(Harness::Agy.unavailable_on("macos"), None);
    assert_eq!(Harness::Agy.unavailable(), None);
    assert_eq!(harness_path(Harness::Agy, &env), Some(bin.join("agy")));
    assert_eq!(
        executable(Harness::Agy, &env),
        Ok(bin.join("agy").to_string_lossy().into_owned())
    );
    assert!(!missing_harnesses(&env).contains(&Harness::Agy));
}

/// Windows' live check is pending: agy is held there, with the words that say so.
#[cfg(windows)]
#[test]
fn agy_is_still_held_on_windows_with_an_installed_launcher() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    startable(&bin.join("agy.exe"));
    let env = Env::from_vars([
        ("HOME", dir.path().to_str().unwrap()),
        ("PATH", bin.to_str().unwrap()),
        ("OS", "Windows_NT"),
    ]);
    assert_eq!(Harness::Agy.unavailable(), Some(HELD_ON_WINDOWS));
    assert_eq!(harness_path(Harness::Agy, &env), None);
    assert_eq!(
        executable(Harness::Agy, &env),
        Err(HELD_ON_WINDOWS.to_owned())
    );
    assert!(missing_harnesses(&env).contains(&Harness::Agy));
}

#[test]
fn the_gate_holds_agy_on_windows_and_nowhere_else() {
    assert_eq!(
        Harness::Agy.unavailable_on("windows"),
        Some(HELD_ON_WINDOWS)
    );
    for os in ["macos", "linux"] {
        assert_eq!(Harness::Agy.unavailable_on(os), None, "{os}");
    }
}

/// agy is held on Windows until its Windows live check passes: it is not found whatever is
/// installed, its refusal says why, and only the rig's stand-in (its variable in the environment
/// and the mark beside its launcher) lifts that (T-1887). Asked of the Windows rows on any system.
#[test]
fn agy_is_held_on_windows_until_its_windows_live_check_passes() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    startable(&bin.join("agy"));
    startable(&bin.join("agy.exe"));
    let vars = |os: &str| {
        Env::from_vars([
            ("HOME", dir.path().to_str().unwrap()),
            ("PATH", bin.to_str().unwrap()),
            ("OS", os),
        ])
    };
    for os in ["Darwin", "Windows_NT"] {
        let env = vars(os);
        assert_eq!(harness_path_on(Harness::Agy, &env, "windows"), None, "{os}");
        assert_eq!(
            executable_on(Harness::Agy, &env, "windows"),
            Err(HELD_ON_WINDOWS.to_owned()),
            "{os}"
        );
        assert!(
            harness_path_on(Harness::Agy, &env, "windows").is_none(),
            "{os}"
        );
    }
    // An environment variable alone lifts nothing (T-1903, 16): empty, naming nothing, or naming a
    // file, an installed agy is no stand-in, on either platform.
    let program = dir.path().join("stand-in-program");
    startable(&program);
    for os in ["Darwin", "Windows_NT"] {
        for value in [
            "",
            "/missing/not-a-stand-in",
            program.to_str().unwrap(),
            "1",
        ] {
            let env = vars(os).with_var("CF_TEST_AGY", value);
            assert_eq!(
                harness_path_on(Harness::Agy, &env, "windows"),
                None,
                "{os} {value:?}"
            );
            assert_eq!(
                executable_on(Harness::Agy, &env, "windows"),
                Err(HELD_ON_WINDOWS.to_owned()),
                "{os} {value:?}"
            );
            assert!(
                harness_path_on(Harness::Agy, &env, "windows").is_none(),
                "{os} {value:?}"
            );
        }
    }
    // The rig's stand-in is the one way past the gate: its launcher is a script that runs the
    // program the variable names, found on the PATH as the rig seats it.
    let rig_bin = dir.path().join("rig-bin");
    let launcher = rig_bin.join(if cfg!(windows) { "agy.exe" } else { "agy" });
    startable_with(&launcher, "#!/bin/sh\nexec \"$CF_TEST_AGY\" \"$@\"\n");
    let rig = Env::from_vars([
        ("HOME", dir.path().to_str().unwrap()),
        ("PATH", rig_bin.to_str().unwrap()),
        ("OS", "Darwin"),
        ("CF_TEST_AGY", program.to_str().unwrap()),
    ]);
    // A launcher with no mark of the rig's beside it is none, whatever it runs.
    assert_eq!(harness_path_on(Harness::Agy, &rig, "windows"), None);
    std::fs::write(
        stand_in_mark(&launcher),
        program.to_string_lossy().as_bytes(),
    )
    .unwrap();
    let found =
        harness_path_on(Harness::Agy, &rig, "windows").expect("the stand-in's launcher is found");
    assert_eq!(found.parent(), Some(rig_bin.as_path()));
    assert_eq!(
        found.file_stem().and_then(|name| name.to_str()),
        Some("agy")
    );
    // A mark that names another program is no stand-in's either.
    let other = dir.path().join("other-program");
    startable(&other);
    std::fs::write(stand_in_mark(&launcher), other.to_string_lossy().as_bytes()).unwrap();
    assert_eq!(harness_path_on(Harness::Agy, &rig, "windows"), None);
    std::fs::write(
        stand_in_mark(&launcher),
        program.to_string_lossy().as_bytes(),
    )
    .unwrap();
    // Where the mark and the variable both name a file that does not exist, the launcher is
    // none either.
    let missing = "/missing/not-a-stand-in";
    std::fs::write(stand_in_mark(&launcher), missing.as_bytes()).unwrap();
    let named_missing = Env::from_vars([
        ("HOME", dir.path().to_str().unwrap()),
        ("PATH", rig_bin.to_str().unwrap()),
        ("OS", "Darwin"),
        ("CF_TEST_AGY", missing),
    ]);
    assert_eq!(
        harness_path_on(Harness::Agy, &named_missing, "windows"),
        None
    );
    std::fs::write(
        stand_in_mark(&launcher),
        program.to_string_lossy().as_bytes(),
    )
    .unwrap();
    // The same launcher with the variable gone, empty, or naming no file is no stand-in.
    for value in [None, Some(""), Some("/missing/not-a-stand-in")] {
        let mut env = Env::from_vars([
            ("HOME", dir.path().to_str().unwrap()),
            ("PATH", rig_bin.to_str().unwrap()),
            ("OS", "Darwin"),
        ]);
        if let Some(value) = value {
            env = env.with_var("CF_TEST_AGY", value);
        }
        assert_eq!(
            harness_path_on(Harness::Agy, &env, "windows"),
            None,
            "{value:?}"
        );
    }
    // Every other harness is offered wherever it is installed.
    assert!(Harness::ALL
        .into_iter()
        .filter(|harness| *harness != Harness::Agy)
        .all(|harness| harness.unavailable_on("windows").is_none()
            && harness.unavailable_on("macos").is_none()));
}

/// K3: the kit's own launcher for its copy of agy lifts the gate where the rig names the copy;
/// an installed agy does not, whatever the environment carries (T-1903, 16).
#[cfg(unix)]
#[test]
fn the_live_kits_launcher_lifts_agys_gate_and_an_installed_agy_is_not_lifted_by_a_variable() {
    let owner = tempfile::tempdir().unwrap();
    let installed = owner.path().join("agy");
    startable_with(&installed, "#!/bin/sh\necho 1.5.14\n");
    let (folder, copy) = cf_e2e::live::agy_home::own_copy(&installed).unwrap();
    let kit_path = folder.path().to_str().unwrap().to_owned();
    let lifted = Env::from_vars([
        ("HOME", "/nonexistent"),
        ("PATH", kit_path.as_str()),
        ("CF_TEST_AGY", copy.to_str().unwrap()),
    ]);
    assert_eq!(
        harness_path_on(Harness::Agy, &lifted, "windows").as_deref(),
        Some(folder.path().join("agy").as_path())
    );
    // The same variable, even empty or naming a file, on an installation's own launcher.
    let own = owner.path().to_str().unwrap().to_owned();
    for variable in ["", copy.to_str().unwrap()] {
        let real = Env::from_vars([
            ("HOME", "/nonexistent"),
            ("PATH", own.as_str()),
            ("CF_TEST_AGY", variable),
        ]);
        assert_eq!(
            harness_path_on(Harness::Agy, &real, "windows"),
            None,
            "{variable:?}"
        );
    }
}

/// agy's live checks have passed on the Mac (T-2512) and on Windows (T-2530, 2026-12-02): an
/// installed agy is found like any harness's on both platforms, whatever the environment
/// carries, and its refusal where none is installed is the one every harness has.
#[test]
fn an_installed_agy_is_offered_on_both_platforms_whatever_the_environment_carries() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let launcher = bin.join(if cfg!(windows) { "agy.exe" } else { "agy" });
    startable(&launcher);
    let program = dir.path().join("some-program");
    startable(&program);
    let base = Env::from_vars([
        ("HOME", dir.path().to_str().unwrap()),
        ("PATH", bin.to_str().unwrap()),
    ]);
    for os in ["windows", "macos"] {
        for value in [None, Some(""), Some("1"), Some(program.to_str().unwrap())] {
            let env = match value {
                Some(value) => base.clone().with_var("CF_TEST_AGY", value),
                None => base.clone(),
            };
            assert_eq!(
                harness_path_on(Harness::Agy, &env, os).as_deref(),
                Some(launcher.as_path()),
                "{os} {value:?}"
            );
            assert_eq!(
                executable_on(Harness::Agy, &env, os),
                Ok(launcher.to_string_lossy().into_owned()),
                "{os} {value:?}"
            );
        }
    }
    let nothing = Env::from_vars([
        ("HOME", dir.path().to_str().unwrap()),
        ("PATH", dir.path().join("empty").to_str().unwrap()),
    ]);
    for os in ["windows", "macos"] {
        assert_eq!(
            executable_on(Harness::Agy, &nothing, os),
            Err("agy is not installed on this machine".to_owned()),
            "{os}"
        );
    }
}
