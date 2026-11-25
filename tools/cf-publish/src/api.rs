//! GitHub's API, as the one place a decision is read from. Everything the publisher decides by
//! it reads here, by identity: a release's files by their listed SHA-256 (or, where the listing
//! gives none, the SHA-256 of the bytes read by the asset's id), a file of a branch by its blob
//! id (the bytes read are hashed again to that id), and a release by the listing that shows
//! drafts, never by a lookup that cannot see one. A read that fails is an error: it is never
//! "not there". No public download is read here, and none decides anything ([`crate::read`]).
//!
//! Every read goes into one record, and a command's last act reads everything in it again
//! ([`crate::record`], [`Api::last_read`]). A record that moved is spent.
//!
//! Bytes are bytes: what `gh` prints is read as bytes and is text only where a caller parses
//! JSON from it.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::rc::Rc;

use serde_json::{json, Value};

use crate::archive::Inspected;
use crate::digest::{base64_decode, base64_encode, git_blob_id, sha256_hex};
use crate::failure::Failure;
use crate::gh::{Answer, Runner};
use crate::record::{row, Record};
use crate::state::LATEST;

/// The most pages of releases it reads: a repository with more than this many releases is read
/// as an error, never as a short list.
const MAX_PAGES: usize = 200;

/// The name the old feed's file is moved aside to in the freeze's window.
pub(crate) const ASIDE: &str = "latest.previous.json";

/// A file of a release, as the API's listing gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    /// Its number in GitHub's API, which is what reads and renames it.
    pub id: u64,
    pub name: String,
    pub size: Option<u64>,
    pub state: Option<String>,
    /// The digest the API lists for the bytes it holds (`sha256:<hex>`), where it lists one.
    pub digest: Option<String>,
    /// The tag of the release that holds it.
    pub release: String,
}

impl Asset {
    fn from_json(asset: &Value, release: &str) -> Option<Self> {
        Some(Self {
            release: release.to_string(),
            id: asset.get("id")?.as_u64()?,
            name: asset.get("name")?.as_str()?.to_string(),
            size: asset.get("size").and_then(Value::as_u64),
            state: asset
                .get("state")
                .and_then(Value::as_str)
                .map(str::to_string),
            digest: asset
                .get("digest")
                .and_then(Value::as_str)
                .map(str::to_string),
        })
    }

    /// The SHA-256 the listing gives it, in hex, where it gives one that is well formed.
    pub fn listed_sha256(&self) -> Option<&str> {
        self.digest
            .as_deref()
            .and_then(|digest| digest.strip_prefix("sha256:"))
            .filter(|hex| {
                hex.len() == 64
                    && hex
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            })
    }
}

/// A release, as the listing gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub id: u64,
    pub tag: String,
    pub draft: bool,
    pub prerelease: bool,
    pub title: String,
    pub body: String,
    pub assets: Vec<Asset>,
}

impl Release {
    fn from_json(release: &Value) -> Option<Self> {
        let tag = release.get("tag_name")?.as_str()?.to_string();
        Some(Self {
            id: release.get("id")?.as_u64()?,
            draft: release
                .get("draft")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            prerelease: release
                .get("prerelease")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            title: release
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            body: release
                .get("body")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            assets: release
                .get("assets")
                .and_then(Value::as_array)
                .map(|assets| {
                    assets
                        .iter()
                        .filter_map(|asset| Asset::from_json(asset, &tag))
                        .collect()
                })
                .unwrap_or_default(),
            tag,
        })
    }

    /// The file named `name`, if the release holds one.
    pub fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|asset| asset.name == name)
    }

    /// Whether the release holds a file named `name`.
    pub fn has(&self, name: &str) -> bool {
        self.asset(name).is_some()
    }
}

/// Every release of the repository, drafts included, read at one time. A release is only read
/// from it by looking its tag up ([`Releases::of`], [`Releases::public`]), and each lookup goes
/// into the run's record: nothing walks the listing.
#[derive(Clone, Debug, Default)]
pub struct Releases {
    all: Vec<Release>,
    record: Option<Rc<RefCell<Record>>>,
}

