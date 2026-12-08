//! A stand-in for the `agy` CLI in the integration tests (T-1861). It speaks agy 1.5.13's launch
//! arguments (`--add-dir`, `--model`, `--conversation`, the permission flag), keeps its
//! conversation as agy does (`$HOME/.gemini/antigravity-cli/brain/<id>/.system_generated/logs/
//! transcript_full.jsonl`, a line a step: `USER_INPUT`, `PLANNER_RESPONSE`, `GENERIC`,
//! `ERROR_MESSAGE`), runs the hooks of the `.agents/hooks.json` of each folder it was given with the
//! payload on their input (`SessionStart` at the first message, `PreInvocation`, `PostInvocation`,
//! `Stop`), and draws what the daemon reads off its screen: its footer, `? for shortcuts` at rest
//! and `esc to cancel` at work, and its folder trust dialog (`FAKE_AGY_TRUST=1`). It reads its
//! terminal raw: a bracketed paste followed by Enter is one message, Control-U empties its box, and
//! Escape alone stops a turn at work (`ERROR_MESSAGE` "The stream was interrupted"). It draws a
//! paste in its box as the paste ends, as agy does (the pane host's echo of it, T-2649).
//! `FAKE_AGY_DEAF_AFTER_STOP_MS` is agy busy after its turn's `Stop` (the field's m-22710): for that
//! long it drops what it is given and draws nothing of it, and an Enter only draws its box again.
//! Each bracketed paste it is given is written, a line of JSON a paste, to
//! `$HOME/.gemini/antigravity-cli/fake-pastes.jsonl` (a test counts the pastes of a message).
//!
//! With `AGY_LLM_GATEWAY_URL` set it asks that endpoint instead, as agy does in gateway mode
//! (`gateway.rs`): the answer, the tool call and the failure are the endpoint's.
//!
//! Its working folder is agy's (seen on 1.5.25, T-2585): a conversation saves its workspace
//! folders sorted by address when it is made (`workspaces.json` beside its transcript, the
//! stand-in's own), and works in the first of them for life; a resume keeps the saved list and
//! adds its own folders after it. A command whose working folder is gone fails as agy's does
//! (`Command failed to run: <folder>: no such directory`), and the hooks' `cwd` names it.
//!
//! It has no conversation before its first message, which makes one (`SessionStart` carries the
//! message); a resumed one has no hook event before its first message, whose `PreInvocation` is
//! its first. An id on `--conversation` it keeps no transcript of opens another conversation at
//! the first message, as agy 1.5.25's interactive window does (`Conversation <id> not found,
//! ignoring --conversation flag`). What is typed before its box is drawn is dropped. A launch
//! with a prompt (`-i`) fails: ConsensFlow opens agy on none (T-2606).
//!
//! What it answers: the word a message asks for (`exactly the word: X`, `exactly one line: X`,
//! `exactly: X`), else `ok`. `SLEEP <seconds>` in a message makes the turn last that long, and
//! `RUN: <command>` runs the command in its shell, as agy's `run_command` tool, and answers its
//! output.

// A stand-in is a program of its own: its clock, its environment and the shell its hooks run in
// are its own, as a real agy's are.
#![allow(clippy::disallowed_methods)]

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use cf_e2e::door::spawn::Window;
use cf_e2e::process::Run;
use serde_json::{json, Value};

#[path = "fake_agy/gateway.rs"]
mod gateway;
#[path = "fake_agent/terminal.rs"]
#[allow(dead_code)]
mod terminal;

const REST: &str = "? for shortcuts";
const WORK: &str = "esc to cancel";

/// A command line as agy runs it: by `/bin/sh -c` where it is Unix, and on Windows by
/// `cmd /s /c "<line>"` (no `/d`), which is how agy 1.5.21 runs a hook there (read from its
/// binary, T-2524); its own `run_command` tool is PowerShell's there, and cmd.exe is what the stand-in's
/// words need of it.
fn shell(command: &str) -> Run {
    #[cfg(windows)]
    {
        Run::new("cmd.exe")
            .args(["/s", "/c"])
            .raw_arg(format!("\"{command}\""))
    }
    #[cfg(not(windows))]
    Run::shell_line(command)
}

