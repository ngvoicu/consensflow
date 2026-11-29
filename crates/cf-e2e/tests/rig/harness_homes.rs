//! The homes of the real harnesses a live run's windows run on, held to what they say
//! without spending a token (the programs are never started here: a rig only has the
//! variables its windows would be given): a rig clears the environment and a harness reads
//! its login by what the rig sets, so what the rig sets last must be the run's own home, and
//! the owner's files must be as they were when the rig ends (T-724, after T-696: a live run
//! on Pi refreshed the owner's `openai` login because no case ever set a throwaway Pi
//! folder).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cf_e2e::live::isolation::Isolation;
use cf_e2e::live::{self, Harness, Installed};
use cf_e2e::rig::Rig;
use serde_json::json;

use crate::{Outcome, FAKE_AGENT};

/// A folder or file standing for the owner's, as a test makes one: read for `Guard`, never written.
fn owned(path: impl AsRef<std::path::Path>) -> cf_e2e::door::source::Source {
    cf_e2e::door::source::Account::this().named(path, cf_e2e::door::source::Purpose::Guard)
}

/// What the owner's setups hold that no run may touch.
const SENTINEL: &str = "SENTINEL-the-owners-own";

/// A pretend owner: a home with the three harnesses' setups in it, each file holding the
/// sentinel, and a Pi login of a key.
struct Owner {
    home: cf_e2e::door::Made,
}

type Made<T> = Result<T, Box<dyn std::error::Error>>;

