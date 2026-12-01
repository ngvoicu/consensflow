//! The sweep: the setup, then Stable's bridge before, between and after Alpha's bridge and the
//! alpha that raises the minimum, then the stable that raises it, each in its own order; and for
//! each step (`init`; for each release `release publish`, `feeds offer`; `feeds freeze` after a
//! bridge) a fault at every remote call in turn, and the faults of the design's model:
//!
//! | | Fault | Where |
//! |---|---|---|
//! | F1 | the call fails with no effect | every `gh` call |
//! | F2 | the call takes effect and its answer is lost | every call that writes |
//! | F3 | the process stops: before the call, and after its effect | every call |
//! | F4 | F2, then the next state read fails: once, three times, for good | every call that writes |
//! | F5 | a failure during recovery: each call of the rerun fails, F1 and F2 | after each fault that writes |
//! | F6 | a persistent error on one endpoint, the ones the step does not write included | the ref, each old feed's release, each named release, the listing, the git objects |
//! | F7 | a public address serves an earlier file, a 404 or a 503: for 6 reads, and for good; or an earlier file to one way of asking (no `Accept-Encoding`, `identity`, `gzip`) | each of the five addresses and the archive, each alone |
//! | F8 | a listing without digests: one asset, and all | every step |
//! | F9 | a draft the listing shows; a listing page that fails | publish, init, offer |
//! | F10 | another writer moves the branch between the plan and the write | init, offer |
//!
//! The faults are not cleared before the assertions about the run itself are read. The oracle is
//! this file's own model of the releases that were published and of the apps; it calls none of the
//! publisher's checks but `document_problems`, for A9.
//!
//! - A1, the new feeds are never missing: after every state change from `init` on, the branch
//!   holds both files and each is an authentic, valid document of a release that was published.
//! - A2, the old feeds: after every state change each holds an authentic `latest.json`, except
//!   between a freeze's two renames. A run that ends there exits non-zero, says so in its first
//!   line, which is the one command that closes it; a freeze that finds the window writes nothing,
//!   and that command (`feeds close`) and then the freeze restore the file. The cases that end
//!   there are listed.
//! - A3, forward only: no feed's version goes down at any change.
//! - A4, the ceilings: no old feed ever names more than its pin or declares above 13.5;
//!   `update-alpha` never changes.
//! - A5, no app is offered what its Mac can't run: every body a public address served at any time,
//!   stale ones included, declares a minimum an app that cannot check one can run.
//! - A6, green means proved: when `init`, `offer` or `freeze` exits 0 (a tag's publication claims only its own release and archive, and reads no feed), the faults still in place, each of the five
//!   public addresses serves exactly what the API holds.
//! - A7, checks before writes: a run refused by its plan made no mutating call and read no public
//!   address.
//! - A8, it converges: faults cleared, the same command succeeds, and a third run makes no
//!   mutating call of any kind, titles included.
//! - A9, every body is usable: every document a public address served validates.
//! - The starts of the table still end at the newest release their Mac can run.
//!
//! Beside the three orders, `close_under_every_fault_…` runs `feeds close` under the faults of F1
//! to F3 at each of its calls, on both channels, from a window a freeze left; and
//! `floor_and_proof` (T-2194's findings 24, 26 and 28) holds the release of every step of the road
//! to the macOS its archive's own bytes say, an archive that changes during the proof, and the
//! retained releases.

// A failure in a test is the test's answer.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::too_many_lines)]

use std::collections::BTreeMap;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Once};

use cf_publish::read::{body, Encoding};
use cf_publish::testing::bridges::{today, Checkpoint, World, BRANCH};
use cf_publish::testing::{
    archive_bytes, archive_name, built_files, latest_json, v, Event, Handle, Served, Spec, Stopped,
    AFTER_GUARD, AFTER_STABLE_GUARD, ALPHA_BEFORE, BRIDGE, GUARD, OLDER, STABLE_BEFORE,
    STABLE_GUARD,
};
use cf_publish::valid::document_problems;
use cf_publish::version::{Channel, Version};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Init,
    Publish(&'static str),
    Offer(&'static str),
    Freeze(Channel),
}

impl Step {
    fn label(self) -> String {
        match self {
            Step::Init => "init".to_string(),
            Step::Publish(version) => format!("publish {version}"),
            Step::Offer(version) => format!("offer {version}"),
            Step::Freeze(channel) => format!("freeze {}", channel.name()),
        }
    }
}

/// The two alphas keep their order; Stable's bridge goes in at `stable_bridge_after` of them.
fn order_of(stable_bridge_after: usize) -> Vec<Step> {
    let mut steps = vec![Step::Init];
    let release = |steps: &mut Vec<Step>, version: &'static str, freeze: Option<Channel>| {
        steps.push(Step::Publish(version));
        steps.push(Step::Offer(version));
        if let Some(channel) = freeze {
            steps.push(Step::Freeze(channel));
        }
    };
    if stable_bridge_after == 0 {
        release(&mut steps, STABLE_GUARD, Some(Channel::Stable));
    }
    release(&mut steps, GUARD, Some(Channel::Alpha));
    if stable_bridge_after == 1 {
        release(&mut steps, STABLE_GUARD, Some(Channel::Stable));
    }
    release(&mut steps, AFTER_GUARD, None);
    if stable_bridge_after == 2 {
        release(&mut steps, STABLE_GUARD, Some(Channel::Stable));
    }
    release(&mut steps, AFTER_STABLE_GUARD, None);
    steps
}

fn world() -> World {
    cf_publish::read::in_process(true);
    let world = today();
    world.declares(AFTER_GUARD, "15.4");
    world.declares(AFTER_STABLE_GUARD, "15.4");
    // A public address that is wrong for six reads is waited out; one wrong for good is not.
    world.patient(8);
    world
}

