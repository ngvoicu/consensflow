//! GitHub on this machine, as far as the publisher touches it: the releases and their assets that
//! `gh` makes, the git data of a branch (blobs, trees, commits, refs that move only forward, and
//! a ruleset), and the addresses installed apps and the checks read: a release's downloads
//! (`/<tag>/<name>`, a draft's not served) and the raw host (`/<repo>/refs/heads/<branch>/<path>`,
//! which serves a branch's file and, for a while after the branch moves, the previous commit's).
//! It knows the commands the publisher runs and no others: one it does not know, or a flag it
//! does not know, is a failure, so a command the publisher starts using is noticed here.
//!
//! ```text
//! let github = Github::start();
//! github.base()                  // where files are downloaded from: <base>/<tag>/<name>
//! github.raw_base()              // where the branch is served: <raw>/<path>
//! github.gh(&args, cwd)          // one `gh` call: the answer
//! github.release(tag, spec)      // a release as it already is
//! github.fail(|args, index| …)   // says why a call fails, or nothing
//! github.stop_at(index, after)   // the process ends inside call `index`
//! github.watch(|github| …)       // asked after every call that changed something
//! github.serve(path, served)     // what an address serves instead
//! github.snapshot() / restore()  // the data, to start again from
//! ```
//!
//! `POST /__gh` runs a call for a `gh` that is a process of its own (the workflow's step, run as
//! written, with the `fake-gh` binary on its PATH).

mod commands;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Deref;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use serde_json::{json, Value};

use self::commands::{api, mutation_kind, refuse, release, snapshot};
use super::http::{Reply, Request, Server};
use crate::digest::hex;
use crate::gh::{Answer, Gh};

/// What a download address serves instead of the release's file.
#[derive(Clone, Debug)]
pub enum Served {
    /// A status and no body.
    Status(u16),
    /// A body, with 200, whatever the release holds.
    Body(Vec<u8>),
    /// The connection dropped, with no answer.
    Reset,
    /// A redirect to another address, as GitHub's downloads are.
    Redirect(String),
}

impl From<u16> for Served {
    fn from(status: u16) -> Self {
        Served::Status(status)
    }
}

impl From<&str> for Served {
    fn from(body: &str) -> Self {
        Served::Body(body.as_bytes().to_vec())
    }
}

impl From<String> for Served {
    fn from(body: String) -> Self {
        Served::Body(body.into_bytes())
    }
}

/// When an armed change is made: an event of the run, which the code under test still reaches
/// whatever it makes of the change, never a count of the listings it makes.
#[derive(Clone, Debug)]
pub enum When {
    /// Before the `nth` public read since it was armed is served (1 for the first). The reads of
    /// an address are the fixed code's own: three ways to ask for it.
    PublicRead(usize),
    /// Before the call that follows public reads, the `nth` time one does: the last read of a
    /// proof (the first, for a command that proves once; each in turn for one that proves twice).
    CallAfterReads(usize),
    /// Before the first call that has this text in it.
    Call(String),
    /// After the first call that has this text in it took effect.
    AfterCall(String),
}

type Change = Box<dyn FnOnce(&Handle) + Send>;

/// A change a test armed, and whether it has fired.
struct Armed {
    name: String,
    when: When,
    change: Option<Change>,
    saw_read: bool,
    turns: usize,
}

/// What the run does that an armed change waits on.
enum Seen<'a> {
    Read,
    Call(&'a str),
    Applied(&'a str),
}

/// The payload of the panic that stands for the process ending inside a call: a test catches it,
/// and nothing of the publisher runs after.
#[derive(Debug)]
pub struct Stopped;

type Sometimes = Arc<Mutex<dyn FnMut() -> Option<Served> + Send>>;
type Failing = Arc<Mutex<dyn FnMut(&[String], usize) -> Option<String> + Send>>;
type FailingReads = Arc<Mutex<dyn FnMut(&str, usize) -> Option<Served> + Send>>;
type Watcher = Arc<dyn Fn(&Handle) + Send + Sync>;

#[derive(Clone)]
enum Override {
    Always(Served),
    /// Asked on each request: what it serves then, or nothing, for the release's file.
    Sometimes(Sometimes),
}

#[derive(Clone)]
struct Asset {
    id: u64,
    data: Vec<u8>,
}

#[derive(Clone)]
struct Model {
    id: u64,
    draft: bool,
    prerelease: bool,
    title: String,
    notes: String,
    /// In the order they were made; a renamed asset moves to the end.
    assets: Vec<(String, Asset)>,
}

#[derive(Clone)]
struct Commit {
    tree: String,
    parents: Vec<String>,
    message: String,
}

/// The git data of the repository.
#[derive(Clone, Default)]
struct Git {
    blobs: HashMap<String, Vec<u8>>,
    /// A tree's files: path to blob id.
    trees: HashMap<String, BTreeMap<String, String>>,
    commits: HashMap<String, Commit>,
    refs: BTreeMap<String, String>,
    /// The branches a ruleset binds: no deletion, no update that is not a fast-forward.
    protected: BTreeSet<String>,
    /// Trees are cut short when asked for.
    truncate_trees: bool,
    serial: u64,
}

/// A release as the tests give it: whether it is a draft or a prerelease, and
/// its assets (name to bytes).
#[derive(Default)]
pub struct Spec {
    draft: bool,
    prerelease: bool,
    assets: Vec<(String, Vec<u8>)>,
}

impl Spec {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn draft(mut self) -> Self {
        self.draft = true;
        self
    }

    pub fn prerelease(mut self) -> Self {
        self.prerelease = true;
        self
    }

    /// These assets, in this order.
    pub fn assets<N: AsRef<str>, D: AsRef<[u8]>>(
        mut self,
        assets: impl IntoIterator<Item = (N, D)>,
    ) -> Self {
        self.assets.extend(
            assets
                .into_iter()
                .map(|(name, data)| (name.as_ref().to_string(), data.as_ref().to_vec())),
        );
        self
    }
}

/// A release's state after a call: whether it is a draft, and its assets' names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub draft: bool,
    pub assets: Vec<String>,
}

