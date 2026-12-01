//! Where the public is read from: `curl`, as a process, asked again as often and as long as the
//! caller says. This is how an installed app sees a feed, and it is read for one purpose: to
//! prove ([`crate::prove`]) that what the API holds is what the public addresses serve. Nothing
//! decided is ever read here: a raw address answers from a cache for up to five minutes, and
//! GitHub's download links catch up with a replaced file after a few, so a public read can only
//! confirm, never decide.

use std::io::Read;
use std::thread;
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::digest::hex;
use crate::process;

/// How long a body is read for, and how long a hash: the archive is the
/// biggest file, and is read as it streams.
const BODY_LIMIT: Duration = Duration::from_secs(30);
const HASH_LIMIT: Duration = Duration::from_secs(15 * 60);

/// A read that got no success: the status it got (none where nothing
/// answered) and why, as a problem says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub status: Option<u16>,
    pub why: String,
}

/// What a read found: the thing read, or why there is none.
pub type Fetched<T> = Result<T, Refusal>;

/// How a client asks: the apps' HTTP clients and the installers' `curl` may or may not ask for a
/// compressed body, so a proof reads every form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    /// No `Accept-Encoding` header at all, as the shell installer's `curl` and a client that sets
    /// none ask.
    Absent,
    /// `Accept-Encoding: identity`, exactly.
    Plain,
    /// `Accept-Encoding: gzip`, exactly, the body decoded.
    Gzip,
}

impl Encoding {
    /// The three ways a client asks: no header, `identity` and `gzip`. A host that varies on the
    /// header can serve a different body to each.
    pub const ALL: [Encoding; 3] = [Encoding::Absent, Encoding::Plain, Encoding::Gzip];

    pub fn name(self) -> &'static str {
        match self {
            Encoding::Absent => "no Accept-Encoding",
            Encoding::Plain => "plain",
            Encoding::Gzip => "gzip",
        }
    }
}

/// How often a read is asked, and how long it waits between asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Patience {
    /// At least one.
    pub attempts: u32,
    pub wait: Duration,
}

impl Patience {
    /// `attempts` asks (one at least), `wait` apart.
    pub fn new(attempts: u32, wait: Duration) -> Self {
        Self {
            attempts: attempts.max(1),
            wait,
        }
    }

    /// The patience for a raw address: asks every 15 seconds for ten minutes (twice the cache's
    /// lifetime).
    pub fn raw() -> Self {
        Self::new(41, Duration::from_secs(15))
    }

    /// The patience for a release download: every 5 seconds for five minutes.
    pub fn download() -> Self {
        Self::new(61, Duration::from_secs(5))
    }

    /// The patience for the file of a release published long ago: a few asks past a blip.
    pub fn blips() -> Self {
        Self::new(3, Duration::from_secs(5))
    }
}

