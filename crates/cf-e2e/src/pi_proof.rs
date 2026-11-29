//! The offline proof of the live kit's own Pi on published Pis (K4 section 9): the rows that need
//! a real Pi, on the pin and the version before it. Each test installs the version through the
//! kit's own door (`live::own_pi`, the npm door) into a root of its own, from the npm registry,
//! and runs that Pi offline (`PI_OFFLINE=1`), with no login but a dummy key and Pi's own stand-in
//! model where a turn is needed. Ignored by default: `cargo xtask live pi-pin <version>` runs them,
//! and writes the pin and `proved` only where they passed.
//!
//! - **Row 1**, Pi's own rule: given a managed install that is not its own it leaves the decoy's
//!   staging, and given a throwaway one that is its own it removes the staging
//!   (`tests/pi-above/managed.mjs`).
//! - **Row 3**, with the real Pi: the context a session in the ground holds is read apart from the
//!   model list's answer, and holds no context file at all, while a control's holds its own.
//! - **Row 12**, the install: a lock with one family hash changed fails from an empty cache and a
//!   filled one; a decoy npm configuration changes no setting npm reports.
//! - **Row 15**, the loader's table (`tests/pi-above/above.mjs --prove`).
//! - The packaged catalog the pin's `catalog.json` holds is the installed Pi's.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Value};

use crate::live::ground::{Base, Looks, Root};
use crate::live::own_pi::{before, pin, OwnPi, Pin, Tools};
use crate::live::pi_said::PiSaid;
use crate::process::Run;

const WHY: &str = "the offline proof of the kit's Pi: it installs published Pi from the npm registry; cargo xtask live pi-pin";

/// A candidate pin `cargo xtask live pi-pin` asks the proof of: the three files of a version it
/// fetched, in the folder `CF_PI_PROOF_CANDIDATE` names. The kit's pin is then the version before.
fn candidate() -> Option<Pin> {
    let folder = PathBuf::from(crate::process::own_var("CF_PI_PROOF_CANDIDATE")?);
    let read = |name: &str| crate::door::reads::read_to_string(folder.join(name)).unwrap();
    Some(Pin::of(
        &read("release.json"),
        &read("package.json"),
        &read("package-lock.json"),
        "",
        include_str!("../pi/pin/catalog.json"),
    ))
}

/// The two versions the proof runs on: the one proved (a candidate, or the pin) and the one
/// before it.
fn versions() -> [Pin; 2] {
    match candidate() {
        Some(candidate) => [candidate, pin().clone()],
        None => [pin().clone(), before().clone()],
    }
}

/// Node and npm as a run finds them.
fn tools(pin: &Pin) -> Tools {
    let engines = serde_json::from_str::<Value>(&pin.package).unwrap()["engines"]["node"]
        .as_str()
        .unwrap()
        .to_owned();
    Tools::found(
        &crate::process::own_var("PATH").unwrap_or_default(),
        &engines,
        &pin.version,
    )
    .unwrap()
}

/// A base of the proof's own, in the run's temp folder.
fn base() -> (crate::door::Made, Base) {
    let made = crate::door::made("t-pi-proof-").unwrap();
    let base = Base::chosen(
        Some(made.path()),
        &std::env::temp_dir(),
        Path::new("/no-such-home-of-the-proof"),
        &Looks::door(),
    )
    .unwrap();
    (made, base)
}

/// `pin` installed into a root of its own.
fn installed(pin: &Pin) -> (crate::door::Made, Arc<OwnPi>) {
    let (made, base) = base();
    let root = Root::made_in(&base, "t-pi-proof").unwrap();
    let own = OwnPi::install(pin, root, &tools(pin)).unwrap();
    (made, own)
}

fn program(own: &OwnPi) -> PathBuf {
    own.root().path().join("program")
}

fn fixture(name: &str) -> PathBuf {
    crate::checkout::path(&format!("crates/cf-e2e/tests/pi-above/{name}"))
}

