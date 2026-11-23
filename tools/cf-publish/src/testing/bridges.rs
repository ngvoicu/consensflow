//! The world of the two bridges: GitHub as it is today (the first bridge crossed, `feed-alpha`
//! and `feed-stable` serving an alpha and a stable made before the checking apps), the setup that
//! makes the new feeds, and the releases that follow it, each built once and published through
//! the real publisher. The apps are modelled as the feeds each generation reads, and what each
//! does with an update ([`Bridges::walk`]).
//!
//! The versions keep the real ones' order: Stable's bridge (3.0.1, as 3.0.6) comes before every
//! alpha of the next line in version order and is cut before, between or after them.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::worlds::{crossed, feed};
use super::{
    built_files_declaring, folder_of, latest_json, quick, rule_guarded, v, Files, Github, Spec,
    TempDir, GUARD, OLD_LAYOUT, STABLE_GUARD,
};
use crate::checks::check_feeds_with;
use crate::failure::Failure;
use crate::manifest::{numbers, Manifest};
use crate::publish::{publish_release, Means, Publication, Published};
use crate::read::Reader;
use crate::setup::{setup_feeds, Done, SetupMeans};
use crate::version::{Channel, Version};

/// The alpha `feed-alpha` serves before anything is done (the real alpha.15), and the stable
/// `feed-stable` serves (3.0.5).
pub const ALPHA_BEFORE: &str = "3.0.2-alpha.1";
pub const STABLE_BEFORE: &str = "3.0.0";

/// Every feed a test looks at.
pub const FEEDS: [&str; 5] = [
    "update-alpha",
    "feed-alpha",
    "feed-stable",
    "feed2-alpha",
    "feed2-stable",
];

/// What a client is: the version it runs, the channel it reads, and its Mac's macOS.
#[derive(Clone, Debug)]
pub struct Client {
    pub installed: String,
    pub channel: Channel,
    pub mac: &'static str,
}

pub struct Bridges {
    pub github: Github,
    pub manifest: Manifest,
    declared: RefCell<BTreeMap<String, String>>,
    built: RefCell<BTreeMap<String, (Files, TempDir)>>,
}

/// The world today: the first bridge crossed, the old feeds serving what they serve.
pub fn today() -> Bridges {
    today_with(rule_guarded())
}

/// The same under another manifest.
pub fn today_with(manifest: Manifest) -> Bridges {
    let crossed = crossed();
    feed(
        &crossed.github,
        "feed-alpha",
        latest_json(crossed.github.base(), ALPHA_BEFORE, "notes"),
    );
    feed(
        &crossed.github,
        "feed-stable",
        latest_json(crossed.github.base(), STABLE_BEFORE, "stable notes"),
    );
    Bridges {
        github: crossed.github,
        manifest,
        declared: RefCell::default(),
        built: RefCell::default(),
    }
}

