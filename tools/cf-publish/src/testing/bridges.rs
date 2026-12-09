//! The world of the two bridges: GitHub as it is today (the old feeds serving what they serve, the
//! ruleset on the branch of the new feeds made, the branch not yet), and the operations on it,
//! each built once and run through the real publisher. The apps are modelled as the feeds each
//! generation reads, and what each does with an update ([`World::walk`]).
//!
//! The versions are a world of their own: Stable's bridge (3.0.1) comes before every alpha of the
//! next line in version order and is cut before, between or after them, the harder order for the
//! rule (the real Stable bridge, 3.0.7, comes after Alpha's).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use super::{
    built_files_of, folder_of, latest_json, published_assets, quick, rule_guarded, signing, v,
    Files, Github, Spec, TempDir, ALPHA_BEFORE, BRIDGE, GUARD, OLDER, STABLE_BEFORE, STABLE_GUARD,
};
use crate::api::Api;
use crate::assets::members_of;
use crate::failure::Failure;
use crate::freeze::{close, freeze, Closing, Frozen};
use crate::gh::Runner;
use crate::init::{init, Inited};
use crate::manifest::{numbers, Manifest};
use crate::offer::{offer, Means, Offered, Source};
use crate::prove::{Held, Proved, Public};
use crate::publish::{
    prove_published, publish_release, Means as PublishMeans, Publication, Published,
};
use crate::state::{problems, read};
use crate::version::{Channel, Version};

/// The branch of the new feeds.
pub const BRANCH: &str = "feeds";

/// The old feeds, every one a test looks at.
pub const OLD_FEEDS: [&str; 3] = ["update-alpha", "feed-alpha", "feed-stable"];

/// What a client is: the version it runs, the channel it reads, and its Mac's macOS.
#[derive(Clone, Debug)]
pub struct Client {
    pub installed: String,
    pub channel: Channel,
    pub mac: &'static str,
}

/// Where an app reads a feed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Read {
    /// An old feed's `latest.json`.
    Old(&'static str),
    /// The new feed of a channel, on the branch.
    New(Channel),
}

pub struct World {
    pub github: Github,
    pub manifest: Manifest,
    declared: RefCell<BTreeMap<String, String>>,
    /// The Mac archives that are not the default one, by version.
    archives: RefCell<BTreeMap<String, Vec<u8>>>,
    published: RefCell<Vec<String>>,
    offered: RefCell<Vec<String>>,
    frozen: RefCell<Vec<Channel>>,
    patience: std::cell::Cell<crate::read::Patience>,
    // The temporary folders go last: Windows will not remove one from under a file that is open.
    built: RefCell<BTreeMap<String, (Files, TempDir)>>,
    /// The folder the feed commands work in.
    pub scratch: TempDir,
}

/// The world today: the old feeds serving what they serve, the ruleset on the branch, no branch.
pub fn today() -> World {
    today_with(rule_guarded())
}

/// The same under another manifest.
pub fn today_with(manifest: Manifest) -> World {
    let github = Github::start();
    for version in [OLDER, BRIDGE, ALPHA_BEFORE, STABLE_BEFORE] {
        let files = super::built_files(version);
        github.release(
            &format!("v{version}"),
            Spec::new().assets(published_assets(&files).iter()),
        );
    }
    let feed = |name: &str, version: &str| {
        github.release(
            name,
            Spec::new()
                .prerelease()
                .assets([("latest.json", latest_json(version, "notes"))]),
        );
    };
    feed("update-alpha", BRIDGE);
    feed("feed-alpha", ALPHA_BEFORE);
    feed("feed-stable", STABLE_BEFORE);
    github.protect(BRANCH, true);
    World {
        github,
        manifest,
        scratch: TempDir::new("feeds"),
        declared: RefCell::default(),
        archives: RefCell::default(),
        built: RefCell::default(),
        published: RefCell::default(),
        offered: RefCell::default(),
        frozen: RefCell::default(),
        patience: std::cell::Cell::new(quick()),
    }
}

impl World {
    /// The minimum release `version` declares: set before it is built; 13.5 where not said.
    pub fn declares(&self, version: &str, minimum: &str) {
        self.declared
            .borrow_mut()
            .insert(version.to_string(), minimum.to_string());
    }