fn run(world: &World, step: Step) -> Result<(), String> {
    match step {
        Step::Init => world.init().map(|_| ()),
        Step::Publish(version) => world.publish_and_prove(version).map(|_| ()),
        Step::Offer(version) => world.offer(version).map(|_| ()),
        Step::Freeze(channel) => world.freeze(channel).map(|_| ()),
    }
    .map_err(|failure| failure.to_string())
}

/// How a faulted run ended.
#[derive(Debug)]
enum Ended {
    Green,
    Refused(String),
    Stopped,
}

/// The step as its operator runs it to its end: a freeze that finds its feed in the window writes
/// nothing and prints the one command that closes it; that command is run, and the freeze again.
fn converge(world: &World, step: Step) -> Result<(), String> {
    match step {
        Step::Freeze(channel) => world
            .freeze_attended(channel)
            .map(|_| ())
            .map_err(|failure| failure.to_string()),
        _ => run(world, step),
    }
}

fn run_caught(world: &World, step: Step) -> Ended {
    quiet_stops();
    match catch_unwind(AssertUnwindSafe(|| run(world, step))) {
        Ok(Ok(())) => Ended::Green,
        Ok(Err(why)) => Ended::Refused(why),
        Err(payload) if payload.is::<Stopped>() => Ended::Stopped,
        Err(payload) => resume_unwind(payload),
    }
}

/// A stop is a panic the sweep catches: it is not printed.
fn quiet_stops() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let default = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if !info.payload().is::<Stopped>() {
                default(info);
            }
        }));
    });
}

// ---- the oracle ----

const OLD: [&str; 3] = ["update-alpha", "feed-alpha", "feed-stable"];

struct Oracle {
    docs: BTreeMap<String, Vec<u8>>,
    pins: BTreeMap<&'static str, Version>,
    first_bridge: Vec<u8>,
    violations: Mutex<Vec<String>>,
    windows: Mutex<Vec<String>>,
    last: Mutex<BTreeMap<String, Version>>,
    changes: AtomicUsize,
}

fn named(bytes: &[u8]) -> Option<Version> {
    cf_publish::version::named_release(bytes)
}

fn declared(bytes: &[u8]) -> Vec<u64> {
    let document: serde_json::Value = serde_json::from_slice(bytes).unwrap_or_default();
    document
        .pointer("/consensflow/minimum_system/macos")
        .and_then(|text| text.as_str())
        .and_then(cf_publish::manifest::numbers)
        .unwrap_or_else(|| vec![13, 5])
}

fn at_most(left: &[u64], right: &[u64]) -> bool {
    cf_publish::manifest::at_most(left, right)
}

impl Oracle {
    fn new(world: &World) -> Arc<Self> {
        let mut docs = BTreeMap::new();
        for version in [OLDER, BRIDGE, ALPHA_BEFORE, STABLE_BEFORE] {
            docs.insert(
                format!("v{version}"),
                built_files(version).text("latest.json").into_bytes(),
            );
        }
        for version in [GUARD, AFTER_GUARD, STABLE_GUARD, AFTER_STABLE_GUARD] {
            docs.insert(format!("v{version}"), world.latest(version).into_bytes());
        }
        let pins = BTreeMap::from([
            ("update-alpha", v(BRIDGE)),
            ("feed-alpha", v(GUARD)),
            ("feed-stable", v(STABLE_GUARD)),
        ]);
        let oracle = Arc::new(Self {
            docs,
            pins,
            first_bridge: world
                .bytes("update-alpha")
                .expect("update-alpha serves its bridge"),
            violations: Mutex::default(),
            windows: Mutex::default(),
            last: Mutex::default(),
            changes: AtomicUsize::new(0),
        });
        // What it has seen so far is what the world is.
        oracle.check(&world.github, "the start");
        oracle.violations.lock().unwrap().clear();
        oracle.windows.lock().unwrap().clear();
        oracle
    }

    fn violate(&self, at: &str, what: String) {
        self.violations
            .lock()
            .unwrap()
            .push(format!("{at}: {what}"));
    }

    fn authentic(&self, bytes: &[u8]) -> Result<Version, String> {
        let version = named(bytes).ok_or("it names no release")?;
        match self.docs.get(&format!("v{version}")) {
            Some(known) if known == bytes => Ok(version),
            Some(_) => Err(format!(
                "it names {version} with bytes that are not that release's"
            )),
            None => Err(format!("it names {version}, which was never published")),
        }
    }

    fn forward(&self, feed: &str, version: Version, at: &str) {
        let mut last = self.last.lock().unwrap();
        if let Some(before) = last.get(feed) {
            if version < *before {
                self.violate(
                    at,
                    format!("A3: {feed} went backward, from {before} to {version}"),
                );
            }
        }
        last.insert(feed.to_string(), version);
    }

