//! What the candidate's own publisher writes for its tag. CI at the exact commit a release
//! is made from runs that commit's `cf-publish release describe` and keeps what it prints as
//! the artifact `publisher-plan.json`. The release commands read it before anything is pushed
//! and hold it to the one versioned release and no feed and no branch: the code a tag runs
//! writes its release, and only main's publisher moves a feed. A commit whose publisher is from
//! before the update feeds' publication keeps no such answer, or another, and is refused; so is
//! a backport that carries the new manifest on the old publisher.

use std::fs;
use std::path::Path;

use serde_json::{json, Value};

use super::super::{refused, short, Error, Release, REPOSITORY};
use super::runs::Left;

/// The artifact CI keeps, and the file it holds.
pub(in crate::release) const PLAN: &str = "publisher-plan.json";

impl Release<'_> {
    /// Holds the publisher at `commit` to writing the versioned release of `version` alone, by
    /// the `publisher-plan.json` CI's run `run` (which passed the commit) kept of it. Any other
    /// answer, or none, is refused, saying the commit carries a publisher from before this work,
    /// then what `left` says to do.
    pub(in crate::release) fn plan_holds(
        &mut self,
        commit: &str,
        run: u64,
        version: &str,
        left: Left,
    ) -> Result<(), Error> {
        let before = format!(
            "{} carries a publisher from before the update feeds' publication",
            short(commit)
        );
        let listing = self.gh(&[
            "api",
            &format!("repos/{REPOSITORY}/actions/runs/{run}/artifacts?per_page=100"),
        ])?;
        let document: Value = serde_json::from_str(&listing).map_err(|cause| Error::Answer {
            what: format!("the artifacts of run {run}"),
            said: cause.to_string(),
        })?;
        let kept = document
            .get("artifacts")
            .and_then(Value::as_array)
            .and_then(|artifacts| {
                artifacts
                    .iter()
                    .find(|artifact| artifact.get("name").and_then(Value::as_str) == Some(PLAN))
            })
            .cloned();
        let Some(artifact) = kept else {
            return Err(refused(format!(
                "{before}: CI's run {run} of it keeps no {PLAN}, what its own publisher says its tag \
                 writes (`cf-publish release describe`), so its tag could write feeds; a release is \
                 made from a commit whose publisher writes its versioned release alone; {}",
                left.then(None)
            )));
        };
        if artifact.get("expired").and_then(Value::as_bool) == Some(true) {
            return Err(refused(format!(
                "the {PLAN} CI's run {run} kept of {} has expired: rerun that run, `gh run rerun {run} \
                 --repo {REPOSITORY}`, which keeps a new one, and run the command again; {}",
                short(commit),
                left.then(None)
            )));
        }
        let folder = self
            .root
            .join("app")
            .join("src-tauri")
            .join("target")
            .join("plan");
        let into = folder.join(run.to_string());
        // One a run that died left is taken away first.
        let _ = fs::remove_dir_all(&into);
        fs::create_dir_all(&into).map_err(|source| Error::File {
            action: "make",
            path: into.clone(),
            source,
        })?;
        let read = self.plan_of_run(run, &into);
        let _ = fs::remove_dir_all(&into);
        // The folder that held it, once nothing else is in it.
        let _ = fs::remove_dir(&folder);
        let problems = plan_problems(&read?, version);
        if problems.is_empty() {
            self.say(&format!(
                "plan: CI's run {run} of {} keeps {PLAN}: its publisher writes v{version} and no feed",
                short(commit)
            ));
            return Ok(());
        }
        Err(refused(format!(
            "{before}: the {PLAN} CI's run {run} kept of it does not list v{version} alone and no feed \
             and no branch:\n- {}\na release is made from a commit whose publisher writes its versioned \
             release alone; {}",
            problems.join("\n- "),
            left.then(None)
        )))
    }

    /// The plan CI's run `run` kept, downloaded into `folder`: what it says, or `null` where it
    /// is not JSON.
    fn plan_of_run(&mut self, run: u64, folder: &Path) -> Result<Value, Error> {
        let id = run.to_string();
        let into = folder.to_string_lossy().into_owned();
        self.gh(&[
            "run", "download", &id, "--repo", REPOSITORY, "--name", PLAN, "--dir", &into,
        ])?;
        let path = folder.join(PLAN);
        let text = fs::read_to_string(&path).map_err(|source| Error::File {
            action: "read",
            path,
            source,
        })?;
        Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
    }
}

/// What is wrong with `plan` (a `publisher-plan.json`) for the tag of `version`: every way it
/// is not the one versioned release `v<version>`, with no feed and no branch.
pub(in crate::release) fn plan_problems(plan: &Value, version: &str) -> Vec<String> {
    let Some(plan) = plan.as_object() else {
        return vec!["it is not a JSON object".to_owned()];
    };
    let mut problems = Vec::new();
    let wanted = json!([format!("v{version}")]);
    match plan.get("releases") {
        Some(releases) if *releases == wanted => {}
        Some(releases) => problems.push(format!("it writes the releases {releases}, not {wanted}")),
        None => problems.push("it names no release it writes".to_owned()),
    }
    for kind in ["feeds", "branches"] {
        match plan.get(kind) {
            Some(Value::Array(listed)) if listed.is_empty() => {}
            Some(listed) => problems.push(format!(
                "it writes the {kind} {listed}, and a tag's publisher writes none"
            )),
            None => problems.push(format!("it does not say which {kind} it writes")),
        }
    }
    problems
}
