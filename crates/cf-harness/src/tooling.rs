//! What the live tests of `crates/cf-e2e` ask of
//! the harness code. They start the real harnesses themselves, in windows of the
//! pane host, and need what the daemon needs to open one the way the app does
//! and to read what comes of it, so they ask through the test binary
//! `harness-ask` (`live::ask` of `crates/cf-e2e` runs it), which has no logic of
//! its own: this module is the answers, one function per question.
//!
//! A question is a JSON object with an `op`, and its answer one JSON value:
//!
//! | `op` | the question | the answer |
//! |---|---|---|
//! | `records` | `kind`, `session`, `env`: what the harness's own record of the conversation says | `{reading, settled}`: the reading as [`records::answers`] writes it, and whether the window's turn is over, as the dispatcher reads it |
//! | `turn_cut` | `kind`, `session`, `env`: the record of a conversation whose window is closed, as the human's Resume reads it | `{cut, began, words}`: whether its turn was cut ([`Records::turn_cut`](crate::contract::Records::turn_cut)), null where the record cannot tell, and of a cut turn when the message that began it came and its words, where the record holds it |
//! | `start` | `agent` (`kind`, `model`, `effort`, `thinking`), `session`, `seed`: the harness's own window on a new conversation, or with `resume` true on the one `session` names | `{command, args, prompt?, env, dropEnv}`, or null for a kind with no window of its own |
//! | `window_text` | `text`: as a window can take it | the text |
//! | `console_text` | `text`: as Windows' console carries it to a window | the text |
//! | `claude_settings` | `env`, `launch`, `boardQuestions`, `cf`, `compaction` (tokens) where the window is a member's of a project that chose a size, and `advisorOff` and `suggestionOff` (flags, off when absent) where the launch is told to switch Claude Code's advisor tool and prompt suggestion off: the settings file of a Claude window, its hooks run by the `cf` at that path | `["--settings", file]`, the file written |
//! | `interrupt` | `kind`: the keys that interrupt a turn in the harness's window | `{presses, closeAfterMs}`: Escape that many times in a row and, where `closeAfterMs` is not null, once more that long after |
//! | `input` | `kind`: how the harness's windows take what they are handed | `{pasted, clear}`: whether it is pasted into the window's input box, and the keys that empty the box (null for a harness whose windows take it over a channel) |
//! | `silent_paste` | `kind`: how the harness's windows read a paste on this machine, as the engine declares it when it opens a window (`pane.open`'s `silentPaste`) | the adapter's declaration as the pane host takes it (`paceUsPerCharacter`, `drawnAfterMs`, `quietMs`, `mostMs`, `mostUsPerCharacter`), or null for a harness that reads a paste as it comes |
//! | `program` | `argv`, `env`: a program and its arguments to open a window on (the program's absolute path first) | the argv the pane host is asked to open: an npm shim (a `.cmd` on Windows) as the node and the script it runs, anything else as it is; an error for a script of another shape, or a shim that has no node |
//! | `newest_session` | `kind`, `workspace`, `since`, `env`: the newest top-level conversation a harness of that kind (Devin, Codex or Muse) opened in `workspace` at or after `since` (milliseconds), from its own store | the session's id, or null while there is none |
//! | `specmint` | `kind`, `variant`, `env`: where the harness has the Specmint variant installed for its user (the adapter's own look, in the places the harness reads), with a home that is the one `env` names | `{installed, skill}`: whether the harness has it, and the file of its `SKILL.md` (where ConsensFlow's own copy would be written, for a launch of a made-up id, where it has none) |
//! | `devin_launch` | `launch` (a lowercase uuid), `role`, `directory`, `resume`, `message`, `agent` (`model`, `effort`), `instructions` (the role's text), `cf` (the `cf` its session hook runs), `env`: a Devin window as the adapter prepares it for that role | `{command, args, env, dropEnv, session}` as `start` answers, the command being the program the adapter found: its `--config` (the owner's, with ConsensFlow's hooks) and the launch's files are written under the ConsensFlow home `env` names, and Devin is asked its version, as it is at every launch |
//! | `pi_launch` | `launch`, `role`, `directory`, `resume`, `message`, `agent` (`model`, `thinking`), `instructions`, `env`: a Pi window as the adapter prepares it for that role | `{command, args, env, dropEnv, session}` as `devin_launch` answers: its extension and role skill are written under the ConsensFlow home `env` names, and the `APPEND_SYSTEM.md` Pi would find by itself in `directory` or the agent folder is given before the role's text |
//! | `devin_ready` | `wire`: the wire log of a Devin window's launch | `{shown, mode, command}`: what the daemon's readiness reads of it (the conversation the window shows, the permission mode it is in) and the command the window is given before it is ready for work (`/bypass` where the wire says the normal mode), or null |
//! | `devin_took` | `env`, `session`, `pasted`, `atMs`: Devin's store, a window's conversation, the text the window was given as it was pasted and when | `{took, prompts}`: whether the TUI took that text, as the engine asks the window after a paste (a history row of the session, written since, that begins with it whole), and how many history rows the session has |
//! | `devin_readiness` | `wire`, `session`, `pane` (`id`, `generation`), `withinMs`, `everyMs`: a Devin window that is open, asked whether it is ready as the engine asks it, until it is ready or unfit or the time is up; the pane host it asks is the asker's, a request a line of the output and its answer a line of the input (`readiness`) | `{answers, ready}`: what the looks answered, in order (`ready`, `held: …`, `unfit: …`, one that came again in a row said once), and whether the last was ready |
//! | `devin_hooks` | `cf`, `member`: the hooks ConsensFlow adds to the owner's in a Devin launch (a member's, or the chief's), its session hook run by `cf` | `{event: [entry]}`: each event with the entries added, as the launch's config has them written |
//! | `devin_config` | `env`: the owner's own config of Devin, read as the adapter reads it for a launch, in the config folder `env` names | the config, an object: its comments and trailing commas left out, and an empty one where there is none |
//! | `trust` | `kind`, `screen` (a window's last lines), `directory` where asked, and `added_dirs` from the launch where relevant: what the engine reads there of the harness's trust question | `{key, prompt, grants, servers}`: the key it presses next toward a yes (`down`, `up`, `enter`), or null where the lines show no such question or the harness never asks one, whether they are the harness's prompt, and whether the question is the one of a trusted folder's grants or Claude's dialog of new servers of `.mcp.json`; with `directory`, `trusts` too: `{folder, inside, servers_above}`, what a yes trusts for a window opened in that project's folder, and the nearest folder above it whose `.mcp.json` Claude reads too |
//! | `muse_models` | `env`: the models Muse's host lists (`model/list` of one bounded `muse serve`, no model turn), as the daemon reads them | `{stale, models: [{id, label, efforts, defaultEffort, contributor, markedDefault}], default, warnings}`: whether the list is Muse's bundled one, each model with its efforts, the model a member is given where its agent names none (never a contributor model), and the warning of each contributor model |
//! | `muse_usage` | `env`: what `muse usage --json` says of the account (no model turn), as the daemon reads it | the quota as the engine is told it (`{state, ...}`), or null where it says nothing known |
//! | `input_box` | `kind`, `screen` (a window's last lines as drawn, the pane host's `bottom`): what the adapter reads of the window's input box there | `"empty"`, `"holds"`, or null where it reads no box |
//! | `codex_agent_types` | nothing: Codex's own agent types, whose sub-agents a Codex window starts from its own file with Codex's words for each (`cf_proto::codex::agent_types`), which the live sub-agent suite holds to the Codex the machine runs | `{codex, types: [{name, description}]}`: the Codex they are of, and each type with its words |
//! | `found` | `kind`, `env`: the program the harness's CLI is found as for that environment, by the product's own lookup (`detect::harness_path`), which starts, writes and asks nothing | `{"path": …}`, or null where it finds none |
//! | `models` | `kind`, `env`, `fetch`: the models the harness lists, read as the daemon reads them (no model turn), `fetch` being the human's Refresh | `{models, stale, how, default, warnings}`: each model as the home keeps it, whether the list is stale, how it was read, the model a harness is started on where nothing names one, and the warning of each contributor model by its `--model` |
//!
//! The last nine are the live tests' own: the program a window
//! opens on, which the daemon asks `cf_process::pane_argv` for, the
//! conversation a window of a harness that names its own opened, which only
//! its store says, the Specmint skill a chief's window is given, which the
//! live test of specs names the copy it was given by, the Devin window a
//! member is given, whole, which `start` leaves bare (no config, no hooks, no
//! first message), what the daemon's readiness makes of that window's
//! permission mode, read and then done, whether its TUI took a paste, as the
//! engine reads it after the paste, the owner's Devin config as a launch reads
//! it, which the live test of a compacted turn sets a threshold in, and the key
//! the engine presses into a
//! harness's question about trusting a window's folder, which the live test of
//! folder trust holds against the real harnesses' screens.

