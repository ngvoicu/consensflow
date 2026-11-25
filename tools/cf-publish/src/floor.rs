//! What a Mac archive says of the macOS it needs: the highest of the bundle's `Info.plist`
//! (`LSMinimumSystemVersion`, and every entry of `LSMinimumSystemVersionByArchitecture`) and of
//! the minimum each Mach-O file in the bundle declares ([`crate::macho`], the one reader
//! `prepare-update` compiles too). The document a release publishes must declare at least that:
//! the system refuses to open the app on an older macOS whatever the feed said, and an installed
//! client that was told the app runs there would take it.
//!
//! Every Mach-O file must hold an arm64 slice too: the feeds hold one platform, `darwin-aarch64`.
//!
//! The archive is read as it streams out of `gzip -dc`, one tar entry at a time, and nothing of it
//! is written to disk. Every regular file whose first bytes are a Mach-O magic is read whole (up
//! to [`MACHO_LIMIT`]) and its slices read; everything else is skipped. An archive that cannot be
//! read, an `Info.plist` that cannot be read (a binary list is not), or a Mach-O that is cut short
//! is an error: the minimum is never "none" for lack of reading.

use std::io::{self, BufReader, Read};
use std::path::Path;

use crate::failure::Failure;
use crate::macho::{self, Version};
use crate::process;

/// The bundle's `Info.plist` in the archive.
const INFO_PLIST: &str = "ConsensFlow.app/Contents/Info.plist";
/// The most of an `Info.plist` that is read: an archive that holds a larger one has not an app's.
const INFO_LIMIT: u64 = 1 << 20;
/// The most of one Mach-O file that is read whole.
const MACHO_LIMIT: u64 = 1 << 30;

/// What an archive needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Floor {
    /// The highest of all of it.
    pub highest: Version,
    /// Where each part came from, as a sentence's words: `Info.plist LSMinimumSystemVersion 13.5`,
    /// `ConsensFlow.app/Contents/MacOS/app (arm64 slice) 26.0`.
    pub sources: Vec<(String, Version)>,
    /// The Mach-O files that hold no arm64 slice.
    pub without_arm64: Vec<String>,
}

impl Floor {
    /// The highest, as the system writes it.
    pub fn text(&self) -> String {
        macho::text(self.highest)
    }

