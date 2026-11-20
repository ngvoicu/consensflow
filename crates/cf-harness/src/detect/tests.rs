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

/// agy's first release is the Mac's: on Windows it is not found whatever is installed, and its
/// refusal says why (T-1861).
#[test]
fn agy_is_found_on_the_mac_and_on_windows_is_not_offered_with_its_reason() {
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
    let mac = vars("Darwin");
    if !cfg!(windows) {
        assert_eq!(harness_path(Harness::Agy, &mac), Some(bin.join("agy")));
    }
    let windows = vars("Windows_NT");
    assert_eq!(harness_path(Harness::Agy, &windows), None);
    assert_eq!(
        executable(Harness::Agy, &windows),
        Err("agy is not offered on Windows yet: its first release is for the Mac".to_owned())
    );
    assert!(missing_harnesses(&windows).contains(&Harness::Agy));
    // Every other harness is offered wherever it is installed.
    assert!(Harness::ALL
        .into_iter()
        .filter(|harness| *harness != Harness::Agy)
        .all(|harness| harness.unavailable(true).is_none()));
}