/// One `gh` call: its arguments, how it ended, and every release after it.
#[derive(Clone, Debug)]
pub struct Call {
    pub args: Vec<String>,
    pub status: i32,
    pub after: BTreeMap<String, Snapshot>,
}

/// What happened, in order: a call of `gh` (with the kind of change it makes, where it makes
/// one), or a public address read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Gh {
        args: Vec<String>,
        change: Option<&'static str>,
    },
    Public(String),
}

/// The data of the simulated GitHub, to start again from.
#[derive(Clone)]
pub struct Saved {
    releases: BTreeMap<String, Model>,
    git: Git,
    next_id: u64,
}

struct State {
    releases: BTreeMap<String, Model>,
    git: Git,
    page_size: usize,
    failing_pages: BTreeSet<usize>,
    hidden_digests: BTreeSet<u64>,
    all_digests_hidden: bool,
    hidden_sizes: BTreeSet<u64>,
    /// How many reads of a raw file still serve the previous commit's bytes after a move.
    raw_lag: usize,
    lagging: HashMap<(String, String), (Vec<u8>, usize)>,
    overrides: HashMap<String, Override>,
    /// Bodies a path serves to a request whose `Accept-Encoding` is exactly this, as a host that
    /// varies on the header does.
    by_encoding: HashMap<(String, String), Vec<u8>>,
    /// The `Accept-Encoding` of each request, in order (none where it sent none).
    encodings: Vec<Option<String>>,
    requests: Vec<String>,
    trace: Vec<Call>,
    events: Vec<Event>,
    bodies: Vec<(String, Vec<u8>)>,
    mutations: BTreeMap<&'static str, usize>,
    failing: Option<Failing>,
    failing_after: Option<Failing>,
    failing_reads: Option<FailingReads>,
    stop: Option<(usize, bool)>,
    watchers: Vec<Watcher>,
    calls: usize,
    read_calls: usize,
    next_id: u64,
}

impl State {
    fn new() -> Self {
        Self {
            releases: BTreeMap::new(),
            git: Git::default(),
            page_size: 100,
            failing_pages: BTreeSet::new(),
            hidden_digests: BTreeSet::new(),
            all_digests_hidden: false,
            hidden_sizes: BTreeSet::new(),
            raw_lag: 0,
            lagging: HashMap::new(),
            overrides: HashMap::new(),
            by_encoding: HashMap::new(),
            encodings: Vec::new(),
            requests: Vec::new(),
            trace: Vec::new(),
            events: Vec::new(),
            bodies: Vec::new(),
            mutations: BTreeMap::new(),
            failing: None,
            failing_after: None,
            failing_reads: None,
            stop: None,
            watchers: Vec::new(),
            calls: 0,
            read_calls: 0,
            next_id: 1000,
        }
    }

    fn size_hidden(&self, id: u64) -> bool {
        self.hidden_sizes.contains(&id)
    }

    fn digest_hidden(&self, id: u64) -> bool {
        self.all_digests_hidden || self.hidden_digests.contains(&id)
    }

    /// The bytes of `path` in the commit `commit`.
    fn file_at(&self, commit: &str, path: &str) -> Option<Vec<u8>> {
        let tree = self.git.trees.get(&self.git.commits.get(commit)?.tree)?;
        self.git.blobs.get(tree.get(path)?).cloned()
    }

