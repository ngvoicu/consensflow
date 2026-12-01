//! The `gh` commands the simulator knows: `gh release create|upload|delete-asset|edit` and the
//! `gh api` calls the publisher makes (the paged listing of releases, an asset's bytes by id and
//! its rename, the git data of a branch and its rules), as the publisher runs them. A command or
//! a flag it does not know is an error of the simulator's own (status 2), not an answer of
//! GitHub's: a call the publisher starts making is noticed here.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;

use serde_json::{json, Value};

use super::{Asset, Commit, Model, Snapshot, State};
use crate::digest::{base64_decode, base64_encode, git_blob_id, sha1_hex};
use crate::gh::Answer;

/// A call that went well, and printed `stdout`.
pub(super) fn done(stdout: impl Into<Vec<u8>>) -> Answer {
    Answer {
        status: 0,
        stdout: stdout.into(),
        stderr: String::new(),
    }
}

/// A call GitHub refused, in `stderr`'s words.
pub(super) fn refuse(stderr: &str, status: i32) -> Answer {
    Answer {
        status,
        stdout: Vec::new(),
        stderr: format!("{stderr}\n"),
    }
}

/// What `gh` says of a 404.
fn not_found() -> Answer {
    refuse("gh: Not Found (HTTP 404)", 1)
}

/// The kind of change a call makes, where it makes one: how the tests count what was written.
pub(super) fn mutation_kind(args: &[String]) -> Option<&'static str> {
    let line = args.join(" ");
    let call = line.as_str();
    if let Some(verb) = call.strip_prefix("release ") {
        return if verb.starts_with("create") {
            Some("release made")
        } else if verb.starts_with("upload") {
            Some("upload")
        } else if verb.starts_with("delete-asset") {
            Some("file deleted")
        } else if verb.starts_with("edit") {
            Some("release edited")
        } else {
            None
        };
    }
    let post = call.contains("--method POST");
    let patch = call.contains("--method PATCH");
    if patch && call.contains("/releases/assets/") {
        Some("file renamed")
    } else if post && call.contains("/git/blobs") {
        Some("blob")
    } else if post && call.contains("/git/trees") {
        Some("tree")
    } else if post && call.contains("/git/commits") {
        Some("commit")
    } else if post && call.contains("/git/refs") {
        Some("branch made")
    } else if patch && call.contains("/git/refs/") {
        Some("branch update")
    } else {
        None
    }
}

/// The words a command's arguments say, by what each flag takes.
struct Parsed {
    positional: Vec<String>,
    flags: HashMap<String, String>,
}

fn parse(rest: &[String], values: &[&str], booleans: &[&str]) -> Result<Parsed, String> {
    let mut positional = Vec::new();
    let mut flags = HashMap::new();
    let mut at = 0;
    while at < rest.len() {
        let arg = &rest[at];
        at += 1;
        if !arg.starts_with('-') {
            positional.push(arg.clone());
            continue;
        }
        let bare = arg
            .strip_prefix("--")
            .or_else(|| arg.strip_prefix('-'))
            .unwrap_or(arg);
        match bare.split_once('=') {
            Some((name, joined)) => {
                flags.insert(name.to_string(), joined.to_string());
            }
            None if values.contains(&bare) => {
                flags.insert(bare.to_string(), rest.get(at).cloned().unwrap_or_default());
                at += 1;
            }
            None if booleans.contains(&bare) => {
                flags.insert(bare.to_string(), "true".to_string());
            }
            None => return Err(format!("the simulator does not know the flag {arg}")),
        }
    }
    Ok(Parsed { positional, flags })
}

fn asset_json(state: &State, asset: &Asset, name: &str) -> Value {
    let mut listed = json!({
        "id": asset.id,
        "name": name,
        "content_type": "application/octet-stream",
        "size": asset.data.len(),
        "state": "uploaded",
    });
    if state.size_hidden(asset.id) {
        if let Some(fields) = listed.as_object_mut() {
            fields.remove("size");
        }
    }
    if !state.digest_hidden(asset.id) {
        listed["digest"] = json!(format!("sha256:{}", crate::digest::sha256_hex(&asset.data)));
    }
    listed
}

