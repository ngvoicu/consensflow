//! What a run leaves to be read and run again: a folder of its own,
//! `app/src-tauri/target/live-matrix/<run-id>/` (ignored by git, and kept by the Windows runner),
//! written before the rig's homes are dropped. It holds the seats and the models, the
//! scenario and its bounds, the human's lines with their times, each task's binding, each
//! window's last lines and turns, and every check. And the owner's files the run must never
//! touch, looked at before and after: the link Claude Code runs by, and Muse's.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::door::source::{Account, Purpose};
use crate::live::report::Check;
use crate::{Error, Result};

/// The folder of the reports, from the checkout's root.
pub const REPORTS: &str = "app/src-tauri/target/live-matrix";

/// What the owner's files were at a moment: links, content hashes and login metadata.
#[derive(Debug, Clone, PartialEq)]
pub struct Owner {
    links: Vec<PathBuf>,
    files: Vec<PathBuf>,
    login_files: Vec<PathBuf>,
    seen: BTreeMap<PathBuf, OwnerFile>,
}

#[derive(Debug, Clone, PartialEq)]
enum OwnerFile {
    Text(String),
    Login(Option<cf_base::file::Stat>),
    LoginUnreadable,
}

impl OwnerFile {
    fn said(&self) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Login(Some(stat)) => format!(
                "metadata only: size {}, modification time {}, file identity {:?}",
                stat.size, stat.mtime_ms, stat.identity
            ),
            Self::Login(None) => {
                "absent (compared by size, modification time and file identity only)".to_owned()
            }
            Self::LoginUnreadable => {
                "could not compare login metadata (size, modification time and file identity only)"
                    .to_owned()
            }
        }
    }
}

impl Owner {
    /// The links `links` and the files `files`, as they are now.
    pub fn look(links: &[PathBuf], files: &[PathBuf]) -> Self {
        Self::look_with_logins(links, files, &[])
    }

    /// Login files are stated by metadata alone, never read or hashed.
    fn look_with_logins(links: &[PathBuf], files: &[PathBuf], login_files: &[PathBuf]) -> Self {
        let mut seen = BTreeMap::new();
        for link in links {
            let target = Account::this()
                .named(link, Purpose::Guard)
                .link_target()
                .map_or_else(
                    |_| "no link".to_owned(),
                    |to| format!("-> {}", to.display()),
                );
            seen.insert(link.clone(), OwnerFile::Text(target));
        }
        for file in files.iter().filter(|file| !login_files.contains(file)) {
            let hash = Account::this()
                .named(file, Purpose::Guard)
                .read()
                .map_or_else(
                    |_| "absent".to_owned(),
                    |bytes| {
                        let digest = Sha256::digest(bytes);
                        digest
                            .iter()
                            .take(8)
                            .map(|byte| format!("{byte:02x}"))
                            .collect()
                    },
                );
            seen.insert(file.clone(), OwnerFile::Text(hash));
        }
        for file in login_files {
            let observed = match Account::this().named(file, Purpose::Guard).stat() {
                Ok(stat) => OwnerFile::Login(Some(stat)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    OwnerFile::Login(None)
                }
                Err(_) => OwnerFile::LoginUnreadable,
            };
            seen.insert(file.clone(), observed);
        }
        Self {
            links: links.to_vec(),
            files: files.to_vec(),
            login_files: login_files.to_vec(),
            seen,
        }
    }

    /// The owner's files of this machine that a matrix run must never touch, as they are now:
    /// the link `~/.local/bin/claude` (which a Claude window's updater re-points: T-1082), the
    /// owner's Claude settings, and Muse's login, settings, trust and session index.
    pub fn of_machine() -> Result<Self> {
        let home = crate::live::machine::home()?;
        let links = [home.join(".local/bin/claude")];
        let files = [
            home.join(".claude/settings.json"),
            home.join(".config/muse/settings.json"),
            home.join(".config/muse/trust.json"),
            home.join(".local/share/muse/session-index.db"),
        ];
        let login_files = [home.join(".config/muse/auth.json")];
        Ok(Self::look_with_logins(&links, &files, &login_files))
    }

    /// The same paths, looked at again now.
    pub fn again(&self) -> Self {
        Self::look_with_logins(&self.links, &self.files, &self.login_files)
    }