/// The whole-list comparison is for the tests that look at a listing; no decision is made by it.
#[cfg(any(test, feature = "test-support"))]
impl PartialEq for Releases {
    fn eq(&self, other: &Self) -> bool {
        self.all == other.all
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Eq for Releases {}

impl Releases {
    /// The release `tag`: public or a draft; none where the listing holds none; an error where it
    /// holds two (no decision is made between them), or where it is not the one this run read.
    pub fn of(&self, tag: &str) -> Result<Option<&Release>, Failure> {
        let mut found = self.all.iter().filter(|release| release.tag == tag);
        let first = found.next();
        if found.next().is_some() {
            return Err(Failure::new(format!(
                "the listing holds more than one release for {tag}: nothing is decided between them"
            )));
        }
        if let Some(record) = &self.record {
            let mut record = record.borrow_mut();
            record.alive()?;
            record.note_release(tag, first)?;
        }
        Ok(first)
    }

    /// The public release `tag`, if the listing holds one that is public.
    pub fn public(&self, tag: &str) -> Result<Option<&Release>, Failure> {
        Ok(self.of(tag)?.filter(|release| !release.draft))
    }

    /// Every row, for a test to look at.
    #[cfg(any(test, feature = "test-support"))]
    pub fn rows(&self) -> &[Release] {
        &self.all
    }

    /// A row added, for a test of a listing that holds two releases of one tag.
    #[cfg(any(test, feature = "test-support"))]
    pub fn add(&mut self, release: Release) {
        self.all.push(release);
    }
}

/// A file of a branch, by the id git gives its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blob {
    pub path: String,
    pub id: String,
}

/// What a read of the record was a read of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Object {
    /// The listing of the releases, by which every release is looked up.
    Listing,
    /// A release, looked up by its tag.
    Release(String),
    /// A file of a release, read by its id.
    File {
        release: String,
        name: String,
    },
    Branch(String),
    Commit(String),
    Tree(String),
    /// The rules that bind a branch.
    Rules(String),
    /// The state of the feeds read as a whole (the branch, its rules, every release a feed names),
    /// by a command that has read what it serves by itself before.
    State,
}

impl std::fmt::Display for Object {
    /// The object in the words an operator reads.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Object::Listing => write!(formatter, "the listing of the releases"),
            Object::Release(tag) => write!(formatter, "the release {tag}"),
            Object::File { release, name } => {
                write!(formatter, "the file {name} of the release {release}")
            }
            Object::Branch(branch) => write!(formatter, "the branch {branch}"),
            Object::Commit(commit) => write!(formatter, "the commit {commit}"),
            Object::Tree(tree) => write!(formatter, "the tree {tree}"),
            Object::Rules(branch) => write!(formatter, "the rules of the branch {branch}"),
            Object::State => write!(formatter, "the state of the feeds"),
        }
    }
}

/// A read of the last read that failed, and of what.
#[derive(Clone, Debug)]
pub struct Unread {
    pub object: Object,
    pub failure: Failure,
}

/// The publisher's reads and writes of GitHub, through `gh`, in the scratch folder of its runner.
pub struct Api<'a> {
    runner: Runner<'a>,
    repo: &'a str,
    /// What the run read; none for a tag's publication, which is held to the folder it built.
    record: Option<Rc<RefCell<Record>>>,
    /// Whether this run sent the rename that moves an old feed's file aside: its closing rename is
    /// then never refused.
    window: Cell<bool>,
}

fn json_of(answer: &Answer, what: &str) -> Result<Value, Failure> {
    serde_json::from_slice(&answer.stdout).map_err(|cause| {
        Failure::new(format!(
            "{what}: gh said something that is not JSON ({cause})"
        ))
    })
}

impl<'a> Api<'a> {
    /// The API of `repo`, asked through `runner`, with an empty record.
    pub fn new(runner: Runner<'a>, repo: &'a str) -> Self {
        Self {
            runner,
            repo,
            record: Some(Rc::default()),
            window: Cell::new(false),
        }
    }