mod launch;
mod models;
mod muse;
mod readiness;
mod session;

use std::path::Path;

use cf_base::env::Env;
use cf_base::text::{console_text, window_text};
use cf_base::time::{Clock, SystemClock};
use cf_proto::agents::Harness;
use cf_proto::panes::ReadEmpty;
use cf_proto::specs::{Variant, DEFAULT_FOLDER};
use serde_json::{json, Value};

use crate::claude::install;
use crate::contract::{Agent, Input, Interrupt, LaunchId, Question, Records, Skill, TurnLeft};
use crate::launch::adapter;
use crate::records::{self, Options, Reading};
use crate::shared::input_box::{self, InputBox};
use crate::shared::record_state::record_state;
use crate::shared::{trust, window_args};
use crate::testing::{finished, Fakes};

/// The answer to `question`, or why it cannot be answered.
pub fn answer(question: &Value) -> Result<Value, String> {
    match text(question, "op")? {
        "records" => read_record(question),
        "turn_cut" => turn_cut(question),
        "start" => start(question),
        "window_text" => Ok(json!(window_text(text(question, "text")?))),
        "console_text" => Ok(json!(console_text(text(question, "text")?))),
        "claude_settings" => claude_settings(question),
        "interrupt" => interrupt(question),
        "input" => input(question),
        "silent_paste" => silent_paste(question),
        "program" => program(question),
        "newest_session" => newest_session(question),
        "specmint" => specmint(question),
        "devin_launch" => launch::devin_launch(question),
        "pi_launch" => launch::pi_launch(question),
        "devin_ready" => launch::devin_ready(question),
        "devin_took" => launch::devin_took(question),
        "muse_models" => muse::models(question),
        "muse_usage" => muse::usage(question),
        "devin_readiness" => readiness::devin_readiness(question),
        "devin_hooks" => launch::devin_hooks(question),
        "devin_config" => launch::devin_config(question),
        "trust" => trust(question),
        "input_box" => input_box(question),
        "unsent" => unsent(question),
        "codex_agent_types" => Ok(codex_agent_types()),
        "models" => models::models(question),
        "last_used" => models::last_used(question),
        "found" => found(question),
        other => Err(format!(
            "the question asks for {other}, which is none of records, turn_cut, start, window_text, console_text, claude_settings, interrupt, input, silent_paste, program, newest_session, specmint, devin_launch, pi_launch, devin_ready, devin_took, devin_readiness, devin_hooks, devin_config, trust, muse_models, muse_usage, input_box, unsent, codex_agent_types, models, last_used and found"
        )),
    }
}

