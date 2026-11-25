//! The oldest macOS a Mach-O file says it runs on, and whether it holds an Apple silicon slice,
//! read from its own bytes. One reader, std only:
//! `cf-publish` (which holds a release's document to its archive) and `cf-release prepare-update`
//! (which writes the document) both compile this file, so they cannot read one executable two
//! ways. A bundle's effective minimum is the highest of its `Info.plist`'s keys and of what every
//! Mach-O file in it declares: a build tool or a linked framework can raise the latter above what
//! the configuration says, and the system refuses to open the app on an older macOS regardless of
//! what a feed declared.
//!
//! A file is a Mach-O when it starts with the 64-bit or 32-bit little-endian magic, or is a fat
//! file (big-endian magic, a short list of slices, each a Mach-O inside the file). For each slice
//! the macOS version is the `minos` of `LC_BUILD_VERSION` for the macOS platform, or the version
//! of `LC_VERSION_MIN_MACOSX`; a slice that declares none, and a slice built for another platform,
//! declares nothing about macOS. A file that starts as a Mach-O and is cut short or inconsistent
//! is an error: it is not read as "no minimum".
//!
//! Each slice's CPU type is in the same header: a file holds an arm64 slice where it is a thin
//! arm64 Mach-O, or a fat one with an arm64 slice among its slices. Headers are read; nothing is
//! run, so this cannot tell that an arm64 build starts.

/// A macOS version as its three numbers.
pub type Version = [u64; 3];

/// What a Mach-O file says of itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MachO {
    /// The highest macOS minimum its slices declare: none where none declares one.
    pub minimum: Option<Version>,
    /// Whether a slice of it is for arm64.
    pub arm64: bool,
}

const MAGIC_64: u32 = 0xfeed_facf;
const MAGIC_32: u32 = 0xfeed_face;
const FAT: u32 = 0xcafe_babe;
const FAT_64: u32 = 0xcafe_babf;
const CPU_ARM64: u32 = 0x0100_000c;
const LC_VERSION_MIN_MACOSX: u32 = 0x24;
const LC_BUILD_VERSION: u32 = 0x32;
const PLATFORM_MACOS: u32 = 1;
/// More slices than this is not a fat file (a Java class starts with the same magic).
const MOST_SLICES: u32 = 20;

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    let part: [u8; 4] = bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_le_bytes(part))
}

fn big(bytes: &[u8], at: usize) -> Option<u32> {
    let part: [u8; 4] = bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_be_bytes(part))
}

fn big64(bytes: &[u8], at: usize) -> Option<u64> {
    let part: [u8; 8] = bytes.get(at..at.checked_add(8)?)?.try_into().ok()?;
    Some(u64::from_be_bytes(part))
}

/// `xxxx.yy.zz` packed as the load commands pack it.
fn unpacked(packed: u32) -> Version {
    [
        u64::from(packed >> 16),
        u64::from((packed >> 8) & 0xff),
        u64::from(packed & 0xff),
    ]
}

/// Whether `bytes` begin as a Mach-O file or a fat file (so that the caller keeps them whole).
pub fn looks_like_macho(head: &[u8]) -> bool {
    let Some(first) = head.get(..4) else {
        return false;
    };
    matches!(
        u32::from_le_bytes([first[0], first[1], first[2], first[3]]),
        MAGIC_64 | MAGIC_32
    ) || matches!(
        u32::from_be_bytes([first[0], first[1], first[2], first[3]]),
        FAT | FAT_64 | MAGIC_64 | MAGIC_32
    )
}

/// What the Mach-O file `bytes` says, over all its slices: none for a file that is no Mach-O.
pub fn read(bytes: &[u8]) -> Result<Option<MachO>, String> {
    if bytes.len() < 4 {
        return Ok(None);
    }
    match (word(bytes, 0), big(bytes, 0)) {
        (Some(MAGIC_64 | MAGIC_32), _) => slice(bytes).map(Some),
        (_, Some(kind @ (FAT | FAT_64))) => fat(bytes, kind == FAT_64),
        // A big-endian Mach-O is a PowerPC one: no arm64 slice, and no macOS it declares here.
        (_, Some(MAGIC_64 | MAGIC_32)) => Ok(Some(MachO {
            minimum: None,
            arm64: false,
        })),
        _ => Ok(None),
    }
}