    /// An API that keeps no record of reads: for `release publish` alone, which holds its release
    /// to the folder it built (its own writes would move any record) and reads no feed.
    pub fn unrecorded(runner: Runner<'a>, repo: &'a str) -> Self {
        Self {
            runner,
            repo,
            record: None,
            window: Cell::new(false),
        }
    }

    pub fn repo(&self) -> &str {
        self.repo
    }

    /// What the archive of the ids said when this run read it, where it did.
    pub(crate) fn inspected(&self, archive: u64, signature: u64) -> Option<Inspected> {
        self.record.as_ref().and_then(|record| {
            record
                .borrow()
                .inspected
                .get(&(archive, signature))
                .cloned()
        })
    }

    pub(crate) fn keep_inspected(&self, archive: u64, signature: u64, inspected: &Inspected) {
        if let Some(record) = &self.record {
            record
                .borrow_mut()
                .inspected
                .insert((archive, signature), inspected.clone());
        }
    }

    /// The scratch folder its calls run in.
    pub fn dir(&self) -> &Path {
        self.runner.dir()
    }

    /// Says `line` to the log of the calls.
    pub fn log(&self, line: &str) {
        self.runner.log(line);
    }

    /// Refuses where the record has moved.
    fn alive(&self) -> Result<(), Failure> {
        match &self.record {
            Some(record) => record.borrow().alive(),
            None => Ok(()),
        }
    }

    /// Does `act` on the record, where one is kept.
    fn noting(&self, act: impl FnOnce(&mut Record) -> Result<(), Failure>) -> Result<(), Failure> {
        match &self.record {
            Some(record) => act(&mut record.borrow_mut()),
            None => Ok(()),
        }
    }

    /// A GET that must succeed.
    fn get(&self, path: &str, what: &str) -> Result<Answer, Failure> {
        self.alive()?;
        self.get_now(path, what)
    }

    fn get_now(&self, path: &str, what: &str) -> Result<Answer, Failure> {
        let url = format!("repos/{}/{path}", self.repo);
        let answer = self.runner.ask(&["api", &url]);
        if answer.status != 0 {
            return Err(Failure::new(format!("{what}: {}", answer.said())));
        }
        Ok(answer)
    }

    /// A call with a JSON body, sent as a file of the scratch folder.
    fn send(&self, method: &str, path: &str, body: &Value, what: &str) -> Result<Value, Failure> {
        self.alive()?;
        let file = "api-input.json";
        let target = self.runner.dir().join(file);
        fs::write(&target, body.to_string())
            .map_err(|cause| Failure::new(format!("{what}: could not write {file}: {cause}")))?;
        let url = format!("repos/{}/{path}", self.repo);
        let answer = self
            .runner
            .ask(&["api", "--method", method, &url, "--input", file]);
        let _ = fs::remove_file(&target);
        if answer.status != 0 {
            return Err(Failure::new(format!("{what}: {}", answer.said())));
        }
        json_of(&answer, what)
    }

    /// Every release, drafts included, page by page until an empty one. A page that fails is an
    /// error for the whole listing.
    pub fn releases(&self) -> Result<Releases, Failure> {
        let mut all = Vec::new();
        for page in 1..=MAX_PAGES {
            let answer = self.get(
                &format!("releases?per_page=100&page={page}"),
                "listing the releases",
            )?;
            let document = json_of(&answer, "listing the releases")?;
            let Some(listed) = document.as_array() else {
                return Err(Failure::new(
                    "listing the releases: gh did not say a list".to_string(),
                ));
            };
            if listed.is_empty() {
                return Ok(Releases {
                    all,
                    record: self.record.clone(),
                });
            }
            for release in listed {
                match Release::from_json(release) {
                    Some(release) => all.push(release),
                    None => {
                        return Err(Failure::new(
                            "listing the releases: a release is not as GitHub describes one"
                                .to_string(),
                        ))
                    }
                }
            }
        }
        Err(Failure::new(
            "listing the releases: more pages than are read".to_string(),
        ))
    }