    /// The Mac archive of `version` is this one (set before it is built): its signature, its
    /// document and its sums follow it.
    pub fn archive_is(&self, version: &str, archive: Vec<u8>) {
        self.archives
            .borrow_mut()
            .insert(version.to_string(), archive);
    }

    /// `version` declares no minimum at all: set before it is built.
    pub fn declares_nothing(&self, version: &str) {
        self.declared
            .borrow_mut()
            .insert(version.to_string(), String::new());
    }

    /// The minimum `version` declares.
    pub fn minimum_of(&self, version: &str) -> String {
        match self.declared.borrow().get(version) {
            Some(minimum) if !minimum.is_empty() => minimum.clone(),
            _ => "13.5".to_string(),
        }
    }

    /// The folder `version` is built into, made on the first ask.
    pub fn folder(&self, version: &str) -> PathBuf {
        let mut built = self.built.borrow_mut();
        let (_, dir) = built.entry(version.to_string()).or_insert_with(|| {
            let minimum = self
                .declared
                .borrow()
                .get(version)
                .cloned()
                .unwrap_or_else(|| "13.5".to_string());
            let files = built_files_of(
                version,
                Some(minimum.as_str()).filter(|m| !m.is_empty()),
                self.archives.borrow().get(version).cloned(),
            );
            let dir = folder_of(&files);
            (files, dir)
        });
        dir.path().to_path_buf()
    }

    /// `version`'s latest.json replaced by `change` of it, and the sums signed again over what
    /// the folder holds, as the signing job would have: a release whose metadata is wrong and
    /// whose signed sums cover it.
    pub fn tamper_latest(&self, version: &str, change: impl FnOnce(String) -> String) {
        self.folder(version);
        let mut built = self.built.borrow_mut();
        let (files, dir) = built.get_mut(version).expect("built");
        let text = change(files.text("latest.json"));
        *files = super::signed(files.clone().with("latest.json", text));
        for name in ["latest.json", crate::sums::SUMS, crate::sums::SIGNATURE] {
            std::fs::write(dir.path().join(name), files.get(name).expect("a file"))
                .expect("a file written");
        }
    }

    /// The latest.json `version` publishes.
    pub fn latest(&self, version: &str) -> String {
        self.folder(version);
        self.built.borrow()[version].0.text("latest.json")
    }

    /// Runs `run` with the means of the feed commands: the API through the simulator, the public
    /// addresses of the simulator, no pause.
    pub fn with_means<R>(&self, run: impl FnOnce(&Means) -> R) -> R {
        self.with_means_under(&self.manifest, run)
    }

    /// The public addresses of the simulator.
    fn public(&self) -> Public {
        Public {
            raw: self.github.raw_base(BRANCH),
            download: self.github.base().to_string(),
            raw_patience: self.patience.get(),
            download_patience: self.patience.get(),
            key: Some(signing::test_key().to_string()),
        }
    }

    /// The same under another manifest.
    pub fn with_means_under<R>(&self, manifest: &Manifest, run: impl FnOnce(&Means) -> R) -> R {
        let log = |_: &str| {};
        let runner = Runner::new(&self.github, self.scratch.path(), &log);
        let api = Api::new(runner, self.github.repo());
        let public = self.public();
        let means = Means {
            api: &api,
            manifest,
            key: signing::test_key(),
            public: &public,
            pause: Duration::ZERO,
        };
        run(&means)
    }

    /// `feeds init`, from the alpha and the stable the old feeds serve today.
    pub fn init(&self) -> Result<Inited, Failure> {
        self.with_means(|means| {
            init(
                means,
                &format!("v{ALPHA_BEFORE}"),
                &format!("v{STABLE_BEFORE}"),
                false,
            )
        })
    }

    /// `release publish` of `version` from its folder.
    pub fn publish(&self, version: &str) -> Result<Published, Failure> {
        let dir = self.folder(version);
        let tag = format!("v{version}");
        let publication = Publication {
            dir: &dir,
            tag: &tag,
            repo: self.github.repo(),
            manifest: &self.manifest,
            key: signing::test_key(),
        };
        let log = |_: &str| {};
        let means = PublishMeans {
            gh: &self.github,
            members: &members_of,
            log: &log,
        };
        let done = publish_release(&publication, &means);
        if done.is_ok() && !self.published.borrow().iter().any(|held| held == version) {
            self.published.borrow_mut().push(version.to_string());
        }
        done
    }

