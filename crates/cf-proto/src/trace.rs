//! A line of the daemon's trace, which the daemon writes as JSON, one line
//! each: what happened at a window, a project deleted, an event the ledger
//! logged, or an error nobody caught. The engine says what happens at a window
//! and a deleted project as it happens; the ledger says each of its events; the
//! daemon says what it did not catch. The daemon writes them all.

use serde::ser::{Serialize, SerializeMap, Serializer};
use serde_json::Value;

use crate::ledger::DeletedProject;
use crate::panes::{HumanInput, PasteReport};

/// A line of the trace: when it happened, and what.
#[derive(Debug, Clone, PartialEq)]
pub struct TraceLine {
    /// As JavaScript's `toISOString` writes the time. A ledger event's line
    /// carries the event's own time, which wins over the moment it was
    /// traced (`{ at: now, ...entry }`).
    pub at: String,
    pub what: Traced,
}

/// What a line says.
#[derive(Debug, Clone, PartialEq)]
pub enum Traced {
    /// Something at a window, by its project and participant while the
    /// ledger still knows them.
    Window {
        project: Option<i64>,
        participant: Option<String>,
        event: WindowEvent,
    },
    /// A project deleted: the line names no project, its data says which
    /// one went.
    ProjectDeleted(DeletedProject),
    /// An event of a project's log, as the ledger logged it.
    Event {
        project: i64,
        kind: String,
        data: Value,
    },
    /// An error nobody caught (`daemon.error`): for Node an exception thrown
    /// or a rejection nobody handled, here a panic, said as
    /// `<what failed>: <its message>`. The line names no project.
    DaemonError { reason: String },
}

/// What happened at a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowEvent {
    /// `window.activity`: what the window does now, and why where it says.
    Activity {
        state: String,
        reason: Option<String>,
    },
    /// `window.kill_failed`: the pane host would not end it, in its words.
    KillFailed { error: Option<String> },
    /// `delivery.held`: a message waits for the window, and why; and what the pane host
    /// said of the human's input at that look, where the look read it (`typed`,
    /// `typedQuietMs`, `unsent`, `humanWrites`: the trace a hold for words nobody typed
    /// is read from, T-839).
    DeliveryHeld {
        message: i64,
        reason: String,
        input: Option<HumanInput>,
    },
    /// A native handover whose admission could not be established.
    DeliveryUncertain {
        message: i64,
        cause: crate::codex::DeliveryCause,
    },
    /// `delivery.enter_again`: Enter pressed once more for a paste.
    EnterAgain { message: i64 },
    /// `delivery.pasted`: how the paste went, as the pane host saw it (numbers and fixed words).
    Pasted { message: i64, paste: PasteReport },
    /// `delivery.unseen`: one look at the window once the record is late for a message handed
    /// over: what it printed since the paste and whether its box changed.
    Unseen {
        message: i64,
        printed_since: Option<u64>,
        output_quiet_ms: Option<u64>,
        screen_quiet_ms: Option<u64>,
        paste_quiet_ms: Option<u64>,
        box_changed: Option<bool>,
        box_shown: Option<bool>,
    },
}

impl WindowEvent {
    /// The line's `kind`.
    pub fn kind(&self) -> &'static str {
        match self {
            WindowEvent::Activity { .. } => "window.activity",
            WindowEvent::KillFailed { .. } => "window.kill_failed",
            WindowEvent::DeliveryHeld { .. } => "delivery.held",
            WindowEvent::DeliveryUncertain { .. } => "delivery.uncertain",
            WindowEvent::EnterAgain { .. } => "delivery.enter_again",
            WindowEvent::Pasted { .. } => "delivery.pasted",
            WindowEvent::Unseen { .. } => "delivery.unseen",
        }
    }
}