    /// The check that nothing of them changed between `self` and `now`.
    pub fn unchanged(&self, now: &Self) -> Check {
        let changed: Vec<String> = self
            .seen
            .iter()
            .filter(|(path, was)| {
                **was == OwnerFile::LoginUnreadable
                    || matches!(now.seen.get(*path), Some(OwnerFile::LoginUnreadable))
                    || now.seen.get(*path) != Some(*was)
            })
            .map(|(path, was)| {
                format!(
                    "{}: {} became {}",
                    path.display(),
                    was.said(),
                    now.seen
                        .get(path)
                        .map_or_else(|| "unread".to_owned(), OwnerFile::said)
                )
            })
            .collect();
        let mut detail = if changed.is_empty() {
            self.seen
                .iter()
                .map(|(path, was)| format!("{} {}", path.display(), was.said()))
                .collect::<Vec<_>>()
                .join("; ")
        } else {
            changed.join("; ")
        };
        if !self.login_files.is_empty() {
            detail.push_str(
                "; login files compared by size, modification time and file identity only",
            );
        }
        Check::new(
            "owner",
            "no file of the owner's changed",
            changed.is_empty(),
            detail,
        )
    }

    /// As the evidence has it.
    pub fn manifest(&self) -> Value {
        json!(self
            .seen
            .iter()
            .map(|(path, was)| (path.display().to_string(), was.said()))
            .collect::<BTreeMap<_, _>>())
    }
}

/// The folder of a run's evidence.
#[derive(Debug, Clone)]
pub struct Evidence {
    pub folder: PathBuf,
}

impl Evidence {
    /// The evidence of the run `run` under `reports`: the folder is made new, as one of this
    /// run's own, and refused where it is there ([`crate::door::made_dir`]: the id of a run is
    /// unique, so a folder of that name is another run's and is never written into).
    pub fn under(reports: &Path, run: &str) -> Result<Self> {
        let folder = reports.join(run);
        // The account's alone: it holds what the windows showed and what the harnesses wrote.
        crate::door::made_dir_private(&folder)?;
        Ok(Self { folder })
    }

    /// Writes the run's manifest: what the kit itself records of the run (its id, its source,
    /// its seats, its scenario, its counts), which a replay reads back as written, so with no
    /// masking but of a value of the run's login ([`crate::live::pi_kept::without_login_values`]).
    pub fn manifest(&self, value: &Value) -> Result {
        let mut value = value.clone();
        crate::live::pi_kept::without_login_values_in(&mut value);
        self.write_json("manifest.json", &value)
    }

    fn write_json(&self, name: &str, value: &Value) -> Result {
        let text = serde_json::to_string_pretty(value)
            .map_err(|failed| Error::Daemon(format!("{name}: {failed}")))?;
        self.write(name, &format!("{text}\n"))
    }

    /// Writes `value` as `name` (pretty JSON), the folder made first, its texts masked
    /// ([`crate::live::pi_kept::mask_value`]).
    pub fn json(&self, name: &str, value: &Value) -> Result {
        let mut value = value.clone();
        crate::live::pi_kept::mask_value(&mut value);
        self.write_json(name, &value)
    }

    /// Writes `text` as `name`, masked ([`crate::live::pi_kept::masked_report`]).
    pub fn text(&self, name: &str, text: &str) -> Result {
        self.write(name, &crate::live::pi_kept::masked_report(text))
    }

    fn write(&self, name: &str, text: &str) -> Result {
        let file = self.folder.join(name);
        if let Some(folder) = file.parent() {
            crate::door::make_dir_private(folder)?;
        }
        crate::live::pi_kept::write_private(&file, text.as_bytes())
    }

    /// Writes the checks, as JSON and as the table a person reads: `known` are the checks that
    /// fail on today's main by design (each until the work its detail names lands), said apart
    /// and never as passes.
    pub fn checks(&self, checks: &[Check], known: &[Check]) -> Result {
        // What a check saw is free text, and masked; whose it was and which it was are the
        // case's own names, written as they are.
        let seen = |checks: &[Check]| -> Vec<Check> {
            checks
                .iter()
                .map(|check| Check {
                    detail: crate::live::pi_kept::masked_report(&check.detail),
                    ..check.clone()
                })
                .collect()
        };
        let (checks, known) = (seen(checks), seen(known));
        let (checks, known) = (checks.as_slice(), known.as_slice());
        let row = |check: &Check, known: bool| json!({ "who": check.who, "what": check.what, "ok": check.ok, "known": known, "detail": check.detail });
        let rows: Vec<Value> = checks
            .iter()
            .map(|check| row(check, false))
            .chain(known.iter().map(|check| row(check, true)))
            .collect();
        let mut rows = Value::Array(rows);
        crate::live::pi_kept::without_login_values_in(&mut rows);
        self.write_json("checks.json", &rows)?;
        let failed = checks.iter().filter(|check| !check.ok).count();
        let mut text = format!(
            "{}: {} of {} checks held{}\n\n{}\n",
            if failed == 0 && !checks.is_empty() {
                "GREEN"
            } else {
                "RED"
            },
            checks.len() - failed,
            checks.len(),
            if known.is_empty() {
                String::new()
            } else {
                format!(", and {} known red(s) wait for their fix", known.len())
            },
            crate::live::report::table(checks)
        );
        if !known.is_empty() {
            text.push_str(&format!(
                "\nKNOWN RED, by design on today's main, each until the work named lands (never a pass):\n{}\n",
                crate::live::report::table(known)
            ));
        }
        self.write(
            "verdict.txt",
            &crate::live::pi_kept::without_login_values(&text),
        )
    }
}

