//! The oldest system an update runs on. A feed names it for each platform
//! (`consensflow.minimum_system.macos` / `.windows`, written by the release
//! tools from the app's configuration); an app that is told of an update
//! before it downloads anything compares it with the system it runs on, and
//! stays on its version when the update would not open there. A feed without
//! the field is one from before it: nothing is refused.

use serde_json::Value;

/// The platform the feed's field is read for, and the words for its system.
#[derive(Clone, Copy)]
pub(super) struct Platform {
    key: &'static str,
    system: &'static str,
    this: &'static str,
}

pub(super) const MACOS: Platform = Platform {
    key: "macos",
    system: "macOS",
    this: "Mac",
};

#[cfg_attr(not(windows), allow(dead_code))]
pub(super) const WINDOWS: Platform = Platform {
    key: "windows",
    system: "Windows",
    this: "PC",
};

/// This platform's.
pub(super) const THIS: Platform = if cfg!(windows) { WINDOWS } else { MACOS };

/// The most digits one part of a version may have, as the release tool holds it to.
const PART_DIGITS: usize = 9;

/// A minimum a feed names, as its numbers: one to three parts of digits only, as the release tool
/// writes it. Anything else is not one.
fn minimum_numbers(version: &str) -> Option<Vec<u64>> {
    let parts: Vec<&str> = version.split('.').collect();
    let digits = |part: &&str| {
        !part.is_empty() && part.len() <= PART_DIGITS && part.bytes().all(|b| b.is_ascii_digit())
    };
    if parts.len() > 3 || !parts.iter().all(digits) {
        return None;
    }
    parts.iter().map(|part| part.parse().ok()).collect()
}

/// The version a system names, as its numbers: the dotted digits it begins with
/// (`14.6-beta` is `[14, 6]`).
fn running_numbers(version: &str) -> Option<Vec<u64>> {
    let end = version
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(version.len());
    let parts: Vec<&str> = version[..end].split('.').collect();
    let digits = |part: &&str| {
        !part.is_empty() && part.len() <= PART_DIGITS && part.bytes().all(|b| b.is_ascii_digit())
    };
    if !parts.iter().all(digits) {
        return None;
    }
    parts.iter().map(|part| part.parse().ok()).collect()
}

/// Whether `running` is at least `minimum`, a missing number counting as 0.
fn at_least(running: &[u64], minimum: &[u64]) -> bool {
    let len = running.len().max(minimum.len());
    let pad = |v: &[u64]| {
        (0..len)
            .map(|i| v.get(i).copied().unwrap_or(0))
            .collect::<Vec<_>>()
    };
    pad(running) >= pad(minimum)
}

/// What the feed `document` declares as the minimum for `platform`.
enum Declared<'a> {
    /// Nothing: a feed from before the field, or one that names no minimum for this platform.
    Nothing,
    /// A minimum, as the text the feed gave.
    Minimum(&'a str),
    /// Something is declared, and it is not a minimum that can be read.
    Unreadable,
}

fn declared<'a>(document: &'a Value, platform: Platform) -> Declared<'a> {
    let Some(section) = document.get("consensflow") else {
        return Declared::Nothing;
    };
    let Some(section) = section.as_object() else {
        return Declared::Unreadable;
    };
    let Some(systems) = section.get("minimum_system") else {
        return Declared::Nothing;
    };
    let Some(systems) = systems.as_object() else {
        return Declared::Unreadable;
    };
    match systems.get(platform.key) {
        None => Declared::Nothing,
        Some(Value::String(text)) if minimum_numbers(text).is_some() => Declared::Minimum(text),
        Some(_) => Declared::Unreadable,
    }
}

/// Where a person reads about the release `document` names, and downloads it by hand.
fn page_of(document: &Value) -> String {
    match document.get("version").and_then(Value::as_str) {
        Some(version) => crate::update_page::page_of(version),
        None => "https://github.com/ngvoicu/consensflow/releases".to_string(),
    }
}

/// Why the update the feed `document` names cannot be offered on a system whose version is
/// `running`, in words for the person; none when it can, or when the feed declares no minimum for
/// this platform (a feed from before the field is taken as it always was). An update that declares
/// a minimum is not offered when the minimum cannot be read or the system's version cannot be, and
/// the words say so and point to the release's page: an update that will not open is worse than one
/// that was refused.
pub(super) fn refusal(
    document: &Value,
    platform: Platform,
    running: Option<&str>,
) -> Option<String> {
    let named = match declared(document, platform) {
        Declared::Nothing => return None,
        Declared::Minimum(named) => named,
        Declared::Unreadable => {
            return Some(format!(
                "The minimum {system} version this update needs could not be read from the update feed, so it was not offered. See {page} to check that this {this} can run it.",
                system = platform.system,
                this = platform.this,
                page = page_of(document),
            ))
        }
    };
    let Some(have) = running.and_then(running_numbers) else {
        return Some(format!(
            "This update needs {system} {named} or later, and this {this}'s {system} version could not be read, so it was not offered. See {page} to check that this {this} can run it.",
            system = platform.system,
            this = platform.this,
            page = page_of(document),
        ));
    };
    let minimum = minimum_numbers(named)?;
    if at_least(&have, &minimum) {
        return None;
    }
    Some(format!(
        "This update needs {system} {named} or later. This {this} has {system} {running}.",
        system = platform.system,
        this = platform.this,
        running = running.unwrap_or_default(),
    ))
}

/// The version of the system this app runs on, as the system names it.
pub(super) fn running_version() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let name = c"kern.osproductversion";
        let mut buffer = [0u8; 32];
        let mut size = buffer.len();
        // SAFETY: `buffer` is `size` bytes long and `name` is a C string; the call
        // writes at most `size` bytes and sets `size` to what it wrote.
        let status = unsafe {
            libc::sysctlbyname(
                name.as_ptr(),
                buffer.as_mut_ptr().cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        if status != 0 {
            return None;
        }
        let text = std::str::from_utf8(&buffer[..size]).ok()?;
        Some(text.trim_end_matches('\0').to_string())
    }
    #[cfg(windows)]
    {
        #[repr(C)]
        struct VersionInfo {
            size: u32,
            major: u32,
            minor: u32,
            build: u32,
            platform: u32,
            service_pack: [u16; 128],
        }
        #[link(name = "ntdll")]
        extern "system" {
            fn RtlGetVersion(info: *mut VersionInfo) -> i32;
        }
        let mut info = VersionInfo {
            size: std::mem::size_of::<VersionInfo>() as u32,
            major: 0,
            minor: 0,
            build: 0,
            platform: 0,
            service_pack: [0; 128],
        };
        // SAFETY: `info` is a whole OSVERSIONINFOW with its size set, as the call asks.
        let status = unsafe { RtlGetVersion(&mut info) };
        (status == 0).then(|| format!("{}.{}.{}", info.major, info.minor, info.build))
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        None
    }
}

/// The refusal of the update `document` names on the system this app runs on.
pub(super) fn refusal_here(document: &Value) -> Option<String> {
    refusal(document, THIS, running_version().as_deref())
}

#[cfg(test)]
mod tests;