/// A fixture script run by the checked Node on `own`'s program, in a fresh work folder of its
/// root: its code and what it printed.
fn node_fixture(own: &OwnPi, tools: &Tools, name: &str, words: &[&str]) -> crate::process::Ran {
    let work = own.root().path().join(format!("work-{name}"));
    Run::new(&tools.node)
        .arg(fixture(name))
        .args(words)
        .arg(program(own))
        .arg(&work)
        // The fixtures hold their folders to the temp folder they are given: the root's.
        .var("TMPDIR", own.root().path())
        .var("HOME", own.root().path().join("home"))
        .cwd(own.root().path().join("ground"))
        .limit(std::time::Duration::from_secs(300))
        .run()
        .unwrap()
}

/// The pin and the version before it, each installed, its version said, and its catalog the pin's.
#[test]
#[ignore = "the offline proof of the kit's Pi: it installs published Pi from the npm registry; cargo xtask live pi-pin"]
fn each_proved_version_installs_checked_and_says_its_version() {
    let _ = WHY;
    for pin in &versions() {
        let (_made, own) = installed(pin);
        let ground = own.ground().unwrap();
        let ran = Run::pi(&own, &ground).arg("--version").run().unwrap();
        assert_eq!(ran.stdout.trim(), pin.version);
        // Every link of the program leads inside it.
        assert_eq!(crate::live::own_pi::links_leading_out(&program(&own)), 0);
    }
}

/// The packaged catalog the pin's `catalog.json` holds is the installed pin's own.
#[test]
#[ignore = "the offline proof of the kit's Pi: it installs published Pi from the npm registry; cargo xtask live pi-pin"]
fn the_pins_catalog_is_the_installed_pis_packaged_catalog() {
    let [proved, _] = versions();
    let pin = &proved;
    let (_made, own) = installed(pin);
    let models = program(&own).join("node_modules/@earendil-works/pi-ai/dist/models.generated.js");
    let script = "import(process.argv[1]).then((m) => { const M = m.MODELS; const out = {}; for (const p of Object.keys(M).sort()) out[p] = Object.keys(M[p]).sort(); process.stdout.write(JSON.stringify(out)) })";
    let ran = Run::new(&tools(pin).node)
        .args(["-e", script])
        .arg(url_of(&models))
        .cwd(own.root().path().join("ground"))
        .run()
        .unwrap();
    let installed: Value = serde_json::from_str(&ran.stdout).unwrap();
    // A candidate's catalog is written beside its files, for the pin to take; the pin's is held to
    // the installed Pi's.
    if let Some(folder) = crate::process::own_var("CF_PI_PROOF_CANDIDATE") {
        let folder = PathBuf::from(folder);
        // A file the caller named for the run to write, made new and written by the door.
        let catalog = folder.join("catalog.json");
        drop(crate::door::made_file(&catalog).unwrap());
        crate::door::write(
            &catalog,
            serde_json::to_string_pretty(&installed).unwrap() + "\n",
        )
        .unwrap();
        return;
    }
    let held: Value = serde_json::from_str(include_str!("../pi/pin/catalog.json")).unwrap();
    assert_eq!(
        installed, held,
        "pi/pin/catalog.json is not the installed Pi's catalog"
    );
}

fn url_of(path: &Path) -> String {
    format!("file://{}", path.display())
}

/// Row 1, Pi's own rule, on every version proved: a managed install not its own keeps its
/// staging, and its own loses it.
#[test]
#[ignore = "the offline proof of the kit's Pi: it installs published Pi from the npm registry; cargo xtask live pi-pin"]
fn pi_leaves_a_managed_install_not_its_own_and_cleans_its_own() {
    for pin in &versions() {
        let (_made, own) = installed(pin);
        let ran = node_fixture(&own, &tools(pin), "managed.mjs", &[]);
        assert_eq!(ran.code, Some(0), "{}: {}", pin.version, ran.output());
    }
}