    /// The bytes the API holds for `asset`, read by its id and held to the listing's size and
    /// digest where they are given.
    pub fn bytes(&self, asset: &Asset) -> Result<Vec<u8>, Failure> {
        self.alive()?;
        let path = format!("repos/{}/releases/assets/{}", self.repo, asset.id);
        let bytes = self.runner.must_bytes(
            &["api", "-H", "Accept: application/octet-stream", &path],
            &format!("reading {}", asset.name),
        )?;
        if asset.size.is_some_and(|size| size != bytes.len() as u64) {
            return Err(Failure::new(format!(
                "{} read as {} bytes, not the {} the listing gives it",
                asset.name,
                bytes.len(),
                asset.size.unwrap_or_default()
            )));
        }
        let sha256 = sha256_hex(&bytes);
        if asset.listed_sha256().is_some_and(|listed| sha256 != listed) {
            return Err(Failure::new(format!(
                "{} does not read as the digest the listing gives it",
                asset.name
            )));
        }
        self.noting(|record| record.note_asset(asset, &sha256))?;
        Ok(bytes)
    }

    /// The SHA-256 of `asset`: the one the listing gives it, or, where it gives none, the SHA-256
    /// of the bytes the API gives for its id. Both are read through the API. It is never an
    /// archive's expectation: that is what [`crate::archive`] verified.
    pub fn digest_of(&self, asset: &Asset) -> Result<String, Failure> {
        match asset.listed_sha256() {
            Some(listed) => Ok(listed.to_string()),
            None => Ok(sha256_hex(&self.bytes(asset)?)),
        }
    }

    /// The commit the branch `branch` is at; none where GitHub says there is no such branch. Any
    /// other failure is an error.
    pub fn branch(&self, branch: &str) -> Result<Option<String>, Failure> {
        self.alive()?;
        let at = self.branch_now(branch)?;
        self.note_branch(branch, at.as_deref())?;
        Ok(at)
    }

    /// The commit `branch` is at, noted nowhere.
    fn branch_now(&self, branch: &str) -> Result<Option<String>, Failure> {
        let url = format!("repos/{}/git/ref/heads/{branch}", self.repo);
        let answer = self.runner.ask(&["api", &url]);
        if answer.is_not_found() {
            return Ok(None);
        }
        if answer.status != 0 {
            return Err(Failure::new(format!(
                "reading the branch {branch}: {}",
                answer.said()
            )));
        }
        let document = json_of(&answer, "reading the branch")?;
        document
            .pointer("/object/sha")
            .and_then(Value::as_str)
            .map(|sha| Some(sha.to_string()))
            .ok_or_else(|| Failure::new("reading the branch: gh named no commit".to_string()))
    }

    /// Holds what the branch was read at to the record: where it moved, the failure names the
    /// files of the branch that differ.
    fn note_branch(&self, branch: &str, at: Option<&str>) -> Result<(), Failure> {
        let Some(record) = &self.record else {
            return Ok(());
        };
        let was = {
            let record = record.borrow();
            if record.is_open_branch(branch) {
                return Ok(());
            }
            record.branches.get(branch).cloned()
        };
        match was {
            None => {
                record
                    .borrow_mut()
                    .branches
                    .insert(branch.to_string(), at.map(str::to_string));
                Ok(())
            }
            Some(was) if was.as_deref() == at => Ok(()),
            Some(was) => {
                let paths = self.paths_that_differ(was.as_deref(), at);
                let word = |commit: Option<&str>| {
                    commit.map_or_else(|| "no such branch".to_string(), |c| format!("at {c}"))
                };
                let first = word(was.as_deref());
                let now = format!("{}{paths}", word(at));
                Err(record
                    .borrow_mut()
                    .move_off(&format!("the branch {branch}"), &first, &now))
            }
        }
    }