    /// `release publish` of `version` and its read-only final proof, as a tag's publication ends.
    pub fn publish_and_prove(&self, version: &str) -> Result<Published, Failure> {
        let done = self.publish(version)?;
        // A tag's publication proves its own release and archive, and no feed.
        let dir = self.folder(version);
        let log = |_: &str| {};
        let runner = Runner::new(&self.github, self.scratch.path(), &log);
        let api = Api::unrecorded(runner, self.github.repo());
        prove_published(&dir, &api, &self.public(), &done.version)?;
        Ok(done)
    }

    /// `feeds offer` of `version`. A green one is noted: the release is offered.
    pub fn offer(&self, version: &str) -> Result<Offered, Failure> {
        let done = self
            .with_means(|means| offer(means, &format!("v{version}"), &Source::Published, false));
        if done.is_ok() && !self.offered.borrow().iter().any(|held| held == version) {
            self.offered.borrow_mut().push(version.to_string());
        }
        done
    }

    /// `feeds offer --dry-run --latest` of `version`: the decision about the document `latest`.
    pub fn would_offer(&self, version: &str, latest: &[u8]) -> Result<Offered, Failure> {
        self.with_means(|means| offer(means, &format!("v{version}"), &Source::Built(latest), true))
    }

    /// `feeds freeze` of `channel`. A green one is noted: the channel's old feeds are frozen.
    pub fn freeze(&self, channel: Channel) -> Result<Vec<(String, Frozen)>, Failure> {
        let done = self.with_means(|means| freeze(means, channel, false));
        if done.is_ok() && !self.frozen.borrow().contains(&channel) {
            self.frozen.borrow_mut().push(channel);
        }
        done
    }

    /// `feeds close` of `channel`: the one rename that closes a freeze's window.
    pub fn close(&self, channel: Channel) -> Result<Closing, Failure> {
        self.with_means(|means| close(means, channel, false))
    }

    /// The freeze as its operator runs it: a window it finds is closed by the one command it
    /// prints, and the freeze is run again.
    pub fn freeze_attended(&self, channel: Channel) -> Result<Vec<(String, Frozen)>, Failure> {
        match self.freeze(channel) {
            Err(failure)
                if failure.message().starts_with("THE FEED ")
                    && failure.message().contains("operation=close") =>
            {
                self.close(channel)?;
                self.freeze(channel)
            }
            other => other,
        }
    }

    /// How long the public reads of the feed commands wait: `attempts` asks, no pause.
    pub fn patient(&self, attempts: u32) {
        self.patience
            .set(crate::read::Patience::new(attempts, Duration::ZERO));
    }

    /// The world as it is: GitHub's data, and what the model of the apps has been told.
    pub fn checkpoint(&self) -> Checkpoint {
        Checkpoint {
            saved: self.github.snapshot(),
            published: self.published.borrow().clone(),
            offered: self.offered.borrow().clone(),
            frozen: self.frozen.borrow().clone(),
        }
    }

    /// The world as `checkpoint` had it: no fault, no count, no watcher.
    pub fn rewind(&self, checkpoint: &Checkpoint) {
        self.github.restore(&checkpoint.saved);
        *self.published.borrow_mut() = checkpoint.published.clone();
        *self.offered.borrow_mut() = checkpoint.offered.clone();
        *self.frozen.borrow_mut() = checkpoint.frozen.clone();
    }

    /// The releases offered that an app can reach: a bridge only once its channel's old feeds are
    /// frozen (the apps that cannot check read those), any other once offered.
    fn reachable(&self) -> Vec<String> {
        self.offered
            .borrow()
            .iter()
            .filter(|version| {
                let version = v(version);
                Channel::ALL.into_iter().all(|channel| {
                    self.manifest.bridge(channel).version != version
                        || self.frozen.borrow().contains(&channel)
                        || !version.channels().contains(&channel)
                })
            })
            .cloned()
            .collect()
    }

