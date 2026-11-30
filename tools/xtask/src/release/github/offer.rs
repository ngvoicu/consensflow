//! The run of the Feeds workflow that offers a published release: main's publisher, on the
//! commit CI passed, moves the new feeds; the tag's never does.

use super::super::{short, Error, Release, REPOSITORY};
use super::runs::{HeadOf, Left, Watched, FEEDS};

impl Release<'_> {
    /// A run of `feeds.yml` with `operation=offer` and `tag=v<version>`, asked for on main and
    /// watched to its end: its run must be of `main`, the commit of upstream's main the caller
    /// recorded and CI passed. A run is asked for on a branch's head, so a main that moves on
    /// before GitHub takes it is told from a run that is only late, and refused at once with the
    /// run of the new head. The run, once it ends green; what is said otherwise is `Left::Offer`'s.
    pub(in crate::release) fn feeds_run(
        &mut self,
        main: &str,
        version: &str,
    ) -> Result<u64, Error> {
        let left = Left::Offer(version);
        let before = self.newest_run(FEEDS, Some(main), Some("workflow_dispatch"))?;
        let newest_before = self.newest_run(FEEDS, None, Some("workflow_dispatch"))?;
        let tag = format!("tag=v{version}");
        self.gh(&[
            "workflow",
            "run",
            FEEDS,
            "--repo",
            REPOSITORY,
            "--ref",
            "main",
            "-f",
            "operation=offer",
            "-f",
            &tag,
            // The workflow's default is a dry run: a release's offer is the real one.
            "-f",
            "dry_run=false",
        ])?;
        self.say(&format!(
            "feeds: a run of {FEEDS} asked for on main at {}, to offer v{version}",
            short(main)
        ));
        self.watch(&Watched {
            label: "feeds",
            workflow: FEEDS,
            commit: main,
            event: Some("workflow_dispatch"),
            before,
            left,
            head: Some(HeadOf {
                branch: "main",
                newest_before,
            }),
        })
    }
}