fn release_json(state: &State, tag: &str, one: &Model) -> Value {
    json!({
        "id": one.id,
        "tag_name": tag,
        "name": one.title,
        "body": one.notes,
        "draft": one.draft,
        "prerelease": one.prerelease,
        "assets": one.assets.iter().map(|(name, asset)| asset_json(state, asset, name)).collect::<Vec<_>>(),
    })
}

/// `gh release <verb> …`, run in the folder `cwd`. A release command that does not say which
/// repository it is for would take the shell's `GH_REPO`: here it is an error, and a repository
/// that is not the simulated one is a 404, as GitHub answers for a repository that is not there.
pub(super) fn release(
    state: &mut State,
    repo: &str,
    verb: &str,
    rest: &[String],
    cwd: &Path,
) -> Result<Answer, String> {
    let named = rest
        .iter()
        .position(|word| word == "--repo" || word == "-R");
    let Some(at) = named else {
        return Err(format!(
            "gh release {verb} names no --repo: it would take the ambient GH_REPO"
        ));
    };
    if rest.get(at + 1).map(String::as_str) != Some(repo) {
        return Ok(not_found());
    }
    let mut rest = rest.to_vec();
    rest.drain(at..at + 2);
    let rest = &rest[..];
    match verb {
        "create" => {
            let Parsed { positional, flags } = parse(
                rest,
                &["title", "notes", "notes-file"],
                &["draft", "prerelease", "verify-tag"],
            )?;
            if positional.len() != 1 {
                return Err("the simulator makes a release with no files".to_string());
            }
            let tag = positional[0].clone();
            if state.releases.contains_key(&tag) {
                return Ok(refuse("HTTP 422: Validation Failed (already_exists)", 1));
            }
            let notes = match (flags.get("notes"), flags.get("notes-file")) {
                (Some(notes), _) => notes.clone(),
                (None, Some(file)) => {
                    fs::read_to_string(cwd.join(file)).map_err(|cause| cause.to_string())?
                }
                (None, None) => String::new(),
            };
            let id = state.next_id;
            state.next_id += 1;
            state.releases.insert(
                tag.clone(),
                Model {
                    id,
                    draft: flags.get("draft").is_some_and(|draft| draft == "true"),
                    prerelease: flags
                        .get("prerelease")
                        .is_some_and(|prerelease| prerelease == "true"),
                    title: flags.get("title").cloned().unwrap_or_else(|| tag.clone()),
                    notes,
                    assets: Vec::new(),
                },
            );
            Ok(done(format!(
                "https://github.com/{repo}/releases/tag/{tag}\n"
            )))
        }
        "upload" => {
            let Parsed { positional, .. } = parse(rest, &[], &[])?;
            let Some((tag, files)) = positional.split_first() else {
                return Ok(refuse("gh: Not Found (HTTP 404)", 1));
            };
            let State {
                releases, next_id, ..
            } = state;
            let Some(one) = releases.get_mut(tag) else {
                return Ok(refuse("gh: Not Found (HTTP 404)", 1));
            };
            for file in files {
                let name = file.rsplit(['/', '\\']).next().unwrap_or(file).to_string();
                if one.assets.iter().any(|(held, _)| *held == name) {
                    return Ok(refuse(&format!("a file named {name} already exists"), 1));
                }
                let data = fs::read(cwd.join(file)).map_err(|cause| cause.to_string())?;
                one.assets.push((name, Asset { id: *next_id, data }));
                *next_id += 1;
            }
            Ok(done(""))
        }
        "delete-asset" => {
            let Parsed { positional, .. } = parse(rest, &[], &["yes", "y"])?;
            let (tag, name) = (
                positional.first().cloned().unwrap_or_default(),
                positional.get(1).cloned().unwrap_or_default(),
            );
            let Some(one) = state.releases.get_mut(&tag) else {
                return Ok(refuse("gh: Not Found (HTTP 404)", 1));
            };
            let before = one.assets.len();
            one.assets.retain(|(held, _)| *held != name);
            if one.assets.len() == before {
                return Ok(refuse(
                    &format!("asset under the name \"{name}\" is missing"),
                    1,
                ));
            }
            Ok(done(""))
        }
        "edit" => {
            let Parsed { positional, flags } = parse(rest, &["title", "notes", "draft"], &[])?;
            let tag = positional.first().cloned().unwrap_or_default();
            let Some(one) = state.releases.get_mut(&tag) else {
                return Ok(refuse("gh: Not Found (HTTP 404)", 1));
            };
            if let Some(title) = flags.get("title") {
                one.title = title.clone();
            }
            if let Some(notes) = flags.get("notes") {
                one.notes = notes.clone();
            }
            if let Some(draft) = flags.get("draft") {
                one.draft = draft != "false";
            }
            Ok(done(""))
        }
        other => Err(format!("the simulator does not know gh release {other}")),
    }
}