struct Agy {
    home: PathBuf,
    cwd: PathBuf,
    folders: Vec<PathBuf>,
    model: String,
    conversation: Option<String>,
    steps: usize,
    last: String,
    /// Whether the input box is not drawn yet.
    hidden: bool,
}

fn now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    format!("1970-01-01T00:00:{:02}Z", secs % 60)
}

impl Agy {
    fn new_conversation(&mut self) -> String {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let id = format!(
            "{:08x}-0000-4000-8000-{:012x}",
            std::process::id(),
            nanos & 0xffff_ffff_ffff
        );
        self.conversation = Some(id.clone());
        id
    }

    /// The file a conversation keeps its saved workspace folders in.
    fn saved_folders(&self) -> Option<PathBuf> {
        let id = self.conversation.as_ref()?;
        Some(
            self.home
                .join(".gemini/antigravity-cli/brain")
                .join(id)
                .join("workspaces.json"),
        )
    }

    /// A new conversation saves its folders sorted by address, and works in the first.
    fn save_folders(&mut self) {
        let mut sorted: Vec<String> = self
            .folders
            .iter()
            .map(|folder| folder.to_string_lossy().into_owned())
            .collect();
        sorted.sort();
        sorted.dedup();
        if let Some(first) = sorted.first() {
            self.cwd = PathBuf::from(first);
        }
        if let Some(file) = self.saved_folders() {
            let _ = cf_e2e::door::make_dir(file.parent().unwrap_or(Path::new(".")));
            let _ = cf_e2e::door::write(file, json!(sorted).to_string());
        }
    }

    /// A resumed conversation works in the first of the folders it saved when it was made.
    fn resume_folders(&mut self) {
        let saved = self
            .saved_folders()
            .and_then(|file| fs::read_to_string(file).ok())
            .and_then(|text| serde_json::from_str::<Vec<String>>(&text).ok())
            .unwrap_or_default();
        if let Some(first) = saved.first() {
            self.cwd = PathBuf::from(first);
        }
    }

    fn transcript(&self) -> Option<PathBuf> {
        let id = self.conversation.as_ref()?;
        Some(
            self.home
                .join(".gemini/antigravity-cli/brain")
                .join(id)
                .join(".system_generated/logs/transcript_full.jsonl"),
        )
    }

    fn step(&mut self, kind: &str, source: &str, extra: Value) {
        let Some(file) = self.transcript() else {
            return;
        };
        let _ = cf_e2e::door::make_dir(file.parent().unwrap_or(Path::new(".")));
        let mut step = json!({
            "step_index": self.steps, "source": source, "type": kind, "status": "DONE",
            "created_at": now(),
        });
        if let (Some(into), Some(from)) = (step.as_object_mut(), extra.as_object()) {
            into.extend(from.clone());
        }
        self.steps += 1;
        if let Ok(mut out) = cf_e2e::door::append(&file) {
            let _ = writeln!(out, "{step}");
        }
    }

    /// Runs the hooks of every folder for `event`, as agy does, with the payload on their input.
    fn hook(&self, event: &str, extra: Value) {
        let mut payload = json!({
            "hookEventName": event,
            "conversationId": self.conversation,
            "transcriptPath": self.transcript().map(|file| file.to_string_lossy().into_owned()),
            "cwd": self.cwd.to_string_lossy(),
            "lastUserInput": self.last,
            "modelName": self.model,
        });
        if let (Some(into), Some(from)) = (payload.as_object_mut(), extra.as_object()) {
            into.extend(from.clone());
        }
        for folder in &self.folders {
            let Ok(text) = fs::read_to_string(folder.join(".agents/hooks.json")) else {
                continue;
            };
            let Ok(groups) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            for group in groups
                .as_object()
                .into_iter()
                .flat_map(|groups| groups.values())
            {
                for handler in group[event].as_array().into_iter().flatten() {
                    let Some(command) = handler["command"].as_str() else {
                        continue;
                    };
                    let _ = shell(command)
                        .as_this_window(Window::this())
                        .input(payload.to_string())
                        .run();
                }
            }
        }
    }