impl Owner {
    fn new() -> Made<Self> {
        let owner = Self {
            home: cf_e2e::door::made("t-")?,
        };
        for file in [
            ".pi/agent/settings.json",
            ".pi/agent/models.json",
            ".pi/agent/mcp-auth.json",
            ".codex/config.toml",
            ".config/devin/config.json",
            ".local/share/devin/credentials.toml",
            ".local/share/devin/cli/trusted_workspaces.json",
            ".local/share/devin/cli/sessions.db",
            ".config/muse/settings.json",
            ".local/share/muse/session-index.db",
        ] {
            owner.write(file, SENTINEL)?;
        }
        owner.write(
            ".pi/agent/auth.json",
            &json!({ "openrouter": { "type": "api_key", "key": "sk-or-OWNERS" } }).to_string(),
        )?;
        owner.write(".codex/auth.json", r#"{"OPENAI_API_KEY":"sk-OWNERS"}"#)?;
        owner.write(
            ".local/share/devin/credentials.toml",
            "api_key = 'fixture'\n",
        )?;
        // Muse's login is JSON: a live rig copies it into its own home with no key named
        // refresh, and refuses one that is none (T-1121).
        owner.write(
            ".config/muse/auth.json",
            &json!({ "sentinel": SENTINEL }).to_string(),
        )?;
        Ok(owner)
    }

    fn path(&self, below: &str) -> PathBuf {
        self.home.path().join(below)
    }

    fn write(&self, below: &str, text: &str) -> Made<()> {
        let file = self.path(below);
        cf_e2e::door::make_dir(file.parent().ok_or("a file below the home has a folder")?)?;
        cf_e2e::door::write(file, text)?;
        Ok(())
    }

    /// Every file below the owner's home and what it holds, in order: the owner's setup, whole.
    fn everything(&self) -> Made<Vec<(String, Vec<u8>)>> {
        fn walk(folder: &Path, base: &Path, into: &mut Vec<(String, Vec<u8>)>) -> Made<()> {
            let mut entries: Vec<_> = fs::read_dir(folder)?.flatten().collect();
            entries.sort_by_key(fs::DirEntry::file_name);
            for entry in entries {
                let path = entry.path();
                let name = path.strip_prefix(base)?.display().to_string();
                if entry.file_type()?.is_dir() {
                    into.push((format!("{name}/"), Vec::new()));
                    walk(&path, base, into)?;
                } else {
                    into.push((name, fs::read(&path)?));
                }
            }
            Ok(())
        }
        let mut found = Vec::new();
        walk(self.home.path(), self.home.path(), &mut found)?;
        Ok(found)
    }

    /// Pi's install on this owner's machine, with the home the kit makes it: in a rig of its own,
    /// for the run's Pi is seated beside no other real harness (K4 section 5).
    fn pi(&self) -> Installed {
        let home = self.home.path();
        Installed::at(Harness::Pi, self.path("bin/pi"), home).with_isolation(Arc::new(
            Isolation::pi(
                owned(home),
                owned(self.path(".pi/agent")),
                "openrouter/meta/muse-spark-1.3",
                Duration::from_secs(3600),
            ),
        ))
    }

    /// The installs of Codex and Devin on this owner's machine, each with the home the kit
    /// makes it, and what a case that clears the environment would still carry.
    fn installs(&self) -> Vec<Installed> {
        let home = self.home.path();
        vec![
            Installed::at(Harness::Codex, self.path("bin/codex"), self.path(".codex"))
                .with_isolation(Arc::new(Isolation::codex(
                    owned(home),
                    owned(self.path(".codex")),
                ))),
            Installed::at(Harness::Devin, self.path("bin/devin"), home).with_isolation(Arc::new(
                Isolation::devin(
                    owned(home),
                    owned(self.path(".config")),
                    owned(self.path(".local/share")),
                ),
            )),
        ]
    }
}

/// The path a variable of the rig names, which must be below the owner's home in none.
fn named(rig: &Rig, name: &str) -> PathBuf {
    PathBuf::from(
        rig.var(name)
            .unwrap_or_else(|| panic!("the rig has no {name}")),
    )
}

#[test]
fn a_rig_that_clears_the_environment_still_runs_each_harness_on_a_home_of_the_runs_own() -> Outcome
{
    let owner = Owner::new()?;
    // The case sets the owner's folders itself, as a case that reads a login by hand did, and
    // unsets one: the kit's variables are the last word.
    let config = live::rig(&owner.installs(), FAKE_AGENT)
        .var("CODEX_HOME", owner.path(".codex").to_string_lossy())
        .var(
            "PI_CODING_AGENT_DIR",
            owner.path(".pi/agent").to_string_lossy(),
        )
        .var(
            "XDG_DATA_HOME",
            owner.path(".local/share").to_string_lossy(),
        )
        .unset("XDG_CONFIG_HOME");
    let home = owner.home.path();
    // Pi in a rig of its own, its folder named by the case too: the kit's is the last word. One
    // rig at a time, as the suite runs them.
    let pi_rig = Rig::start(live::rig(&[owner.pi()], FAKE_AGENT).var(
        "PI_CODING_AGENT_DIR",
        owner.path(".pi/agent").to_string_lossy(),
    ))?;
    let pi = named(&pi_rig, "PI_CODING_AGENT_DIR");
    assert!(
        !pi.starts_with(home),
        "PI_CODING_AGENT_DIR is {}",
        pi.display()
    );
    assert!(pi.is_dir(), "PI_CODING_AGENT_DIR is {}", pi.display());
    assert!(fs::read_to_string(pi.join("auth.json"))?.contains("sk-or-OWNERS"));
    assert!(!pi.join("settings.json").exists() && !pi.join("models.json").exists());
    pi_rig.close()?;
    let rig = Rig::start(config)?;
    for name in [
        "CODEX_HOME",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_STATE_HOME",
        "XDG_CACHE_HOME",
    ] {
        let at = named(&rig, name);
        assert!(!at.starts_with(home), "{name} is {}", at.display());
        assert!(at.is_dir(), "{name} is {}", at.display());
    }
    // No variable a program finds a home by names the owner's: the windows' own `HOME` is the
    // rig's (K3 review T-1978, 2).
    // The person's home is where the other harnesses' windows' project folders are below, as
    // before (K3 review T-1978, 2), and no variable a program finds a home by names it.
    assert_eq!(rig.project_home().map(PathBuf::from).as_deref(), Some(home));
    let own = named(&rig, "HOME");
    assert!(!own.starts_with(home), "HOME is {}", own.display());
    assert!(own.is_dir(), "HOME is {}", own.display());
    // The homes hold the logins (a Codex login, Devin's) and nothing else of the owner's.
    let codex = named(&rig, "CODEX_HOME");
    assert!(codex.join("auth.json").is_file() && !codex.join("config.toml").exists());
    let devin = named(&rig, "XDG_DATA_HOME").join("devin");
    assert!(devin.join("credentials.toml").is_file() && !devin.join("cli").exists());
    rig.close()?;
    Ok(())
}

#[test]
fn a_run_that_writes_only_in_its_homes_leaves_the_owners_setup_as_it_was() -> Outcome {
    let owner = Owner::new()?;
    let before = owner.everything()?;
    let pi_rig = Rig::start(live::rig(&[owner.pi()], FAKE_AGENT))?;
    // What the harnesses write as they run: sessions, settings, a trust table, a database.
    let write = |folder: PathBuf, file: &str| -> Made<()> {
        let file = folder.join(file);
        cf_e2e::door::make_dir(file.parent().ok_or("a file has a folder")?)?;
        cf_e2e::door::write(file, "the run's own")?;
        Ok(())
    };
    write(
        named(&pi_rig, "PI_CODING_AGENT_DIR"),
        "sessions/--run--/s.jsonl",
    )?;
    write(named(&pi_rig, "PI_CODING_AGENT_DIR"), "settings.json")?;
    pi_rig.close()?;
    // One rig at a time, as the suite runs them.
    let rig = Rig::start(live::rig(&owner.installs(), FAKE_AGENT))?;
    write(named(&rig, "CODEX_HOME"), "config.toml")?;
    write(
        named(&rig, "CODEX_HOME"),
        "sessions/2026/10/26/rollout.jsonl",
    )?;
    write(named(&rig, "XDG_DATA_HOME"), "devin/cli/sessions.db")?;
    write(
        named(&rig, "XDG_DATA_HOME"),
        "devin/cli/trusted_workspaces.json",
    )?;
    write(named(&rig, "XDG_CACHE_HOME"), "devin/telemetry_state.json")?;
    rig.close()?;
    assert_eq!(
        owner.everything()?,
        before,
        "the owner's files and folders are as they were"
    );
    Ok(())
}

#[test]
fn a_run_that_changes_the_owners_files_fails_the_rig_that_ends_and_names_every_file() -> Outcome {
    let owner = Owner::new()?;
    // One rig at a time, as the suite runs them: Pi's first.
    let pi_rig = Rig::start(live::rig(&[owner.pi()], FAKE_AGENT))?;
    // A window that ignored its variable would have written these.
    owner.write(".pi/agent/auth.json", "refreshed")?;
    owner.write(
        ".pi/agent/sessions/--Users-me-.consensflow-candidate-live-pi--/s.jsonl",
        "{}",
    )?;
    let pi_failed = pi_rig.close().unwrap_err();
    let rig = Rig::start(live::rig(&owner.installs(), FAKE_AGENT))?;
    owner.write(
        ".codex/config.toml",
        "[projects.\"/run\"]\ntrust_level = \"trusted\"\n",
    )?;
    owner.write(
        ".local/share/devin/cli/trusted_workspaces.json",
        "[\"/run\"]",
    )?;
    let failed = format!("{}\n{pi_failed}", rig.close().unwrap_err());
    // Pi's are said by their roles, never a path or a session's name (K4 sections 3 and 6).
    assert!(
        !pi_failed.to_string().contains(".pi/agent")
            && !pi_failed
                .to_string()
                .contains("consensflow-candidate-live-pi"),
        "{pi_failed}"
    );
    for named in [
        "the login file (auth.json) is not as it was",
        // The owner in this test had no sessions folder before the run.
        "the sessions folder was made",
        "~/.codex/config.toml is not as it was",
        "~/.local/share/devin/cli/trusted_workspaces.json is not as it was",
    ] {
        assert!(failed.contains(named), "{named}: {failed}");
    }
    assert!(
        !failed.contains("refreshed") && !failed.contains("sk-or-OWNERS"),
        "{failed}"
    );
    Ok(())
}

#[test]
fn a_pi_login_that_will_not_last_the_run_stops_the_rig_before_anything_starts() -> Outcome {
    let owner = Owner::new()?;
    let soon = jiff::Timestamp::now().as_millisecond() + 10 * 60 * 1000;
    owner.write(
        ".pi/agent/auth.json",
        &json!({ "openai": { "type": "oauth", "access": "A", "refresh": "R", "expires": soon } })
            .to_string(),
    )?;
    let home = owner.home.path();
    let pi = Installed::at(Harness::Pi, owner.path("bin/pi"), home).with_isolation(Arc::new(
        Isolation::pi(
            owned(home),
            owned(owner.path(".pi/agent")),
            "openai/gpt-6-luna",
            Duration::from_secs(3600),
        ),
    ));
    let Err(failed) = Rig::start(live::rig(&[pi], FAKE_AGENT)) else {
        panic!("a rig started on a Pi login that ends in ten minutes");
    };
    let failed = failed.to_string();
    // An hour's run and the margin (ten minutes): the Pi login that ends in ten does not last it,
    // said in the fixed words, and no Pi is started to renew it (K4 section 3).
    assert!(
        failed.contains("min left, and the run needs 1 h 10 min"),
        "{failed}"
    );
    assert!(
        failed.contains("send one message on that provider in pi"),
        "{failed}"
    );
    assert!(
        !failed.contains("\"A\"") && !failed.contains("refresh\":"),
        "{failed}"
    );
    Ok(())
}

/// T-1081: Devin's home moves the XDG folders (`XDG_CONFIG_HOME`, `XDG_DATA_HOME`), which Muse
/// reads its settings and keeps its sessions by too, and a home's variables are the rig's last
/// word. The rig's Muse keeps its folders in the rig's home, so with Devin seated beside it the
/// daemon looked for a Muse window's session in Devin's data folder, where the owner's Muse was
/// reached through a link, and never found it: the window read "starting" for good and its brief
/// was never pasted (alpha.1's release check, a Muse advisor under a Devin chief, 2 runs of 2).
/// Where the daemon reads Muse's folders is where the rig's Muse writes them, and no home
/// reaches the owner's Muse.
#[test]
fn a_rig_that_runs_muse_beside_devins_home_reads_muse_where_its_muse_writes() -> Outcome {
    let owner = Owner::new()?;
    let before = owner.everything()?;
    // No window runs Muse here; a live rig asks Muse its allowance before it writes its
    // launcher (T-1076), which this one answers, at 10% of its window and its week.
    let bin = cf_e2e::door::made("t-")?;
    let binary = bin.path().join("muse-bin-1.4.14-R7309.1");
    cf_e2e::files::write_executable(
        &binary,
        "#!/bin/sh\n[ \"$1 $2\" = \"usage --json\" ] || exit 9\necho '{\"schemaVersion\":1,\"allowance\":{\"window\":{\"usedPercent\":10,\"resetsAtMs\":1},\"weekly\":{\"usedPercent\":10,\"resetsAtMs\":2}}}'\n",
    )?;
    let muse = cf_e2e::muse::Installed {
        binary,
        version: "1.4.14-R7309.1".to_owned(),
        stand_in: None,
    };
    // A home lasts the run, and the next rig starts on it (the next project, the app's restart):
    // it finds the link the last one left, which leads to that rig's Muse.
    let installs = owner.installs();
    // K3: a real Muse window on a Mac runs only on a machine marked as a test machine; off one the
    // rig is refused before anything is made.
    if cfg!(target_os = "macos") && cf_e2e::live::renew::TestMachine::detect().is_none() {
        let config = live::rig(&installs, FAKE_AGENT).muse_live(muse.clone(), owner.home.path());
        match Rig::start(config) {
            Ok(rig) => {
                rig.close()?;
                return Err("a live Muse rig started on a Mac off a test machine".into());
            }
            Err(refused) => assert!(refused.to_string().contains("test machine"), "{refused}"),
        }
        assert_eq!(
            owner.everything()?,
            before,
            "the refused rig changed the owner's homes"
        );
        return Ok(());
    }
    for run in 1..=2 {
        let config = live::rig(&installs, FAKE_AGENT).muse_live(muse.clone(), owner.home.path());
        let rig = Rig::start(config)?;
        let root = rig.home();
        let root = root
            .parent()
            .ok_or("the daemon's home is in the rig's folder")?;
        let own = fs::canonicalize(root.join("home"))?;
        for (name, below) in [
            ("XDG_CONFIG_HOME", ".config"),
            ("XDG_DATA_HOME", ".local/share"),
        ] {
            // Devin's home still holds the folder the variable names.
            let given = named(&rig, name);
            assert!(
                !given.starts_with(own.as_path()),
                "{name} is {}",
                given.display()
            );
            let read = fs::canonicalize(given.join("muse"))
                .map_err(|failed| format!("{name}'s muse folder: {failed}"))?;
            assert_eq!(read, own.join(below).join("muse"), "{name}, rig {run}");
        }
        // The daemon finds the session a window of the rig's Muse writes.
        let session = "01a19a82-dd62-7210-add6-a1f89c2624bc";
        let log = own
            .join(".local/share/muse/sessions/2026/11/02")
            .join(session)
            .join("session.jsonl");
        cf_e2e::door::make_dir(log.parent().ok_or("a log has a folder")?)?;
        cf_e2e::door::write(&log, "{}\n")?;
        let found = named(&rig, "XDG_DATA_HOME")
            .join("muse/sessions/2026/11/02")
            .join(session)
            .join("session.jsonl");
        assert!(found.is_file(), "{}", found.display());
        rig.close()?;
    }
    assert_eq!(
        owner.everything()?,
        before,
        "the owner's files and folders are as they were"
    );
    Ok(())
}