/// `found`: the absolute path the harness `kind`'s CLI resolves to on the environment `env`, as
/// every start of it the product makes asks (`detect::harness_path`), or null. Nothing is started,
/// written or asked further: the live kit holds the run's own Pi to this answer (K4).
fn found(question: &Value) -> Result<Value, String> {
    let harness = harness(text(question, "kind")?)?;
    let env = env(question)?;
    Ok(match crate::detect::harness_path(harness, &env) {
        Some(path) => json!({ "path": path.to_string_lossy() }),
        None => Value::Null,
    })
}

/// A text field of `object`: how a question is read.
fn text<'a>(object: &'a Value, name: &str) -> Result<&'a str, String> {
    object
        .get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("the question names no {name}"))
}

/// A text field that may be none: absent, null or not text.
fn optional<'a>(object: &'a Value, name: &str) -> Option<&'a str> {
    object.get(name).and_then(Value::as_str)
}

/// The harness a kind (`claude-code`) names.
fn harness(kind: &str) -> Result<Harness, String> {
    Harness::from_kind(kind).ok_or_else(|| format!("no harness runs as {kind}"))
}

/// The environment the question carries, in `env`: its variables that are
/// text (a variable given null is one the caller removed).
fn env(question: &Value) -> Result<Env, String> {
    let variables = question
        .get("env")
        .and_then(Value::as_object)
        .ok_or("the question names no env")?;
    Ok(Env::from_vars(variables.iter().filter_map(
        |(name, value)| value.as_str().map(|value| (name.as_str(), value)),
    )))
}