fn fat(bytes: &[u8], wide: bool) -> Result<Option<MachO>, String> {
    let count = big(bytes, 4).ok_or("a fat header is cut short")?;
    if count == 0 || count > MOST_SLICES {
        // Not a fat file: the same bytes begin a Java class.
        return Ok(None);
    }
    let stride = if wide { 32 } else { 20 };
    let mut found = MachO {
        minimum: None,
        arm64: false,
    };
    for index in 0..count as usize {
        let at = 8 + index * stride;
        let (offset, size) = if wide {
            (big64(bytes, at + 8), big64(bytes, at + 16))
        } else {
            (
                big(bytes, at + 8).map(u64::from),
                big(bytes, at + 12).map(u64::from),
            )
        };
        let (Some(offset), Some(size)) = (offset, size) else {
            return Err("a fat header is cut short".into());
        };
        let (Ok(start), Ok(end)) = (
            usize::try_from(offset),
            usize::try_from(offset.saturating_add(size)),
        ) else {
            return Err("a slice lies outside its file".into());
        };
        let part = bytes
            .get(start..end)
            .ok_or("a slice lies outside its file")?;
        let one = slice(part)?;
        found.arm64 |= one.arm64;
        found.minimum = found.minimum.max(one.minimum);
    }
    Ok(Some(found))
}

/// One thin Mach-O (little-endian).
fn slice(bytes: &[u8]) -> Result<MachO, String> {
    let header: usize = match word(bytes, 0) {
        Some(MAGIC_64) => 32,
        Some(MAGIC_32) => 28,
        _ => return Err("a slice is no Mach-O".into()),
    };
    let cpu = word(bytes, 4).ok_or("a Mach-O header is cut short")?;
    let count = word(bytes, 16).ok_or("a Mach-O header is cut short")?;
    let total = word(bytes, 20).ok_or("a Mach-O header is cut short")? as usize;
    let commands = bytes
        .get(header..header.saturating_add(total))
        .ok_or("the load commands of a Mach-O are cut short")?;
    let mut at = 0usize;
    let mut highest: Option<Version> = None;
    for _ in 0..count {
        let (Some(kind), Some(size)) = (word(commands, at), word(commands, at + 4)) else {
            return Err("a load command is cut short".into());
        };
        let size = size as usize;
        if size < 8 || at.saturating_add(size) > commands.len() {
            return Err("a load command's size is wrong".into());
        }
        let found = match kind {
            LC_BUILD_VERSION if word(commands, at + 8) == Some(PLATFORM_MACOS) => {
                Some(word(commands, at + 12).ok_or("LC_BUILD_VERSION is cut short")?)
            }
            LC_VERSION_MIN_MACOSX => {
                Some(word(commands, at + 8).ok_or("LC_VERSION_MIN_MACOSX is cut short")?)
            }
            _ => None,
        };
        if let Some(packed) = found {
            let version = unpacked(packed);
            highest = highest.map_or(Some(version), |held| Some(held.max(version)));
        }
        at += size;
    }
    Ok(MachO {
        minimum: highest,
        arm64: cpu == CPU_ARM64,
    })
}