/// In the order JavaScript wrote the keys: `at`, `kind`, `project`,
/// `participant`, then what the event says; a ledger event's are `at`,
/// `project`, `kind`, `data`, as the ledger logs them.
impl Serialize for TraceLine {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut line = serializer.serialize_map(None)?;
        line.serialize_entry("at", &self.at)?;
        match &self.what {
            Traced::Event {
                project,
                kind,
                data,
            } => {
                line.serialize_entry("project", project)?;
                line.serialize_entry("kind", kind)?;
                line.serialize_entry("data", data)?;
            }
            Traced::DaemonError { reason } => {
                line.serialize_entry("kind", "daemon.error")?;
                line.serialize_entry("project", &None::<i64>)?;
                line.serialize_entry("reason", reason)?;
            }
            Traced::ProjectDeleted(deleted) => {
                line.serialize_entry("kind", "project.deleted")?;
                line.serialize_entry("project", &None::<i64>)?;
                line.serialize_entry("data", deleted)?;
            }
            Traced::Window {
                project,
                participant,
                event,
            } => {
                line.serialize_entry("kind", event.kind())?;
                line.serialize_entry("project", project)?;
                line.serialize_entry("participant", participant)?;
                match event {
                    WindowEvent::Activity { state, reason } => {
                        line.serialize_entry("state", state)?;
                        line.serialize_entry("reason", reason)?;
                    }
                    WindowEvent::KillFailed { error } => line.serialize_entry("error", error)?,
                    WindowEvent::DeliveryHeld {
                        message,
                        reason,
                        input,
                    } => {
                        line.serialize_entry("message", message)?;
                        line.serialize_entry("reason", reason)?;
                        if let Some(input) = input {
                            let writes: Vec<Value> = input
                                .writes
                                .iter()
                                .map(|write| {
                                    serde_json::json!({
                                        "agoMs": write.ago_ms,
                                        "length": write.length,
                                        "classes": write.classes,
                                    })
                                })
                                .collect();
                            line.serialize_entry("typed", &input.typed)?;
                            line.serialize_entry("typedQuietMs", &input.typed_quiet_ms)?;
                            line.serialize_entry("unsent", &input.unsent)?;
                            line.serialize_entry("humanWrites", &writes)?;
                        }
                    }
                    WindowEvent::DeliveryUncertain { message, cause } => {
                        line.serialize_entry("message", message)?;
                        line.serialize_entry("cause", cause)?;
                    }
                    WindowEvent::EnterAgain { message } => {
                        line.serialize_entry("message", message)?;
                    }
                    WindowEvent::Pasted { message, paste } => {
                        line.serialize_entry("message", message)?;
                        line.serialize_entry("paste", paste)?;
                    }
                    WindowEvent::Unseen {
                        message,
                        printed_since,
                        output_quiet_ms,
                        screen_quiet_ms,
                        paste_quiet_ms,
                        box_changed,
                        box_shown,
                    } => {
                        line.serialize_entry("message", message)?;
                        line.serialize_entry("printedSince", printed_since)?;
                        line.serialize_entry("outputQuietMs", output_quiet_ms)?;
                        line.serialize_entry("screenQuietMs", screen_quiet_ms)?;
                        line.serialize_entry("pasteQuietMs", paste_quiet_ms)?;
                        line.serialize_entry("boxChanged", box_changed)?;
                        line.serialize_entry("boxShown", box_shown)?;
                    }
                }
            }
        }
        line.end()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(line: &TraceLine) -> String {
        serde_json::to_string(line).unwrap_or_default()
    }

    fn at(project: Option<i64>, participant: Option<&str>, event: WindowEvent) -> TraceLine {
        TraceLine {
            at: "2026-09-19T12:00:00.000Z".to_owned(),
            what: Traced::Window {
                project,
                participant: participant.map(str::to_owned),
                event,
            },
        }
    }