/// Whether the window's last lines show the harness's question about trusting its
/// folder, as the engine reads them, and the key it presses next toward a yes: null
/// where they show none, the harness never asks one, or its choice cannot be placed;
/// whether it is the question of a trusted folder's grants, whether it is the
/// dialog of new servers of `.mcp.json`, and whether it names the question's choices
/// (`names`): a prompt that does is read as the engine reads it, below a conversation
/// that quoted the question, and its yes is not banked.
fn trust(question: &Value) -> Result<Value, String> {
    let screen: Vec<String> = question
        .get("screen")
        .and_then(Value::as_array)
        .ok_or("the question names no screen")?
        .iter()
        .filter_map(|line| line.as_str().map(str::to_owned))
        .collect();
    let (key, prompt, names) = match harness(text(question, "kind")?)? {
        Harness::Claude if crate::claude::trust::names_added_choices(&screen) => {
            let added: Vec<String> = question
                .get("added_dirs")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
            (
                crate::claude::trust::added(&screen, &added),
                crate::claude::trust::shows_prompt(&screen),
                crate::claude::trust::names_choices(&screen),
            )
        }
        Harness::Claude => (
            crate::claude::trust::toward_trust(&screen),
            crate::claude::trust::shows_prompt(&screen),
            crate::claude::trust::names_choices(&screen),
        ),
        Harness::Codex | Harness::Pi | Harness::Devin | Harness::Muse | Harness::Agy => {
            (None, false, false)
        }
    };
    let pressed = match key {
        Some(
            Question::Toward(key)
            | Question::Added(Some(key))
            | Question::Grants(Some(key))
            | Question::Servers(Some(key)),
        ) => Some(match key {
            trust::ENTER => "enter",
            trust::UP => "up",
            _ => "down",
        }),
        Some(
            Question::Unplaced
            | Question::Added(None)
            | Question::Grants(None)
            | Question::Servers(None),
        )
        | None => None,
    };
    let mut answer =
        json!({ "asks": key.is_some(), "key": pressed, "prompt": prompt, "names": names });
    answer["grants"] = json!(matches!(key, Some(Question::Grants(_))));
    answer["servers"] = json!(matches!(key, Some(Question::Servers(_))));
    // What a yes trusts, for a window opened in a project's folder `directory`, and the
    // folder above it whose servers Claude Code asks of as well.
    if let Some(directory) = optional(question, "directory") {
        let trust::Trusts {
            folder,
            inside,
            servers_above,
        } = trust::trusts(directory);
        answer["trusts"] =
            json!({ "folder": folder, "inside": inside, "servers_above": servers_above });
    }
    Ok(answer)
}

/// What the adapter reads of a window's input box in `screen` (its last lines as
/// drawn): `empty`, `holds`, or null where it reads none.
fn input_box(question: &Value) -> Result<Value, String> {
    let screen: Vec<String> = question
        .get("screen")
        .and_then(Value::as_array)
        .ok_or("the question names no screen")?
        .iter()
        .filter_map(|line| line.as_str().map(str::to_owned))
        .collect();
    Ok(
        match input_box::read(
            harness(text(question, "kind")?)?,
            &screen,
            input_box::Cursor::of(question.get("cursor")),
        ) {
            Some(InputBox::Empty) => json!("empty"),
            Some(InputBox::Holds) => json!("holds"),
            None => Value::Null,
        },
    )
}