    /// A branch moved from `old` to `new`: for a while the raw host serves what it served.
    fn moved(&mut self, branch: &str, old: Option<&str>, _new: &str) {
        let Some(old) = old else {
            return;
        };
        if self.raw_lag == 0 {
            return;
        }
        let Some(commit) = self.git.commits.get(old) else {
            return;
        };
        let Some(tree) = self.git.trees.get(&commit.tree) else {
            return;
        };
        for (path, id) in tree {
            if let Some(bytes) = self.git.blobs.get(id) {
                for encoding in ["plain", "gzip"] {
                    self.lagging.insert(
                        (format!("{branch}/{path}"), encoding.to_string()),
                        (bytes.clone(), self.raw_lag),
                    );
                }
            }
        }
    }
}

struct Inner {
    repo: String,
    base: OnceLock<String>,
    state: Mutex<State>,
    /// Apart from the data, so that no [`Handle::restore`] forgets one that has not fired.
    armed: Mutex<Vec<Armed>>,
}

/// GitHub, to ask and to change: what a test and its closures hold.
#[derive(Clone)]
pub struct Handle(Arc<Inner>);

/// GitHub, serving on loopback until it is dropped.
pub struct Github {
    handle: Handle,
    _server: Server,
}

impl Deref for Github {
    type Target = Handle;

    fn deref(&self) -> &Handle {
        &self.handle
    }
}

impl Gh for Github {
    fn run(&self, args: &[String], cwd: &Path) -> Answer {
        self.handle.gh(args, cwd)
    }
}

impl Gh for Handle {
    fn run(&self, args: &[String], cwd: &Path) -> Answer {
        self.gh(args, cwd)
    }
}

impl Github {
    /// GitHub as `ngvoicu/consensflow`, with no release yet.
    pub fn start() -> Self {
        let handle = Handle(Arc::new(Inner {
            repo: "ngvoicu/consensflow".to_string(),
            base: OnceLock::new(),
            state: Mutex::new(State::new()),
            armed: Mutex::default(),
        }));
        let serving = handle.clone();
        let server = Server::start(Arc::new(move |request| serving.answer(request)));
        let _ = handle.0.base.set(server.base());
        Self {
            handle,
            _server: server,
        }
    }

    /// A handle that outlives the borrow, for a closure the simulator calls.
    pub fn handle(&self) -> Handle {
        self.handle.clone()
    }
}

/// A proof that can't fail is no proof, and a test whose change never happens is no test: an
/// armed change that never fired fails the test as its GitHub goes.
impl Drop for Github {
    fn drop(&mut self) {
        let unfired = self.handle.unfired();
        if !unfired.is_empty() && !std::thread::panicking() {
            panic!("armed and never fired: {}", unfired.join(", "));
        }
    }
}

fn respond(status: u16, body: Vec<u8>) -> Reply {
    Reply::Respond {
        status,
        headers: Vec::new(),
        body,
    }
}