    /// The invariants of the state, read from the simulator's own data.
    fn check(&self, github: &Handle, at: &str) {
        self.changes.fetch_add(1, Ordering::SeqCst);
        let at = &format!("{at} (change {})", self.changes.load(Ordering::SeqCst));
        if github.branch_at(BRANCH).is_some() {
            for (name, path) in [
                ("new-alpha", "alpha/latest.json"),
                ("new-stable", "stable/latest.json"),
            ] {
                match github.file_on(BRANCH, path) {
                    None => self.violate(at, format!("A1: the branch holds no {path}")),
                    Some(bytes) => match self.authentic(&bytes) {
                        Err(why) => self.violate(at, format!("A1: {path}: {why}")),
                        Ok(version) => {
                            let json: serde_json::Value =
                                serde_json::from_slice(&bytes).unwrap_or_default();
                            let usable = json["pub_date"].is_string()
                                && json["platforms"]["darwin-aarch64"]["url"]
                                    .as_str()
                                    .is_some_and(|url| url.starts_with("https://github.com/ngvoicu/consensflow/releases/download/v"))
                                && json["platforms"]["darwin-aarch64"]["signature"]
                                    .as_str()
                                    .is_some_and(|signature| !signature.is_empty());
                            if !usable {
                                self.violate(at, format!("A1: {path} is not valid"));
                            }
                            if name == "new-stable" && version.is_prerelease() {
                                self.violate(
                                    at,
                                    format!("A1: the stable feed names the prerelease {version}"),
                                );
                            }
                            self.forward(name, version, at);
                        }
                    },
                }
            }
            for path in github.paths_on(BRANCH) {
                if !["README.md", "alpha/latest.json", "stable/latest.json"]
                    .contains(&path.as_str())
                {
                    self.violate(at, format!("A1: the branch holds {path}"));
                }
            }
        }
        for feed in OLD {
            let Some(bytes) = github.asset(feed, "latest.json") else {
                let mut windows = self.windows.lock().unwrap();
                if windows.last().map(String::as_str) != Some(feed) {
                    windows.push(feed.to_string());
                }
                continue;
            };
            match self.authentic(&bytes) {
                Err(why) => self.violate(at, format!("A2: {feed}: {why}")),
                Ok(version) => {
                    if version > self.pins[feed] {
                        self.violate(
                            at,
                            format!(
                                "A4: {feed} names {version}, above its pin {}",
                                self.pins[feed]
                            ),
                        );
                    }
                    if !at_most(&declared(&bytes), &[13, 5]) {
                        self.violate(at, format!("A4: {feed} declares above 13.5"));
                    }
                    self.forward(feed, version, at);
                }
            }
        }
        if github.asset("update-alpha", "latest.json").as_deref()
            != Some(self.first_bridge.as_slice())
        {
            self.violate(at, "A4: update-alpha changed".to_string());
        }
    }

    fn take_violations(&self) -> Vec<String> {
        std::mem::take(&mut *self.violations.lock().unwrap())
    }

    /// Whether an old feed lacked its file at the last check: ends the run in the window.
    fn in_window(&self, github: &Handle) -> Vec<&'static str> {
        OLD.iter()
            .copied()
            .filter(|feed| github.asset(feed, "latest.json").is_none())
            .collect()
    }
}

/// A5 and A9: every body a feed address served.
fn bodies_hold(github: &Handle, at: &str) -> Vec<String> {
    let mut wrong = Vec::new();
    for (path, bytes) in github.bodies() {
        for problem in document_problems(&bytes, github.repo(), None, None) {
            wrong.push(format!(
                "{at}: A9: {path} served a document that does not validate: {problem}"
            ));
        }
        let old = path.starts_with("/update-") || path.starts_with("/feed-");
        if old {
            if !at_most(&declared(&bytes), &[13, 5]) {
                wrong.push(format!("{at}: A5: {path} served a build that declares above 13.5 to apps that cannot refuse it"));
            }
            let pin = if path.contains("alpha") {
                v(GUARD)
            } else {
                v(STABLE_GUARD)
            };
            let pin = if path.starts_with("/update-") {
                v(BRIDGE)
            } else {
                pin
            };
            if named(&bytes).is_some_and(|version| version > pin) {
                wrong.push(format!("{at}: A5: {path} served a release above its pin"));
            }
        }
    }
    wrong
}

/// A6: with the faults still in place, each of the five public addresses serves what the API holds.
fn proved(world: &World, at: &str) -> Vec<String> {
    let github = &world.github;
    let mut wrong = Vec::new();
    let mut want: Vec<(String, Option<Vec<u8>>)> = Vec::new();
    for path in ["alpha/latest.json", "stable/latest.json"] {
        want.push((
            format!("{}/{path}", github.raw_base(BRANCH)),
            github.file_on(BRANCH, path),
        ));
    }
    for feed in OLD {
        want.push((
            format!("{}/{feed}/latest.json", github.base()),
            github.asset(feed, "latest.json"),
        ));
    }
    for (url, held) in want {
        // Each encoding, asked for exactly: a host that varies on the header serves each its own.
        for encoding in Encoding::ALL {
            match (body(&url, encoding), &held) {
                (Ok(served), Some(held)) if served == *held => {}
                (served, held) => wrong.push(format!(
                    "{at}: A6: the command ended green and {url} ({}) serves {:?}, not what the API holds ({} bytes)",
                    encoding.name(),
                    served.map(|bytes| bytes.len()),
                    held.as_ref().map_or(0, Vec::len)
                )),
            }
        }
    }
    wrong
}

/// The starts of the table end at the newest release their Mac can run.
fn table_holds(world: &World, at: &str) -> Vec<String> {
    let mut wrong = Vec::new();
    for client in world.clients() {
        let (taken, why) = world.walk(&client);
        let end = taken
            .last()
            .cloned()
            .unwrap_or_else(|| client.installed.clone());
        let wanted = world.newest_runnable(&client);
        if end != wanted {
            wrong.push(format!(
                "{at}: {client:?} took {taken:?} and stopped ({why}); the newest its Mac can run is {wanted}"
            ));
        }
    }
    wrong
}

// ---- the faults ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wrong {
    Stale,
    NotFound,
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lasts {
    Six,
    Good,
}