/// What a window whose pane host counts the human's keys as left unsent is licensed by the
/// look `snapshot` is (with its `bottom`, `cursor`, `seen` and `unsentAt`): what a paste told
/// the box read empty says (`{"readEmpty": {"typed": n, "by": "erased" | "elsewhere"}, "at":
/// seen}`), `"held"` where the look reads it holding anything, the keys are too young or no
/// evidence shows where they went, or `"nolook"`
/// where the snapshot is no look ([`crate::licence_paste`]).
fn unsent(question: &Value) -> Result<Value, String> {
    let snapshot = question
        .get("snapshot")
        .ok_or("the question names no snapshot")?;
    let harness = harness(text(question, "kind")?)?;
    let Ok(look) = crate::Look::of(snapshot) else {
        return Ok(json!("nolook"));
    };
    Ok(
        match crate::licence_paste(&look, harness, crate::BoxState::default(), None) {
            crate::PasteLicence::Go {
                at,
                read_empty: Some(by),
                ..
            } => json!({ "readEmpty": ReadEmpty { typed: at.typed, by }, "at": at.seen }),
            crate::PasteLicence::Go { .. } => json!({ "readEmpty": null }),
            crate::PasteLicence::Wait(_) => json!("held"),
        },
    )
}

/// What the harness's own record of a conversation says, read whole once.
fn read_record(question: &Value) -> Result<Value, String> {
    let reading = records::answers(
        harness(text(question, "kind")?)?,
        text(question, "session")?,
        &env(question)?,
        &Options::default(),
        &records::machine_zone(),
        SystemClock.now_ms(),
    );
    let settled = record_state(reading.clone()).settled;
    // Which of the adapter's three states the read came to: a reader that takes a failure for
    // an empty record reads a conversation as having said nothing (T-1997 finding 7).
    let read = match &*reading {
        Reading::Known(_) => "held",
        Reading::Missing(_) => "absent",
        Reading::Unknown(_) => "failed",
    };
    Ok(json!({ "reading": &*reading, "settled": settled, "read": read }))
}

/// Whether the turn of the conversation the question names was cut, as the human's
/// Resume reads its record with no window open.
fn turn_cut(question: &Value) -> Result<Value, String> {
    let records = Fakes::new(&env(question)?).records;
    let left = finished(records.turn_cut(
        harness(text(question, "kind")?)?,
        text(question, "session")?,
    ));
    Ok(match left {
        None => json!({ "cut": null }),
        Some(TurnLeft::AtRest) => json!({ "cut": false }),
        Some(TurnLeft::Cut(opening)) => json!({
            "cut": true,
            "began": opening.as_ref().and_then(|opening| opening.at.clone()),
            "delivery": opening.and_then(|opening| opening.delivery),
        }),
    })
}

/// The harness's own window on a new conversation, or, when the question says
/// `resume`, on the one `session` names, which the harness already keeps.
fn start(question: &Value) -> Result<Value, String> {
    let agent = question.get("agent").ok_or("the question names no agent")?;
    let fields = Agent {
        model: optional(agent, "model"),
        effort: optional(agent, "effort"),
        thinking: optional(agent, "thinking"),
        designer: false,
    };
    let resumed = question.get("resume").and_then(Value::as_bool) == Some(true);
    let invocation = harness(text(agent, "kind")?).ok().and_then(|harness| {
        let open = if resumed {
            window_args::resume
        } else {
            window_args::start
        };
        open(
            harness,
            fields,
            optional(question, "session"),
            optional(question, "seed"),
        )
    });
    Ok(invocation.map_or(Value::Null, |invocation| invocation.written()))
}

/// The settings file of a Claude window, written under the home `env` names, its hooks run by
/// the bundle's `cf` the question names (`cf`, a path).
fn claude_settings(question: &Value) -> Result<Value, String> {
    let launch = LaunchId::new(text(question, "launch")?)
        .ok_or("the question's launch is not a launch id (a lowercase uuid)")?;
    let board_questions = question
        .get("boardQuestions")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let compaction = question
        .get("compaction")
        .and_then(Value::as_u64)
        .map(|size| u32::try_from(size).map_err(|_| format!("the compaction {size} is too large")))
        .transpose()?;
    let advisor_off = question
        .get("advisorOff")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let suggestion_off = question
        .get("suggestionOff")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let cf = launch::bundle_of(Path::new(text(question, "cf")?)).pane_cf;
    Ok(json!(install::settings(
        &env(question)?,
        &launch,
        board_questions,
        compaction,
        advisor_off,
        suggestion_off,
        &cf,
        // A question that names no folder gets the file Node wrote: no folder is denied.
        question.get("directory").and_then(Value::as_str),
        None,
    )?))
}