    #[test]
    fn a_window_s_line_is_written_as_javascript_wrote_its_keys() {
        let activity = WindowEvent::Activity {
            state: "waiting".to_owned(),
            reason: Some("a question".to_owned()),
        };
        assert_eq!(
            written(&at(Some(1), Some("chief"), activity)),
            r#"{"at":"2026-09-19T12:00:00.000Z","kind":"window.activity","project":1,"participant":"chief","state":"waiting","reason":"a question"}"#
        );
        let killed = WindowEvent::KillFailed { error: None };
        assert_eq!(
            written(&at(None, None, killed)),
            r#"{"at":"2026-09-19T12:00:00.000Z","kind":"window.kill_failed","project":null,"participant":null,"error":null}"#
        );
        let held = WindowEvent::DeliveryHeld {
            message: 7,
            reason: "the window is not ready for a paste: a paste is on its way".to_owned(),
            input: None,
        };
        assert_eq!(
            written(&at(Some(2), Some("zeus"), held)),
            r#"{"at":"2026-09-19T12:00:00.000Z","kind":"delivery.held","project":2,"participant":"zeus","message":7,"reason":"the window is not ready for a paste: a paste is on its way"}"#
        );
        assert_eq!(
            written(&at(
                Some(2),
                Some("zeus"),
                WindowEvent::EnterAgain { message: 7 }
            )),
            r#"{"at":"2026-09-19T12:00:00.000Z","kind":"delivery.enter_again","project":2,"participant":"zeus","message":7}"#
        );
    }
    /// A held delivery's line carries what the pane host said of the human's input at that
    /// look, read field by field from its snapshot (T-883): a kind by its known name alone,
    /// and nothing else the snapshot held.
    #[test]
    fn a_held_deliverys_line_says_what_the_pane_host_said_of_the_humans_input() {
        let snapshot = serde_json::json!({
            "ok": true,
            "typed": 3,
            "typedQuietMs": 1200,
            "unsent": true,
            "outputQuietMs": 9,
            "bottom": ["> QZXJ"],
            "humanWrites": [
                { "agoMs": 1500, "length": 25, "classes": ["string"] },
                { "agoMs": 1200, "length": 4, "classes": ["text", "QZXJ"], "bytes": "QZXJ" },
            ],
        });
        let input = HumanInput::of(&snapshot);
        let held = WindowEvent::DeliveryHeld {
            message: 7,
            reason:
                "the window is not ready for a paste: you have typed in this window and not sent it"
                    .to_owned(),
            input,
        };
        assert_eq!(
            written(&at(Some(2), Some("chief"), held)),
            r#"{"at":"2026-09-19T12:00:00.000Z","kind":"delivery.held","project":2,"participant":"chief","message":7,"reason":"the window is not ready for a paste: you have typed in this window and not sent it","typed":3,"typedQuietMs":1200,"unsent":true,"humanWrites":[{"agoMs":1500,"length":25,"classes":["string"]},{"agoMs":1200,"length":4,"classes":["text"]}]}"#
        );
        assert_eq!(HumanInput::of(&serde_json::json!({ "ok": false })), None);
    }

    #[test]
    fn a_ledger_event_is_written_at_project_kind_data_with_its_own_time() {
        let line = TraceLine {
            at: "2026-09-19T12:00:00.123Z".to_owned(),
            what: Traced::Event {
                project: 4,
                kind: "task.created".to_owned(),
                data: serde_json::json!({ "number": 2, "to": "zeus", "title": "Caf\u{e9}" }),
            },
        };
        assert_eq!(
            written(&line),
            r#"{"at":"2026-09-19T12:00:00.123Z","project":4,"kind":"task.created","data":{"number":2,"to":"zeus","title":"Café"}}"#
        );
    }

    #[test]
    fn an_error_nobody_caught_is_a_daemon_error_of_no_project() {
        let line = TraceLine {
            at: "2026-09-19T12:00:00.000Z".to_owned(),
            what: Traced::DaemonError {
                reason: "a pass failed: it said \"no\"".to_owned(),
            },
        };
        assert_eq!(
            written(&line),
            r#"{"at":"2026-09-19T12:00:00.000Z","kind":"daemon.error","project":null,"reason":"a pass failed: it said \"no\""}"#
        );
    }

    #[test]
    fn a_deleted_project_s_line_names_no_project_and_carries_what_went() {
        let line = TraceLine {
            at: "2026-09-19T12:00:00.000Z".to_owned(),
            what: Traced::ProjectDeleted(DeletedProject {
                id: 3,
                name: "Parser".to_owned(),
                directory: "/work/parser".to_owned(),
                created_at: "2026-09-19T11:00:00.000Z".to_owned(),
                members: 1,
                sessions: 2,
                tasks: 4,
                messages: 9,
                copies: Vec::new(),
            }),
        };
        assert_eq!(
            written(&line),
            r#"{"at":"2026-09-19T12:00:00.000Z","kind":"project.deleted","project":null,"data":{"id":3,"name":"Parser","directory":"/work/parser","createdAt":"2026-09-19T11:00:00.000Z","members":1,"sessions":2,"tasks":4,"messages":9}}"#
        );
    }
}
