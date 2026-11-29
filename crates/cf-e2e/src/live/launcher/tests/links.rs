// The tests for the machines that install by links: the Unix ones. The portable ones, a launcher that
// is a file as Windows installs it, are in the parent.

use crate::door::symlink;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use super::*;
use crate::live::machine::Installed;

impl OwnerHome {
    /// An executable file at `below`.
    fn executable(&self, below: &str, text: &str) {
        self.write(below, text);
        crate::door::set_permissions(self.path(below), fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// A link at `below` to `to`, over one that is there, as an installer makes it.
    fn link(&self, below: &str, to: &Path) {
        let at = self.path(below);
        crate::door::make_dir(at.parent().unwrap()).unwrap();
        let staged = at.with_extension("staged");
        symlink(to, &staged).unwrap();
        crate::door::rename(&staged, &at).unwrap();
    }

    /// Claude Code as its native installer leaves it.
    fn claude(&self) -> PathBuf {
        self.write(".local/share/claude/versions/2.1.316", "claude 2.1.316");
        self.link(
            ".local/bin/claude",
            &self.path(".local/share/claude/versions/2.1.316"),
        );
        self.path(".local/bin/claude")
    }
}

/// What the probe says, asked again where a script just written was refused as a file still open
/// for writing (a program another test started held it, for a moment, in a child).
fn version_of(install: &Installed) -> String {
    for _ in 0..20 {
        let said = install.version();
        if !said.starts_with("unknown") {
            return said;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    install.version()
}

#[test]
fn a_version_probe_is_run_with_the_switches_of_its_harness() {
    // The probe runs the owner's launcher with the owner's environment: Muse's, run with
    // `--version`, ran its hourly check (T-1082), which may rewrite itself.
    let home = OwnerHome::new();
    home.executable(
        ".local/bin/muse",
        "#!/bin/sh\necho \"muse-update-off-${MUSE_NO_AUTO_UPDATE:-unset}\"\n",
    );
    home.executable(
        ".local/bin/claude",
        "#!/bin/sh\necho \"claude-${DISABLE_AUTOUPDATER:-unset}-${DISABLE_UPDATES:-unset}\"\n",
    );
    // Muse is not started for its version at all: the file beside its launcher says it
    // (T-1997 finding 4).
    home.executable(".local/bin/.muse-version", "1.4.25\n");
    let muse = Installed::at(Harness::Muse, home.path(".local/bin/muse"), home.0.path());
    assert_eq!(version_of(&muse), "1.4.25");
    let claude = Installed::at(
        Harness::Claude,
        home.path(".local/bin/claude"),
        home.0.path(),
    );
    assert_eq!(version_of(&claude), "claude-1-1");
}

#[test]
fn a_launcher_that_is_left_alone_is_no_change_and_the_summary_names_it_and_its_hash() {
    let home = OwnerHome::new();
    let command = home.claude();
    let watch = Watch::of(Harness::Claude, &command, home.0.path());
    let seen = watch.look();
    assert!(seen
        .changes_to(
            &watch.look(),
            &crate::door::source::Source::from(home.0.path())
        )
        .is_empty());
    let summary = seen.summary(&crate::door::source::Source::from(home.0.path()));
    assert!(summary.starts_with("~/.local/bin/claude "), "{summary}");
    assert_eq!(
        summary.matches("~/.local/bin/claude ").count(),
        1,
        "{summary}"
    );
}

#[test]
fn a_link_taken_to_a_copy_of_the_same_binary_is_a_change_whatever_the_bytes_say() {
    let home = OwnerHome::new();
    let command = home.claude();
    let was = fs::read_link(&command).unwrap();
    let elsewhere = home.path("rig/claude/versions/2.1.316");
    crate::door::make_dir(elsewhere.parent().unwrap()).unwrap();
    crate::door::copy_keeping_mode(&was, &elsewhere).unwrap();
    let found = changes(
        &Watch::of(Harness::Claude, &command, home.0.path()),
        &home,
        || home.link(".local/bin/claude", &elsewhere),
    );
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].starts_with("~/.local/bin/claude now points at "),
        "{found:?}"
    );
    assert!(
        found[0].contains(&format!("ln -sfn {} ~/.local/bin/claude", was.display())),
        "{found:?}"
    );
}

#[test]
fn a_binary_replaced_in_place_is_a_change_though_the_link_is_the_same() {
    let home = OwnerHome::new();
    let command = home.claude();
    let found = changes(
        &Watch::of(Harness::Claude, &command, home.0.path()),
        &home,
        || home.write(".local/share/claude/versions/2.1.316", "claude 2.1.317"),
    );
    assert_eq!(
        found,
        ["~/.local/share/claude/versions/2.1.316 is not as it was"]
    );
}

#[test]
fn a_launcher_that_dangles_that_is_gone_or_that_became_a_file_is_named_for_what_it_became() {
    let home = OwnerHome::new();
    let command = home.claude();
    let watch = Watch::of(Harness::Claude, &command, home.0.path());
    // The run's folder was removed when it ended (T-1068): the link reads what it read, and
    // ends nowhere.
    let found = changes(&watch, &home, || {
        crate::door::remove(home.path(".local/share/claude/versions/2.1.316")).unwrap();
    });
    assert!(
        found
            .iter()
            .any(|said| said.contains("now ends at nothing (it dangles)")),
        "{found:?}"
    );
    // Gone; made; a link for a file.
    let found = changes(&watch, &home, || {
        crate::door::remove(home.path(".local/bin/claude")).unwrap();
    });
    assert!(
        found
            .iter()
            .any(|said| said == "~/.local/bin/claude is gone"),
        "{found:?}"
    );
    let found = changes(&watch, &home, || {
        home.write(".local/bin/claude", "a file");
    });
    assert!(
        found
            .iter()
            .any(|said| said.contains("~/.local/bin/claude was made")),
        "{found:?}"
    );
    let watch = Watch::of(Harness::Claude, &command, home.0.path());
    let nowhere = home.path("nowhere");
    let found = changes(&watch, &home, || {
        home.link(".local/bin/claude", &nowhere);
    });
    assert!(
        found.iter().any(|said| said.contains(&format!(
            "is a link to {} now, and was a file",
            nowhere.display()
        ))),
        "{found:?}"
    );
    // And a link that became a file says the link it was.
    let home = OwnerHome::new();
    let command = home.claude();
    let was = fs::read_link(&command).unwrap();
    let found = changes(
        &Watch::of(Harness::Claude, &command, home.0.path()),
        &home,
        || {
            crate::door::remove(home.path(".local/bin/claude")).unwrap();
            home.write(".local/bin/claude", "a file");
        },
    );
    assert!(
        found.iter().any(|said| said.contains(&format!(
            "is a file now, and was a link to {}; put the link back with `ln -sfn {} ~/.local/bin/claude`",
            was.display(),
            was.display()
        ))),
        "{found:?}"
    );
}

#[test]
fn a_version_installed_among_the_owners_is_named() {
    let home = OwnerHome::new();
    let command = home.claude();
    let found = changes(
        &Watch::of(Harness::Claude, &command, home.0.path()),
        &home,
        || home.write(".local/share/claude/versions/2.1.317", "newer"),
    );
    assert_eq!(found, ["~/.local/share/claude/versions gained 2.1.317"]);
}

#[test]
fn devin_is_watched_through_its_current_link_and_its_versions() {
    let home = OwnerHome::new();
    home.write(
        ".local/share/devin/cli/_versions/3000.11.1/bin/devin",
        "devin",
    );
    home.link(
        ".local/share/devin/cli/_versions/current",
        Path::new("3000.11.1"),
    );
    home.link(
        ".local/bin/devin",
        &home.path(".local/share/devin/cli/_versions/current/bin/devin"),
    );
    let command = home.path(".local/bin/devin");
    let found = changes(
        &Watch::of(Harness::Devin, &command, home.0.path()),
        &home,
        || {
            home.write(
                ".local/share/devin/cli/_versions/3000.11.2/bin/devin",
                "devin2",
            );
            home.link(
                ".local/share/devin/cli/_versions/current",
                Path::new("3000.11.2"),
            );
        },
    );
    assert!(
        found
            .iter()
            .any(|said| said.starts_with("~/.local/bin/devin now ends at ")),
        "{found:?}"
    );
    assert!(
        found
            .iter()
            .any(|said| said == "~/.local/share/devin/cli/_versions gained 3000.11.2"),
        "{found:?}"
    );
}

#[test]
fn muses_launcher_binaries_and_version_line_are_watched_beside_it() {
    let home = OwnerHome::new();
    home.write(".local/bin/muse", "#!/bin/sh\n# the launcher\n");
    home.write(".local/bin/muse-bin-1.4.14-R1", "binary");
    home.write(".local/bin/.muse-version", "1.4.14-R1\n");
    home.write(".local/bin/.muse-update-checked-at", "1793577896\n");
    let command = home.path(".local/bin/muse");
    let watch = Watch::of(Harness::Muse, &command, home.0.path());
    // The hourly stamp is what a launcher run without the switch writes; it is no damage
    // (the switch keeps it from being written), and an owner's own Muse writes it too.
    let found = changes(&watch, &home, || {
        home.write(".local/bin/.muse-update-checked-at", "1793581496\n");
    });
    assert!(found.is_empty(), "{found:?}");
    let found = changes(&watch, &home, || {
        home.write(".local/bin/muse-bin-1.4.15-R2", "newer binary");
        home.write(".local/bin/.muse-version", "1.4.15-R2\n");
        home.write(".local/bin/muse", "#!/bin/sh\n# the launcher, updated\n");
    });
    assert!(
        found
            .iter()
            .any(|said| said == "~/.local/bin gained muse-bin-1.4.15-R2"),
        "{found:?}"
    );
    assert!(
        found
            .iter()
            .any(|said| said == "~/.local/bin/.muse-version is not as it was"),
        "{found:?}"
    );
    assert!(
        found
            .iter()
            .any(|said| said == "~/.local/bin/muse is not as it was"),
        "{found:?}"
    );
}

#[test]
fn codex_is_watched_where_the_kit_runs_it_and_nowhere_in_a_home_that_is_its_own_folder() {
    let home = OwnerHome::new();
    let watch = Watch::of(
        Harness::Codex,
        Path::new("/opt/homebrew/bin/codex"),
        home.0.path(),
    );
    assert_eq!(
        watch.launchers,
        [crate::door::source::Source::from(PathBuf::from(
            "/opt/homebrew/bin/codex"
        ))]
    );
    assert!(watch.folders.is_empty() && watch.files.is_empty());
}

/// T-2462 finding 15, the check's probe q1 on a decoy home: the kit never starts the machine's Pi
/// launcher, so a rig that seats Pi looks at the owner's `~/.local/bin/pi` as a link and at
/// nothing it ends at, which the installer keeps inside `~/.pi`.
#[test]
fn a_pi_seats_guard_looks_at_the_owners_launcher_as_a_link_and_at_nothing_it_ends_at() {
    let home = OwnerHome::new();
    let end = ".pi/install/current/bin/pi-launcher.sh";
    home.write(end, "#!/bin/sh\n# the decoy's managed launcher\n");
    home.link(".local/bin/pi", &home.path(end));
    home.write("run-root/bin/pi", "#!/bin/sh\nexit 0\n");
    let watch = Watch::of(Harness::Pi, &home.path("run-root/bin/pi"), home.0.path());
    // The run's own command is watched as a launcher; the machine's only as a link.
    assert_eq!(
        watch.launchers,
        [crate::door::source::Source::from(
            home.path("run-root/bin/pi")
        )]
    );
    let seen = watch.look();
    let said = format!("{seen:?}");
    assert!(
        !said.contains("pi-launcher"),
        "the end of the link was looked at: {said}"
    );
    // What it ends at changes, or the folder of Pi's is gone: neither is looked at.
    home.write(end, "#!/bin/sh\n# another launcher\n");
    let source = crate::door::source::Source::from(home.0.path());
    let found = seen.changes_to(&watch.look(), &source);
    assert!(found.is_empty(), "{found:?}");
    crate::door::rename(home.path(".pi"), home.path("moved")).unwrap();
    let found = seen.changes_to(&watch.look(), &source);
    assert!(found.is_empty(), "{found:?}");
    // The link itself re-pointed (an installer's `ln -sfn`), or gone, is a change.
    home.link(".local/bin/pi", &home.path("elsewhere/pi"));
    let found = seen.changes_to(&watch.look(), &source);
    assert_eq!(
        found,
        ["~/.local/bin/pi is not the link it was (looked at as a link alone, never followed)"]
    );
    crate::door::rename(home.path(".local/bin/pi"), home.path("taken")).unwrap();
    let found = seen.changes_to(&watch.look(), &source);
    assert_eq!(found, ["~/.local/bin/pi is gone"]);
    let summary = seen.summary(&source);
    assert!(
        summary.contains("~/.local/bin/pi (as a link, never followed)"),
        "{summary}"
    );
}

#[test]
fn the_guard_fails_what_ends_with_the_way_back_and_is_silent_before_it_looked() {
    let home = OwnerHome::new();
    let command = home.claude();
    let guard = Guard::new(Harness::Claude, &command, home.0.path());
    // A guard that was never asked for its variables looked at nothing, and has nothing to say.
    guard.finish().unwrap();
    assert!(guard.vars().unwrap().is_empty());
    let was = fs::read_link(&command).unwrap();
    let gone = home.path("gone/claude");
    home.link(".local/bin/claude", &gone);
    // The first look is the one that holds: asked again, it is not taken again.
    assert!(guard.vars().unwrap().is_empty());
    let failed = guard.finish().unwrap_err().to_string();
    assert!(
        failed.contains("THE RUN CHANGED THE OWNER'S CLAUDE LAUNCHER"),
        "{failed}"
    );
    assert!(
        failed.contains(&format!("ln -sfn {} ~/.local/bin/claude", was.display())),
        "{failed}"
    );
    // The way back is not taken by the kit.
    assert_eq!(fs::read_link(&command).unwrap(), gone);
}

#[test]
fn a_launcher_made_by_a_guard_that_saw_none_is_named_made() {
    let home = OwnerHome::new();
    let command = home.path(".local/bin/claude");
    let guard = Guard::new(Harness::Claude, &command, home.0.path());
    guard.vars().unwrap();
    home.claude();
    let failed = guard.finish().unwrap_err().to_string();
    assert!(failed.contains("~/.local/bin/claude was made"), "{failed}");
    assert!(
        failed.contains("~/.local/share/claude/versions was made"),
        "{failed}"
    );
}

/// T-2471 finding 4: a launcher the guard cannot look at is never "not installed": the guard
/// fails, with the words. A folder on the way that denies traversal refuses the lookup.
#[test]
fn a_launcher_that_cannot_be_looked_at_fails_the_guard() {
    for harness in [Harness::Pi, Harness::Claude] {
        let home = OwnerHome::new();
        let program = harness.name();
        home.write(&format!(".local/bin/{program}"), "#!/bin/sh\n");
        home.write("run/bin/x", "#!/bin/sh\n");
        let guard = Guard::new(harness, &home.path("run/bin/x"), home.0.path());
        let bin = home.path(".local/bin");
        let mode = |mode: u32| {
            crate::door::set_permissions(&bin, fs::Permissions::from_mode(mode)).unwrap();
        };
        mode(0o000);
        guard.vars().unwrap();
        let ended = guard.finish();
        mode(0o755);
        let said = ended.expect_err("a launcher not seen").to_string();
        assert!(
            said.contains(&format!("~/.local/bin/{program} could not be looked at")),
            "{said}"
        );
    }
}

/// T-2471 finding 5: the guard's end look never follows the run's launcher. Replaced by a link to
/// the owner's launcher, which ends in their Pi folder, it is a change said as one, and nothing it
/// leads to is looked at or read.
#[test]
fn a_run_launcher_replaced_by_a_link_is_a_change_that_is_not_followed() {
    let home = OwnerHome::new();
    let owners = ".pi/install/current/bin/pi-launcher.sh";
    home.write(owners, "#!/bin/sh\n# the owner's managed launcher\n");
    home.write("run-root/bin/pi", "#!/bin/sh\nexit 0\n");
    let watch = Watch::of(Harness::Pi, &home.path("run-root/bin/pi"), home.0.path());
    let before = watch.look();
    // The run's own command is watched: a launcher written again is a change.
    home.write("run-root/bin/pi", "#!/bin/sh\nexit 1\n");
    let source = crate::door::source::Source::from(home.0.path());
    assert_eq!(
        before.changes_to(&watch.look(), &source),
        ["~/run-root/bin/pi is not as it was"]
    );
    home.write("run-root/bin/pi", "#!/bin/sh\nexit 0\n");
    crate::door::rename(home.path("run-root/bin/pi"), home.path("taken")).unwrap();
    home.link("run-root/bin/pi", &home.path(owners));
    let after = watch.look();
    let said = format!("{after:?}");
    assert!(
        !said.contains("ends_at: Some") && !said.contains("hash"),
        "followed: {said}"
    );
    let found = before.changes_to(&after, &source);
    assert_eq!(
        found,
        ["~/run-root/bin/pi is a link now, and was a file (the kit does not follow it)"]
    );
}

/// T-2473: a launcher that is no regular file is never opened, which a FIFO would keep waiting
/// for a writer: it is a change, said by its type.
#[test]
fn a_launcher_replaced_by_a_fifo_is_a_change_that_is_never_opened() {
    let home = OwnerHome::new();
    let command = home.claude();
    let watch = Watch::of(Harness::Claude, &command, home.0.path());
    let before = watch.look();
    crate::door::rename(home.path(".local/bin/claude"), home.path("taken")).unwrap();
    nix::unistd::mkfifo(
        &home.path(".local/bin/claude"),
        nix::sys::stat::Mode::S_IRUSR | nix::sys::stat::Mode::S_IWUSR,
    )
    .unwrap();
    let source = crate::door::source::Source::from(home.0.path());
    let (said, answer) = std::sync::mpsc::channel();
    let looking = std::thread::spawn(move || {
        let _ = said.send(before.changes_to(&watch.look(), &source));
    });
    let found = answer
        .recv_timeout(std::time::Duration::from_secs(20))
        .expect("the look waits on the FIFO");
    looking.join().unwrap();
    assert!(
        found
            .iter()
            .any(|said| said == "~/.local/bin/claude is a FIFO now, which is never opened"),
        "{found:?}"
    );
}
