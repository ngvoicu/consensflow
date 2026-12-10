//! The folder every window of a project opens in: the project's own.

use std::path::PathBuf;

use cf_ledger::ProjectView;

/// The folder a window of `project` works in where it has no copy: the project's, as the
/// system names it, its links resolved (a Mac's `/var/folders/…` is `/private/var/folders/…`,
/// and `/tmp` is `/private/tmp`). ConsensFlow's folder for a window is so the folder its harness
/// has: a window's program is given its folder only as its working folder, which the system
/// resolves (no `PWD` reaches it), so every harness already saw, and wrote in its records, the
/// real path (T-783, T-1036). The launch is prepared for that folder too. It changes nothing a
/// harness sees, and fixes no screen of Devin's (T-724's finding 1, T-1038). On Windows a folder
/// is as the project names it, its real path being a verbatim one programs do not take
/// (`cf_base::file::real_path`).
pub fn project_folder(project: &ProjectView) -> PathBuf {
    cf_base::file::real_path(std::path::Path::new(&project.directory))
}