    /// The files that differ between the commit the record holds and the one a branch is now at,
    /// for the words of a failure: read as they can be, and left out where they cannot.
    fn paths_that_differ(&self, was: Option<&str>, now: Option<&str>) -> String {
        let (Some(record), Some(was), Some(now)) = (&self.record, was, now) else {
            return String::new();
        };
        let held = {
            let record = record.borrow();
            record
                .commits
                .get(was)
                .and_then(|(tree, _)| record.trees.get(tree))
                .cloned()
        };
        let Some(held) = held else {
            return String::new();
        };
        let Ok(files) = self
            .commit_now(now)
            .and_then(|(tree, _)| self.tree_now(&tree))
        else {
            return String::new();
        };
        let mut paths: Vec<&String> = held
            .keys()
            .chain(files.keys())
            .filter(|path| held.get(*path) != files.get(*path))
            .collect();
        paths.sort();
        paths.dedup();
        if paths.is_empty() {
            return String::new();
        }
        let paths: Vec<&str> = paths.iter().map(|path| path.as_str()).collect();
        format!(", which changes {}", paths.join(", "))
    }

    /// The tree and the parents of a commit.
    pub fn commit(&self, sha: &str) -> Result<(String, Vec<String>), Failure> {
        self.alive()?;
        let commit = self.commit_now(sha)?;
        self.noting(|record| record.note_commit(sha, &commit))?;
        Ok(commit)
    }

    fn commit_now(&self, sha: &str) -> Result<(String, Vec<String>), Failure> {
        let answer = self.get_now(&format!("git/commits/{sha}"), "reading a commit")?;
        let document = json_of(&answer, "reading a commit")?;
        let tree = document
            .pointer("/tree/sha")
            .and_then(Value::as_str)
            .ok_or_else(|| Failure::new("reading a commit: gh named no tree".to_string()))?;
        let parents = document
            .get("parents")
            .and_then(Value::as_array)
            .map(|parents| {
                parents
                    .iter()
                    .filter_map(|parent| parent.get("sha").and_then(Value::as_str))
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        Ok((tree.to_string(), parents))
    }

    /// The files of a tree, by path, with the id of each; a tree that is cut short is an error.
    pub fn tree(&self, sha: &str) -> Result<BTreeMap<String, String>, Failure> {
        self.alive()?;
        let files = self.tree_now(sha)?;
        self.noting(|record| record.note_tree(sha, &files))?;
        Ok(files)
    }

    fn tree_now(&self, sha: &str) -> Result<BTreeMap<String, String>, Failure> {
        let answer = self.get_now(&format!("git/trees/{sha}?recursive=1"), "reading a tree")?;
        let document = json_of(&answer, "reading a tree")?;
        if document
            .get("truncated")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            return Err(Failure::new(
                "reading a tree: GitHub cut it short".to_string(),
            ));
        }
        let mut files = BTreeMap::new();
        for entry in document
            .get("tree")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            if entry.get("type").and_then(Value::as_str) != Some("blob") {
                continue;
            }
            let (Some(path), Some(id)) = (
                entry.get("path").and_then(Value::as_str),
                entry.get("sha").and_then(Value::as_str),
            ) else {
                return Err(Failure::new(
                    "reading a tree: an entry is not as GitHub describes one".to_string(),
                ));
            };
            files.insert(path.to_string(), id.to_string());
        }
        Ok(files)
    }

    /// The bytes of the blob `id`, held to it: they are hashed again as git hashes a file.
    pub fn blob(&self, id: &str) -> Result<Vec<u8>, Failure> {
        let answer = self.get(&format!("git/blobs/{id}"), "reading a file of the branch")?;
        let document = json_of(&answer, "reading a file of the branch")?;
        if document.get("encoding").and_then(Value::as_str) != Some("base64") {
            return Err(Failure::new(
                "reading a file of the branch: it is not given as base64".to_string(),
            ));
        }
        let text: String = document
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .chars()
            .filter(|letter| !letter.is_whitespace())
            .collect();
        let bytes = base64_decode(&text).ok_or_else(|| {
            Failure::new("reading a file of the branch: it is not base64".to_string())
        })?;
        if git_blob_id(&bytes) != id {
            return Err(Failure::new(format!(
                "reading a file of the branch: the bytes do not hash to {id}"
            )));
        }
        Ok(bytes)
    }

