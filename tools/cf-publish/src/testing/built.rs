//! What the jobs built, and what GitHub then holds of it: the files of a
//! release in a folder of their own, the way `npm test` made them, in the
//! system's temporary folder.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::digest::sha256_hex;
use crate::sums::{SIGNATURE, SUMS};

/// A folder that is gone when this is dropped.
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    /// A new empty folder, named for `label`.
    pub fn new(label: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        loop {
            let path = std::env::temp_dir().join(format!(
                "cf-publish-{label}-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            if fs::create_dir(&path).is_ok() {
                return Self { path };
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Files by name or path, in the order they were given.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Files(Vec<(String, Vec<u8>)>);

impl Files {
    /// These files with `data` at `name`, which replaces what was there.
    pub fn with(mut self, name: &str, data: impl AsRef<[u8]>) -> Self {
        self.set(name, data);
        self
    }

    /// `name` set to `data`.
    pub fn set(&mut self, name: &str, data: impl AsRef<[u8]>) {
        let data = data.as_ref().to_vec();
        match self.0.iter_mut().find(|(have, _)| have == name) {
            Some((_, held)) => *held = data,
            None => self.0.push((name.to_string(), data)),
        }
    }

    /// These files but `name`.
    pub fn without(mut self, name: &str) -> Self {
        self.0.retain(|(have, _)| have != name);
        self
    }

    /// The bytes of `name`.
    pub fn get(&self, name: &str) -> Option<&[u8]> {
        self.0
            .iter()
            .find(|(have, _)| have == name)
            .map(|(_, data)| data.as_slice())
    }

    /// The text of `name`; it is there, and text.
    pub fn text(&self, name: &str) -> String {
        String::from_utf8_lossy(self.get(name).expect("the file is there")).into_owned()
    }

    /// The names, in order.
    pub fn names(&self) -> Vec<&str> {
        self.0.iter().map(|(name, _)| name.as_str()).collect()
    }

    /// Each name with its bytes.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.0
            .iter()
            .map(|(name, data)| (name.as_str(), data.as_slice()))
    }
}

/// The path a release's file is downloaded from.
pub fn download(version: &str, name: &str) -> String {
    format!("/v{version}/{name}")
}

/// The name of the Mac archive of `version`.
pub fn archive_name(version: &str) -> String {
    format!("ConsensFlow_{version}_aarch64.app.tar.gz")
}

/// The name of the Windows installer of `version`.
pub fn installer_name(version: &str) -> String {
    format!("ConsensFlow_{version}_x64-setup.exe")
}

/// The name of the portable Windows exe of `version`.
pub fn portable_name(version: &str) -> String {
    format!("ConsensFlow_{version}_x64-portable.exe")
}

/// Where a release's files are downloaded from on GitHub: what a latest.json names.
pub const DOWNLOADS: &str = "https://github.com/ngvoicu/consensflow/releases/download";

/// The member names of the real alpha.81 archive (GitHub's release `v3.0.0-alpha.81`, files only):
/// the historical layout, the Node program and the five CLI paths the apps before the bridge need.
const ALPHA_81_MEMBERS: &str = include_str!("../../tests/fixtures/alpha81-archive-members.txt");

/// The Mac archive of `version` and its signature, made once: the archive is built, signed and
/// stored together, under one hold of the lock, so that two tests asking at once get the same
/// bytes and the signature that belongs to them. (A tar made twice in two seconds differs.)
fn archive_made(version: &str) -> (Vec<u8>, String) {
    type Made = HashMap<String, (Vec<u8>, String)>;
    static MADE: OnceLock<Mutex<Made>> = OnceLock::new();
    let mut made = MADE
        .get_or_init(Mutex::default)
        .lock()
        .expect("the archives made");
    if let Some(found) = made.get(version) {
        return found.clone();
    }
    // The stock alpha.81 carries the member names of the real one (tiny contents); the others the
    // native bundle an installed app takes, and a member of their own so that no two releases'
    // archives are the same bytes.
    let mut names: Vec<String> = if version == super::BRIDGE {
        ALPHA_81_MEMBERS.lines().map(str::to_string).collect()
    } else {
        super::bundle_layout()
    };
    names.push(format!(
        "ConsensFlow.app/Contents/Resources/release-{version}"
    ));
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let bytes = archive_of(&names);
    let signature = super::signing::sign(&bytes, &archive_name(version));
    made.insert(version.to_string(), (bytes.clone(), signature.clone()));
    (bytes, signature)
}

/// The bytes of the Mac archive of `version`.
pub fn archive_bytes(version: &str) -> Vec<u8> {
    archive_made(version).0
}

/// The signature file Tauri's signer leaves beside the archive of `version`, by the tests' key.
pub fn archive_signature(version: &str) -> String {
    archive_made(version).1
}

/// A release's latest.json, as `prepare-update` writes it: the archive it publishes at its
/// download address on GitHub, and the signature of that archive.
pub fn latest_json(version: &str, notes: &str) -> String {
    format!(
        "{{\"version\":\"{version}\",\"notes\":\"{notes}\",\"pub_date\":\"2026-10-06T12:00:00Z\",\"platforms\":{{\"darwin-aarch64\":{{\"url\":\"{DOWNLOADS}/v{version}/ConsensFlow_{version}_aarch64.app.tar.gz\",\"signature\":\"{}\"}}}}}}\n",
        archive_signature(version)
    )
}

/// `latest` with the address of the archive it names replaced by `url`.
pub fn with_archive_url(latest: &str, url: &str) -> String {
    let marker = "\"url\":\"";
    let start = latest
        .find(marker)
        .expect("the latest.json names an archive")
        + marker.len();
    let end = start + latest[start..].find('"').expect("the address ends");
    format!("{}{url}{}", &latest[..start], &latest[end..])
}

/// What a built release's folder holds: a path in it mapped to its bytes, with
/// the SHA256SUMS of its files and the signature the signing job adds
/// ([`signed`]).
pub fn built_files(version: &str) -> Files {
    let mac = format!("ConsensFlow_{version}_aarch64");
    let text = |what: &str| format!("{what} of {version}\n");
    let files = Files::default()
        .with("notes.txt", format!("ConsensFlow {version}, the notes\n"))
        .with(&format!("{mac}.dmg"), text("dmg"))
        .with(&format!("{mac}.app.tar.gz"), archive_bytes(version))
        .with(&format!("{mac}.app.tar.gz.sig"), archive_signature(version))
        .with("latest.json", latest_json(version, "notes"))
        .with(
            &format!("nsis/ConsensFlow_{version}_x64-setup.exe"),
            text("installer"),
        )
        .with(
            &format!("portable/ConsensFlow_{version}_x64-portable.exe"),
            text("portable"),
        );
    signed(files)
}

/// [`built_files`] whose latest.json declares `minimum` as the macOS the build needs, as
/// `prepare-update` writes it; none declares none.
pub fn built_files_declaring(version: &str, minimum: Option<&str>) -> Files {
    built_files_of(version, minimum, None)
}

/// [`built_files_declaring`] with the Mac archive given instead of the default one: its signature
/// is made again, latest.json carries it, and the sums list the new archive.
pub fn built_files_of(version: &str, minimum: Option<&str>, archive: Option<Vec<u8>>) -> Files {
    let mut files = built_files(version);
    if let Some(archive) = archive {
        let name = archive_name(version);
        let sig = super::signing::sign(&archive, &name);
        let latest = files
            .text("latest.json")
            .replace(&archive_signature(version), &sig);
        files = files
            .with(&name, archive)
            .with(&format!("{name}.sig"), sig)
            .with("latest.json", latest);
    }
    let Some(minimum) = minimum else {
        return signed(files);
    };
    let latest = files.text("latest.json");
    let body = latest.trim_end().strip_suffix('}').expect("a JSON object");
    signed(files.with(
        "latest.json",
        format!("{body},\"consensflow\":{{\"minimum_system\":{{\"macos\":\"{minimum}\"}}}}}}\n"),
    ))
}

/// The Mac archive of `version` whose `Info.plist` says `plist` (and, per architecture,
/// `by_architecture`) and whose program, where `program` is given, is a Mach-O needing that macOS.
pub fn archive_needing(
    version: &str,
    plist: &str,
    by_architecture: &[(&str, &str)],
    program: Option<&str>,
) -> Vec<u8> {
    let mut names = super::bundle_layout();
    names.push(format!(
        "ConsensFlow.app/Contents/Resources/release-{version}"
    ));
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut contents = vec![(
        "ConsensFlow.app/Contents/Info.plist",
        info_plist(plist, by_architecture),
    )];
    if let Some(program) = program {
        contents.push(("ConsensFlow.app/Contents/MacOS/app", macho_needing(program)));
    }
    archive_with(&names, &contents)
}

/// Whether `path` is one of the release's files, which SHA256SUMS lists: not
/// the notes, nor SHA256SUMS and its signature.
fn listed(path: &str) -> bool {
    !matches!(path, "notes.txt" | SUMS | SIGNATURE)
}

/// The SHA256SUMS of `files`' release files, by file name, in their order.
fn sums_of(files: &Files) -> String {
    files
        .iter()
        .filter(|(path, _)| listed(path))
        .map(|(path, data)| {
            format!(
                "{}  {}\n",
                sha256_hex(data),
                path.rsplit('/').next().unwrap_or(path)
            )
        })
        .collect()
}

/// `files` with their SHA256SUMS made again, and its signature by the tests'
/// key ([`signing`](super::signing)) for the release the files are of, as the
/// signing job leaves them beside the files: what a test changes in a file
/// after it was built is signed again by this.
pub fn signed(files: Files) -> Files {
    let sums = sums_of(&files);
    let version = files
        .names()
        .iter()
        .find_map(|name| {
            name.strip_prefix("ConsensFlow_")
                .and_then(|rest| rest.strip_suffix("_aarch64.dmg"))
        })
        .expect("a release has its DMG")
        .to_string();
    let sig = super::signing::sign(
        sums.as_bytes(),
        &format!("ConsensFlow_{version}_SHA256SUMS"),
    );
    files.with(SUMS, &sums).with(SIGNATURE, sig)
}

/// A built release's files as the published release holds them, by file name,
/// with their SHA256SUMS (`<sha256>  <name>`, as sha256sum writes them) and its
/// signature: what [`built_files`] made, less the notes.
pub fn published_assets(files: &Files) -> Files {
    let mut published = Files::default();
    for (path, data) in signed(files.clone()).iter() {
        if path != "notes.txt" {
            published.set(path.rsplit('/').next().unwrap_or(path), data);
        }
    }
    published
}

/// The bytes of a ustar archive of the files `names` (paths in it, each
/// holding its own name), made as the release makes its own: what `tar -t`
/// lists is what the old apps' updater is held to.
pub fn archive_of(names: &[&str]) -> Vec<u8> {
    archive_with(names, &[])
}

/// An `Info.plist` as the build writes one, naming the macOS it needs (`LSMinimumSystemVersion`)
/// and, where given, one per architecture.
pub fn info_plist(minimum: &str, by_architecture: &[(&str, &str)]) -> Vec<u8> {
    let mut text = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict>\n<key>CFBundleExecutable</key><string>app</string>\n<key>LSMinimumSystemVersion</key><string>{minimum}</string>\n"
    );
    if !by_architecture.is_empty() {
        text.push_str("<key>LSMinimumSystemVersionByArchitecture</key><dict>");
        for (architecture, version) in by_architecture {
            text.push_str(&format!(
                "<key>{architecture}</key><string>{version}</string>"
            ));
        }
        text.push_str("</dict>\n");
    }
    text.push_str("</dict></plist>\n");
    text.into_bytes()
}

/// A thin x86_64 Mach-O (an Intel build) that needs macOS `minimum`.
pub fn intel_macho_needing(minimum: &str) -> Vec<u8> {
    let mut file = macho_needing(minimum);
    file[4..8].copy_from_slice(&0x0100_0007_u32.to_le_bytes());
    file
}

/// A thin arm64 Mach-O whose `LC_BUILD_VERSION` says it needs macOS `minimum` (`26.0`).
pub fn macho_needing(minimum: &str) -> Vec<u8> {
    let mut parts = minimum
        .split('.')
        .map(|part| part.parse::<u32>().expect("a number"));
    let packed = (parts.next().unwrap_or(0) << 16)
        | (parts.next().unwrap_or(0) << 8)
        | parts.next().unwrap_or(0);
    let mut command = Vec::new();
    for word in [0x32u32, 24, 1, packed, 0, 0] {
        command.extend(word.to_le_bytes());
    }
    let mut file = Vec::new();
    for word in [0xfeed_facf_u32, 0x0100_000c, 0, 2, 1, 24, 0, 0] {
        file.extend(word.to_le_bytes());
    }
    file.extend(command);
    file
}

/// The files of `archive_of`, with the content of some given (a path in the archive and its
/// bytes): the `Info.plist` and the program of a build that needs another macOS than the default.
pub fn archive_with(names: &[&str], contents: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let dir = TempDir::new("archive");
    let tree = dir.path().join("tree");
    let plist = "ConsensFlow.app/Contents/Info.plist";
    for name in names {
        let target = tree.join(name);
        fs::create_dir_all(target.parent().expect("a file has a folder")).expect("a folder");
        let given = contents.iter().find(|(path, _)| path == name);
        let data = match given {
            Some((_, data)) => data.clone(),
            // The default build needs macOS 13.5, as the bridges do.
            None if *name == plist => info_plist("13.5", &[]),
            None => name.as_bytes().to_vec(),
        };
        fs::write(target, data).expect("a file");
    }
    let target = dir.path().join("archive.tar.gz");
    // The test starts what it archives with.
    #[allow(clippy::disallowed_methods)]
    // Bare, as this crate's tests start every program (see `testing`'s words: no dependency here).
    let made = Command::new("tar")
        .args(["--format", "ustar", "-czf"])
        .arg(&target)
        .arg("-C")
        .arg(&tree)
        .arg("ConsensFlow.app")
        .env("COPYFILE_DISABLE", "1")
        .output()
        .expect("tar runs");
    assert!(
        made.status.success(),
        "tar: {}",
        String::from_utf8_lossy(&made.stderr)
    );
    fs::read(target).expect("the archive")
}

/// A folder of `files` (a path in it mapped to its bytes).
pub fn folder_of(files: &Files) -> TempDir {
    let dir = TempDir::new("release");
    for (path, data) in files.iter() {
        let target = path
            .split('/')
            .fold(dir.path().to_path_buf(), |at, part| at.join(part));
        fs::create_dir_all(target.parent().expect("a file has a folder")).expect("a folder");
        fs::write(target, data).expect("a file");
    }
    dir
}
