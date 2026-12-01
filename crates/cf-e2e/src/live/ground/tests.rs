#![cfg(unix)]

//! The base, the root and the one check (K4 section 4; section 9 row 13, and the folder rules of
//! rows 1, 3 and 5), on folders of the test's own.

use std::io;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use super::*;
use crate::live::pi_said::{NoBase, NotGround, PiSaid};

fn made() -> crate::door::Made {
    crate::door::made("t-ground-").unwrap()
}

fn real(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap()
}

/// A base of a folder the test made.
fn base_of(folder: &Path) -> Base {
    Base::chosen(
        Some(folder),
        &std::env::temp_dir(),
        Path::new("/no-such-home"),
        &Looks::door(),
    )
    .unwrap()
}

/// Row 13: a temp folder below the account's home gives the system's shared place.
#[test]
fn a_temp_folder_below_the_home_gives_the_shared_place() {
    let home = made();
    let temp = home.path().join("Library/Caches/T");
    crate::door::make_dir(&temp).unwrap();
    let base = Base::chosen(None, &temp, home.path(), &Looks::door()).unwrap();
    assert_eq!(base.path(), real(Path::new("/tmp")));
    // A temp folder outside the home is the run's base.
    let outside = made();
    let base = Base::chosen(None, outside.path(), home.path(), &Looks::door()).unwrap();
    assert_eq!(base.path(), real(outside.path()));
}

/// Row 13: a named base in the home is refused.
#[test]
fn a_named_base_in_the_home_is_refused() {
    let home = made();
    assert_eq!(
        Base::chosen(Some(home.path()), home.path(), home.path(), &Looks::door()),
        Err(PiSaid::NoBase {
            why: NoBase::InHome
        })
    );
}

/// Row 13: a base that lets other accounts write, and is no shared folder the system keeps so, is
/// refused before anything is made in it.
#[test]
fn a_base_that_lets_others_write_is_refused() {
    let folder = made();
    let open = folder.path().join("open");
    crate::door::make_dir(&open).unwrap();
    crate::door::set_permissions(&open, std::fs::Permissions::from_mode(0o777)).unwrap();
    assert_eq!(
        Base::chosen(
            Some(&open),
            &std::env::temp_dir(),
            Path::new("/no-such-home"),
            &Looks::door()
        ),
        Err(PiSaid::NoBase {
            why: NoBase::OthersWrite
        })
    );
    // The same with the sticky bit, as the system's shared place is kept, owned by the account.
    crate::door::set_permissions(&open, std::fs::Permissions::from_mode(0o1777)).unwrap();
    assert!(Base::chosen(
        Some(&open),
        &std::env::temp_dir(),
        Path::new("/no-such-home"),
        &Looks::door()
    )
    .is_ok());
}

/// Row 13: a base whose rights cannot be read is refused.
#[test]
fn a_base_whose_rights_cannot_be_read_is_refused() {
    let folder = made();
    let unread = |_: &Path| -> io::Result<(u32, u32)> {
        Err(io::Error::from(io::ErrorKind::PermissionDenied))
    };
    let looks = Looks {
        rights: &unread,
        ..Looks::door()
    };
    assert_eq!(
        Base::chosen(
            Some(folder.path()),
            &std::env::temp_dir(),
            Path::new("/no-home"),
            &looks
        ),
        Err(PiSaid::NoBase {
            why: NoBase::Unreadable
        })
    );
}

/// Row 13: a caller's base reached through a link is refused; the system's own names for its temp
/// folders on a Mac are resolved.
#[test]
fn a_callers_base_reached_through_a_link_is_refused() {
    let folder = made();
    let good = folder.path().join("good");
    crate::door::make_dir(&good).unwrap();
    let link = folder.path().join("link");
    crate::door::symlink(&good, &link).unwrap();
    assert_eq!(
        Base::chosen(
            Some(&link),
            &std::env::temp_dir(),
            Path::new("/no-home"),
            &Looks::door()
        ),
        Err(PiSaid::NoBase { why: NoBase::Link })
    );
    if cfg!(target_os = "macos") {
        let base = Base::chosen(
            Some(Path::new("/tmp")),
            Path::new("/tmp"),
            Path::new("/no-home"),
            &Looks::door(),
        )
        .unwrap();
        assert_eq!(base.path(), Path::new("/private/tmp"));
    }
}

/// Row 13: a root is the account's alone when it is made, and one whose rights are changed after
/// is refused before a login is written.
#[test]
fn a_root_is_the_accounts_alone_and_one_opened_after_is_refused() {
    let folder = made();
    let root = Root::made_in(&base_of(folder.path()), "t-root").unwrap();
    root.check_private(&Looks::door()).unwrap();
    crate::door::set_permissions(root.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        root.check_private(&Looks::door()),
        Err(PiSaid::RootNotPrivate)
    );
}

/// Rule 1: each name of the table, in the base or a folder above it, is found and refuses the
/// root, a broken link among them.
#[test]
fn each_name_of_the_table_above_the_root_is_found() {
    for &name in names() {
        let folder = made();
        let base = folder.path().join("base");
        crate::door::make_dir(&base).unwrap();
        crate::door::write(folder.path().join(name), "").unwrap();
        let said = above_clear(&real(&base), &Looks::door()).unwrap_err();
        // A file system that ignores case finds the first spelling of the table that is there.
        let PiSaid::Above {
            name: found,
            folders,
        } = said
        else {
            panic!("{name}: {said:?}");
        };
        assert!(
            found.eq_ignore_ascii_case(name) && folders == 1,
            "{name}: {found} {folders}"
        );
    }
    let folder = made();
    crate::door::symlink("/no/such/target", folder.path().join(".git")).unwrap();
    assert_eq!(
        above_clear(&real(folder.path()), &Looks::door()),
        Err(PiSaid::Above {
            name: ".git",
            folders: 0
        })
    );
}

