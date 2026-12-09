//! Whether a program has a folder as its own: on Windows, a program whose working folder it is
//! holds it open with read access, and a removal of it fails midway (T-1808). Asked before a
//! copy is removed (leads step 24a), by opening the folder to list it with no sharing, then
//! closing it at once. Nothing is made, nothing is followed, nothing is deleted.

use std::path::Path;

/// What the probe found of a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unshared {
    /// Nothing holds it: it opened with no sharing.
    Free,
    /// A program holds it (`ERROR_SHARING_VIOLATION`, and only it).
    Held,
    /// It could not be opened, for another reason than a holder: the system's code.
    Unread(i32),
}

/// Opens `folder` to list it, sharing nothing, and closes it: [`Unshared::Held`] where the
/// system refuses the open as shared with another, [`Unshared::Unread`] for any other refusal.
/// Off Windows it answers [`Unshared::Free`] and opens nothing.
pub fn unshared(folder: &Path) -> Unshared {
    #[cfg(windows)]
    {
        windows::unshared(folder)
    }
    #[cfg(not(windows))]
    {
        let _ = folder;
        Unshared::Free
    }
}

#[cfg(windows)]
mod windows {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::Path;

    use windows_sys::Win32::Foundation::ERROR_SHARING_VIOLATION;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY,
    };

    use super::Unshared;

    /// The access the probe asks. With none asked the system checks no sharing, and the probe
    /// would pass whatever holds the folder (T-1960).
    pub(super) const ACCESS: u32 = FILE_LIST_DIRECTORY;

    pub(super) fn unshared(folder: &Path) -> Unshared {
        // A folder opens only with backup semantics; a junction opens as itself. Never
        // delete-on-close, and the open makes nothing: `OPEN_EXISTING` is std's for a read.
        let opened = OpenOptions::new()
            .access_mode(ACCESS)
            .share_mode(0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(folder);
        match opened {
            Ok(handle) => {
                drop(handle);
                Unshared::Free
            }
            Err(cause) => match cause.raw_os_error() {
                Some(code) if code == ERROR_SHARING_VIOLATION as i32 => Unshared::Held,
                Some(code) => Unshared::Unread(code),
                None => Unshared::Unread(-1),
            },
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_probe_asks_to_list_the_folder() {
            assert_eq!(ACCESS, FILE_LIST_DIRECTORY);
            assert_ne!(ACCESS, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_nothing_holds_is_free_and_one_not_there_is_unread_or_free_off_windows() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(unshared(dir.path()), Unshared::Free);
        let missing = unshared(&dir.path().join("missing"));
        if cfg!(windows) {
            assert!(
                matches!(missing, Unshared::Unread(code) if code != 32),
                "{missing:?}"
            );
        } else {
            assert_eq!(missing, Unshared::Free);
        }
    }

    /// A handle that shares reading and writing, as a program's working folder's does, holds
    /// the folder: the probe, which shares nothing, is refused with error 32.
    #[cfg(windows)]
    #[test]
    fn a_folder_another_handle_has_open_is_held() {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE,
        };
        let dir = tempfile::tempdir().unwrap();
        let held = std::fs::OpenOptions::new()
            .access_mode(FILE_TRAVERSE)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(dir.path())
            .unwrap();
        assert_eq!(unshared(dir.path()), Unshared::Held);
        drop(held);
        assert_eq!(unshared(dir.path()), Unshared::Free);
    }

    /// A program whose working folder it is holds it.
    #[cfg(windows)]
    #[test]
    #[allow(clippy::disallowed_methods)] // The test starts what holds the folder, and ends it.
    fn a_folder_a_program_works_in_is_held() {
        let dir = tempfile::tempdir().unwrap();
        let mut child = std::process::Command::new("cmd")
            .args(["/c", "ping -n 30 127.0.0.1 >NUL"])
            .current_dir(dir.path())
            .spawn()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(500));
        let seen = unshared(dir.path());
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(seen, Unshared::Held);
    }
}