impl Bridges {
    /// The minimum release `version` declares: set before it is built; 13.5 where not said.
    pub fn declares(&self, version: &str, minimum: &str) {
        self.declared
            .borrow_mut()
            .insert(version.to_string(), minimum.to_string());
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
            let files = built_files_declaring(
                self.github.base(),
                version,
                Some(minimum.as_str()).filter(|minimum| !minimum.is_empty()),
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

    /// A latest.json of `version` as the feeds hold one: what it publishes where it has been
    /// built, else the fixture a feed was made with.
    pub fn latest_of(&self, version: &str) -> String {
        if self.built.borrow().contains_key(version) {
            return self.latest(version);
        }
        latest_json(self.github.base(), version, "notes")
    }

    /// The latest.json `version` publishes.
    pub fn latest(&self, version: &str) -> String {
        self.folder(version);
        self.built.borrow()[version].0.text("latest.json")
    }

    /// The setup of the new feeds, as the command runs it.
    pub fn setup(&self) -> Result<Vec<(String, Done)>, Failure> {
        let scratch = TempDir::new("setup");
        let log = |_: &str| {};
        let means = SetupMeans {
            gh: &self.github,
            log: &log,
        };
        setup_feeds(
            &self.manifest,
            self.github.base(),
            self.github.repo(),
            quick(),
            &means,
            scratch.path(),
            false,
        )
    }

    /// Publishes `version` from its folder.
    pub fn publish(&self, version: &str) -> Result<Published, Failure> {
        self.publish_under(version, &self.manifest)
    }

    /// The same, held to another manifest.
    pub fn publish_under(&self, version: &str, manifest: &Manifest) -> Result<Published, Failure> {
        let dir = self.folder(version);
        let tag = format!("v{version}");
        let publication = Publication {
            dir: &dir,
            tag: &tag,
            base: self.github.base(),
            repo: self.github.repo(),
            manifest,
            patience: quick(),
            key: super::signing::test_key(),
        };
        let members = |_: &Path| Ok(OLD_LAYOUT.iter().map(|name| (*name).to_string()).collect());
        let log = |_: &str| {};
        let means = Means {
            gh: &self.github,
            members: &members,
            log: &log,
        };
        publish_release(&publication, &means)
    }

    /// What the check finds once `version` is published.
    pub fn check(&self, version: &str) -> Vec<String> {
        check_feeds_with(
            &self.folder(version),
            &v(version),
            self.github.base(),
            &self.manifest,
            &mut Reader::through(&self.github, self.github.repo(), quick()),
            Some(&mut Reader::new(quick())),
        )
        .expect("the check reads the folder")
    }

    /// The bytes feed `feed` serves, none where it has no latest.json.
    pub fn bytes(&self, feed: &str) -> Option<Vec<u8>> {
        self.github.asset(feed, "latest.json")
    }

    /// The release feed `feed` serves, none where it serves none.
    pub fn served(&self, feed: &str) -> Option<String> {
        let bytes = self.bytes(feed)?;
        crate::version::named_release(&bytes).map(|named| named.to_string())
    }

    /// The macOS minimum feed `feed` declares, none where it declares none.
    pub fn declared_by(&self, feed: &str) -> Option<String> {
        let document: serde_json::Value = serde_json::from_slice(&self.bytes(feed)?).ok()?;
        document
            .pointer("/consensflow/minimum_system/macos")?
            .as_str()
            .map(str::to_string)
    }

    /// Every feed as it is: the release it serves.
    pub fn snapshot(&self) -> BTreeMap<String, Option<String>> {
        FEEDS
            .iter()
            .map(|feed| ((*feed).to_string(), self.served(feed)))
            .collect()
    }

    /// The releases the world holds: `(version, minimum)`.
    fn releases(&self, published: &[String]) -> Vec<(Version, String)> {
        let mut found = vec![
            (v(ALPHA_BEFORE), "13.5".to_string()),
            (v(STABLE_BEFORE), "13.5".to_string()),
            (v(super::OLDER), "13.5".to_string()),
            (v(super::BRIDGE), "13.5".to_string()),
        ];
        found.extend(
            published
                .iter()
                .map(|version| (v(version), self.minimum_of(version))),
        );
        found
    }

    /// Whether the app of `version` checks an update's minimum before it downloads it: Stable's
    /// bridge and every release from Alpha's on.
    pub fn checks(&self, version: &Version) -> bool {
        let Some(guard) = &self.manifest.guard else {
            return false;
        };
        *version == guard.stable || *version >= guard.alpha
    }

    /// The feed an app of `version` reads for `channel`.
    pub fn reads(&self, version: &Version, channel: Channel) -> String {
        let Some(guard) = &self.manifest.guard else {
            return self.manifest.feeds.of(channel).to_string();
        };
        let name = channel.name();
        if self.checks(version) {
            guard.feeds.of(channel).to_string()
        } else if *version >= self.manifest.bridge.version {
            self.manifest.feeds.of(channel).to_string()
        } else {
            format!("update-{name}")
        }
    }

    /// What `client` goes through: the releases it is offered and takes, in order, and why it
    /// stopped.
    pub fn walk(&self, client: &Client) -> (Vec<String>, String) {
        let mut at = v(&client.installed);
        let mac = numbers(client.mac).expect("a macOS version");
        let mut taken = Vec::new();
        for _ in 0..12 {
            let feed = self.reads(&at, client.channel);
            let Some(bytes) = self.bytes(&feed) else {
                return (taken, format!("{feed} serves nothing"));
            };
            let Some(offered) = crate::version::named_release(&bytes) else {
                return (taken, format!("{feed} names no release"));
            };
            if offered <= at {
                return (taken, "current".to_string());
            }
            let document: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_default();
            let wanted = document
                .pointer("/consensflow/minimum_system/macos")
                .and_then(|text| text.as_str())
                .and_then(numbers);
            if let Some(wanted) = wanted {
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
    /// world holds (`published`: what the publisher put out), and not older than what it runs.
    pub fn newest_runnable(&self, client: &Client, published: &[String]) -> String {
        let mac = numbers(client.mac).expect("a macOS version");
        let mut best = v(&client.installed);
        for (version, minimum) in self.releases(published) {
            let on_channel = client.channel == Channel::Alpha || !version.is_prerelease();
            let wanted = numbers(&minimum).expect("a minimum");
            if on_channel && pad(&wanted) <= pad(&mac) && version > best {
                best = version;
            }
        }
        best.to_string()
    }

    /// Whether the app of `version` ever ran on a Mac that is not 14.6 or 26: the starting
    /// versions of the table.
    pub fn clients(&self, published: &[String]) -> Vec<Client> {
        let mut clients = Vec::new();
        let mut starts: Vec<(String, Channel)> = vec![
            (super::OLDER.to_string(), Channel::Alpha),
            (super::BRIDGE.to_string(), Channel::Alpha),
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

/// A published release the world holds, for tests that give it one directly.
pub fn released(github: &Github, version: &str, files: &Files) {
    github.release(
        &format!("v{version}"),
        Spec::new().assets(super::published_assets(files).iter()),
    );
}