/// Rule 1: a lookup that fails for another reason than a plain absence, and a folder that cannot
/// be resolved, are refusals.
#[test]
fn a_lookup_above_that_fails_and_a_folder_that_cannot_be_resolved_are_refusals() {
    let folder = made();
    let denied =
        |_: &Path| -> io::Result<Found> { Err(io::Error::from(io::ErrorKind::PermissionDenied)) };
    let looks = Looks {
        lstat: &denied,
        ..Looks::door()
    };
    assert_eq!(
        above_clear(&real(folder.path()), &looks),
        Err(PiSaid::AboveUnreadable { folders: 0 })
    );
    let lost = |_: &Path| -> io::Result<PathBuf> { Err(io::Error::other("gone")) };
    let looks = Looks {
        canonical: &lost,
        ..Looks::door()
    };
    assert_eq!(
        above_clear(&real(folder.path()), &looks),
        Err(PiSaid::AboveUnreadable { folders: 0 })
    );
}

/// Rule 1: a clear base has nothing of the table above it.
#[test]
fn a_clear_base_is_clear() {
    let folder = made();
    above_clear(&real(folder.path()), &Looks::door()).unwrap();
}

/// Rule 2: the folder a Pi process is given is a real folder of the root's, no link, there,
/// spelled as it resolves, and inside the root; a root that is not the folder made is refused.
#[test]
fn a_ground_is_a_real_folder_of_the_root_and_nothing_else_is() {
    let folder = made();
    let root = Root::made_in(&base_of(folder.path()), "t-root").unwrap();
    let ground = root.folder("ground").unwrap();
    root.ground(&ground).unwrap();
    let not = |why| Err(PiSaid::NotGround { why });
    let looks = Looks::door();
    let link = root.path().join("link");
    crate::door::symlink(&ground, &link).unwrap();
    assert_eq!(
        root.ground_with(&link, &looks).map(drop),
        not(NotGround::Link)
    );
    assert_eq!(
        root.ground_with(&ground.join("missing"), &looks).map(drop),
        not(NotGround::Missing)
    );
    crate::door::write(root.path().join("a-file"), "").unwrap();
    assert_eq!(
        root.ground_with(&root.path().join("a-file"), &looks)
            .map(drop),
        not(NotGround::NotFolder)
    );
    assert_eq!(
        root.ground_with(&link.join("."), &looks).map(drop),
        not(NotGround::Spelled)
    );
    let outside = made();
    assert_eq!(
        root.ground_with(&real(outside.path()), &looks).map(drop),
        not(NotGround::Outside)
    );
    let moved = Root::at(root.path(), Identity(0, 0));
    assert_eq!(
        moved.ground_with(&ground, &looks).map(drop),
        not(NotGround::RootChanged)
    );
}

/// Rule 3: a `.git` between a window's folder and the root is a real folder with no `commondir`,
/// never a file or a link.
#[test]
fn a_git_between_the_folder_and_the_root_is_a_real_folder_with_no_commondir() {
    let folder = made();
    let root = Root::made_in(&base_of(folder.path()), "t-root").unwrap();
    let project = root.folder("ground/project/sub").unwrap();
    let git = root.path().join("ground/project/.git");
    let looks = Looks::door();
    let not = |why| Err(PiSaid::NotGround { why });
    crate::door::make_dir(&git).unwrap();
    root.ground_with(&project, &looks).unwrap();
    crate::door::write(git.join("commondir"), "../../elsewhere").unwrap();
    assert_eq!(
        root.ground_with(&project, &looks).map(drop),
        not(NotGround::GitCommondir)
    );
    crate::door::remove(git.join("commondir")).unwrap();
    crate::door::remove(&git).unwrap();
    crate::door::write(&git, "gitdir: /elsewhere").unwrap();
    assert_eq!(
        root.ground_with(&project, &looks).map(drop),
        not(NotGround::GitFile)
    );
    crate::door::remove(&git).unwrap();
    crate::door::symlink(folder.path(), &git).unwrap();
    assert_eq!(
        root.ground_with(&project, &looks).map(drop),
        not(NotGround::GitLink)
    );
}

/// The one table: every name of `reads.json` is looked for, Node's and the other harnesses'
/// among them.
#[test]
fn the_table_is_reads_json_whole() {
    let listed = names();
    for name in [
        "AGENTS.override.md",
        "AGENTS.md",
        "AGENTS.MD",
        "CLAUDE.md",
        "CLAUDE.MD",
        ".agents",
        ".pi",
        ".git",
        "node_modules",
        "package.json",
        "CLAUDE.local.md",
        ".claude",
        ".codex",
        ".devin",
        ".cognition",
        ".muse",
    ] {
        assert!(listed.contains(&name), "{name} is not looked for");
    }
}

/// A contributor whose temp folder is inside their home meets one of these refusals: each says to
/// set TMPDIR outside it.
#[test]
fn a_refusal_of_what_is_above_the_base_says_to_set_tmpdir_outside_the_home() {
    for refusal in [
        PiSaid::AboveUnreadable { folders: 5 },
        PiSaid::Above {
            name: ".claude",
            folders: 5,
        },
    ] {
        let said = refusal.to_string();
        assert!(
            said.ends_with(
                ". If your temp folder is inside your home, set TMPDIR to one outside it"
            ),
            "{said}"
        );
    }
}