    /// Runs `command` as agy's `run_command` tool, with its two rows: what it printed.
    fn run_command(&mut self, command: &str) -> String {
        self.step("PLANNER_RESPONSE", "MODEL", json!({ "tool_calls": [{ "name": "run_command", "args": { "CommandLine": command } }], "content": "" }));
        let output = if self.cwd.is_dir() {
            let ran = shell(command)
                .as_this_window(Window::this())
                .cwd(&self.cwd)
                .run();
            ran.map(|ran| ran.stdout).unwrap_or_default()
        } else {
            format!(
                "Command failed to run: {}: no such directory",
                self.cwd.display()
            )
        };
        self.step("GENERIC", "MODEL", json!({ "content": output }));
        output
    }

    /// What agy's hooks are told as a turn ends: `error` where it ends on one.
    fn stop(&self, error: &str) {
        self.hook(
            "PostInvocation",
            json!({ "invocationNum": 0, "initialNumSteps": self.steps }),
        );
        let reason = if error.is_empty() {
            "NO_TOOL_CALL"
        } else {
            "ERROR"
        };
        self.hook("Stop", json!({ "terminationReason": reason, "fullyIdle": true, "error": error, "continuationActive": false }));
    }

    fn draw(&self, footer: &str, above: &str) {
        self.draw_box(footer, above, "");
    }

    /// The screen with `typed` in its box: its first line, as agy draws a long paste.
    fn draw_box(&self, footer: &str, above: &str, typed: &str) {
        if self.hidden {
            return;
        }
        let rule = "─".repeat(100);
        let typed = typed.lines().next().unwrap_or("");
        let boxed = if typed.is_empty() {
            ">".to_owned()
        } else {
            format!("> {typed}")
        };
        let mut out = std::io::stdout();
        let _ = write!(
            out,
            "\x1b[2J\x1b[H{above}\r\n{rule}\r\n{boxed}\r\n{rule}\r\n{footer}auto · {}\r\n",
            self.model
        );
        let _ = out.flush();
    }
}

/// The word a message asks to be answered with.
fn answer_to(text: &str) -> String {
    for key in ["exactly the word:", "exactly one line:", "exactly:"] {
        if let Some(at) = text.find(key) {
            let word = text[at + key.len()..].lines().next().unwrap_or("").trim();
            if !word.is_empty() {
                return word.to_owned();
            }
        }
    }
    "ok".to_owned()
}

/// The folder agy keeps its home in: its profile on Windows (agy ignores `HOME` there, seen on
/// zeewin2, T-2523), `HOME` elsewhere.
fn home() -> PathBuf {
    let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    PathBuf::from(std::env::var_os(name).unwrap_or_default())
}