    /// A file made on GitHub: its id.
    pub fn create_blob(&self, bytes: &[u8]) -> Result<String, Failure> {
        let body = json!({"content": base64_encode(bytes), "encoding": "base64"});
        let made = self.send("POST", "git/blobs", &body, "making a file of the branch")?;
        let id = made
            .get("sha")
            .and_then(Value::as_str)
            .ok_or_else(|| Failure::new("making a file: gh named no id".to_string()))?;
        if id != git_blob_id(bytes) {
            return Err(Failure::new(format!(
                "making a file: GitHub gave it the id {id}, which is not its bytes'"
            )));
        }
        Ok(id.to_string())
    }

    /// A tree of exactly `files` (path and blob id): its id.
    pub fn create_tree(&self, files: &BTreeMap<String, String>) -> Result<String, Failure> {
        let entries: Vec<Value> = files
            .iter()
            .map(|(path, id)| json!({"path": path, "mode": "100644", "type": "blob", "sha": id}))
            .collect();
        let made = self.send(
            "POST",
            "git/trees",
            &json!({ "tree": entries }),
            "making the branch's tree",
        )?;
        made.get("sha")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| Failure::new("making the tree: gh named no id".to_string()))
    }

    /// A commit of `tree` on `parents`: its id.
    pub fn create_commit(
        &self,
        message: &str,
        tree: &str,
        parents: &[String],
    ) -> Result<String, Failure> {
        let made = self.send(
            "POST",
            "git/commits",
            &json!({"message": message, "tree": tree, "parents": parents}),
            "making the branch's commit",
        )?;
        made.get("sha")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| Failure::new("making the commit: gh named no id".to_string()))
    }

    /// The branch made at `sha`: GitHub refuses it where the branch exists.
    pub fn create_branch(&self, branch: &str, sha: &str) -> Result<(), Failure> {
        self.send(
            "POST",
            "git/refs",
            &json!({"ref": format!("refs/heads/{branch}"), "sha": sha}),
            "making the branch",
        )
        .map(|_| ())
    }

    /// The branch moved to `sha`, never by force: GitHub refuses it unless `sha` follows the
    /// commit the branch is at.
    pub fn move_branch(&self, branch: &str, sha: &str) -> Result<(), Failure> {
        self.send(
            "PATCH",
            &format!("git/refs/heads/{branch}"),
            &json!({"sha": sha, "force": false}),
            "moving the branch",
        )
        .map(|_| ())
    }

    /// The kinds of rule that bind the branch `branch` (`deletion`, `non_fast_forward`, …).
    pub fn rules(&self, branch: &str) -> Result<Vec<String>, Failure> {
        let answer = self.get(
            &format!("rules/branches/{branch}"),
            "reading the rules of the branch",
        )?;
        let document = json_of(&answer, "reading the rules of the branch")?;
        let mut kinds: Vec<String> = document
            .as_array()
            .map(|rules| {
                rules
                    .iter()
                    .filter_map(|rule| rule.get("type").and_then(Value::as_str))
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        kinds.sort();
        self.noting(|record| record.note_rules(branch, &kinds))?;
        Ok(kinds)
    }

    /// Whether the branch is protected as the design needs: no deletion and no update that is
    /// not a fast-forward.
    pub fn protected(&self, branch: &str) -> Result<bool, Failure> {
        let rules = self.rules(branch)?;
        Ok(["deletion", "non_fast_forward"]
            .iter()
            .all(|needed| rules.iter().any(|rule| rule == needed)))
    }

    /// A `gh release <verb> …` call, bound to this repository: the call names it, so the ambient
    /// `GH_REPO` of the shell it runs in never decides where it writes. `args` are the verb and
    /// what follows it.
    pub fn release(&self, args: &[&str], what: &str) -> Result<String, Failure> {
        self.alive()?;
        // Only what writes: a read made here would decide outside the record, which no last read
        // holds (reads go through the typed lookups).
        let verb = args.first().copied().unwrap_or_default();
        if !["create", "upload", "delete-asset", "edit"].contains(&verb) {
            return Err(Failure::new(format!(
                "{what}: `gh release {verb}` is not a write, and this call makes writes only"
            )));
        }
        let mut call = vec!["release"];
        call.extend(args.first());
        call.extend(["--repo", self.repo]);
        call.extend(args.iter().skip(1));
        self.runner.must(&call, what)
    }

    /// An asset of a release renamed, which GitHub does in one call. A record that moved refuses
    /// it, but for the closing rename of a window this run opened (the one place a feed can lack
    /// its file; no read moves the record while the window is open, so this is a second lock).
    pub fn rename(&self, asset: &Asset, to: &str) -> Result<(), Failure> {
        if !(to == LATEST && self.window.get()) {
            self.alive()?;
        }
        if to == ASIDE {
            self.window.set(true);
        }
        let renamed = self
            .runner
            .must(
                &[
                    "api",
                    "--method",
                    "PATCH",
                    &format!("repos/{}/releases/assets/{}", self.repo, asset.id),
                    "-f",
                    &format!("name={to}"),
                ],
                &format!("renaming {} to {to}", asset.name),
            )
            .map(|_| ());
        if to == LATEST && renamed.is_ok() {
            self.window.set(false);
        }
        renamed
    }

    /// Whether this run moved an old feed's file aside and has not seen it closed.
    pub fn window_open(&self) -> bool {
        self.window.get()
    }

    /// The branch is about to be written: what it is meanwhile is not held.
    pub fn open_branch(&self, branch: &str) {
        let _ = self.noting(|record| {
            record.open_branch(branch);
            Ok(())
        });
    }

    /// What this run made, put in the record as it made it, so that the next read of it is held
    /// to that.
    pub fn made_commit(
        &self,
        commit: &str,
        tree: &str,
        parents: &[String],
        files: &BTreeMap<String, String>,
    ) -> Result<(), Failure> {
        self.noting(|record| {
            record.note_commit(commit, &(tree.to_string(), parents.to_vec()))?;
            record.note_tree(tree, files)
        })
    }

    /// The write of `branch` is over, and it must be at exactly `commit`: the closing read, which
    /// fails where it is not.
    pub fn close_branch(&self, branch: &str, commit: &str) -> Result<(), Failure> {
        self.noting(|record| {
            record.close_branch(branch, commit);
            Ok(())
        })?;
        self.branch(branch).map(|_| ())
    }

    /// The release `tag` is about to be written: its row and its files are not held meanwhile.
    pub fn open_release(&self, tag: &str) {
        let _ = self.noting(|record| {
            record.open_release(tag);
            Ok(())
        });
    }

    /// The write of the release `tag` is over: the closing read. `held` says whether the row read
    /// now (first: the row as it was before the write) is what the run's write must have left, and
    /// where it is not, why. Resolves to the row, which the next read is held to.
    pub fn close_release(
        &self,
        tag: &str,
        held: impl FnOnce(&Release, &Release) -> Result<(), String>,
    ) -> Result<Release, Failure> {
        let Some(record) = &self.record else {
            return Err(Failure::new("a write is closed against a record"));
        };
        let before = record.borrow().releases.get(tag).cloned().flatten();
        let listing = self.releases()?;
        let now = listing.of(tag)?.cloned();
        let (Some(before), Some(now)) = (before, now) else {
            return Err(record.borrow_mut().move_off(
                &format!("the release {tag}"),
                "a release",
                "gone, or not read",
            ));
        };
        if let Err(why) = held(&before, &now) {
            return Err(record.borrow_mut().move_off(
                &format!("the release {tag}, after this run wrote it,"),
                "what this run wrote",
                &why,
            ));
        }
        record.borrow_mut().close_release(tag, &now);
        Ok(row(Some(&now)).unwrap_or(now))
    }

    /// The last read: everything in the record is read again, by the record's own entries. Nothing
    /// in the run decides after it. The first read that failed is its failure.
    pub fn last_read(&self) -> Result<(), Failure> {
        match self.last_read_each()?.into_iter().next() {
            None => Ok(()),
            Some(unread) => Err(unread.failure),
        }
    }

    /// The last read, saying which object each failed read was of. A state that moved under the
    /// record ends it, as always; a read that fails for another reason (the object could not be
    /// read again, as GitHub answers 404 or 503) is returned beside the others, by what it was a
    /// read of, so that a command decides by what the object is and by nothing else.
    pub fn last_read_each(&self) -> Result<Vec<Unread>, Failure> {
        let Some(record) = &self.record else {
            return Ok(Vec::new());
        };
        let (tags, assets, branches, commits, trees, rules) = {
            let record = record.borrow();
            record.alive()?;
            (
                record.releases.keys().cloned().collect::<Vec<_>>(),
                record
                    .assets
                    .iter()
                    .map(|(id, read)| (*id, read.tag.clone(), read.name.clone()))
                    .collect::<Vec<_>>(),
                record.branches.keys().cloned().collect::<Vec<_>>(),
                record.commits.keys().cloned().collect::<Vec<_>>(),
                record.trees.keys().cloned().collect::<Vec<_>>(),
                record.rules.keys().cloned().collect::<Vec<_>>(),
            )
        };
        let mut unread = Vec::new();
        // What a read said: a moved record ends the run; another failure is kept, by its object.
        let mut settle = |object: Object, result: Result<(), Failure>| match result {
            Err(failure) if failure.is_moved() => Err(failure),
            Err(failure) => {
                unread.push(Unread { object, failure });
                Ok(())
            }
            Ok(()) => Ok(()),
        };
        if !tags.is_empty() {
            match self.releases() {
                // Without the listing no release can be looked up again.
                Err(failure) => settle(Object::Listing, Err(failure))?,
                Ok(listing) => {
                    for tag in &tags {
                        settle(Object::Release(tag.clone()), listing.of(tag).map(|_| ()))?;
                    }
                    // A file whose row lists a digest is held by its row; one with none is read
                    // again.
                    for (id, tag, name) in &assets {
                        let object = || Object::File {
                            release: tag.clone(),
                            name: name.clone(),
                        };
                        let found = match listing.of(tag) {
                            Ok(release) => release.and_then(|release| {
                                release.assets.iter().find(|asset| asset.id == *id)
                            }),
                            Err(failure) => {
                                settle(object(), Err(failure))?;
                                continue;
                            }
                        };
                        if let Some(asset) = found.filter(|asset| asset.listed_sha256().is_none()) {
                            settle(object(), self.bytes(asset).map(|_| ()))?;
                        }
                    }
                }
            }
        }
        for branch in &branches {
            settle(
                Object::Branch(branch.clone()),
                self.branch(branch).map(|_| ()),
            )?;
        }
        for commit in &commits {
            settle(
                Object::Commit(commit.clone()),
                self.commit(commit).map(|_| ()),
            )?;
        }
        for tree in &trees {
            settle(Object::Tree(tree.clone()), self.tree(tree).map(|_| ()))?;
        }
        for branch in &rules {
            settle(
                Object::Rules(branch.clone()),
                self.rules(branch).map(|_| ()),
            )?;
        }
        Ok(unread)
    }
}

#[cfg(test)]
mod tests {
    use super::Object;

    #[test]
    fn an_object_is_said_in_words() {
        let said = |object: Object| object.to_string();
        assert_eq!(said(Object::Listing), "the listing of the releases");
        assert_eq!(said(Object::Release("v3.0.7".into())), "the release v3.0.7");
        assert_eq!(
            said(Object::File {
                release: "feed-alpha".into(),
                name: "latest.json".into()
            }),
            "the file latest.json of the release feed-alpha"
        );
        assert_eq!(said(Object::Branch("feeds".into())), "the branch feeds");
        assert_eq!(
            said(Object::Rules("feeds".into())),
            "the rules of the branch feeds"
        );
        assert_eq!(said(Object::Commit("abc".into())), "the commit abc");
        assert_eq!(said(Object::Tree("def".into())), "the tree def");
        assert_eq!(said(Object::State), "the state of the feeds");
    }
}