/// The argv a window opens on, for the program and arguments the question
/// gives, as the daemon opens a harness's window (`cf_process::pane_argv`).
fn program(question: &Value) -> Result<Value, String> {
    let words = question
        .get("argv")
        .and_then(Value::as_array)
        .ok_or("the question names no argv")?;
    let argv: Vec<String> = words
        .iter()
        .map(|word| {
            word.as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("a word of the argv is not text: {word}"))
        })
        .collect::<Result<_, _>>()?;
    Ok(json!(cf_process::pane_argv(&argv, &env(question)?)?))
}

/// The newest conversation of a harness that names its own in its store, in a
/// folder, since a time.
fn newest_session(question: &Value) -> Result<Value, String> {
    let kind = text(question, "kind")?;
    let since = question
        .get("since")
        .and_then(Value::as_i64)
        .ok_or("the question names no since, in milliseconds")?;
    let found = session::newest(
        harness(kind)?,
        kind,
        text(question, "workspace")?,
        since,
        &env(question)?,
    )?;
    Ok(found.map_or(Value::Null, Value::from))
}

/// Where the harness has the Specmint variant installed for its user: the
/// adapter's own answer (`Adapter::specmint`) with the home `env` names, which
/// is the one the daemon would ask it in, for a project that keeps its specs in the
/// question's `folder` (`.specs` where it names none). Where the harness has none, or
/// the folder is another than the one an installed copy names, the answer is where
/// ConsensFlow's own copy is kept for it, which is the same for every launch.
fn specmint(question: &Value) -> Result<Value, String> {
    let variant = Variant::from_name(text(question, "variant")?)
        .ok_or("the question's variant is none of core, core-html, tdd and tdd-html")?;
    let folder = optional(question, "folder").unwrap_or(DEFAULT_FOLDER);
    let env = env(question)?;
    let services = Fakes::new(&env).services(&env, Path::new(""));
    let skill = adapter(harness(text(question, "kind")?)?, &services).specmint(variant, folder)?;
    Ok(json!({
        "installed": matches!(skill, Skill::Global(_)),
        "skill": skill.path(),
    }))
}

/// The keys that interrupt a turn in the harness's window, as its adapter
/// says them: what the adapter is built with does not matter to them.
fn interrupt(question: &Value) -> Result<Value, String> {
    let env = Env::from_vars::<&str, &str>([]);
    let services = Fakes::new(&env).services(&env, Path::new(""));
    let Interrupt {
        presses,
        close_after,
    } = adapter(harness(text(question, "kind")?)?, &services).interrupt();
    Ok(json!({
        "presses": presses,
        "closeAfterMs": close_after.and_then(|after| u64::try_from(after.as_millis()).ok()),
    }))
}

/// How the harness's windows take what they are handed, as its adapter says it.
fn input(question: &Value) -> Result<Value, String> {
    let env = Env::from_vars::<&str, &str>([]);
    let services = Fakes::new(&env).services(&env, Path::new(""));
    Ok(
        match adapter(harness(text(question, "kind")?)?, &services).input() {
            Input::Channel => json!({ "pasted": false, "clear": null }),
            Input::Pasted { clear } => json!({ "pasted": true, "clear": clear }),
        },
    )
}

/// How the harness's windows read a paste on this machine, as its adapter declares it to the
/// pane host (`silent_paste`): what the engine opens a window with, so that a window the live
/// tests open themselves has its pastes held for the Enter as the app's are.
fn silent_paste(question: &Value) -> Result<Value, String> {
    let env = Env::from_vars::<&str, &str>([]);
    let services = Fakes::new(&env).services(&env, Path::new(""));
    let declared = adapter(harness(text(question, "kind")?)?, &services).silent_paste();
    serde_json::to_value(declared).map_err(|failed| failed.to_string())
}

/// Codex's own agent types as a window's supervisor defines them again for its sub-agents.
fn codex_agent_types() -> Value {
    use cf_proto::codex::agent_types::{AGENT_TYPES, AGENT_TYPES_OF};
    json!({
        "codex": AGENT_TYPES_OF,
        "types": AGENT_TYPES
            .iter()
            .map(|kind| json!({ "name": kind.name, "description": kind.description }))
            .collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests;