/// The body a call sent as a file (`--input <file>`), as JSON.
fn input_of(flags: &HashMap<String, String>, cwd: &Path) -> Result<Value, String> {
    let file = flags
        .get("input")
        .ok_or("the simulator wants the body of this call as --input <file>")?;
    let bytes = fs::read(cwd.join(file)).map_err(|cause| format!("{file}: {cause}"))?;
    serde_json::from_slice(&bytes).map_err(|cause| format!("{file}: {cause}"))
}

/// Whether `ancestor` is `commit` or one of its ancestors.
fn follows(state: &State, commit: &str, ancestor: &str) -> bool {
    let mut stack = vec![commit.to_string()];
    while let Some(at) = stack.pop() {
        if at == ancestor {
            return true;
        }
        if let Some(found) = state.git.commits.get(&at) {
            stack.extend(found.parents.iter().cloned());
        }
    }
    false
}

/// `gh api` as the publisher runs it.
pub(super) fn api(
    state: &mut State,
    repo: &str,
    rest: &[String],
    cwd: &Path,
) -> Result<Answer, String> {
    let Parsed { positional, flags } = parse(rest, &["method", "f", "H", "input"], &[])?;
    let full = positional.first().cloned().unwrap_or_default();
    let (path, query) = full.split_once('?').unwrap_or((full.as_str(), ""));
    let query: HashMap<&str, &str> = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .collect();
    let method = flags.get("method").map_or("GET", String::as_str);
    let Some(path) = path.strip_prefix(&format!("repos/{repo}/")) else {
        return Err(format!(
            "the simulator does not know gh api {}",
            rest.join(" ")
        ));
    };
    // The releases, listed page by page, drafts among them.
    if path == "releases" && method == "GET" {
        let per_page: usize = query
            .get("per_page")
            .and_then(|n| n.parse().ok())
            .unwrap_or(30);
        let page: usize = query.get("page").and_then(|n| n.parse().ok()).unwrap_or(1);
        let size = per_page.min(state.page_size).max(1);
        if state.failing_pages.contains(&page) {
            return Ok(refuse("gh: Bad Gateway (HTTP 502)", 1));
        }
        let all: Vec<Value> = state
            .releases
            .iter()
            .map(|(tag, one)| release_json(state, tag, one))
            .collect();
        let listed: Vec<Value> = all.into_iter().skip((page - 1) * size).take(size).collect();
        return Ok(done(Value::Array(listed).to_string()));
    }
    // An asset: its bytes by id, or its rename.
    if let Some(id) = path
        .strip_prefix("releases/assets/")
        .and_then(|id| id.parse::<u64>().ok())
    {
        if method == "GET" {
            for one in state.releases.values() {
                if let Some((_, asset)) = one.assets.iter().find(|(_, asset)| asset.id == id) {
                    return Ok(done(asset.data.clone()));
                }
            }
            return Ok(not_found());
        }
        let renamed = flags.get("f").and_then(|field| field.strip_prefix("name="));
        let (Some(renamed), "PATCH") = (renamed, method) else {
            return Err(format!(
                "the simulator does not know gh api {}",
                rest.join(" ")
            ));
        };
        for one in state.releases.values_mut() {
            let Some(at) = one.assets.iter().position(|(_, asset)| asset.id == id) else {
                continue;
            };
            if one.assets.iter().any(|(held, _)| held == renamed) {
                return Ok(refuse(
                    "gh: Validation Failed (HTTP 422): already_exists",
                    1,
                ));
            }
            let (_, asset) = one.assets.remove(at);
            one.assets.push((renamed.to_string(), asset));
            return Ok(done("{}\n"));
        }
        return Ok(not_found());
    }
    // The rules of a branch.
    if let (Some(branch), "GET") = (path.strip_prefix("rules/branches/"), method) {
        let rules = if state.git.protected.contains(branch) {
            json!([{"type": "deletion"}, {"type": "non_fast_forward"}])
        } else {
            json!([])
        };
        return Ok(done(rules.to_string()));
    }
    // Git data.
    if let (Some(branch), "GET") = (path.strip_prefix("git/ref/heads/"), method) {
        return Ok(match state.git.refs.get(branch) {
            Some(sha) => done(
                json!({"ref": format!("refs/heads/{branch}"), "object": {"type": "commit", "sha": sha}})
                    .to_string(),
            ),
            None => not_found(),
        });
    }
    if let (Some(sha), "GET") = (path.strip_prefix("git/commits/"), method) {
        return Ok(match state.git.commits.get(sha) {
            Some(commit) => done(
                json!({
                    "sha": sha,
                    "tree": {"sha": commit.tree},
                    "parents": commit.parents.iter().map(|parent| json!({"sha": parent})).collect::<Vec<_>>(),
                    "message": commit.message,
                })
                .to_string(),
            ),
            None => not_found(),
        });
    }
    if let (Some(sha), "GET") = (path.strip_prefix("git/trees/"), method) {
        return Ok(match state.git.trees.get(sha) {
            Some(files) => done(
                json!({
                    "sha": sha,
                    "truncated": state.git.truncate_trees,
                    "tree": files.iter().map(|(path, id)| json!({"path": path, "mode": "100644", "type": "blob", "sha": id})).collect::<Vec<_>>(),
                })
                .to_string(),
            ),
            None => not_found(),
        });
    }
    if let (Some(sha), "GET") = (path.strip_prefix("git/blobs/"), method) {
        return Ok(match state.git.blobs.get(sha) {
            Some(bytes) => done(
                json!({"sha": sha, "encoding": "base64", "content": base64_encode(bytes), "size": bytes.len()})
                    .to_string(),
            ),
            None => not_found(),
        });
    }
    match (path, method) {
        ("git/blobs", "POST") => {
            let body = input_of(&flags, cwd)?;
            let bytes = body["content"]
                .as_str()
                .and_then(base64_decode)
                .ok_or("a blob that is not base64")?;
            let id = git_blob_id(&bytes);
            state.git.blobs.insert(id.clone(), bytes);
            Ok(done(json!({"sha": id}).to_string()))
        }
        ("git/trees", "POST") => {
            let body = input_of(&flags, cwd)?;
            let mut files = BTreeMap::new();
            for entry in body["tree"].as_array().ok_or("a tree with no entries")? {
                let (Some(path), Some(sha)) = (entry["path"].as_str(), entry["sha"].as_str())
                else {
                    return Err("a tree entry without a path and a sha".to_string());
                };
                if !state.git.blobs.contains_key(sha) {
                    return Ok(refuse(
                        "gh: Validation Failed (HTTP 422): tree.sha is not a blob",
                        1,
                    ));
                }
                files.insert(path.to_string(), sha.to_string());
            }
            let id = sha1_hex(format!("tree {files:?}").as_bytes());
            state.git.trees.insert(id.clone(), files);
            Ok(done(json!({"sha": id}).to_string()))
        }
        ("git/commits", "POST") => {
            let body = input_of(&flags, cwd)?;
            let tree = body["tree"]
                .as_str()
                .ok_or("a commit with no tree")?
                .to_string();
            if !state.git.trees.contains_key(&tree) {
                return Ok(refuse(
                    "gh: Validation Failed (HTTP 422): tree is missing",
                    1,
                ));
            }
            let parents: Vec<String> = body["parents"]
                .as_array()
                .map(|parents| {
                    parents
                        .iter()
                        .filter_map(|p| p.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            if parents
                .iter()
                .any(|parent| !state.git.commits.contains_key(parent))
            {
                return Ok(refuse(
                    "gh: Validation Failed (HTTP 422): a parent is missing",
                    1,
                ));
            }
            let message = body["message"].as_str().unwrap_or_default().to_string();
            state.git.serial += 1;
            let id = sha1_hex(
                format!("commit {tree} {parents:?} {message} {}", state.git.serial).as_bytes(),
            );
            state.git.commits.insert(
                id.clone(),
                Commit {
                    tree,
                    parents,
                    message,
                },
            );
            Ok(done(json!({"sha": id}).to_string()))
        }
        ("git/refs", "POST") => {
            let body = input_of(&flags, cwd)?;
            let name = body["ref"]
                .as_str()
                .and_then(|name| name.strip_prefix("refs/heads/"))
                .ok_or("a ref that is no branch")?
                .to_string();
            let sha = body["sha"].as_str().ok_or("a ref with no sha")?.to_string();
            if state.git.refs.contains_key(&name) {
                return Ok(refuse("gh: Reference already exists (HTTP 422)", 1));
            }
            if !state.git.commits.contains_key(&sha) {
                return Ok(refuse(
                    "gh: Validation Failed (HTTP 422): the commit is missing",
                    1,
                ));
            }
            state.git.refs.insert(name.clone(), sha.clone());
            state.moved(&name, None, &sha);
            Ok(done(
                json!({"ref": format!("refs/heads/{name}")}).to_string(),
            ))
        }
        (other, "PATCH") if other.starts_with("git/refs/heads/") => {
            let branch = other.trim_start_matches("git/refs/heads/").to_string();
            let body = input_of(&flags, cwd)?;
            let sha = body["sha"].as_str().ok_or("a ref with no sha")?.to_string();
            let force = body["force"].as_bool().unwrap_or(false);
            let Some(old) = state.git.refs.get(&branch).cloned() else {
                return Ok(not_found());
            };
            if !state.git.commits.contains_key(&sha) {
                return Ok(refuse(
                    "gh: Validation Failed (HTTP 422): the commit is missing",
                    1,
                ));
            }
            if (!force || state.git.protected.contains(&branch)) && !follows(state, &sha, &old) {
                return Ok(refuse("gh: Update is not a fast forward (HTTP 422)", 1));
            }
            state.git.refs.insert(branch.clone(), sha.clone());
            state.moved(&branch, Some(&old), &sha);
            Ok(done(
                json!({"ref": format!("refs/heads/{branch}")}).to_string(),
            ))
        }
        _ => Err(format!(
            "the simulator does not know gh api {}",
            rest.join(" ")
        )),
    }
}

/// Every release as it stands: whether it is a draft, and its assets' names, sorted.
pub(super) fn snapshot(state: &State) -> BTreeMap<String, Snapshot> {
    state
        .releases
        .iter()
        .map(|(tag, one)| {
            let mut assets: Vec<String> = one.assets.iter().map(|(name, _)| name.clone()).collect();
            assets.sort();
            (
                tag.clone(),
                Snapshot {
                    draft: one.draft,
                    assets,
                },
            )
        })
        .collect()
}