/// A system version as text (`26.0`, `13.5.1`) as its numbers: one to three parts of digits.
pub fn parse(text: &str) -> Option<Version> {
    let parts: Vec<&str> = text.trim().split('.').collect();
    if parts.len() > 3
        || !parts
            .iter()
            .all(|part| (1..=9).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let mut numbers = [0; 3];
    for (slot, part) in numbers.iter_mut().zip(&parts) {
        *slot = part.parse().ok()?;
    }
    Some(numbers)
}

/// A version as text, with the patch only where it is not zero (`26.0`, `13.5.1`).
pub fn text(version: Version) -> String {
    if version[2] == 0 {
        format!("{}.{}", version[0], version[1])
    } else {
        format!("{}.{}.{}", version[0], version[1], version[2])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimum(bytes: &[u8]) -> Result<Option<Version>, String> {
        read(bytes).map(|found| found.and_then(|found| found.minimum))
    }

    fn arm64(bytes: &[u8]) -> Result<Option<bool>, String> {
        read(bytes).map(|found| found.map(|found| found.arm64))
    }

    #[test]
    fn a_slice_is_arm64_by_its_own_header() {
        let ours = thin(&[build(1, 13 << 16)]);
        assert_eq!(arm64(&ours), Ok(Some(true)));
        let mut intel = ours.clone();
        intel[4..8].copy_from_slice(&0x0100_0007_u32.to_le_bytes());
        assert_eq!(arm64(&intel), Ok(Some(false)));
        // A fat file with an arm64 slice among its slices has one, whatever the first is.
        let mut both = Vec::new();
        both.extend(FAT.to_be_bytes());
        both.extend(2u32.to_be_bytes());
        let first = 8 + 2 * 20;
        for (offset, part) in [(first, &intel), (first + intel.len(), &ours)] {
            for word in [0, 0, offset as u32, part.len() as u32, 0] {
                both.extend(word.to_be_bytes());
            }
        }
        both.extend(&intel);
        both.extend(&ours);
        assert_eq!(arm64(&both), Ok(Some(true)));
        // A big-endian Mach-O is no arm64 one; a Java class is no Mach-O.
        assert_eq!(
            arm64(&[0xfe, 0xed, 0xfa, 0xcf, 0, 0, 0, 18]),
            Ok(Some(false))
        );
        assert_eq!(
            arm64(&[0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 65, 1, 2]),
            Ok(None)
        );
    }

    /// A thin arm64 Mach-O with the given commands (`(kind, body)`).
    fn thin(commands: &[(u32, Vec<u8>)]) -> Vec<u8> {
        let mut body = Vec::new();
        for (kind, rest) in commands {
            body.extend(kind.to_le_bytes());
            body.extend((8 + rest.len() as u32).to_le_bytes());
            body.extend(rest);
        }
        let mut file = Vec::new();
        file.extend(MAGIC_64.to_le_bytes());
        file.extend(0x0100_000c_u32.to_le_bytes());
        file.extend(0u32.to_le_bytes());
        file.extend(2u32.to_le_bytes());
        file.extend((commands.len() as u32).to_le_bytes());
        file.extend((body.len() as u32).to_le_bytes());
        file.extend(0u32.to_le_bytes());
        file.extend(0u32.to_le_bytes());
        file.extend(body);
        file
    }

    fn build(platform: u32, minos: u32) -> (u32, Vec<u8>) {
        let mut body = Vec::new();
        body.extend(platform.to_le_bytes());
        body.extend(minos.to_le_bytes());
        body.extend(0u32.to_le_bytes());
        body.extend(0u32.to_le_bytes());
        (LC_BUILD_VERSION, body)
    }

    #[test]
    fn a_build_version_for_macos_is_its_minimum() {
        let file = thin(&[build(1, 26 << 16)]);
        assert_eq!(minimum(&file), Ok(Some([26, 0, 0])));
        let file = thin(&[build(1, (13 << 16) | (5 << 8) | 1)]);
        assert_eq!(minimum(&file), Ok(Some([13, 5, 1])));
    }

    #[test]
    fn another_platform_declares_nothing_about_macos() {
        assert_eq!(minimum(&thin(&[build(6, 26 << 16)])), Ok(None));
        assert_eq!(minimum(&thin(&[])), Ok(None));
    }

    #[test]
    fn the_older_version_min_command_is_read() {
        let mut body = Vec::new();
        body.extend(((12u32 << 16) | (3u32 << 8)).to_le_bytes());
        body.extend(0u32.to_le_bytes());
        assert_eq!(
            minimum(&thin(&[(LC_VERSION_MIN_MACOSX, body)])),
            Ok(Some([12, 3, 0]))
        );
    }

    #[test]
    fn a_fat_file_has_the_highest_of_its_slices() {
        let low = thin(&[build(1, 13 << 16)]);
        let high = thin(&[build(1, 26 << 16)]);
        let mut file = Vec::new();
        file.extend(FAT.to_be_bytes());
        file.extend(2u32.to_be_bytes());
        let first = 8 + 2 * 20;
        let second = first + low.len();
        for (offset, part) in [(first, &low), (second, &high)] {
            file.extend(0x0100_000c_u32.to_be_bytes());
            file.extend(0u32.to_be_bytes());
            file.extend((offset as u32).to_be_bytes());
            file.extend((part.len() as u32).to_be_bytes());
            file.extend(0u32.to_be_bytes());
        }
        file.extend(&low);
        file.extend(&high);
        assert_eq!(minimum(&file), Ok(Some([26, 0, 0])));
    }

    #[test]
    fn what_is_no_macho_declares_nothing_and_a_cut_one_is_an_error() {
        assert_eq!(minimum(b"#!/bin/sh\n"), Ok(None));
        assert_eq!(minimum(b""), Ok(None));
        // A Java class starts as a fat file does, with a version where the count is.
        assert_eq!(
            minimum(&[0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 65, 1, 2]),
            Ok(None)
        );
        let file = thin(&[build(1, 26 << 16)]);
        assert!(minimum(&file[..40]).is_err());
        assert!(minimum(&file[..10]).is_err());
    }

    #[test]
    fn versions_are_read_and_written_as_the_system_does() {
        assert_eq!(parse("26.0"), Some([26, 0, 0]));
        assert_eq!(parse("13.5.1"), Some([13, 5, 1]));
        assert_eq!(parse("15"), Some([15, 0, 0]));
        assert_eq!(parse("1.2.3.4"), None);
        assert_eq!(parse("x"), None);
        assert_eq!(parse(""), None);
        assert_eq!(text([26, 0, 0]), "26.0");
        assert_eq!(text([13, 5, 1]), "13.5.1");
    }
}