    /// `feeds prove`, of `version` where one is given: the command's proof, with its one loop.
    pub fn prove(&self, version: Option<&str>) -> Result<Proved, Failure> {
        self.prove_held(version, None)
    }

    /// The same with the list of the release's files `release verify` checked.
    pub fn prove_held(
        &self,
        version: Option<&str>,
        held: Option<&Held>,
    ) -> Result<Proved, Failure> {
        let log = |_: &str| {};
        crate::cli::prove_command(
            || {
                let runner = Runner::new(&self.github, self.scratch.path(), &log);
                Api::new(runner, self.github.repo())
            },
            &self.manifest,
            &self.public(),
            version.map(v).as_ref(),
            held,
        )
    }

    /// What breaks the invariant now, read through the API as the publisher does.
    pub fn broken(&self) -> Result<Vec<String>, Failure> {
        self.with_means(|means| {
            let world = read(means.api, means.manifest)?;
            Ok(problems(&world, means.manifest, means.api.repo()))
        })
    }

    /// The bytes feed `feed` serves, none where it has no latest.json.
    pub fn bytes(&self, feed: &str) -> Option<Vec<u8>> {
        self.github.asset(feed, "latest.json")
    }

    /// The bytes of the new feed of `channel`, none where the branch holds none.
    pub fn new_feed(&self, channel: Channel) -> Option<Vec<u8>> {
        self.github.file_on(BRANCH, self.manifest.path(channel))
    }

    /// The release the bytes name.
    fn named(bytes: Option<Vec<u8>>) -> Option<String> {
        crate::version::named_release(&bytes?).map(|named| named.to_string())
    }

    /// The release feed `feed` serves, none where it serves none.
    pub fn served(&self, feed: &str) -> Option<String> {
        Self::named(self.bytes(feed))
    }

    /// The release the new feed of `channel` serves.
    pub fn served_new(&self, channel: Channel) -> Option<String> {
        Self::named(self.new_feed(channel))
    }

    /// The macOS minimum a document declares, none where it declares none.
    pub fn declared_in(bytes: &[u8]) -> Option<String> {
        let document: serde_json::Value = serde_json::from_slice(bytes).ok()?;
        document
            .pointer("/consensflow/minimum_system/macos")?
            .as_str()
            .map(str::to_string)
    }

    /// Every feed as it is: the release it serves. The new feeds are `new-alpha` and `new-stable`.
    pub fn snapshot(&self) -> BTreeMap<String, Option<String>> {
        let mut found: BTreeMap<String, Option<String>> = OLD_FEEDS
            .iter()
            .map(|feed| ((*feed).to_string(), self.served(feed)))
            .collect();
        for channel in Channel::ALL {
            found.insert(format!("new-{}", channel.name()), self.served_new(channel));
        }
        found
    }

    /// Every file a feed serves, as bytes, by name.
    pub fn feed_bytes(&self) -> BTreeMap<String, Option<Vec<u8>>> {
        let mut found: BTreeMap<String, Option<Vec<u8>>> = OLD_FEEDS
            .iter()
            .map(|feed| ((*feed).to_string(), self.bytes(feed)))
            .collect();
        for channel in Channel::ALL {
            found.insert(format!("new-{}", channel.name()), self.new_feed(channel));
        }
        found
    }

    /// The versions the publisher put out so far.
    pub fn published(&self) -> Vec<String> {
        self.published.borrow().clone()
    }

    /// The releases the world holds: `(version, minimum)`.
    fn releases(&self) -> Vec<(Version, String)> {
        let mut found = vec![
            (v(ALPHA_BEFORE), "13.5".to_string()),
            (v(STABLE_BEFORE), "13.5".to_string()),
            (v(OLDER), "13.5".to_string()),
            (v(BRIDGE), "13.5".to_string()),
        ];
        found.extend(
            self.reachable()
                .iter()
                .map(|version| (v(version), self.minimum_of(version))),
        );
        found
    }

    /// Whether the app of `version` checks an update's minimum before it downloads it: Stable's
    /// bridge and every release from Alpha's on.
    pub fn checks(&self, version: &Version) -> bool {
        *version == self.manifest.bridge(Channel::Stable).version
            || *version >= self.manifest.bridge(Channel::Alpha).version
    }