/// Row 15, the loader's table, on every version proved, with each rule out failing on its own
/// assertion.
#[test]
#[ignore = "the offline proof of the kit's Pi: it installs published Pi from the npm registry; cargo xtask live pi-pin"]
fn the_loaders_table_is_the_installed_loaders_and_each_rule_out_fails_on_its_own() {
    for pin in &versions() {
        let (_made, own) = installed(pin);
        let ran = node_fixture(&own, &tools(pin), "above.mjs", &["--prove"]);
        assert_eq!(ran.code, Some(0), "{}: {}", pin.version, ran.output());
    }
}

/// Row 12: a lock with one family hash changed fails, from an empty cache and from a filled one.
#[test]
#[ignore = "the offline proof of the kit's Pi: it installs published Pi from the npm registry; cargo xtask live pi-pin"]
fn a_changed_family_hash_fails_the_install_cold_and_warm() {
    let [proved, _] = versions();
    let good = &proved;
    let mut release: Value = serde_json::from_str(&good.release).unwrap();
    for package in release["packages"].as_array_mut().unwrap() {
        if package["name"] == "@earendil-works/pi-tui" {
            package["integrity"] = json!(format!("sha512-{}", "A".repeat(86) + "=="));
        }
    }
    let bad = Pin {
        release: release.to_string(),
        ..good.clone()
    };
    let refused = |said: &crate::Error| {
        matches!(
            said.to_string().as_str(),
            text if text == PiSaid::NpmEnded { pin: good.version.clone(), code: Some(1) }.to_string()
        )
    };
    // Cold: a fresh root, its cache empty.
    let (_made, base) = base();
    let cold = Root::made_in(&base, "t-pi-cold").unwrap();
    let said = OwnPi::install(&bad, cold, &tools(good)).unwrap_err();
    assert!(refused(&said), "{said}");
    // Warm: a root whose cache the right release filled.
    let warm = Root::made_in(&base, "t-pi-warm").unwrap();
    OwnPi::install(good, warm.clone(), &tools(good)).unwrap();
    let said = OwnPi::install(&bad, warm, &tools(good)).unwrap_err();
    assert!(refused(&said), "{said}");
}

/// Row 12: a decoy npm configuration in the caller's home and in the caller's prefix changes no
/// setting npm reports, and nothing of npm's is written outside the root.
#[test]
#[ignore = "the offline proof of the kit's Pi: it installs published Pi from the npm registry; cargo xtask live pi-pin"]
fn a_decoy_npm_configuration_of_the_callers_changes_no_setting_npm_reports() {
    let [proved, _] = versions();
    let pin = &proved;
    let (_made, base) = base();
    let root = Root::made_in(&base, "t-pi-npm").unwrap();
    let decoy = crate::door::made("t-npm-decoy-").unwrap();
    crate::door::write(decoy.path().join(".npmrc"), "fetch-retries=17\n").unwrap();
    crate::door::write(decoy.path().join("prefix/etc/npmrc"), "fetch-retries=17\n").unwrap();
    let state = crate::door::npm::State::made_in(&root.folder("npm").unwrap()).unwrap();
    let caller = [
        ("HOME", decoy.path().to_path_buf()),
        (
            "PATH",
            PathBuf::from(crate::process::own_var("PATH").unwrap_or_default()),
        ),
        ("npm_config_prefix", decoy.path().join("prefix")),
    ]
    .map(|(name, value)| (name.into(), value.into_os_string()));
    let said = crate::door::npm::config_get(&tools(pin), &state, caller, "fetch-retries").unwrap();
    assert_eq!(said.trim(), "2", "npm reports a setting of the caller's");
    assert!(
        !decoy.path().join(".npm").exists(),
        "npm wrote in the caller's home"
    );
}