/// Whether this stand-in asks for a login as agy does: a file `<program>.needs-login` beside it
/// says so, and then `models` lists models only where the home holds the login file (and says
/// "Please sign in to view available models" otherwise), as the real one. Without the file it
/// lists them always, as the rig's cases expect.
fn needs_login() -> bool {
    std::env::current_exe().is_ok_and(|exe| {
        let mut marker = exe.into_os_string();
        marker.push(".needs-login");
        Path::new(&marker).exists()
    })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--version") {
        let _ = writeln!(std::io::stdout(), "1.5.13");
        return;
    }
    if args.first().map(String::as_str) == Some("models") {
        let mut out = std::io::stdout();
        if needs_login()
            && !home()
                .join(".gemini/antigravity-cli/antigravity-oauth-token")
                .exists()
        {
            let _ = writeln!(out, "Please sign in to view available models");
            return;
        }
        let _ = writeln!(
            out,
            "gemini-3.8-flash-medium\tGemini 3.8 Flash (Medium)\ngpt-oss-120b-medium\tGPT-OSS 120B (Medium)"
        );
        // A member the rig seats on the stand-in's model is named by its agent.
        if let Some(home) = std::env::var_os("CONSENSFLOW_HOME") {
            for model in cf_e2e::stand_in_lists::listed("agy", Path::new(&home)) {
                let _ = writeln!(out, "{}\t{}", model.id, model.id);
            }
        }
        return;
    }
    let mut agy = Agy {
        home: home(),
        cwd: std::env::current_dir().unwrap_or_default(),
        folders: Vec::new(),
        model: "GPT-OSS 120B (Medium)".to_owned(),
        conversation: None,
        steps: 0,
        last: String::new(),
        hidden: false,
    };
    let mut at = 0;
    while at < args.len() {
        let value = args.get(at + 1).cloned();
        match (args[at].as_str(), value) {
            ("--add-dir", Some(folder)) => {
                agy.folders.push(PathBuf::from(folder));
                at += 1;
            }
            ("--model", Some(model)) => {
                agy.model = model;
                at += 1;
            }
            ("--conversation", Some(id)) => {
                agy.conversation = Some(id);
                at += 1;
            }
            ("-i", _) => {
                let _ = writeln!(
                    std::io::stderr(),
                    "the stand-in agy was opened on a prompt (-i): ConsensFlow opens it on none"
                );
                std::process::exit(2);
            }
            _ => {}
        }
        at += 1;
    }
    agy.folders.push(agy.cwd.clone());
    // An id whose transcript it does not keep is ignored: the first message opens another.
    if agy.transcript().is_some_and(|file| !file.is_file()) {
        let _ = write!(
            std::io::stdout(),
            "Conversation {} not found, ignoring --conversation flag\r\n",
            agy.conversation.take().unwrap_or_default()
        );
    }
    if agy.conversation.is_some() {
        // A conversation resumed has its steps and its working folder already.
        if let Some(file) = agy.transcript() {
            agy.steps = fs::read_to_string(file).map_or(0, |text| text.lines().count());
        }
        agy.resume_folders();
    }
    terminal::raw_mode();

    if std::env::var("FAKE_AGY_TRUST").as_deref() == Ok("1") {
        let _ = write!(
            std::io::stdout(),
            "\x1b[2J\x1b[HAccessing workspace:\r\n\r\n{}\r\n\r\nDo you trust the contents of this project?\r\n\r\n> Yes, I trust this folder\r\n  No, exit\r\n\r\n  ↑/↓ Navigate · enter Confirm\r\n",
            agy.cwd.display()
        );
        let _ = std::io::stdout().flush();
        let mut byte = [0_u8; 1];
        while std::io::stdin().read(&mut byte).is_ok_and(|read| read == 1) {
            if byte[0] == b'\r' {
                break;
            }
        }
    }
    // On a first start in a folder agy 1.5.20 draws its box a while after the answered trust
    // dialog, and drops what comes before it (T-2495): `FAKE_AGY_LATE_BOX_MS` is that while.
    let late = std::env::var("FAKE_AGY_LATE_BOX_MS")
        .ok()
        .and_then(|ms| ms.parse::<u64>().ok());
    agy.hidden = late.is_some();
    agy.draw(REST, "");

    // `FAKE_AGY_STALL_FIRST_INPUT_MS` is a window stopped as the first of its input comes (a
    // SIGSTOP of agy, T-2591): it reads nothing and draws nothing for that long, then reads on, and
    // the rest of what was written waits in the terminal.
    let stall = std::env::var("FAKE_AGY_STALL_FIRST_INPUT_MS")
        .ok()
        .and_then(|ms| ms.parse::<u64>().ok());
    // `FAKE_AGY_STALL_PASTE_MS` is agy busy as its first paste begins (T-2649): its terminal is read
    // on, so nothing written to it waits, but nothing is drawn or done with it for that long.
    let mut stall_paste = std::env::var("FAKE_AGY_STALL_PASTE_MS")
        .ok()
        .and_then(|ms| ms.parse::<u64>().ok());
    let (keys, input) = mpsc::channel::<u8>();
    thread::spawn(move || {
        let mut byte = [0_u8; 1];
        let mut stall = stall;
        while std::io::stdin().read(&mut byte).is_ok_and(|read| read == 1) {
            if let Some(ms) = stall.take() {
                thread::sleep(Duration::from_millis(ms));
            }
            if keys.send(byte[0]).is_err() {
                break;
            }
        }
    });
    if let Some(ms) = late {
        thread::sleep(Duration::from_millis(ms));
        while input.try_recv().is_ok() {}
        agy.hidden = false;
        agy.draw(REST, "");
    }
    let deaf_ms = std::env::var("FAKE_AGY_DEAF_AFTER_STOP_MS")
        .ok()
        .and_then(|ms| ms.parse::<u64>().ok());
    let mut deaf_until: Option<Instant> = None;
    let mut text = Vec::<u8>::new();
    let mut pasting = false;
    let mut paste_from = 0;
    while let Ok(byte) = input.recv() {
        if deaf_until.is_some_and(|until| Instant::now() < until) {
            if byte == b'\r' {
                agy.draw(REST, "");
            }
            continue;
        }
        match byte {
            0x1b => {
                // A control sequence (`ESC [ … final`), or a lone Escape, which at rest does nothing.
                if input.recv_timeout(Duration::from_millis(40)) == Ok(b'[') {
                    let mut sequence = Vec::new();
                    while let Ok(next) = input.recv_timeout(Duration::from_millis(40)) {
                        sequence.push(next);
                        if (0x40..=0x7e).contains(&next) {
                            break;
                        }
                    }
                    match sequence.as_slice() {
                        b"200~" => {
                            pasting = true;
                            paste_from = text.len();
                            if let Some(ms) = stall_paste.take() {
                                thread::sleep(Duration::from_millis(ms));
                            }
                        }
                        b"201~" => {
                            pasting = false;
                            note_paste(&text[paste_from.min(text.len())..]);
                            agy.draw_box(REST, "", &String::from_utf8_lossy(&text));
                        }
                        _ => {}
                    }
                }
            }
            b'\r' | b'\n' if !pasting => {
                let said = String::from_utf8_lossy(&text).into_owned();
                text.clear();
                if !said.trim().is_empty() {
                    turn(&mut agy, said.trim(), &input);
                    deaf_until = deaf_ms.map(|ms| Instant::now() + Duration::from_millis(ms));
                }
            }
            0x15 => text.clear(),
            0x03 => {}
            other => text.push(other),
        }
    }
}