impl Handle {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().expect("the simulator's state")
    }

    /// Arms the change `name`: it is made once, at `when`, and the test fails if it never is.
    pub fn arm(&self, name: &str, when: When, change: impl FnOnce(&Handle) + Send + 'static) {
        self.0.armed.lock().expect("the armed changes").push(Armed {
            name: name.to_string(),
            when,
            change: Some(Box::new(change)),
            saw_read: false,
            turns: 0,
        });
    }

    /// The armed changes that have not been made.
    pub fn unfired(&self) -> Vec<String> {
        self.0
            .armed
            .lock()
            .expect("the armed changes")
            .iter()
            .filter(|armed| armed.change.is_some())
            .map(|armed| armed.name.clone())
            .collect()
    }

    /// Makes the armed changes whose event `seen` is.
    fn due(&self, seen: Seen) {
        let due: Vec<Change> = {
            let mut armed = self.0.armed.lock().expect("the armed changes");
            armed
                .iter_mut()
                .filter_map(|armed| {
                    armed.change.as_ref()?;
                    let now = match (&armed.when, &seen) {
                        (When::PublicRead(nth), Seen::Read) => {
                            armed.turns += 1;
                            armed.turns == *nth
                        }
                        (When::CallAfterReads(_), Seen::Read) => {
                            armed.saw_read = true;
                            false
                        }
                        (When::CallAfterReads(nth), Seen::Call(_)) => {
                            if std::mem::take(&mut armed.saw_read) {
                                armed.turns += 1;
                                armed.turns == *nth
                            } else {
                                false
                            }
                        }
                        (When::Call(text), Seen::Call(call))
                        | (When::AfterCall(text), Seen::Applied(call)) => call.contains(text),
                        _ => false,
                    };
                    if now {
                        armed.change.take()
                    } else {
                        None
                    }
                })
                .collect()
        };
        for change in due {
            change(self);
        }
    }

    /// Where files are downloaded from: `<base>/<tag>/<name>`.
    pub fn base(&self) -> &str {
        self.0.base.get().map_or("", String::as_str)
    }

    /// Where the branch `branch` is served: `<raw>/<path>`, as raw.githubusercontent.com serves
    /// `…/<repo>/refs/heads/<branch>/<path>`.
    pub fn raw_base(&self, branch: &str) -> String {
        format!("{}/{}/refs/heads/{branch}", self.base(), self.0.repo)
    }

    /// `<owner>/<repo>`.
    pub fn repo(&self) -> &str {
        &self.0.repo
    }

    /// One `gh` call, in the folder `cwd`.
    pub fn gh(&self, args: &[String], cwd: &Path) -> Answer {
        let kind = mutation_kind(args);
        let line = args.join(" ");
        self.due(Seen::Call(&line));
        let (index, failing, failing_after, stop) = {
            let mut state = self.state();
            let index = state.calls;
            state.calls += 1;
            state.events.push(Event::Gh {
                args: args.to_vec(),
                change: kind,
            });
            if let Some(kind) = kind {
                *state.mutations.entry(kind).or_default() += 1;
            }
            (
                index,
                state.failing.clone(),
                state.failing_after.clone(),
                state.stop,
            )
        };
        if stop == Some((index, false)) {
            std::panic::panic_any(Stopped);
        }
        // Asked with the state free: it may be a closure that changes a release.
        let why = failing.and_then(|failing| {
            let mut failing = failing.lock().expect("the failing closure");
            failing(args, index)
        });
        let answer = match why {
            Some(why) => refuse(&why, 1),
            None => {
                let mut state = self.state();
                let (group, rest) = args
                    .split_first()
                    .map_or(("", &[][..]), |(group, rest)| (group.as_str(), rest));
                let answer = match group {
                    "release" => match rest.split_first() {
                        Some((verb, rest)) => release(&mut state, self.repo(), verb, rest, cwd),
                        None => Err("the simulator does not know gh release undefined".to_string()),
                    },
                    "api" => api(&mut state, self.repo(), rest, cwd),
                    other => Err(format!("the simulator does not know gh {other}")),
                };
                answer.unwrap_or_else(|message| refuse(&message, 2))
            }
        };
        let applied = answer.status == 0 && kind.is_some();
        if answer.status == 0 {
            self.due(Seen::Applied(&line));
        }
        // A call GitHub carried out and whose reply was lost: it is applied, and fails.
        let answer = match (answer.status, failing_after) {
            (0, Some(failing)) => {
                let mut failing = failing.lock().expect("the failing closure");
                match failing(args, index) {
                    Some(why) => refuse(&why, 1),
                    None => answer,
                }
            }
            _ => answer,
        };
        let watchers = {
            let mut state = self.state();
            let after = snapshot(&state);
            state.trace.push(Call {
                args: args.to_vec(),
                status: answer.status,
                after,
            });
            if applied {
                state.watchers.clone()
            } else {
                Vec::new()
            }
        };
        for watcher in watchers {
            watcher(self);
        }
        if stop == Some((index, true)) {
            std::panic::panic_any(Stopped);
        }
        answer
    }

    /// Every call so far: its arguments.
    pub fn calls(&self) -> Vec<Vec<String>> {
        self.state()
            .trace
            .iter()
            .map(|call| call.args.clone())
            .collect()
    }

    /// Every call so far, with how it ended and every release after it.
    pub fn trace(&self) -> Vec<Call> {
        self.state().trace.clone()
    }

    /// What happened, in order: the `gh` calls and the public addresses read.
    pub fn events(&self) -> Vec<Event> {
        self.state().events.clone()
    }

    /// Every body a feed address (a path ending in `latest.json`) served with a 200, in order: what
    /// an app asking at any time got, stale ones included.
    pub fn bodies(&self) -> Vec<(String, Vec<u8>)> {
        self.state().bodies.clone()
    }

    /// How many calls that change something were made, by kind.
    pub fn mutations(&self) -> BTreeMap<&'static str, usize> {
        self.state().mutations.clone()
    }

    /// How many calls that change something were made.
    pub fn mutation_count(&self) -> usize {
        self.state().mutations.values().sum()
    }

    /// The download and raw addresses asked for, in order.
    pub fn requests(&self) -> Vec<String> {
        self.state().requests.clone()
    }

    /// A release as it already is.
    pub fn release(&self, tag: &str, spec: Spec) {
        let mut state = self.state();
        let id = state.next_id;
        state.next_id += 1;
        let assets = spec
            .assets
            .into_iter()
            .map(|(name, data)| {
                let id = state.next_id;
                state.next_id += 1;
                (name, Asset { id, data })
            })
            .collect();
        state.releases.insert(
            tag.to_string(),
            Model {
                id,
                draft: spec.draft,
                prerelease: spec.prerelease,
                title: tag.to_string(),
                notes: String::new(),
                assets,
            },
        );
    }

    /// An asset's bytes replaced where it is, as no `gh` call does: a file that
    /// is not the one uploaded.
    pub fn put(&self, tag: &str, name: &str, data: impl AsRef<[u8]>) {
        let mut state = self.state();
        let one = state.releases.get_mut(tag).expect("the release is there");
        let (_, asset) = one
            .assets
            .iter_mut()
            .find(|(held, _)| held == name)
            .expect("the asset is there");
        asset.data = data.as_ref().to_vec();
    }

    /// The asset `name` of `tag` set to `data`, made if the release holds none (with a new id).
    pub fn set_asset(&self, tag: &str, name: &str, data: impl AsRef<[u8]>) {
        let mut state = self.state();
        let id = state.next_id;
        state.next_id += 1;
        let one = state.releases.get_mut(tag).expect("the release is there");
        one.assets.retain(|(held, _)| held != name);
        one.assets.push((
            name.to_string(),
            Asset {
                id,
                data: data.as_ref().to_vec(),
            },
        ));
    }

    /// The API's number of the asset `name` of `tag`, if the release holds one.
    pub fn asset_id(&self, tag: &str, name: &str) -> Option<u64> {
        let state = self.state();
        let one = state.releases.get(tag)?;
        one.assets
            .iter()
            .find(|(held, _)| held == name)
            .map(|(_, asset)| asset.id)
    }

    /// An asset gone where it is, as no `gh` call of the publisher does: a file
    /// somebody else deleted.
    pub fn remove(&self, tag: &str, name: &str) {
        let mut state = self.state();
        let one = state.releases.get_mut(tag).expect("the release is there");
        one.assets.retain(|(held, _)| held != name);
    }

    /// A release gone, as no `gh` call of the publisher does.
    pub fn remove_release(&self, tag: &str) {
        self.state().releases.remove(tag);
    }

    pub fn has(&self, tag: &str) -> bool {
        self.state().releases.contains_key(tag)
    }

    pub fn is_draft(&self, tag: &str) -> bool {
        self.state().releases[tag].draft
    }

    pub fn is_prerelease(&self, tag: &str) -> bool {
        self.state().releases[tag].prerelease
    }

    /// A release's title changed where it is, as no `gh` call of the publisher does.
    pub fn retitle(&self, tag: &str, title: &str) {
        let mut state = self.state();
        let one = state.releases.get_mut(tag).expect("the release is there");
        one.title = title.to_string();
    }

    pub fn title(&self, tag: &str) -> String {
        self.state().releases[tag].title.clone()
    }

    pub fn notes(&self, tag: &str) -> String {
        self.state().releases[tag].notes.clone()
    }

    /// The names of a release's assets, sorted; none where there is no release.
    pub fn names(&self, tag: &str) -> Option<Vec<String>> {
        let state = self.state();
        let one = state.releases.get(tag)?;
        let mut names: Vec<String> = one.assets.iter().map(|(name, _)| name.clone()).collect();
        names.sort();
        Some(names)
    }

    /// An asset's bytes, if the release holds it.
    pub fn asset(&self, tag: &str, name: &str) -> Option<Vec<u8>> {
        let state = self.state();
        let one = state.releases.get(tag)?;
        let (_, asset) = one.assets.iter().find(|(held, _)| held == name)?;
        Some(asset.data.clone())
    }

    /// An asset's text; the release holds it.
    pub fn asset_text(&self, tag: &str, name: &str) -> String {
        String::from_utf8_lossy(&self.asset(tag, name).expect("the asset is there")).into_owned()
    }

    /// The listing lists no digest for the asset `name` of `tag` from now on.
    pub fn hide_digest(&self, tag: &str, name: &str) {
        let mut state = self.state();
        let id = state
            .releases
            .get(tag)
            .and_then(|one| one.assets.iter().find(|(held, _)| held == name))
            .map(|(_, asset)| asset.id)
            .expect("the asset is there");
        state.hidden_digests.insert(id);
    }

    /// The listing lists no digest at all, or lists them again.
    pub fn hide_all_digests(&self, hidden: bool) {
        self.state().all_digests_hidden = hidden;
    }

    /// The listing gives no size for the asset `name` of `tag` from now on.
    pub fn hide_size(&self, tag: &str, name: &str) {
        let id = self.asset_id(tag, name).expect("the asset is there");
        self.state().hidden_sizes.insert(id);
    }

    /// The listing holds at most `size` releases a page, whatever the caller asks.
    pub fn page_size(&self, size: usize) {
        self.state().page_size = size;
    }

    /// The listing page `page` fails from now on.
    pub fn fail_page(&self, page: usize) {
        self.state().failing_pages.insert(page);
    }

    /// Reading the asset `name` of `tag` through the API fails from now on, with `why`.
    pub fn fail_api_read(&self, tag: &str, name: &str, why: &str) {
        let id = self.asset_id(tag, name).expect("the asset is there");
        let path = format!("repos/{}/releases/assets/{id}", self.repo());
        let why = why.to_string();
        self.fail(move |args, _| {
            (args.first().map(String::as_str) == Some("api") && args.last() == Some(&path))
                .then(|| why.clone())
        });
    }

    /// Every call from now on is asked of `failing(args, index)`: a reason it
    /// fails, or nothing.
    pub fn fail(&self, failing: impl FnMut(&[String], usize) -> Option<String> + Send + 'static) {
        self.state().failing = Some(Arc::new(Mutex::new(failing)));
    }

    /// Every call that mentions `text` fails with `why`, until [`clear_fail`](Self::clear_fail):
    /// a persistent error on one endpoint.
    pub fn fail_endpoint(&self, text: &str, why: &str) {
        let (text, why) = (text.to_string(), why.to_string());
        self.fail(move |args, _| args.join(" ").contains(&text).then(|| why.clone()));
    }

    /// Every download from now on is asked of `failing(path, index)`: what it serves instead of
    /// the release's file, or nothing. `index` counts the downloads asked for since this was set.
    pub fn fail_reads(&self, failing: impl FnMut(&str, usize) -> Option<Served> + Send + 'static) {
        let mut state = self.state();
        state.read_calls = 0;
        state.failing_reads = Some(Arc::new(Mutex::new(failing)));
    }

    /// No download fails any more.
    pub fn clear_fail_reads(&self) {
        self.state().failing_reads = None;
    }

    /// How many `gh` calls, and how many downloads, have been asked for so far.
    pub fn counts(&self) -> (usize, usize) {
        let state = self.state();
        (state.calls, state.requests.len())
    }

    /// Every call from now on is carried out, and then asked of `failing(args, index)`: a reason
    /// its reply is lost (it failed to the caller, and happened), or nothing.
    pub fn fail_after(
        &self,
        failing: impl FnMut(&[String], usize) -> Option<String> + Send + 'static,
    ) {
        self.state().failing_after = Some(Arc::new(Mutex::new(failing)));
    }

    /// No call fails any more, and none stops the process.
    pub fn clear_fail(&self) {
        let mut state = self.state();
        state.failing = None;
        state.failing_after = None;
        state.stop = None;
    }

    /// The process ends inside the call number `index` (counted from the start of the
    /// simulator): before its effect, or after it. What ends is a panic of the payload
    /// [`Stopped`], which the test catches: nothing of the publisher runs after.
    pub fn stop_at(&self, index: usize, after: bool) {
        self.state().stop = Some((index, after));
    }

    /// `watcher` is asked after every call that changed something, with the state as it is then.
    pub fn watch(&self, watcher: impl Fn(&Handle) + Send + Sync + 'static) {
        self.state().watchers.push(Arc::new(watcher));
    }

    /// No watcher is asked any more.
    pub fn unwatch(&self) {
        self.state().watchers.clear();
    }

    /// `path` serves `served` instead of what the release holds.
    pub fn serve(&self, path: &str, served: impl Into<Served>) {
        self.state()
            .overrides
            .insert(path.to_string(), Override::Always(served.into()));
    }

    /// `path` is asked of `serves` on each request: what it serves then, or
    /// nothing, for the release's file.
    pub fn serve_with(&self, path: &str, serves: impl FnMut() -> Option<Served> + Send + 'static) {
        self.state().overrides.insert(
            path.to_string(),
            Override::Sometimes(Arc::new(Mutex::new(serves))),
        );
    }

    /// `path` serves `body` to a request whose `Accept-Encoding` is exactly `header` (`""` for one
    /// that sent none), and what it serves otherwise to any other: a host that varies on the
    /// header.
    pub fn serve_to_encoding(&self, path: &str, header: &str, body: impl AsRef<[u8]>) {
        self.state().by_encoding.insert(
            (path.to_string(), header.to_string()),
            body.as_ref().to_vec(),
        );
    }

    /// The `Accept-Encoding` each request sent, in order.
    pub fn encodings(&self) -> Vec<Option<String>> {
        self.state().encodings.clone()
    }

    /// `path` serves what the release holds again.
    pub fn unserve(&self, path: &str) {
        self.state().overrides.remove(path);
    }

    /// For `reads` reads of each raw file after the branch moves, the raw host serves the file
    /// the branch held before: the cache's lifetime.
    pub fn raw_lag(&self, reads: usize) {
        self.state().raw_lag = reads;
    }

    /// The branch `branch` is under a ruleset (no deletion, no update that is not a fast-forward),
    /// or is not.
    pub fn protect(&self, branch: &str, on: bool) {
        let mut state = self.state();
        if on {
            state.git.protected.insert(branch.to_string());
        } else {
            state.git.protected.remove(branch);
        }
    }

    /// The commit the branch is at.
    pub fn branch_at(&self, branch: &str) -> Option<String> {
        self.state().git.refs.get(branch).cloned()
    }

    /// The bytes of `path` on the branch's head.
    pub fn file_on(&self, branch: &str, path: &str) -> Option<Vec<u8>> {
        let state = self.state();
        let head = state.git.refs.get(branch)?;
        state.file_at(head, path)
    }

    /// The paths on the branch's head.
    pub fn paths_on(&self, branch: &str) -> Vec<String> {
        let state = self.state();
        state
            .git
            .refs
            .get(branch)
            .and_then(|head| state.git.commits.get(head))
            .and_then(|commit| state.git.trees.get(&commit.tree))
            .map(|files| files.keys().cloned().collect())
            .unwrap_or_default()
    }

    /// The commits of the branch, oldest first, each with its files by path.
    pub fn history(&self, branch: &str) -> Vec<BTreeMap<String, Vec<u8>>> {
        let state = self.state();
        let mut chain = Vec::new();
        let mut at = state.git.refs.get(branch).cloned();
        while let Some(commit) = at {
            let Some(found) = state.git.commits.get(&commit) else {
                break;
            };
            let files = state
                .git
                .trees
                .get(&found.tree)
                .map(|tree| {
                    tree.iter()
                        .filter_map(|(path, id)| {
                            Some((path.clone(), state.git.blobs.get(id)?.clone()))
                        })
                        .collect()
                })
                .unwrap_or_default();
            chain.push(files);
            at = found.parents.first().cloned();
        }
        chain.reverse();
        chain
    }

    /// Another writer: `files` set on the branch's head, as a commit on top of it, as no run of
    /// the publisher does.
    pub fn other_writer(&self, branch: &str, files: &[(&str, &[u8])]) -> String {
        let mut state = self.state();
        let head = state.git.refs.get(branch).cloned();
        let mut tree = head
            .as_ref()
            .and_then(|head| state.git.commits.get(head))
            .and_then(|commit| state.git.trees.get(&commit.tree).cloned())
            .unwrap_or_default();
        for (path, bytes) in files {
            let id = crate::digest::git_blob_id(bytes);
            state.git.blobs.insert(id.clone(), bytes.to_vec());
            tree.insert((*path).to_string(), id);
        }
        state.git.serial += 1;
        let tree_id =
            crate::digest::sha1_hex(format!("tree {tree:?} {}", state.git.serial).as_bytes());
        state.git.trees.insert(tree_id.clone(), tree);
        let commit_id =
            crate::digest::sha1_hex(format!("other {tree_id} {}", state.git.serial).as_bytes());
        state.git.commits.insert(
            commit_id.clone(),
            Commit {
                tree: tree_id,
                parents: head.iter().cloned().collect(),
                message: "another writer".to_string(),
            },
        );
        state.git.refs.insert(branch.to_string(), commit_id.clone());
        commit_id
    }

    /// The commit `id` made to name another parent, which GitHub never does: for the test of
    /// what reads it again.
    pub fn rewrite_commit(&self, id: &str) {
        if let Some(commit) = self.state().git.commits.get_mut(id) {
            commit.parents.push(id.to_string());
        }
    }

    /// The tree of the commit `id` made to hold one more file under the same tree id.
    pub fn rewrite_tree_of(&self, id: &str) {
        let mut state = self.state();
        let Some(tree) = state.git.commits.get(id).map(|commit| commit.tree.clone()) else {
            return;
        };
        let blob = crate::digest::git_blob_id(b"added");
        state.git.blobs.insert(blob.clone(), b"added".to_vec());
        if let Some(files) = state.git.trees.get_mut(&tree) {
            files.insert("added".to_string(), blob);
        }
    }

    /// The blob `id` made to hold `bytes`, which are not the ones that hash to it.
    pub fn corrupt_blob(&self, id: &str, bytes: &[u8]) {
        self.state()
            .git
            .blobs
            .insert(id.to_string(), bytes.to_vec());
    }

    /// A tree is cut short when asked for, or is not.
    pub fn truncate_trees(&self, on: bool) {
        self.state().git.truncate_trees = on;
    }

    /// Every fault gone: no failing call, no stop, no served override, no failing page, no hidden
    /// digest, no lagging cache, the listing whole again. The data and the counts stay.
    pub fn clear_faults(&self) {
        let mut state = self.state();
        state.failing = None;
        state.failing_after = None;
        state.failing_reads = None;
        state.stop = None;
        state.overrides.clear();
        state.by_encoding.clear();
        state.failing_pages.clear();
        state.hidden_digests.clear();
        state.hidden_sizes.clear();
        state.all_digests_hidden = false;
        state.page_size = 100;
        state.raw_lag = 0;
        state.lagging.clear();
        state.git.truncate_trees = false;
    }

    /// The data as it is now.
    pub fn snapshot(&self) -> Saved {
        let state = self.state();
        Saved {
            releases: state.releases.clone(),
            git: state.git.clone(),
            next_id: state.next_id,
        }
    }

    /// The data as `saved` had it, and nothing else of what happened since: no fault, no
    /// override, no watcher, no count.
    pub fn restore(&self, saved: &Saved) {
        let mut fresh = State::new();
        fresh.releases = saved.releases.clone();
        fresh.git = saved.git.clone();
        fresh.next_id = saved.next_id;
        *self.state() = fresh;
    }

    /// An HTTP request: a `gh` call from a process of its own, or a download.
    fn answer(&self, request: Request) -> Reply {
        if request.method == "POST" && request.path == "/__gh" {
            let Ok(call) = serde_json::from_slice::<Value>(&request.body) else {
                return respond(400, Vec::new());
            };
            let args: Vec<String> = call["args"]
                .as_array()
                .map(|args| {
                    args.iter()
                        .filter_map(|arg| arg.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let cwd = call["cwd"].as_str().unwrap_or(".").to_string();
            let answer = self.gh(&args, Path::new(&cwd));
            let body = json!({"status": answer.status, "stdout": hex(&answer.stdout), "stderr": answer.stderr});
            return respond(200, body.to_string().into_bytes());
        }
        self.due(Seen::Read);
        let encoding = if request
            .header("accept-encoding")
            .is_some_and(|value| value.contains("gzip"))
        {
            "gzip"
        } else {
            "plain"
        };
        let header = request.header("accept-encoding").map(str::to_string);
        let exact = {
            let mut state = self.state();
            state.encodings.push(header.clone());
            // A request that sent no header is the one `serve_to_encoding` names with "".
            state
                .by_encoding
                .get(&(request.path.clone(), header.clone().unwrap_or_default()))
                .cloned()
        };
        if let Some(body) = exact {
            let mut state = self.state();
            state.requests.push(request.path.clone());
            state.events.push(Event::Public(request.path.clone()));
            if request.path.ends_with("latest.json") {
                state.bodies.push((request.path.clone(), body.clone()));
            }
            return respond(200, body);
        }
        let (instead, failing) = {
            let mut state = self.state();
            state.requests.push(request.path.clone());
            state.events.push(Event::Public(request.path.clone()));
            let index = state.read_calls;
            state.read_calls += 1;
            (
                state.overrides.get(&request.path).cloned(),
                state.failing_reads.clone().map(|failing| (failing, index)),
            )
        };
        let instead = match failing {
            Some((failing, index)) => {
                let served = {
                    let mut failing = failing.lock().expect("the failing closure");
                    failing(&request.path, index)
                };
                served.map(Override::Always).or(instead)
            }
            None => instead,
        };
        // Asked with the state free, as `gh`'s closure is.
        let forced = match instead {
            None => None,
            Some(Override::Always(served)) => Some(served),
            Some(Override::Sometimes(serves)) => {
                let mut serves = serves.lock().expect("the serving closure");
                serves()
            }
        };
        if matches!(forced, Some(Served::Reset)) {
            return Reply::Drop;
        }
        let file = self.file_for(&request.path, encoding);
        let served = match (forced, file) {
            (Some(Served::Status(status)), _) => return respond(status, Vec::new()),
            (Some(Served::Redirect(to)), _) => {
                return Reply::Respond {
                    status: 302,
                    headers: vec![("Location".to_string(), to)],
                    body: Vec::new(),
                }
            }
            (Some(Served::Body(body)), _) => body,
            (Some(Served::Reset), _) => return Reply::Drop,
            (None, Some(data)) => data,
            (None, None) => return respond(404, Vec::new()),
        };
        if request.path.ends_with("latest.json") {
            self.state()
                .bodies
                .push((request.path.clone(), served.clone()));
        }
        respond(200, served)
    }

    /// What `path` serves where nothing forces it: a branch's file (the raw host, with its
    /// cache), or a public release's file.
    fn file_for(&self, path: &str, encoding: &str) -> Option<Vec<u8>> {
        let raw = format!("/{}/refs/heads/", self.repo());
        if let Some(rest) = path.strip_prefix(&raw) {
            let (branch, file) = rest.split_once('/')?;
            let mut state = self.state();
            let key = (format!("{branch}/{file}"), encoding.to_string());
            if let Some((old, left)) = state.lagging.get_mut(&key) {
                if *left > 0 {
                    *left -= 1;
                    return Some(old.clone());
                }
            }
            let head = state.git.refs.get(branch)?;
            return state.file_at(head, file);
        }
        let (tag, name) = path
            .strip_prefix('/')?
            .split_once('/')
            .filter(|(tag, name)| !tag.is_empty() && !name.is_empty() && !name.contains('/'))?;
        let state = self.state();
        let one = state.releases.get(tag).filter(|one| !one.draft)?;
        let (_, asset) = one.assets.iter().find(|(held, _)| held == name)?;
        Some(asset.data.clone())
    }
}
