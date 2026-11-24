//! GitHub's API, as the one place a decision is read from. Everything the publisher decides by
//! it reads here, by identity: a release's files by their listed SHA-256 (or, where the listing
//! gives none, the SHA-256 of the bytes read by the asset's id), a file of a branch by its blob
//! id (the bytes read are hashed again to that id), and a release by the listing that shows
//! drafts, never by a lookup that cannot see one. A read that fails is an error: it is never
//! "not there". No public download is read here, and none decides anything ([`crate::read`]).
//!
//! Bytes are bytes: what `gh` prints is read as bytes and is text only where a caller parses
//! JSON from it.

use std::collections::BTreeMap;
use std::fs;

use serde_json::{json, Value};

use crate::digest::{base64_decode, base64_encode, git_blob_id, sha256_hex};
use crate::failure::Failure;
use crate::gh::{Answer, Runner};

/// The most pages of releases it reads: a repository with more than this many releases is read
/// as an error, never as a short list.
const MAX_PAGES: usize = 200;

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
}

impl Asset {
    fn from_json(asset: &Value) -> Option<Self> {
        Some(Self {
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
        Some(Self {
            id: release.get("id")?.as_u64()?,
            tag: release.get("tag_name")?.as_str()?.to_string(),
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
                .map(|assets| assets.iter().filter_map(Asset::from_json).collect())
                .unwrap_or_default(),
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

/// Every release of the repository, drafts included, read at one time.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Releases {
    pub all: Vec<Release>,
}

impl Releases {
    /// The release `tag`: public or a draft; none where the listing holds none; an error where it
    /// holds two (no decision is made between them).
    pub fn of(&self, tag: &str) -> Result<Option<&Release>, Failure> {
        let mut found = self.all.iter().filter(|release| release.tag == tag);
        let first = found.next();
        if found.next().is_some() {
            return Err(Failure::new(format!(
                "the listing holds more than one release for {tag}: nothing is decided between them"
            )));
        }
        Ok(first)
    }

    /// The public release `tag`, if the listing holds one that is public.
    pub fn public(&self, tag: &str) -> Result<Option<&Release>, Failure> {
        Ok(self.of(tag)?.filter(|release| !release.draft))
    }
}

/// A file of a branch, by the id git gives its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blob {
    pub path: String,
    pub id: String,
}

/// The publisher's reads and writes of GitHub, through `gh`, in the scratch folder of its runner.
pub struct Api<'a> {
    runner: Runner<'a>,
    repo: &'a str,
}

fn json_of(answer: &Answer, what: &str) -> Result<Value, Failure> {
    serde_json::from_slice(&answer.stdout).map_err(|cause| {
        Failure::new(format!(
            "{what}: gh said something that is not JSON ({cause})"
        ))
    })
}

impl<'a> Api<'a> {
    /// The API of `repo`, asked through `runner`.
    pub fn new(runner: Runner<'a>, repo: &'a str) -> Self {
        Self { runner, repo }
    }

    pub fn repo(&self) -> &str {
        self.repo
    }

    pub fn runner(&self) -> &Runner<'a> {
        &self.runner
    }

    /// A GET that must succeed.
    fn get(&self, path: &str, what: &str) -> Result<Answer, Failure> {
        let url = format!("repos/{}/{path}", self.repo);
        let answer = self.runner.ask(&["api", &url]);
        if answer.status != 0 {
            return Err(Failure::new(format!("{what}: {}", answer.said())));
        }
        Ok(answer)
    }

    /// A call with a JSON body, sent as a file of the scratch folder.
    fn send(&self, method: &str, path: &str, body: &Value, what: &str) -> Result<Value, Failure> {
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
                return Ok(Releases { all });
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
        if let Some(listed) = asset.listed_sha256() {
            if sha256_hex(&bytes) != listed {
                return Err(Failure::new(format!(
                    "{} does not read as the digest the listing gives it",
                    asset.name
                )));
            }
        }
        Ok(bytes)
    }

    /// The identity of `asset`: the SHA-256 the listing gives it, or, where it gives none, the
    /// SHA-256 of the bytes the API gives for its id. Both are read through the API.
    pub fn identity(&self, asset: &Asset) -> Result<String, Failure> {
        match asset.listed_sha256() {
            Some(listed) => Ok(listed.to_string()),
            None => Ok(sha256_hex(&self.bytes(asset)?)),
        }
    }

    /// The commit the branch `branch` is at; none where GitHub says there is no such branch. Any
    /// other failure is an error.
    pub fn branch(&self, branch: &str) -> Result<Option<String>, Failure> {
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

    /// The tree and the parents of a commit.
    pub fn commit(&self, sha: &str) -> Result<(String, Vec<String>), Failure> {
        let answer = self.get(&format!("git/commits/{sha}"), "reading a commit")?;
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
        let answer = self.get(&format!("git/trees/{sha}?recursive=1"), "reading a tree")?;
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
        Ok(document
            .as_array()
            .map(|rules| {
                rules
                    .iter()
                    .filter_map(|rule| rule.get("type").and_then(Value::as_str))
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default())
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
        let mut call = vec!["release"];
        call.extend(args.first());
        call.extend(["--repo", self.repo]);
        call.extend(args.iter().skip(1));
        self.runner.must(&call, what)
    }

    /// An asset of a release renamed, which GitHub does in one call.
    pub fn rename(&self, asset: &Asset, to: &str) -> Result<(), Failure> {
        self.runner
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
            .map(|_| ())
    }
}