/// The fixture's files, each with the first 16 digits of its SHA-256: what a replay makes again.
pub fn fixture_hashes(fixture: &[(&str, &str)]) -> Value {
    Value::Array(
        fixture
            .iter()
            .map(|(name, text)| json!({ "name": name, "sha256": short_hash(text.as_bytes()) }))
            .collect(),
    )
}

fn short_hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// A consistent copy of the ledger `db` in `to`. The daemon holds its ledger in SQLite's
/// exclusive locking mode, which no reader can join, so the file and its WAL are cloned while
/// they hold still (as the lead's `backup-live-ledger.sh` does, five tries), the clone opened on
/// its own, and SQLite's `VACUUM INTO` writes the copy, whose integrity is checked.
pub fn ledger_snapshot(db: &Path, to: &Path) -> Result {
    let failed = |failed: rusqlite::Error| {
        Error::Daemon(format!(
            "the ledger {} could not be copied: {failed}",
            db.display()
        ))
    };
    let wal = PathBuf::from(format!("{}-wal", db.display()));
    let stamp = || {
        [db, wal.as_path()].map(|file| {
            crate::door::reads::metadata(file)
                .ok()
                .map(|meta| (meta.len(), meta.modified().ok()))
        })
    };
    // The clone's folder is one this run makes through the door, which takes it away with the
    // receipt of having made it.
    let clones = crate::door::made("consensflow-ledger-clone-")
        .map_err(Error::file("make a folder in", &std::env::temp_dir()))?;
    let clone = clones.path().join("clone.db");
    let mut held = false;
    for _ in 0..5 {
        let before = stamp();
        crate::door::copy_keeping_mode(db, &clone)?;
        if crate::door::reads::is_file(&wal) {
            crate::door::copy_keeping_mode(&wal, clones.path().join("clone.db-wal"))?;
        }
        if stamp() == before {
            held = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    if !held {
        return Err(Error::Daemon(format!(
            "the ledger {} never held still for a copy",
            db.display()
        )));
    }
    if let Some(folder) = to.parent() {
        crate::door::make_dir(folder)?;
    }
    // `VACUUM INTO` writes the file itself: its destination is its own judged act, made new
    // (T-2002 correction 7).
    let source = crate::door::database::write(&clone)?;
    crate::door::database::vacuum_into(&source, to)?;
    let check: String = crate::door::database::read(to)?
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .map_err(failed)?;
    // It holds the conversations' words, and cannot be masked: it is the account's alone.
    #[cfg(unix)]
    crate::door::set_permissions(to, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    if check != "ok" {
        return Err(Error::Daemon(format!(
            "the copy of the ledger is not whole: {check}"
        )));
    }
    Ok(())
}

/// The check that no file of `folder` holds any of `secrets` (the windows' tokens): the
/// evidence is kept and shared, and holds no login, token or owner's history.
pub fn holds_none(folder: &Path, secrets: &[String]) -> Check {
    let secrets: Vec<&String> = secrets.iter().filter(|secret| secret.len() >= 8).collect();
    let mut found = Vec::new();
    let mut read = 0;
    for file in crate::checkout::files_below(folder, &[]).unwrap_or_default() {
        let Ok(bytes) = crate::door::reads::read(&file) else {
            continue;
        };
        read += 1;
        let text = String::from_utf8_lossy(&bytes);
        if secrets.iter().any(|secret| text.contains(secret.as_str())) {
            found.push(file.display().to_string());
        }
    }
    Check::new(
        "evidence",
        "no file of the evidence holds a window's token",
        found.is_empty() && read > 0,
        if found.is_empty() {
            format!("{read} file(s) read for {} token(s)", secrets.len())
        } else {
            format!("a token is in {}", found.join(", "))
        },
    )
}

/// The id of a run that starts now, of the seats `label` says (`board3`, `seats`, `stand-ins`)
/// and the scenario `scenario`: its time, to the second, then what it ran, the process and the
/// run's number in it.
pub fn run_id(label: &str, scenario: &str) -> String {
    static RUNS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let now = jiff::Timestamp::now()
        .strftime("%Y%m%dT%H%M%SZ")
        .to_string();
    // Two runs of one process in the same second (the stand-in cases, side by side) have
    // folders of their own.
    let nth = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{now}-{label}-{scenario}-{}-{nth}", std::process::id())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t1655_the_matrix_keeps_evidence_with_the_live_test_reports() {
        assert_eq!(REPORTS, "app/src-tauri/target/live-matrix");
    }

    #[test]
    fn t1744_review_matrix_login_changes_are_reported_by_metadata_only() {
        let folder = crate::door::made("cf-matrix-owner-").unwrap();
        let login = folder.path().join("auth.json");
        let before = Owner::look_with_logins(&[], &[], std::slice::from_ref(&login));
        assert!(before.unchanged(&before.again()).ok);
        crate::door::write(&login, "synthetic login").unwrap();
        let after = before.again();
        let changed = before.unchanged(&after);
        assert!(!changed.ok);
        assert!(
            changed.detail.contains("size")
                && changed.detail.contains("modification time")
                && changed.detail.contains("file identity")
        );
        assert!(!changed.detail.contains("synthetic login"));
        assert!(after.unchanged(&after.again()).ok);
    }

    #[test]
    fn t1744_review_matrix_detects_a_login_replaced_at_the_same_size_and_time() {
        let folder = crate::door::made("cf-matrix-owner-").unwrap();
        let login = folder.path().join("auth.json");
        let replacement = folder.path().join("replacement");
        crate::door::write(&login, "one").unwrap();
        crate::door::write(&replacement, "two").unwrap();
        let modified = std::fs::metadata(&login).unwrap().modified().unwrap();
        crate::door::set_modified(&replacement, modified).unwrap();
        let before = Owner::look_with_logins(&[], &[], std::slice::from_ref(&login));
        let old = cf_base::file::stat(&login).unwrap();
        crate::door::rename(&login, folder.path().join("old")).unwrap();
        crate::door::rename(&replacement, &login).unwrap();
        let new = cf_base::file::stat(&login).unwrap();
        assert_eq!((old.size, old.mtime_ms), (new.size, new.mtime_ms));
        assert_ne!(old.identity, new.identity);
        assert!(!before.unchanged(&before.again()).ok);
    }

    #[cfg(unix)]
    #[test]
    fn t1744_review_matrix_cannot_pass_an_unstatable_login() {
        let folder = crate::door::made("cf-matrix-owner-").unwrap();
        let login = folder.path().join("auth.json");
        crate::door::symlink("auth.json", &login).unwrap();
        let before = Owner::look_with_logins(&[], &[], std::slice::from_ref(&login));
        let check = before.unchanged(&before.again());
        assert!(!check.ok);
        assert!(check.detail.contains("could not compare"));
    }

    #[test]
    fn the_owners_files_are_unchanged_until_one_is_written_or_a_link_moved() {
        let folder = crate::door::made("cf-test-").unwrap();
        let (file, link) = (
            folder.path().join("auth.json"),
            folder.path().join("claude"),
        );
        crate::door::write(&file, "{}").unwrap();
        #[cfg(unix)]
        crate::door::symlink("versions/2.1.316", &link).unwrap();
        let missing = folder.path().join("none.json");
        let before = Owner::look(std::slice::from_ref(&link), &[file.clone(), missing]);
        assert!(before.unchanged(&before.again()).ok);
        crate::door::write(&file, "{\"a\":1}").unwrap();
        let after = before.again();
        let check = before.unchanged(&after);
        assert!(!check.ok);
        assert!(check.detail.contains("auth.json"), "{}", check.detail);
        assert!(!check.detail.contains("none.json"), "{}", check.detail);
        #[cfg(unix)]
        {
            crate::door::write(&file, "{}").unwrap();
            crate::door::remove(&link).unwrap();
            crate::door::symlink("versions/2.1.400", &link).unwrap();
            let moved = before.unchanged(&before.again());
            assert!(!moved.ok);
            assert!(
                moved
                    .detail
                    .contains("-> versions/2.1.316 became -> versions/2.1.400"),
                "{}",
                moved.detail
            );
        }
    }

    #[test]
    fn a_reports_folder_that_holds_an_earlier_runs_evidence_is_never_written_into() {
        // `CF_EVIDENCE` names a folder an earlier run kept its evidence in, as CI reuses one.
        let mut layout = crate::live::layout::Layout::new().unwrap();
        let reports = layout.home().join("evidence");
        layout
            .plant_tree(
                &reports,
                &[
                    ("r1/verdict.txt", "an earlier run's verdict"),
                    ("r1/checks.json", "[]"),
                    ("notes.txt", "a person's note"),
                ],
            )
            .unwrap();
        // A run id that is there is refused before a file is written, and the folder is as it was.
        assert!(Evidence::under(&reports, "r1").is_err());
        layout.untouched().unwrap();
        // A new id is made as a folder of the run's own, and the run writes below it only.
        let evidence = Evidence::under(&reports, "r2").unwrap();
        evidence
            .json("manifest.json", &json!({ "board": 0 }))
            .unwrap();
        assert!(reports.join("r2/manifest.json").is_file());
        layout.untouched().unwrap();
        crate::door::again_under_audit(
            "matrix::evidence::tests::a_reports_folder_that_holds_an_earlier_runs_evidence_is_never_written_into",
        )
        .unwrap();
    }

    #[test]
    fn the_evidence_is_written_in_a_folder_of_the_runs_own_with_a_verdict_a_person_reads() {
        let reports = crate::door::made("cf-test-").unwrap();
        let evidence = Evidence::under(reports.path(), "r1").unwrap();
        evidence
            .json("manifest.json", &json!({ "board": 0 }))
            .unwrap();
        evidence
            .checks(
                &[
                    Check::passed("a", "held", "x"),
                    Check::failed("b", "did not", "y"),
                ],
                &[Check::failed("c", "known", "until T-9")],
            )
            .unwrap();
        let verdict = std::fs::read_to_string(reports.path().join("r1/verdict.txt")).unwrap();
        assert!(verdict.starts_with("RED: 1 of 2 checks held"), "{verdict}");
        let rows: Value = serde_json::from_str(
            &std::fs::read_to_string(reports.path().join("r1/checks.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(rows[1]["ok"], false);
        assert_eq!(
            (rows[2]["known"].clone(), rows[2]["ok"].clone()),
            (json!(true), json!(false))
        );
        assert!(
            verdict.contains("and 1 known red(s) wait for their fix"),
            "{verdict}"
        );
        assert!(
            verdict.contains("KNOWN RED, by design on today's main"),
            "{verdict}"
        );
        assert!(reports.path().join("r1/manifest.json").is_file());
    }

    /// T-2471 finding 1: what the matrix keeps of a run holds no value of the run's login and no
    /// value after a credential's name, in its texts and its JSON, and is the account's alone.
    #[test]
    fn the_evidence_is_masked_and_private_to_the_account() {
        const HELD: &str = "zq-evidence-held-value-with-no-shape";
        crate::live::pi_kept::hold(HELD);
        let reports = crate::door::made("cf-test-").unwrap();
        let evidence = Evidence::under(reports.path(), "r1").unwrap();
        evidence
            .text(
                "windows/w.txt",
                &format!("screen {HELD} password=\"two words\"\n"),
            )
            .unwrap();
        evidence
            .json(
                "records/a.json",
                &json!([{ "said": format!("it said {HELD}"), "access": "two words", "n": 3 }]),
            )
            .unwrap();
        // The evidence's folder itself, whatever stands below it.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let folder = reports.path().join("r1");
            let mode = std::fs::metadata(&folder).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700, "{}", folder.display());
        }
        for name in ["windows/w.txt", "records/a.json"] {
            let file = reports.path().join("r1").join(name);
            let kept = std::fs::read_to_string(&file).unwrap();
            assert!(
                !kept.contains(HELD) && !kept.contains("two words"),
                "{kept}"
            );
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let mode =
                    |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
                assert_eq!(mode(&file), 0o600, "{}", file.display());
                assert_eq!(mode(file.parent().unwrap()), 0o700);
            }
        }
        let rows: Value = serde_json::from_str(
            &std::fs::read_to_string(reports.path().join("r1/records/a.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(rows[0]["n"], 3, "{rows}");
    }

    /// T-2473: what identifies a run is written as it is, in its manifest and its checks, for a
    /// replay reads it back: a run id, a commit, a case's name, a count. A value of the run's
    /// login is taken out of them all the same, and the free text of a check is masked.
    #[test]
    fn a_runs_identity_is_written_as_it_is_and_its_free_text_is_masked() {
        const HELD: &str = "zq-identity-held-value-with-no-shape";
        crate::live::pi_kept::hold(HELD);
        let reports = crate::door::made("cf-test-").unwrap();
        let evidence = Evidence::under(reports.path(), "r1").unwrap();
        let run = "20261129T145437Z-stand-ins-field-recap-not-typed-55361-49-4744ei";
        let commit = "6cdf6cd6fe8a2abb5eaa3d5b9bb7c82338fe3211";
        let manifest = json!({
            "run": run,
            "replayOf": run,
            "source": { "commit": commit, "changed": false },
            "scenario": { "name": "field-recap-not-typed", "version": 3 },
            "turns": 7,
            "project": HELD,
        });
        evidence.manifest(&manifest).unwrap();
        let read = |name: &str| -> Value {
            serde_json::from_str(
                &std::fs::read_to_string(reports.path().join("r1").join(name)).unwrap(),
            )
            .unwrap()
        };
        let written = read("manifest.json");
        for field in ["run", "replayOf", "source", "scenario", "turns"] {
            assert_eq!(written[field], manifest[field], "{field}");
        }
        assert!(!written["project"].to_string().contains(HELD), "{written}");
        let long = "the-field-recap-case-with-a-long-name-and-a-count-24-of-it";
        evidence
            .checks(
                &[Check::failed(
                    long,
                    long,
                    format!("said password=\"two words\" {HELD}"),
                )],
                &[],
            )
            .unwrap();
        let rows = read("checks.json");
        assert_eq!(rows[0]["who"], long);
        assert_eq!(rows[0]["what"], long);
        let detail = rows[0]["detail"].to_string();
        assert!(
            !detail.contains(HELD) && !detail.contains("two words"),
            "{detail}"
        );
    }

    #[test]
    fn the_evidence_holds_no_token_and_a_ledger_is_copied_whole_while_it_is_held() {
        let folder = crate::door::made("cf-test-").unwrap();
        crate::door::write(folder.path().join("a.json"), "{\"said\":\"hello\"}").unwrap();
        let tokens = ["0123456789abcdef".to_owned(), "short".to_owned()];
        assert!(holds_none(folder.path(), &tokens).ok);
        crate::door::write(
            folder.path().join("b.log"),
            "env CONSENSFLOW_TOKEN=0123456789abcdef",
        )
        .unwrap();
        let found = holds_none(folder.path(), &tokens);
        assert!(
            !found.ok && found.detail.contains("b.log"),
            "{}",
            found.detail
        );
        assert!(
            !holds_none(&folder.path().join("none"), &tokens).ok,
            "a folder with nothing read proves nothing"
        );

        let db = folder.path().join("ledger.db");
        let held = crate::door::database::write(&db).unwrap();
        // Held as the daemon holds its ledger: no reader can join it.
        held.execute_batch("PRAGMA journal_mode=WAL; PRAGMA locking_mode=EXCLUSIVE; CREATE TABLE task(n INTEGER); INSERT INTO task VALUES (1), (2);").unwrap();
        assert!(crate::door::database::write(&db)
            .map(|reader| {
                reader.query_row("SELECT count(*) FROM task", [], |row| row.get::<_, i64>(0))
            })
            .is_ok_and(|counted| counted.is_err()));
        let copy = folder.path().join("copy/ledger.db");
        ledger_snapshot(&db, &copy).unwrap();
        let read: i64 = crate::door::database::write(&copy)
            .unwrap()
            .query_row("SELECT count(*) FROM task", [], |row| row.get(0))
            .unwrap();
        assert_eq!(read, 2);
        drop(held);
        assert_eq!(
            fixture_hashes(&[("a.cjs", "x")])[0]["sha256"],
            "2d711642b726b044"
        );
    }

    #[test]
    fn a_run_id_says_when_and_what_ran() {
        let id = run_id("board0", "smoke");
        assert!(id.contains("-board0-smoke-"), "{id}");
        assert_ne!(run_id("stand-ins", "smoke"), run_id("stand-ins", "smoke"));
        assert!(
            id.starts_with("20") && id.len() > "20261102T231500Z-board0-smoke-".len(),
            "{id}"
        );
    }
}
