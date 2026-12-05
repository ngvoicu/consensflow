//! What a run keeps of agy: every line its hooks and its transcripts wrote, each with the time it
//! was first seen (the events carry none), the endpoint's requests, and what the board did, in
//! one timeline. Written as it happens into the folder `--transcripts` names, so that a run that
//! stops short keeps what it saw; without the flag it is kept in memory alone.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use cf_e2e::{door, files};
use serde_json::{json, Value};

/// How often the files are looked at.
const LOOK: Duration = Duration::from_millis(50);

#[derive(Default)]
struct Kept {
    folder: Option<PathBuf>,
    lines: Vec<Value>,
    requests: usize,
}

#[derive(Clone, Default)]
pub struct Timeline(Arc<Mutex<Kept>>);

fn now() -> String {
    jiff::Timestamp::now().to_string()
}

fn append(folder: &Path, name: &str, line: &str) {
    if let Ok(mut out) = door::append(folder.join(name)) {
        let _ = writeln!(out, "{line}");
    }
}

impl Timeline {
    /// A timeline written into `folder` too, where there is one.
    pub fn in_folder(folder: Option<PathBuf>) -> Self {
        Self(Arc::new(Mutex::new(Kept {
            folder,
            ..Kept::default()
        })))
    }

    fn kept(&self) -> std::sync::MutexGuard<'_, Kept> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&self, source: &str, said: Value) {
        let line = json!({ "at": now(), "source": source, "said": said });
        let mut kept = self.kept();
        if let Some(folder) = &kept.folder {
            append(folder, "timeline.jsonl", &line.to_string());
        }
        kept.lines.push(line);
    }

    pub fn note(&self, source: &str, said: &str) {
        self.add(source, json!(said));
    }

    /// The body of a request of `case`'s, kept whole beside the timeline.
    pub fn request(&self, case: &str, body: &Value) {
        let mut kept = self.kept();
        kept.requests += 1;
        let line = json!({ "at": now(), "number": kept.requests, "case": case, "body": body });
        if let Some(folder) = &kept.folder {
            append(folder, "requests.jsonl", &line.to_string());
        }
    }

    /// How many lines there are: where a case begins.
    pub fn mark(&self) -> usize {
        self.kept().lines.len()
    }

    /// The lines from `mark` on whose source begins with `source`.
    pub fn since(&self, mark: usize, source: &str) -> Vec<Value> {
        self.kept()
            .lines
            .iter()
            .skip(mark)
            .filter(|line| {
                line["source"]
                    .as_str()
                    .is_some_and(|from| from.starts_with(source))
            })
            .cloned()
            .collect()
    }
}

/// Tails the hook events of every launch below the rig's home, and the transcripts they name.
pub struct Watch {
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

/// The finished lines of `file` past `seen` of them.
fn new_lines(file: &Path, seen: &mut usize) -> Vec<String> {
    let Ok(text) = files::read_finished_lines(file) else {
        return Vec::new();
    };
    let lines: Vec<String> = text.lines().skip(*seen).map(str::to_owned).collect();
    *seen += lines.len();
    lines
}

fn look(
    launches: &Path,
    seen: &mut BTreeMap<PathBuf, usize>,
    transcripts: &mut BTreeSet<PathBuf>,
    timeline: &Timeline,
) {
    let events: Vec<(String, PathBuf)> = std::fs::read_dir(launches)
        .into_iter()
        .flatten()
        .flatten()
        .map(|launch| {
            (
                launch.file_name().to_string_lossy().into_owned(),
                launch.path().join("events.jsonl"),
            )
        })
        .collect();
    for (launch, file) in events {
        for line in new_lines(&file, seen.entry(file.clone()).or_insert(0)) {
            let event: Value = serde_json::from_str(&line).unwrap_or(Value::String(line.clone()));
            if let Some(path) = event["payload"]["transcriptPath"].as_str() {
                transcripts.insert(PathBuf::from(path));
            }
            timeline.add(&format!("hook {launch}"), event);
        }
    }
    for file in transcripts.iter() {
        // The conversation's folder: `brain/<id>/.system_generated/logs/transcript_full.jsonl`.
        let conversation = file
            .ancestors()
            .nth(3)
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().chars().take(8).collect::<String>())
            .unwrap_or_default();
        for line in new_lines(file, seen.entry(file.clone()).or_insert(0)) {
            let row: Value = serde_json::from_str(&line).unwrap_or(Value::String(line.clone()));
            timeline.add(&format!("transcript {conversation}"), row);
        }
    }
}

impl Watch {
    /// Watches the rig whose ConsensFlow home is `home`.
    pub fn start(home: PathBuf, timeline: Timeline) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = thread::spawn(move || {
            let launches = home.join("integrations").join("agy");
            let mut seen = BTreeMap::new();
            let mut transcripts = BTreeSet::new();
            loop {
                let last = stopped.load(Ordering::SeqCst);
                look(&launches, &mut seen, &mut transcripts, &timeline);
                if last {
                    break;
                }
                thread::sleep(LOOK);
            }
        });
        Self {
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