/// Writes down a paste the stand-in was given (`fake-pastes.jsonl`).
fn note_paste(body: &[u8]) {
    let path = home().join(".gemini/antigravity-cli/fake-pastes.jsonl");
    let _ = cf_e2e::door::make_dir(path.parent().unwrap_or(Path::new(".")));
    if let Ok(mut file) = cf_e2e::door::append(&path) {
        let line = json!({ "paste": String::from_utf8_lossy(body) });
        let _ = writeln!(file, "{line}");
    }
}

/// One turn of the conversation on `said`.
fn turn(agy: &mut Agy, said: &str, input: &mpsc::Receiver<u8>) {
    let first = agy.conversation.is_none() || agy.steps == 0;
    if agy.conversation.is_none() {
        agy.new_conversation();
        agy.save_folders();
    }
    agy.last = said.to_owned();
    agy.step("USER_INPUT", "USER_EXPLICIT", json!({ "content": format!("<USER_REQUEST>\n{said}\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nstand-in\n</ADDITIONAL_METADATA>") }));
    if first {
        agy.hook("SessionStart", json!({}));
    }
    agy.hook(
        "PreInvocation",
        json!({ "invocationNum": 0, "initialNumSteps": agy.steps }),
    );
    agy.draw(WORK, "⣷  Generating...");
    if let Some(url) = std::env::var_os("AGY_LLM_GATEWAY_URL") {
        gateway::turn(agy, &url.to_string_lossy(), said);
        return;
    }
    let mut answer = answer_to(said);
    if let Some(at) = said.find("RUN:") {
        let command = said[at + 4..]
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .to_owned();
        answer = agy.run_command(&command).trim().to_owned();
    }
    let seconds = said
        .split("SLEEP ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|word| word.parse::<u64>().ok())
        .unwrap_or(0);
    let until = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < until {
        if input.recv_timeout(Duration::from_millis(100)) == Ok(0x1b) {
            agy.step("ERROR_MESSAGE", "SYSTEM", json!({ "error": "The stream was interrupted. Please continue the task you were working on.", "content": "Error: The stream was interrupted. Please continue the task you were working on." }));
            agy.draw(REST, "");
            return;
        }
    }
    agy.step(
        "PLANNER_RESPONSE",
        "MODEL",
        json!({ "content": answer, "model": agy.model }),
    );
    agy.stop("");
    agy.draw(REST, &format!("  {answer}"));
}
