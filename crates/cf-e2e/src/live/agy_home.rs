//! Where the live kit keeps the test home agy is signed in on (T-1861). agy keeps its login in
//! the OS keyring, so a run's throwaway `HOME` finds none: a person signs in once to a kept
//! home, and runs of the kit give agy that home. It lives outside every `.runs` folder, which a
//! landing deletes. This is the one place that names it; nothing else spells the path.

use std::path::{Path, PathBuf};

/// The folder of the kept homes, beside the trees, under the person's `consensflow-trees`.
pub const KEPT_HOMES: &str = ".kit-homes";

/// The kept home the kit's runs copy agy's login from: `CF_AGY_HOME` where it is set, else the
/// Mac's under the `consensflow-trees` folder of `user`'s home.
pub fn kept(user: &Path) -> PathBuf {
    crate::process::own_var("CF_AGY_HOME")
        .filter(|path| !path.is_empty())
        .map_or_else(
            || {
                mac(&user
                    .join("Projects")
                    .join("ngvoicu")
                    .join("consensflow-trees"))
            },
            PathBuf::from,
        )
}

/// The Mac's kept home for agy, under `trees`.
pub fn mac(trees: &Path) -> PathBuf {
    trees.join(KEPT_HOMES).join("agy-mac")
}

/// The Windows kept home for agy, in the profile of the machine's user (`profile`, as
/// `%USERPROFILE%`): a folder of test files only, apart from the person's own `%USERPROFILE%`.
pub fn windows(profile: &str) -> String {
    format!(r"{profile}\consensflow-kit-homes\agy-win")
}

/// What the person types in Terminal on the Mac to sign agy in on `home`: Google OAuth, then `/exit`.
pub fn mac_sign_in(home: &Path) -> String {
    format!("HOME='{}' agy", home.display())
}

/// What the person types in PowerShell on Windows to sign agy in on `home`.
pub fn windows_sign_in(home: &str) -> String {
    format!(
        "New-Item -ItemType Directory -Force '{home}' | Out-Null; $env:USERPROFILE='{home}'; $env:HOME='{home}'; agy"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kept_homes_are_outside_every_runs_folder_and_the_commands_name_them() {
        let home = mac(Path::new("/t/consensflow-trees"));
        assert_eq!(home, Path::new("/t/consensflow-trees/.kit-homes/agy-mac"));
        assert!(!home.to_string_lossy().contains(".runs"));
        assert_eq!(
            mac_sign_in(&home).replace('\\', "/"),
            "HOME='/t/consensflow-trees/.kit-homes/agy-mac' agy"
        );
        let win = windows(r"C:\Users\AGV");
        assert_eq!(win, r"C:\Users\AGV\consensflow-kit-homes\agy-win");
        assert!(windows_sign_in(&win).ends_with("; agy"));
        assert!(windows_sign_in(&win).contains(&win));
    }
}