#[derive(Clone, Debug)]
enum Fault {
    Fail(usize),
    Lose(usize),
    StopBefore(usize),
    StopAfter(usize),
    LoseThenUnread(usize, Option<usize>),
    Endpoint(String),
    Public(String, Wrong, Lasts, Vec<u8>),
    Lag(usize),
    /// The request that sends exactly this `Accept-Encoding` (`""`: none at all) is served this
    /// body for good, the others the truth: a host that varies on `Accept-Encoding`.
    FormStale(String, &'static str, Vec<u8>),
    HideAll,
    HideOne(String, String),
    Draft(String),
    Pages,
    Other(Step),
}

fn is_read(args: &[String]) -> bool {
    let call = args.join(" ");
    !call.starts_with("release ") && !call.contains("--method")
}

/// Puts `fault` in place for the run that is about to start: its call numbers count from `base`.
fn install(world: &World, fault: &Fault, base: usize) {
    let github = &world.github;
    match fault {
        Fault::Fail(at) => {
            let at = base + at;
            github.fail(move |_, call| {
                (call == at).then(|| "gh: Service Unavailable (HTTP 503)".to_string())
            });
        }
        Fault::Lose(at) => {
            let at = base + at;
            github.fail_after(move |_, call| {
                (call == at).then(|| "gh: Bad Gateway (HTTP 502)".to_string())
            });
        }
        Fault::StopBefore(at) => github.stop_at(base + at, false),
        Fault::StopAfter(at) => github.stop_at(base + at, true),
        Fault::LoseThenUnread(at, reads) => {
            let at = base + at;
            github.fail_after(move |_, call| {
                (call == at).then(|| "gh: Bad Gateway (HTTP 502)".to_string())
            });
            let failed = Arc::new(AtomicUsize::new(0));
            let reads = *reads;
            github.fail(move |args, call| {
                (call > at
                    && is_read(args)
                    && reads.is_none_or(|k| failed.fetch_add(1, Ordering::SeqCst) < k))
                .then(|| "gh: Bad Gateway (HTTP 502)".to_string())
            });
        }
        Fault::Endpoint(text) => github.fail_endpoint(text, "gh: Internal Server Error (HTTP 500)"),
        Fault::Public(sub, wrong, lasts, stale) => {
            let (sub, wrong, lasts, stale) = (sub.clone(), *wrong, *lasts, stale.clone());
            let seen = Arc::new(AtomicUsize::new(0));
            github.fail_reads(move |path, _| {
                if !path.contains(&sub) {
                    return None;
                }
                let n = seen.fetch_add(1, Ordering::SeqCst);
                if lasts == Lasts::Six && n >= 6 {
                    return None;
                }
                Some(match wrong {
                    Wrong::Stale => Served::Body(stale.clone()),
                    Wrong::NotFound => Served::Status(404),
                    Wrong::Unavailable => Served::Status(503),
                })
            });
        }
        Fault::Lag(reads) => github.raw_lag(*reads),
        Fault::FormStale(path, header, stale) => github.serve_to_encoding(path, header, stale),
        Fault::HideAll => github.hide_all_digests(true),
        Fault::HideOne(tag, name) => {
            if github.asset_id(tag, name).is_some() {
                github.hide_digest(tag, name);
            }
        }
        Fault::Draft(tag) => {
            if !github.has(tag) {
                github.release(
                    tag,
                    Spec::new().draft().assets([("junk.txt", "left behind")]),
                );
            }
        }
        Fault::Pages => {
            github.page_size(2);
            github.fail_page(2);
        }
        Fault::Other(step) => {
            let handle = github.handle();
            let (trigger, files) = match step {
                Step::Init => (
                    "--method POST repos/ngvoicu/consensflow/git/refs".to_string(),
                    vec![
                        (
                            "alpha/latest.json".to_string(),
                            github.asset("feed-alpha", "latest.json").unwrap(),
                        ),
                        (
                            "stable/latest.json".to_string(),
                            github.asset("feed-stable", "latest.json").unwrap(),
                        ),
                    ],
                ),
                Step::Offer(version) => {
                    // What another correct run offering the same release would write: the feeds that
                    // name an older release, and a README that is not the one there.
                    let latest = world.latest(version).into_bytes();
                    let mut files =
                        vec![("README.md".to_string(), b"another run was here\n".to_vec())];
                    for channel in v(version).channels() {
                        let current = github
                            .file_on(BRANCH, world.manifest.path(*channel))
                            .as_deref()
                            .and_then(named);
                        if current.is_some_and(|current| current < v(version)) {
                            files.push((world.manifest.path(*channel).to_string(), latest.clone()));
                        }
                    }
                    (
                        "--method POST repos/ngvoicu/consensflow/git/commits".to_string(),
                        files,
                    )
                }
                _ => return,
            };
            let done = AtomicUsize::new(0);
            github.fail(move |args, _| {
                if args.join(" ").contains(&trigger) && done.fetch_add(1, Ordering::SeqCst) == 0 {
                    let files: Vec<(&str, &[u8])> = files
                        .iter()
                        .map(|(path, bytes)| (path.as_str(), bytes.as_slice()))
                        .collect();
                    handle.other_writer(BRANCH, &files);
                }
                None
            });
        }
    }
}

// ---- the sweep ----

#[derive(Default)]
struct Counts(BTreeMap<(String, &'static str), usize>);

impl Counts {
    fn add(&mut self, step: &str, kind: &'static str) {
        *self.0.entry((step.to_string(), kind)).or_default() += 1;
    }
}

/// What the clean run of a step is made of.
struct Plan {
    /// Each `gh` call: whether it writes.
    calls: Vec<bool>,
}

struct Sweep<'a> {
    world: &'a World,
    steps: &'a [Step],
    index: usize,
    base: &'a Checkpoint,
    counts: &'a mut Counts,
    trials: usize,
    windows: &'a mut Vec<String>,
}

impl Sweep<'_> {
    fn step(&self) -> Step {
        self.steps[self.index]
    }

    fn plan(&self) -> Plan {
        self.world.rewind(self.base);
        run(self.world, self.step()).expect("a clean run");
        let events = self.world.github.events();
        Plan {
            calls: events
                .iter()
                .filter_map(|event| match event {
                    Event::Gh { change, .. } => Some(change.is_some()),
                    Event::Public(_) => None,
                })
                .collect(),
        }
    }

    /// One trial: `faults` are put in place for one run each, in order, then the same step runs
    /// unfaulted until it is green (once), and then a third time. `expect` says how the first
    /// faulted run must end where the design says; `window` whether it may end in a freeze's window.
    fn trial(&mut self, kind: &'static str, label: &str, faults: &[Fault], expect: Option<bool>) {
        self.trials += 1;
        let step = self.step();
        let at = format!("{} with {label}", step.label());
        let world = self.world;
        let github = &world.github;
        world.rewind(self.base);
        let oracle = Oracle::new(world);
        let watched = Arc::clone(&oracle);
        let watching = at.clone();
        github.watch(move |github| watched.check(github, &watching));
        let mut wrong: Vec<String> = Vec::new();
        for (round, fault) in faults.iter().enumerate() {
            let base = github.counts().0;
            install(world, fault, base);
            let (writes, reads) = (github.mutation_count(), public_reads(github));
            let ended = run_caught(world, step);
            let round_at = format!("{at}, run {round}");
            // A6, A7 and the window, read with the faults still in place.
            match &ended {
                // Every command that claims the public has proved it: `init`, `offer` and
                // `freeze` end with the proof of the five addresses. A tag's publication claims
                // only its own release and archive, and reads no feed.
                Ended::Green if matches!(step, Step::Publish(_)) => {}
                Ended::Green => wrong.extend(proved(world, &round_at)),
                Ended::Refused(why) => {
                    if why.contains("and nothing was written")
                        && (github.mutation_count() != writes || public_reads(github) != reads)
                    {
                        wrong.push(format!("{round_at}: A7: a run refused by its plan wrote or read the public: {why}"));
                    }
                    if matches!(fault, Fault::Pages)
                        && round == 0
                        && (github.mutation_count() != writes || public_reads(github) != reads)
                    {
                        wrong.push(format!(
                            "{round_at}: a listing that fails wrote or read the public: {why}"
                        ));
                    }
                }
                Ended::Stopped => {}
            }
            let lacking = oracle.in_window(github);
            if !lacking.is_empty() {
                let first_line = match &ended {
                    Ended::Refused(why) => why.lines().next().unwrap_or_default().to_string(),
                    _ => String::new(),
                };
                let says_so = matches!(ended, Ended::Stopped)
                    || (matches!(ended, Ended::Refused(_)) && first_line.starts_with("THE FEED "));
                if !says_so || !matches!(step, Step::Freeze(_)) {
                    wrong.push(format!(
                        "{round_at}: A2: {lacking:?} lack their file and the run says {ended:?}"
                    ));
                }
                self.windows.push(format!("{} :: {label}", step.label()));
            }
            if round == 0 {
                if let Some(must_fail) = expect {
                    let failed = !matches!(ended, Ended::Green);
                    if failed != must_fail {
                        wrong.push(format!(
                            "{round_at}: the run ended {ended:?}, and {} was expected",
                            if must_fail { "a failure" } else { "green" }
                        ));
                    }
                }
            }
            github.clear_faults();
        }
        // Converges: the same step, unfaulted.
        let writes = github.mutation_count();
        let converged = converge(world, step);
        if let Err(why) = &converged {
            wrong.push(format!(
                "{at}: A8: the step run again unfaulted failed: {why}"
            ));
        } else {
            wrong.extend(proved(world, &at));
            let third = github.mutation_count();
            let again = run(world, step);
            if again.is_err() || github.mutation_count() != third {
                wrong.push(format!(
                    "{at}: A8: a third run {} and made {} writes",
                    if again.is_ok() {
                        "went through"
                    } else {
                        "failed"
                    },
                    github.mutation_count() - third
                ));
            }
        }
        let _ = writes;
        oracle.check(github, &format!("{at}, at the end"));
        wrong.extend(oracle.take_violations());
        wrong.extend(bodies_hold(github, &at));
        if converged.is_ok() && !matches!(step, Step::Publish(_)) {
            wrong.extend(table_holds(world, &at));
        }
        // Every so often the road goes on from here, clean, to its end.
        if converged.is_ok() && self.trials.is_multiple_of(9) {
            for later in &self.steps[self.index + 1..] {
                if let Err(why) = run(world, *later) {
                    wrong.push(format!(
                        "{at}: A8: {} after it failed: {why}",
                        later.label()
                    ));
                    break;
                }
                oracle.check(github, &format!("{at}, then {}", later.label()));
                wrong.extend(oracle.take_violations());
            }
            wrong.extend(table_holds(world, &format!("{at}, at the end of the road")));
        }
        github.unwatch();
        github.clear_faults();
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        self.counts.add(&step.label(), kind);
    }

    /// A host that varies on the header: the request that sends exactly this header, or none at
    /// all, is served the older file of `sub`. A step that holds the older file to be the truth is
    /// green; any other must fail; and the archive of a release is refused whichever way it is
    /// asked, since a proof that takes the stale bytes of one of them for the truth is wrong.
    fn stale_to_each_form(&mut self, sub: &str, stale: &[u8]) {
        let path = if sub.starts_with("/refs/") {
            format!("/ngvoicu/consensflow{sub}")
        } else {
            sub.to_string()
        };
        for (form, header) in [
            ("no Accept-Encoding", ""),
            ("Accept-Encoding: identity", "identity"),
            ("Accept-Encoding: gzip", "gzip"),
        ] {
            let expect = sub.ends_with(".app.tar.gz").then_some(true);
            self.trial(
                "F7",
                &format!("{sub} stale to the request with {form}"),
                &[Fault::FormStale(path.clone(), header, stale.to_vec())],
                expect,
            );
        }
    }

    /// The faults of the design at each remote call of the step, and the persistent and public
    /// ones.
    fn sweep(&mut self) {
        let step = self.step();
        let plan = self.plan();
        assert!(!plan.calls.is_empty(), "{step:?} made no remote call");
        let writing: Vec<usize> = plan
            .calls
            .iter()
            .enumerate()
            .filter(|(_, writes)| **writes)
            .map(|(at, _)| at)
            .collect();
        // F1, F3 before: every call. F2, F3 after, F4: every call that writes.
        for at in 0..plan.calls.len() {
            self.trial(
                "F1",
                &format!("call {at} failing"),
                &[Fault::Fail(at)],
                None,
            );
            self.trial(
                "F3",
                &format!("a stop before call {at}"),
                &[Fault::StopBefore(at)],
                None,
            );
        }
        for &at in &writing {
            self.trial(
                "F2",
                &format!("call {at}'s answer lost"),
                &[Fault::Lose(at)],
                None,
            );
            self.trial(
                "F3",
                &format!("a stop after call {at}"),
                &[Fault::StopAfter(at)],
                None,
            );
            for reads in [Some(1), Some(3), None] {
                self.trial(
                    "F4",
                    &format!("call {at}'s answer lost, then {reads:?} reads failing"),
                    &[Fault::LoseThenUnread(at, reads)],
                    None,
                );
            }
        }
        // F5: after a fault that writes, each call of the rerun fails.
        for &at in &writing {
            for first in [
                Fault::Lose(at),
                Fault::StopBefore(at),
                Fault::StopAfter(at),
                Fault::LoseThenUnread(at, Some(1)),
            ] {
                let rerun = self.rerun_plan(&first);
                for j in 0..rerun.calls.len() {
                    self.trial(
                        "F5",
                        &format!("{first:?}, then the rerun's call {j} failing"),
                        &[first.clone(), Fault::Fail(j)],
                        None,
                    );
                    if rerun.calls[j] {
                        self.trial(
                            "F5",
                            &format!("{first:?}, then the rerun's call {j}'s answer lost"),
                            &[first.clone(), Fault::Lose(j)],
                            None,
                        );
                    }
                }
            }
        }
        // F6: a persistent error on one endpoint.
        for endpoint in self.endpoints() {
            self.trial(
                "F6",
                &format!("{endpoint} failing for good"),
                &[Fault::Endpoint(endpoint.clone())],
                None,
            );
        }
        // F7: a public address wrong.
        for (sub, stale) in self.addresses() {
            for wrong in [Wrong::Stale, Wrong::NotFound, Wrong::Unavailable] {
                for lasts in [Lasts::Six, Lasts::Good] {
                    let proves = true;
                    // A 404 or a 503 for good fails every step that proves; for six reads none does.
                    // A release's own archive, read where it is proved, is refused when it is
                    // stale for good too: the stale bytes are not what the API lists.
                    let archive = sub.ends_with(".app.tar.gz");
                    let expect = match (wrong, lasts) {
                        (Wrong::NotFound | Wrong::Unavailable, Lasts::Good) if proves => Some(true),
                        (Wrong::Stale, Lasts::Good) if archive => Some(true),
                        (_, Lasts::Six) => Some(false),
                        _ => None,
                    };
                    self.trial(
                        "F7",
                        &format!("{sub} {wrong:?} {lasts:?}"),
                        &[Fault::Public(sub.clone(), wrong, lasts, stale.clone())],
                        expect,
                    );
                }
            }
        }
        for (sub, stale) in self.addresses() {
            self.stale_to_each_form(&sub, &stale);
        }
        for reads in [1, 3] {
            self.trial(
                "F7",
                &format!("the raw cache lagging {reads} reads"),
                &[Fault::Lag(reads)],
                Some(false),
            );
        }
        // F8: a listing without digests.
        self.trial(
            "F8",
            "no digest listed at all",
            &[Fault::HideAll],
            Some(false),
        );
        for (tag, name) in self.assets_read() {
            self.trial(
                "F8",
                &format!("no digest for {tag}/{name}"),
                &[Fault::HideOne(tag, name)],
                Some(false),
            );
        }
        // F9: a draft the listing shows; a page that fails.
        if matches!(step, Step::Publish(_) | Step::Init | Step::Offer(_)) {
            self.trial(
                "F9",
                "a draft of another tag in the listing",
                &[Fault::Draft("v9.9.9".to_string())],
                Some(false),
            );
            if let Step::Publish(version) = step {
                self.trial(
                    "F9",
                    "a draft of the tag itself",
                    &[Fault::Draft(format!("v{version}"))],
                    Some(false),
                );
            }
            self.trial(
                "F9",
                "a listing page that fails",
                &[Fault::Pages],
                Some(true),
            );
        }
        // F10: another writer moves the branch between the plan and the write.
        if matches!(step, Step::Init | Step::Offer(_)) {
            self.trial(
                "F10",
                "another writer between the plan and the write",
                &[Fault::Other(step)],
                Some(true),
            );
        }
    }

    /// What the rerun after `first` is made of.
    fn rerun_plan(&self, first: &Fault) -> Plan {
        let world = self.world;
        world.rewind(self.base);
        install(world, first, world.github.counts().0);
        let _ = run_caught(world, self.step());
        world.github.clear_faults();
        let before = world.github.events().len();
        let _ = run(world, self.step());
        let events = world.github.events();
        Plan {
            calls: events[before..]
                .iter()
                .filter_map(|event| match event {
                    Event::Gh { change, .. } => Some(change.is_some()),
                    Event::Public(_) => None,
                })
                .collect(),
        }
    }

    /// The endpoints a persistent error is put on: the ref, the listing, the git objects, each old
    /// feed's release (its files and the calls that write it), each release the step names.
    fn endpoints(&self) -> Vec<String> {
        self.world.rewind(self.base);
        let github = &self.world.github;
        let mut found: Vec<String> = vec![
            "git/ref/heads/feeds".to_string(),
            "releases?per_page".to_string(),
            "git/commits".to_string(),
            "git/trees".to_string(),
            "git/blobs".to_string(),
            "rules/branches".to_string(),
            "--method PATCH repos/ngvoicu/consensflow/git/refs".to_string(),
        ];
        let mut tags: Vec<String> = OLD.iter().map(|feed| (*feed).to_string()).collect();
        match self.step() {
            Step::Publish(version) | Step::Offer(version) => tags.push(format!("v{version}")),
            _ => {}
        }
        for version in [ALPHA_BEFORE, STABLE_BEFORE, BRIDGE] {
            tags.push(format!("v{version}"));
        }
        if let Step::Freeze(channel) = self.step() {
            tags.push(format!("v{}", self.world.manifest.bridge(channel).version));
        }
        tags.sort();
        tags.dedup();
        for tag in &tags {
            for verb in ["upload", "delete-asset", "edit", "create"] {
                found.push(format!("release {verb} {tag}"));
            }
            for name in github.names(tag).unwrap_or_default() {
                if let Some(id) = github.asset_id(tag, &name) {
                    found.push(format!("releases/assets/{id}"));
                }
            }
        }
        found.sort();
        found.dedup();
        found
    }

    /// The public addresses the step may read, with a stale body for each.
    fn addresses(&self) -> Vec<(String, Vec<u8>)> {
        let old = |version: &str| latest_json(version, "notes").into_bytes();
        // A tag's publication reads only the archive of its own release.
        if let Step::Publish(version) = self.step() {
            return vec![(
                format!("/v{version}/{}", archive_name(version)),
                archive_bytes(OLDER),
            )];
        }
        let mut found = vec![
            (
                "/refs/heads/feeds/alpha/latest.json".to_string(),
                old(ALPHA_BEFORE),
            ),
            (
                "/refs/heads/feeds/stable/latest.json".to_string(),
                old(STABLE_BEFORE),
            ),
            ("/update-alpha/latest.json".to_string(), old(OLDER)),
            ("/feed-alpha/latest.json".to_string(), old(ALPHA_BEFORE)),
            ("/feed-stable/latest.json".to_string(), old(STABLE_BEFORE)),
        ];
        if let Step::Offer(version) = self.step() {
            found.push((
                format!("/v{version}/{}", archive_name(version)),
                archive_bytes(OLDER),
            ));
        }
        found
    }

    /// The assets a digest may be missing for, which the step reads.
    fn assets_read(&self) -> Vec<(String, String)> {
        let mut found = vec![("feed-alpha".to_string(), "latest.json".to_string())];
        if let Step::Publish(version) | Step::Offer(version) = self.step() {
            found.push((format!("v{version}"), archive_name(version)));
            found.push((format!("v{version}"), "latest.json".to_string()));
            found.push((format!("v{version}"), "SHA256SUMS".to_string()));
        }
        found
    }
}

fn public_reads(github: &Handle) -> usize {
    github
        .events()
        .iter()
        .filter(|event| matches!(event, Event::Public(_)))
        .count()
}

// The sweep says what it ran: that is its output.
#[allow(clippy::print_stdout)]
fn sweep(order: &[Step]) {
    let world = world();
    let mut counts = Counts::default();
    let mut windows = Vec::new();
    let mut trials = 0;
    for index in 0..order.len() {
        let base = world.checkpoint();
        let mut sweep = Sweep {
            world: &world,
            steps: order,
            index,
            base: &base,
            counts: &mut counts,
            trials: 0,
            windows: &mut windows,
        };
        sweep.sweep();
        trials += sweep.trials;
        // On to the next step, clean.
        world.rewind(&base);
        run(&world, order[index]).unwrap_or_else(|why| panic!("{:?}: {why}", order[index]));
    }
    // The cases that end in the window are exactly those of a stop between the renames and of the
    // closing rename failing for good (a persistent error on the staged file or on the renames).
    for case in &windows {
        assert!(
            case.starts_with("freeze ")
                && (case.contains("a stop")
                    || case.contains("failing for good")
                    || case.contains("StopBefore")
                    || case.contains("StopAfter")),
            "a case that ends in the window and should not: {case}"
        );
    }
    let mut table = String::new();
    for ((step, kind), count) in &counts.0 {
        table.push_str(&format!("  {step:<26} {kind:<4} {count}\n"));
    }
    println!(
        "faults by step and kind ({trials} runs, {} ending in a freeze's window):\n{table}",
        windows.len()
    );
    assert!(trials > 500, "the sweep ran {trials} faults");
}

#[test]
fn stable_bridge_before_both_alphas_every_fault_converges() {
    sweep(&order_of(0));
}

#[test]
fn stable_bridge_between_the_two_alphas_every_fault_converges() {
    sweep(&order_of(1));
}

#[test]
fn stable_bridge_after_both_alphas_every_fault_converges() {
    sweep(&order_of(2));
}

#[test]
fn the_orders_run_clean_and_every_start_reaches_what_its_mac_can_run() {
    cf_publish::read::in_process(true);
    for after in 0..3 {
        let steps = order_of(after);
        let world = world();
        for (index, step) in steps.iter().enumerate() {
            run(&world, *step).unwrap_or_else(|why| panic!("step {index} {step:?}: {why}"));
            let wrong = table_holds(&world, &format!("{step:?}"));
            assert!(wrong.is_empty(), "{}", wrong.join("\n"));
            assert_eq!(
                world.broken().unwrap(),
                Vec::<String>::new(),
                "after {step:?}"
            );
        }
        let wrong = bodies_hold(&world.github, "the clean road");
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        let _ = (AFTER_GUARD, AFTER_STABLE_GUARD);
    }
}

/// `feeds close` under the faults of the design at each of its calls, on each channel: from a window
/// a freeze left (stopped after its opening rename), whatever fails, the feed is never given any
/// file but the bridge's own staged one, the staged file is never deleted while the feed lacks its
/// file, and the road the operator takes (the freeze, which prints the command; `close`; the freeze
/// again) ends with the feed frozen and a further run that writes nothing.
// The sweep says what it ran: that is its output.
#[allow(clippy::print_stdout)]
#[test]
fn close_under_every_fault_installs_no_other_document_and_the_attended_road_converges() {
    quiet_stops();
    let mut trials = 0;
    for (channel, bridge, feed) in [
        (Channel::Alpha, GUARD, "feed-alpha"),
        (Channel::Stable, STABLE_GUARD, "feed-stable"),
    ] {
        let world = world();
        world.init().expect("init");
        world.publish(bridge).expect("publish");
        world.offer(bridge).expect("offer");
        let ready = world.checkpoint();
        // Which call of a clean freeze is its opening rename.
        let start = world.github.calls().len();
        world.freeze(channel).expect("a clean freeze");
        let opening = world
            .github
            .calls()
            .iter()
            .skip(start)
            .position(|args| {
                let call = args.join(" ");
                call.contains("--method PATCH") && call.contains("/releases/assets/")
            })
            .expect("a rename")
            + start;
        world.rewind(&ready);
        // The freeze stops right after it: the feed is in the window.
        install(
            &world,
            &Fault::StopAfter(opening - start),
            world.github.counts().0,
        );
        let stopped = catch_unwind(AssertUnwindSafe(|| world.freeze(channel)));
        assert!(stopped.is_err_and(|payload| payload.is::<Stopped>()));
        world.github.clear_faults();
        assert_eq!(world.bytes(feed), None, "the feed is in the window");
        let bridge_bytes = world.latest(bridge).into_bytes();
        let window = world.checkpoint();
        // What a clean close is made of.
        let before = world.github.events().len();
        world.close(channel).expect("a clean close");
        let calls: Vec<bool> = world.github.events()[before..]
            .iter()
            .filter_map(|event| match event {
                Event::Gh { change, .. } => Some(change.is_some()),
                Event::Public(_) => None,
            })
            .collect();
        assert!(calls.len() > 3, "{calls:?}");
        for (at, writes) in calls.iter().copied().enumerate() {
            let mut faults = vec![Fault::Fail(at), Fault::StopBefore(at)];
            if writes {
                faults.extend([Fault::Lose(at), Fault::StopAfter(at)]);
            }
            for fault in faults {
                trials += 1;
                let said = format!("{channel:?} close with {fault:?}");
                world.rewind(&window);
                install(&world, &fault, world.github.counts().0);
                let ended = catch_unwind(AssertUnwindSafe(|| world.close(channel)));
                world.github.clear_faults();
                if let Err(payload) = ended {
                    assert!(payload.is::<Stopped>(), "{said}");
                }
                // Whatever happened, the feed holds the bridge's bytes or nothing, and a feed that
                // holds nothing still has its staged file.
                match world.bytes(feed) {
                    Some(held) => assert_eq!(held, bridge_bytes, "{said}: another document"),
                    None => assert!(
                        world
                            .github
                            .names(feed)
                            .unwrap()
                            .contains(&"latest.next.json".to_string()),
                        "{said}: the staged file is gone while the feed lacks its file"
                    ),
                }
                // The operator's road ends with the feed frozen.
                world
                    .freeze_attended(channel)
                    .unwrap_or_else(|why| panic!("{said}: the road did not converge: {why}"));
                assert_eq!(world.bytes(feed), Some(bridge_bytes.clone()), "{said}");
                assert_eq!(
                    world.github.names(feed),
                    Some(vec!["latest.json".to_string()]),
                    "{said}"
                );
                let writes = world.github.mutation_count();
                world.freeze(channel).expect("a frozen feed");
                assert_eq!(world.github.mutation_count(), writes, "{said}");
            }
        }
    }
    println!("close under faults: {trials} runs, each converging");
    assert!(trials > 20, "the close ran {trials} faults");
}

/// The same refusals of the stale bytes of a release's archive, asked each way, for the steps that
/// read it (each `release publish` and `feeds offer` of one order): what the sweep asserts at every
/// step, in seconds, so that a proof that takes stale bytes for the truth for one way of asking is
/// caught.
#[test]
fn stale_archive_bytes_asked_each_way_are_refused_by_every_step_that_reads_the_archive() {
    let world = world();
    let steps = order_of(0);
    let mut counts = Counts::default();
    let mut windows = Vec::new();
    let mut checked = 0;
    for index in 0..steps.len() {
        let base = world.checkpoint();
        if matches!(steps[index], Step::Publish(_) | Step::Offer(_)) {
            let mut sweep = Sweep {
                world: &world,
                steps: &steps,
                index,
                base: &base,
                counts: &mut counts,
                trials: 0,
                windows: &mut windows,
            };
            for (sub, stale) in sweep.addresses() {
                if sub.ends_with(".app.tar.gz") {
                    sweep.stale_to_each_form(&sub, &stale);
                    checked += 1;
                }
            }
            world.rewind(&base);
        }
        run(&world, steps[index]).unwrap_or_else(|why| panic!("{:?}: {why}", steps[index]));
    }
    assert!(checked >= 8, "{checked} archives were asked");
}