/// Whether a public read is made by the kit's own HTTP client in this process rather than by
/// `curl`: the sweep makes hundreds of thousands of reads of loopback addresses, which a process
/// each would take hours to make. Only the tests' kit has it, and only the sweep turns it on.
#[cfg(feature = "test-support")]
static IN_PROCESS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Turns the in-process reader on or off (the tests' kit only).
#[cfg(feature = "test-support")]
pub fn in_process(on: bool) {
    IN_PROCESS.store(on, std::sync::atomic::Ordering::SeqCst);
}

/// One GET of an `http://` address on loopback, redirects followed, the body whole.
#[cfg(feature = "test-support")]
fn get_in_process(url: &str, encoding: Encoding) -> Fetched<Vec<u8>> {
    use std::io::Write;
    let mut url = url.to_string();
    for _ in 0..5 {
        let rest = url
            .strip_prefix("http://")
            .ok_or_else(|| unreachable("the in-process reader takes http addresses"))?;
        let (host, path) = rest
            .split_once('/')
            .map_or((rest, "/".to_string()), |(host, path)| {
                (host, format!("/{path}"))
            });
        let mut stream =
            std::net::TcpStream::connect(host).map_err(|cause| unreachable(&cause.to_string()))?;
        let accept = match encoding {
            Encoding::Absent => "",
            Encoding::Plain => "Accept-Encoding: identity\r\n",
            Encoding::Gzip => "Accept-Encoding: gzip\r\n",
        };
        stream
            .write_all(
                format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n{accept}Connection: close\r\n\r\n")
                    .as_bytes(),
            )
            .map_err(|cause| unreachable(&cause.to_string()))?;
        let mut response = Vec::new();
        stream
            .read_to_end(&mut response)
            .map_err(|cause| unreachable(&cause.to_string()))?;
        let at = response
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .ok_or_else(|| unreachable("no answer"))?;
        let head = String::from_utf8_lossy(&response[..at]).into_owned();
        let status: u16 = head
            .split(' ')
            .nth(1)
            .and_then(|code| code.parse().ok())
            .ok_or_else(|| unreachable("no status"))?;
        if (300..400).contains(&status) {
            let to = head
                .lines()
                .find_map(|line| line.strip_prefix("Location: "))
                .ok_or_else(|| unreachable("a redirect to nowhere"))?;
            url = to.trim().to_string();
            continue;
        }
        if (200..300).contains(&status) {
            return Ok(response[at + 4..].to_vec());
        }
        return Err(refused(status));
    }
    Err(unreachable("too many redirects"))
}

fn refused(status: u16) -> Refusal {
    Refusal {
        status: Some(status),
        why: format!("HTTP {status}"),
    }
}

fn unreachable(why: &str) -> Refusal {
    Refusal {
        status: None,
        why: format!("unreachable: {why}"),
    }
}

/// `url`, read by `curl` to its end: what the body is, as it arrives, goes to `on_body`. The
/// status comes back after the body, from curl's `--write-out`, so the last three bytes of what
/// curl writes are held back from `on_body`. Redirects are followed (a release download is a
/// redirect to where GitHub keeps the file), and no proxy of the environment is asked. No query
/// is added: an app asks for the address as it is.
fn fetch(
    url: &str,
    encoding: Encoding,
    limit: Duration,
    mut on_body: impl FnMut(&[u8]),
) -> Fetched<()> {
    let limit = limit.as_secs().to_string();
    let mut args = vec![
        "--disable",
        "--silent",
        "--show-error",
        "--location",
        "--noproxy",
        "*",
        "--proto",
        "=http,https",
        "--proto-redir",
        "=http,https",
        "--max-time",
        limit.as_str(),
        "--write-out",
        "%{http_code}",
    ];
    // Each encoding is asked for as exactly this header says: curl's own `--compressed` sends a
    // longer list (`deflate, gzip`), and a host that varies on the header serves another body to
    // it than to the exact one. A decoded body is asked for with the exact header too.
    match encoding {
        // curl sends no `Accept-Encoding` unless it is asked to.
        Encoding::Absent => {}
        Encoding::Plain => args.extend(["--header", "Accept-Encoding: identity"]),
        Encoding::Gzip => args.extend(["--header", "Accept-Encoding: gzip", "--compressed"]),
    }
    args.extend(["--url", url]);
    let mut child = process::start("curl", args)
        .map_err(|cause| unreachable(&format!("curl could not be started: {cause}")))?;
    let mut tail: Vec<u8> = Vec::new();
    let mut chunk = vec![0; 64 * 1024];
    if let Some(mut stdout) = child.stdout.take() {
        loop {
            let read = match stdout.read(&mut chunk) {
                Ok(0) => break,
                Ok(read) => read,
                Err(cause) if cause.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            tail.extend_from_slice(&chunk[..read]);
            if tail.len() > 3 {
                let body = tail.len() - 3;
                on_body(&tail[..body]);
                tail.drain(..body);
            }
        }
    }
    let mut said = Vec::new();
    if let Some(mut stderr) = child.stderr.take() {
        let _ = stderr.read_to_end(&mut said);
    }
    let ended = child
        .wait()
        .map_err(|cause| unreachable(&format!("curl could not be waited for: {cause}")))?;
    if !ended.success() {
        let said = String::from_utf8_lossy(&said);
        let said = said.trim();
        return Err(unreachable(&if said.is_empty() {
            format!("curl exited with {}", ended.code().unwrap_or(1))
        } else {
            said.to_string()
        }));
    }
    let status = std::str::from_utf8(&tail)
        .ok()
        .and_then(|digits| digits.parse::<u16>().ok())
        .ok_or_else(|| unreachable("curl said no status"))?;
    if (200..300).contains(&status) {
        Ok(())
    } else {
        Err(refused(status))
    }
}

/// The body of `url`, as a client asking in `encoding` gets it.
pub fn body(url: &str, encoding: Encoding) -> Fetched<Vec<u8>> {
    #[cfg(feature = "test-support")]
    if IN_PROCESS.load(std::sync::atomic::Ordering::SeqCst) {
        return get_in_process(url, encoding);
    }
    let mut body = Vec::new();
    fetch(url, encoding, BODY_LIMIT, |bytes| {
        body.extend_from_slice(bytes)
    })?;
    Ok(body)
}

/// The SHA-256 of what `url` serves a client asking in `encoding`, read as it streams.
pub fn sha256(url: &str, encoding: Encoding) -> Fetched<String> {
    #[cfg(feature = "test-support")]
    if IN_PROCESS.load(std::sync::atomic::Ordering::SeqCst) {
        return get_in_process(url, encoding).map(|bytes| crate::digest::sha256_hex(&bytes));
    }
    let mut hash = Sha256::new();
    fetch(url, encoding, HASH_LIMIT, |bytes| hash.update(bytes))?;
    Ok(hex(&hash.finalize()))
}

/// What `read` answered once `accept` took it, or what it answered last, after
/// `patience.attempts` asks `patience.wait` apart.
pub fn until<T>(
    patience: Patience,
    mut read: impl FnMut() -> Fetched<T>,
    accept: impl Fn(&Fetched<T>) -> bool,
) -> Fetched<T> {
    let mut attempt = 1;
    loop {
        let found = read();
        if accept(&found) || attempt >= patience.attempts {
            return found;
        }
        attempt += 1;
        thread::sleep(patience.wait);
    }
}
