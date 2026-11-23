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

/// A system version as its numbers: `15.4` is `[15, 4]`.
fn numbers(version: &str) -> Option<Vec<u64>> {
    let parts = version
        .trim()
        .split('.')
        .map(|part| part.parse::<u64>().ok())
        .collect::<Option<Vec<_>>>()?;
    (!parts.is_empty()).then_some(parts)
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

/// Why the update the feed `document` names cannot run on a system of this
/// `running` version, in words for the person; none when it can, when the feed
/// names no minimum for this platform, or when a version is not one that can be
/// compared (the update is then taken as today).
pub(super) fn refusal(document: &Value, platform: Platform, running: &str) -> Option<String> {
    let named = document
        .pointer("/consensflow/minimum_system")?
        .get(platform.key)?
        .as_str()?;
    let minimum = numbers(named)?;
    let have = numbers(running)?;
    if at_least(&have, &minimum) {
        return None;
    }
    Some(format!(
        "This update needs {system} {named} or later. This {this} has {system} {running}.",
        system = platform.system,
        this = platform.this,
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
    refusal(document, THIS, &running_version()?)
}

#[cfg(test)]
mod tests;