    /// The part of it that is the highest, for a sentence.
    pub fn because(&self) -> String {
        self.sources
            .iter()
            .filter(|(_, version)| *version == self.highest)
            .map(|(what, version)| format!("{what} says {}", macho::text(*version)))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// The text between `<string>` and `</string>` that follows `from` straight on, with only white
/// space between.
fn string_after(xml: &str, from: usize) -> Option<(&str, usize)> {
    let rest = xml[from..].trim_start();
    let skipped = xml.len() - from - rest.len();
    let body = rest.strip_prefix("<string>")?;
    let end = body.find("</string>")?;
    Some((
        &body[..end],
        from + skipped + "<string>".len() + end + "</string>".len(),
    ))
}

/// The two keys an `Info.plist` names the macOS it needs by: `(name, version text)`.
fn plist_minimums(bytes: &[u8]) -> Result<Vec<(String, String)>, String> {
    if bytes.starts_with(b"bplist") {
        return Err("it is a binary property list, which is not read here".into());
    }
    let xml = std::str::from_utf8(bytes).map_err(|_| "it is not text")?;
    if !xml.contains("<plist") || !xml.contains("<dict>") {
        return Err("it is not a property list".into());
    }
    let mut found = Vec::new();
    // `<key>NAME</key>` then its value; the by-architecture key's value is a dictionary of them.
    let general = "<key>LSMinimumSystemVersion</key>";
    let mut from = 0;
    while let Some(at) = xml[from..].find(general) {
        let start = from + at + general.len();
        let (text, end) =
            string_after(xml, start).ok_or("LSMinimumSystemVersion does not hold a string")?;
        found.push((
            "LSMinimumSystemVersion".to_string(),
            text.trim().to_string(),
        ));
        from = end;
    }
    let by_arch = "<key>LSMinimumSystemVersionByArchitecture</key>";
    let mut from = 0;
    while let Some(at) = xml[from..].find(by_arch) {
        let start = from + at + by_arch.len();
        let rest = xml[start..].trim_start();
        // Apple's serializer writes an empty dictionary as `<dict/>`: zero overrides.
        if rest.starts_with("<dict/>") || rest.starts_with("<dict />") {
            from = start;
            continue;
        }
        let dict = rest
            .strip_prefix("<dict>")
            .ok_or("LSMinimumSystemVersionByArchitecture does not hold a dictionary")?;
        let close = dict
            .find("</dict>")
            .ok_or("LSMinimumSystemVersionByArchitecture is not closed")?;
        let mut inner = &dict[..close];
        loop {
            inner = inner.trim_start();
            if inner.is_empty() {
                break;
            }
            let key = inner
                .strip_prefix("<key>")
                .and_then(|after| after.split_once("</key>"))
                .ok_or("LSMinimumSystemVersionByArchitecture holds something that is no entry")?;
            let (name, after) = key;
            let (text, end) = string_after(after, 0)
                .ok_or("an LSMinimumSystemVersionByArchitecture entry is no string")?;
            found.push((
                format!("LSMinimumSystemVersionByArchitecture {name}"),
                text.trim().to_string(),
            ));
            inner = &after[end..];
        }
        from = start + (rest.len() - dict.len()) + close;
    }
    Ok(found)
}

/// What the `Info.plist` bytes name.
fn plist_floor(bytes: &[u8]) -> Result<Vec<(String, Version)>, String> {
    plist_minimums(bytes)?
        .into_iter()
        .map(|(name, text)| {
            macho::parse(&text)
                .map(|version| (format!("Info.plist {name}"), version))
                .ok_or_else(|| format!("Info.plist {name} is {text:?}, which is no system version"))
        })
        .collect()
}

fn octal(field: &[u8]) -> Option<u64> {
    if field.first().is_some_and(|byte| byte & 0x80 != 0) {
        // GNU's base-256 size.
        let mut value = u64::from(field[0] & 0x7f);
        for byte in &field[1..] {
            value = value.checked_mul(256)?.checked_add(u64::from(*byte))?;
        }
        return Some(value);
    }
    let text: String = field
        .iter()
        .take_while(|byte| **byte != 0)
        .map(|byte| char::from(*byte))
        .collect();
    let text = text.trim();
    if text.is_empty() {
        return Some(0);
    }
    u64::from_str_radix(text, 8).ok()
}

fn name_of(header: &[u8]) -> String {
    let text = |field: &[u8]| {
        String::from_utf8_lossy(
            &field[..field
                .iter()
                .position(|byte| *byte == 0)
                .unwrap_or(field.len())],
        )
        .into_owned()
    };
    let name = text(&header[..100]);
    if &header[257..262] == b"ustar" {
        let prefix = text(&header[345..500]);
        if !prefix.is_empty() {
            return format!("{prefix}/{name}");
        }
    }
    name
}

fn skip(reader: &mut impl Read, count: u64) -> io::Result<()> {
    let copied = io::copy(&mut reader.by_ref().take(count), &mut io::sink())?;
    if copied == count {
        Ok(())
    } else {
        Err(io::ErrorKind::UnexpectedEof.into())
    }
}

/// Reads the tar `reader` (already decompressed), and what it needs.
fn read_tar(reader: &mut impl Read) -> Result<Floor, String> {
    let mut sources: Vec<(String, Version)> = Vec::new();
    let mut plist_seen = false;
    let mut without_arm64: Vec<String> = Vec::new();
    let mut long_name: Option<String> = None;
    let ended = |cause: io::Error| format!("the archive could not be read: {cause}");
    loop {
        let mut header = [0u8; 512];
        let mut filled = 0;
        while filled < 512 {
            match reader.read(&mut header[filled..]).map_err(ended)? {
                0 => break,
                read => filled += read,
            }
        }
        if filled == 0 || header.iter().all(|byte| *byte == 0) {
            break;
        }
        if filled < 512 {
            return Err("the archive ends inside a header".into());
        }
        let size = octal(&header[124..136]).ok_or("an entry's size is not a number")?;
        let padded = size.div_ceil(512) * 512;
        let kind = header[156];
        match kind {
            b'x' | b'g' | b'L' | b'K' => {
                if size > INFO_LIMIT {
                    return Err("an extended header is too large".into());
                }
                let mut data = vec![0u8; usize::try_from(size).unwrap_or(0)];
                reader.read_exact(&mut data).map_err(ended)?;
                skip(reader, padded - size).map_err(ended)?;
                if kind == b'L' {
                    let end = data
                        .iter()
                        .position(|byte| *byte == 0)
                        .unwrap_or(data.len());
                    long_name = Some(String::from_utf8_lossy(&data[..end]).into_owned());
                } else if kind == b'x' {
                    let text = String::from_utf8_lossy(&data);
                    for record in text.split('\n') {
                        if let Some((_, pair)) = record.split_once(' ') {
                            if let Some(path) = pair.strip_prefix("path=") {
                                long_name = Some(path.to_string());
                            }
                        }
                    }
                }
            }
            b'0' | 0 => {
                let name = long_name.take().unwrap_or_else(|| name_of(&header));
                let name = name.strip_prefix("./").unwrap_or(&name).to_string();
                if name == INFO_PLIST {
                    if size > INFO_LIMIT {
                        return Err("the archive's Info.plist is too large".into());
                    }
                    let mut data = vec![0u8; usize::try_from(size).unwrap_or(0)];
                    reader.read_exact(&mut data).map_err(ended)?;
                    skip(reader, padded - size).map_err(ended)?;
                    sources.extend(
                        plist_floor(&data)
                            .map_err(|why| format!("{INFO_PLIST} cannot be read: {why}"))?,
                    );
                    plist_seen = true;
                } else if size >= 4 {
                    let mut head = [0u8; 4];
                    reader.read_exact(&mut head).map_err(ended)?;
                    if macho::looks_like_macho(&head) {
                        if size > MACHO_LIMIT {
                            return Err(format!("{name} is too large to read"));
                        }
                        let mut data = Vec::with_capacity(usize::try_from(size).unwrap_or(0));
                        data.extend(head);
                        reader
                            .by_ref()
                            .take(size - 4)
                            .read_to_end(&mut data)
                            .map_err(ended)?;
                        if data.len() as u64 != size {
                            return Err("the archive ends inside a file".into());
                        }
                        skip(reader, padded - size).map_err(ended)?;
                        match macho::read(&data) {
                            Ok(Some(found)) => {
                                if !found.arm64 {
                                    without_arm64.push(name.clone());
                                }
                                if let Some(version) = found.minimum {
                                    sources.push((name, version));
                                }
                            }
                            Ok(None) => {}
                            Err(why) => return Err(format!("{name} cannot be read: {why}")),
                        }
                    } else {
                        skip(reader, padded - 4).map_err(ended)?;
                    }
                } else {
                    skip(reader, padded).map_err(ended)?;
                }
            }
            _ => {
                long_name = None;
                skip(reader, padded).map_err(ended)?;
            }
        }
    }
    if !plist_seen {
        return Err(format!("the archive has no {INFO_PLIST}"));
    }
    let highest = sources
        .iter()
        .map(|(_, version)| *version)
        .max()
        .unwrap_or([0, 0, 0]);
    Ok(Floor {
        highest,
        sources,
        without_arm64,
    })
}

/// What the Mac archive at `archive` needs of macOS.
pub fn of_archive(archive: &Path) -> Result<Floor, Failure> {
    let mut child = process::start("gzip", [std::ffi::OsStr::new("-dc"), archive.as_os_str()])
        .map_err(|cause| Failure::new(format!("could not run gzip: {cause}")))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| Failure::new("gzip gave no output"))?;
    let result = read_tar(&mut BufReader::with_capacity(1 << 16, stdout));
    // What is left of the stream is drained so that gzip ends; its own word is the archive's.
    if let Some(mut stderr) = child.stderr.take() {
        let mut said = Vec::new();
        let _ = stderr.read_to_end(&mut said);
    }
    let status = child
        .wait()
        .map_err(|cause| Failure::new(format!("could not wait for gzip: {cause}")))?;
    let floor = result.map_err(|why| Failure::new(format!("{}: {why}", archive.display())))?;
    if !status.success() {
        return Err(Failure::new(format!(
            "gzip could not read {}",
            archive.display()
        )));
    }
    Ok(floor)
}

/// What is wrong with the archive at `archive` under the document `latest`: a Mach-O file with
/// no arm64 slice, and a document that declares less than the archive needs (one that declares
/// none is [`crate::rule`]'s matter).
pub fn problems_of_archive(latest: &[u8], archive: &Path) -> Vec<String> {
    match of_archive(archive) {
        Ok(floor) => problems(latest, &floor),
        Err(failure) => vec![format!(
            "the macOS the archive needs cannot be read: {failure}"
        )],
    }
}

/// The same, for an archive held as bytes (as the API gives it): put into `scratch` while it is
/// read, and removed.
pub fn problems_of_bytes(latest: &[u8], bytes: &[u8], scratch: &Path) -> Vec<String> {
    let file = scratch.join("archive-under-check.tar.gz");
    if let Err(cause) = std::fs::write(&file, bytes) {
        return vec![format!(
            "the macOS the archive needs cannot be read: could not write {}: {cause}",
            file.display()
        )];
    }
    let found = problems_of_archive(latest, &file);
    let _ = std::fs::remove_file(&file);
    found
}

/// What is wrong with an archive of `floor` under the document `latest`.
pub fn problems(latest: &[u8], floor: &Floor) -> Vec<String> {
    let mut found: Vec<String> = floor
        .without_arm64
        .iter()
        .map(|name| {
            format!(
                "{name} in the archive has no arm64 slice: the update is for Apple silicon (darwin-aarch64), and a Mac could not open it"
            )
        })
        .collect();
    let document: serde_json::Value = serde_json::from_slice(latest).unwrap_or_default();
    let Some(declared) = document
        .pointer("/consensflow/minimum_system/macos")
        .and_then(serde_json::Value::as_str)
        .and_then(macho::parse)
    else {
        return found;
    };
    if declared >= floor.highest {
        return found;
    }
    found.push(format!(
        "the archive needs macOS {} ({}), and latest.json declares {}: a Mac below {} would be offered an app it cannot open",
        floor.text(),
        floor.because(),
        macho::text(declared),
        floor.text()
    ));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleExecutable</key><string>app</string>
  <key>LSMinimumSystemVersion</key>
  <string>13.5</string>
  <key>LSMinimumSystemVersionByArchitecture</key>
  <dict>
    <key>arm64</key><string>15.4</string>
    <key>x86_64</key><string>14.0</string>
  </dict>
</dict></plist>"#;

    #[test]
    fn the_plist_names_its_general_and_its_per_architecture_minimums() {
        let found = plist_floor(PLIST.as_bytes()).unwrap();
        assert_eq!(
            found,
            vec![
                ("Info.plist LSMinimumSystemVersion".to_string(), [13, 5, 0]),
                (
                    "Info.plist LSMinimumSystemVersionByArchitecture arm64".to_string(),
                    [15, 4, 0]
                ),
                (
                    "Info.plist LSMinimumSystemVersionByArchitecture x86_64".to_string(),
                    [14, 0, 0]
                ),
            ]
        );
    }

    #[test]
    fn a_plist_that_cannot_be_read_is_an_error_not_no_minimum() {
        assert!(plist_floor(b"bplist00").is_err());
        assert!(plist_floor(b"not a plist").is_err());
        let wrong = PLIST.replace("<string>13.5</string>", "<string>soon</string>");
        assert!(plist_floor(wrong.as_bytes()).is_err());
        let integer = PLIST.replace("<string>13.5</string>", "<integer>13</integer>");
        assert!(plist_floor(integer.as_bytes()).is_err());
    }

    #[test]
    fn an_empty_dictionary_of_architecture_overrides_is_zero_overrides_however_it_is_written() {
        for empty in ["<dict/>", "<dict />", "<dict></dict>", "<dict>\n</dict>"] {
            let xml = format!(
                "<plist version=\"1.0\"><dict><key>LSMinimumSystemVersion</key><string>13.5</string><key>LSMinimumSystemVersionByArchitecture</key>{empty}</dict></plist>"
            );
            assert_eq!(
                plist_floor(xml.as_bytes()).unwrap(),
                vec![("Info.plist LSMinimumSystemVersion".to_string(), [13, 5, 0])],
                "{empty}"
            );
        }
    }

    #[test]
    fn a_plist_with_no_minimum_names_none() {
        let bare = r#"<plist version="1.0"><dict><key>CFBundleName</key><string>x</string></dict></plist>"#;
        assert_eq!(plist_floor(bare.as_bytes()).unwrap(), Vec::new());
    }
}