/// Row 3, with the real Pi: in the ground, a session's context (read by an extension of the run's
/// own, `tests/pi-extensions/context-probe.js`) holds no context file at all, of anyone's (Pi
/// 1.6.1 and 1.7.0 put each it read in a `<project_instructions path="…">` element), while a
/// control's, below a folder of the ground that holds one, holds that one file with its marker;
/// and the model list is read apart from it, over Pi's RPC.
#[test]
#[ignore = "the offline proof of the kit's Pi: it installs published Pi from the npm registry; cargo xtask live pi-pin"]
fn a_session_in_the_ground_holds_no_marker_and_the_model_list_is_read_apart() {
    for pin in &versions() {
        let (_made, own) = installed(pin);
        let ground = own.ground().unwrap();
        let agent = own.root().path().join("agent");
        crate::door::write(
            agent.join("auth.json"),
            json!({ "openrouter": { "type": "api_key", "key": "not-a-key" } }).to_string(),
        )
        .unwrap();
        let listed = Run::pi(&own, &ground)
            .args(["--mode", "rpc", "--no-session", "--no-mcp", "--offline"])
            .input("{\"id\":\"m\",\"type\":\"get_available_models\"}\n")
            .limit(std::time::Duration::from_secs(60))
            .run()
            .unwrap();
        let answer = listed
            .stdout
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .find(|line| line["id"] == "m")
            .unwrap_or_else(|| panic!("{}: no model list", pin.version));
        let models = answer["data"]["models"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        assert!(!models.is_empty(), "{}: {answer}", pin.version);
        let probe = crate::checkout::path("crates/cf-e2e/tests/pi-extensions/context-probe.js");
        let extension = agent.join("extensions/context-probe.js");
        crate::door::write(&extension, crate::door::reads::read(&probe).unwrap()).unwrap();
        // The probe in a folder `at` of the ground: the system prompt Pi's session holds there.
        let prompt_in = |at: &crate::live::ground::Ground, name: &str| -> String {
            let out = own.root().path().join(format!("probe-{name}.json"));
            let ran = Run::pi(&own, at)
                .args(["--mode", "rpc", "--no-session", "--no-mcp", "--offline"])
                .var("PROBE_OUT", &out)
                .input("")
                .limit(std::time::Duration::from_secs(60))
                .run()
                .unwrap();
            let seen: Value =
                serde_json::from_slice(&crate::door::reads::read(&out).unwrap_or_else(|_| {
                    panic!("{}: the probe wrote nothing: {}", pin.version, ran.output())
                }))
                .unwrap();
            assert_eq!(
                seen["cwd"].as_str().map(PathBuf::from),
                Some(std::fs::canonicalize(at.path()).unwrap())
            );
            seen["prompt"].as_str().unwrap_or_default().to_owned()
        };
        // The control: a context file inside the root, above a folder of the ground, is in the
        // session's context there, as the one file Pi read, so the probe sees a context file where
        // one is to be seen.
        let marker = "K4-ROW3-CONTEXT-MARK";
        let control = own.root().folder("ground/control/sub").unwrap();
        let file = own.root().path().join("ground/control/AGENTS.md");
        crate::door::write(&file, marker).unwrap();
        let control = own.root().ground(&control).unwrap();
        let shown = prompt_in(&control, "control");
        let read = std::fs::canonicalize(&file).unwrap();
        assert_eq!(
            shown.matches("<project_instructions").count(),
            1,
            "{}: the control's context does not hold its one file: {shown}",
            pin.version
        );
        assert!(
            shown.contains(&format!(
                "<project_instructions path=\"{}\">",
                read.display()
            )) && shown.contains(marker),
            "{}: the control's context does not hold its file and marker",
            pin.version
        );
        // The ground itself: nothing of the kind is above it, and its session holds no context
        // file of anyone's.
        let prompt = prompt_in(&ground, "ground");
        assert!(
            !prompt.contains("<project_instructions") && !prompt.contains(marker),
            "{}: the ground's context holds a context file: {prompt}",
            pin.version
        );
    }
}