    /// Where an app of `version` reads `channel`'s feed.
    pub fn reads(&self, version: &Version, channel: Channel) -> Read {
        if self.checks(version) {
            Read::New(channel)
        } else if *version >= v(BRIDGE) {
            Read::Old(match channel {
                Channel::Alpha => "feed-alpha",
                Channel::Stable => "feed-stable",
            })
        } else {
            Read::Old(match channel {
                Channel::Alpha => "update-alpha",
                Channel::Stable => "update-stable",
            })
        }
    }

    /// The bytes an app reads there.
    pub fn read_bytes(&self, read: Read) -> Option<Vec<u8>> {
        match read {
            Read::Old(feed) => self.bytes(feed),
            Read::New(channel) => self.new_feed(channel),
        }
    }

    /// What `client` goes through: the releases it is offered and takes, in order, and why it
    /// stopped.
    pub fn walk(&self, client: &Client) -> (Vec<String>, String) {
        let mut at = v(&client.installed);
        let mac = numbers(client.mac).expect("a macOS version");
        let mut taken = Vec::new();
        for _ in 0..12 {
            let read = self.reads(&at, client.channel);
            let Some(bytes) = self.read_bytes(read) else {
                return (taken, format!("{read:?} serves nothing"));
            };
            let Some(offered) = crate::version::named_release(&bytes) else {
                return (taken, format!("{read:?} names no release"));
            };
            if offered <= at {
                return (taken, "current".to_string());
            }
            if let Some(wanted) = Self::declared_in(&bytes).as_deref().and_then(numbers) {
                if self.checks(&at) && pad(&wanted) > pad(&mac) {
                    return (
                        taken,
                        format!("refused {offered}: it needs macOS {wanted:?}"),
                    );
                }
            }
            taken.push(offered.to_string());
            at = offered;
        }
        (taken, "a loop".to_string())
    }

    /// The newest release the Mac of `client` can run, on its channel, among the releases the
    /// world holds, and not older than what it runs.
    pub fn newest_runnable(&self, client: &Client) -> String {
        let mac = numbers(client.mac).expect("a macOS version");
        let mut best = v(&client.installed);
        for (version, minimum) in self.releases() {
            let on_channel = client.channel == Channel::Alpha || !version.is_prerelease();
            let wanted = numbers(&minimum).expect("a minimum");
            if on_channel && pad(&wanted) <= pad(&mac) && version > best {
                best = version;
            }
        }
        best.to_string()
    }

    /// The starting versions of the table, on two Macs each.
    pub fn clients(&self) -> Vec<Client> {
        let mut clients = Vec::new();
        let published = self.published();
        let mut starts: Vec<(String, Channel)> = vec![
            (OLDER.to_string(), Channel::Alpha),
            (BRIDGE.to_string(), Channel::Alpha),
            (ALPHA_BEFORE.to_string(), Channel::Alpha),
            (STABLE_BEFORE.to_string(), Channel::Stable),
        ];
        if published.iter().any(|version| version == GUARD) {
            starts.push((GUARD.to_string(), Channel::Alpha));
        }
        if published.iter().any(|version| version == STABLE_GUARD) {
            starts.push((STABLE_GUARD.to_string(), Channel::Stable));
        }
        for (installed, channel) in starts {
            for mac in ["14.6", "26"] {
                clients.push(Client {
                    installed: installed.clone(),
                    channel,
                    mac,
                });
            }
        }
        clients
    }
}

fn pad(numbers: &[u64]) -> [u64; 3] {
    [0, 1, 2].map(|i| numbers.get(i).copied().unwrap_or(0))
}

/// The world at one moment: see [`World::checkpoint`].
pub struct Checkpoint {
    saved: super::Saved,
    published: Vec<String>,
    offered: Vec<String>,
    frozen: Vec<Channel>,
}

/// A published release the world holds, for tests that give it one directly.
pub fn released(github: &Github, version: &str, files: &Files) {
    github.release(
        &format!("v{version}"),
        Spec::new().assets(super::published_assets(files).iter()),
    );
}
