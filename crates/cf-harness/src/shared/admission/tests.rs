//! The admissions of `tests/goldens/launch/tables.json`, each as Node's
//! `admission` read the answer.

use std::fs;
use std::path::Path;

use serde_json::{json, Value};

use super::*;

/// An outcome as Node wrote it.
fn written(admission: &Admission) -> Value {
    match admission {
        Admission::Admitted { queued: false, .. } => json!({ "admitted": true }),
        Admission::Admitted { queued: true, .. } => json!({ "admitted": true, "queued": true }),
        Admission::Refused { reason } => json!({ "admitted": false, "reason": reason }),
        Admission::Busy { reason } => json!({ "admitted": false, "busy": true, "reason": reason }),
        Admission::LookAgain { reason } => {
            json!({ "admitted": false, "lookAgain": true, "reason": reason })
        }
        Admission::Uncertain { reason, .. } => json!({ "admitted": null, "reason": reason }),
        Admission::Unentered { reason, .. } => {
            json!({ "admitted": true, "unentered": true, "reason": reason })
        }
    }
}

#[test]
fn every_answer_reads_as_the_outcome_node_read() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/goldens/launch/tables.json");
    let tables: Value = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
    let rows = tables["admission"].as_array().unwrap();
    let undefined = json!({ "undefined": true });
    for row in rows {
        let sent = if row["sent"] == undefined {
            Value::Null
        } else {
            row["sent"].clone()
        };
        let refusal = row["refusal"].as_str();
        let queued = row["options"]["queued"] == Value::Bool(true);
        let read = Sent::from_reply(&sent);
        let outcome = admission(&read, refusal.unwrap_or(""), queued);
        let mut written = written(&outcome);
        // Every adapter names its refusal, so a failure with no words of its
        // own reads as that. Node was also asked with none named, and said no
        // reason (undefined, which JSON leaves out): Rust is never asked so.
        if refusal.is_none() && !read.ok && read.cause.is_none() && read.error.is_none() {
            if let Some(fields) = written.as_object_mut() {
                fields.remove("reason");
            }
        }
        assert_eq!(written, row["outcome"], "{row}");
    }
}

#[test]
fn reads_a_refusal_only_where_the_channel_says_nothing_reached_the_harness() {
    let read = |reply: Value| admission(&Sent::from_reply(&reply), "refused", false);
    let refused = |reason: &str| Admission::Refused {
        reason: reason.to_owned(),
    };
    let uncertain = |reason: &str| Admission::Uncertain {
        reason: reason.to_owned(),
        paste: None,
    };
    assert_eq!(
        read(json!({ "ok": true, "admitted": true })),
        Admission::Admitted {
            queued: false,
            paste: None
        }
    );
    let stale = json!({
        "ok": false, "admitted": false, "bytesWritten": 0, "error": "stale-generation", "cause": "gone",
    });
    assert_eq!(read(stale), refused("gone"));
    assert_eq!(
        read(json!({ "ok": false, "admitted": false })),
        refused("refused")
    );
    let cut = json!({ "ok": false, "admitted": null, "error": "uncertain", "cause": "cut off" });
    assert_eq!(read(cut), uncertain("cut off"));
    // An answer that does not say may have reached the harness: sending it
    // again at once is how Pi got a message twice.
    let transport = json!({ "ok": false, "error": "transport", "cause": "EISDIR" });
    assert_eq!(read(transport), uncertain("EISDIR"));
}

#[test]
fn a_reason_that_is_not_words_is_written_as_a_template_writes_it() {
    // Kept from Node on purpose: the pane host's `cause` and `error` are its
    // words; Node passed any other value on as the reason itself (`cause:
    // 0` a reason of 0), which no host of ConsensFlow's sends.
    let read = |reply: Value| admission(&Sent::from_reply(&reply), "refused", false);
    let refused = |reason: &str| Admission::Refused {
        reason: reason.to_owned(),
    };
    assert_eq!(
        read(json!({ "ok": false, "admitted": false, "cause": 0 })),
        refused("0")
    );
    assert_eq!(
        read(json!({ "ok": false, "admitted": false, "cause": false })),
        refused("false")
    );
    assert_eq!(
        read(json!({ "ok": false, "admitted": false, "cause": [1, 2] })),
        refused("1,2")
    );
    assert_eq!(
        read(json!({ "ok": false, "admitted": false, "cause": {} })),
        refused("[object Object]")
    );
    assert_eq!(
        read(json!({ "ok": false, "admitted": false, "cause": null, "error": "" })),
        refused(""),
        "null is none, and an empty word is a word, as `??` took them"
    );
}

/// A pane host's report of how the paste went (T-2591) is read from its answer, and carried by
/// the outcome; an older host sends none, and a report this reads not is no failure of the paste.
#[test]
fn reads_the_paste_report_of_a_host_and_none_of_an_older_one() {
    let report = json!({
        "bytes": 603, "enter": "cap", "waitedMs": 2003, "pendingMs": 0,
        "printedWhileWritten": 0, "printed": 0, "firstPrintMs": null,
        "quietMs": 2003, "boxChanged": false, "read": 48213377,
    });
    let sent = Sent::from_reply(&json!({ "ok": true, "paste": report }));
    let paste = sent.paste.expect("the report");
    assert_eq!(paste.enter, cf_proto::panes::EnterReason::Cap);
    assert_eq!(paste.waited_ms, 2003);
    assert!(paste.entered);
    assert_eq!(
        admission(
            &Sent::from_reply(&json!({ "ok": true, "paste": report })),
            "no",
            false
        ),
        Admission::Admitted {
            queued: false,
            paste: Some(paste)
        }
    );
    // The Enter's write failed after the paste went in: uncertain, and the report with it.
    let mut failed = report.clone();
    failed["entered"] = json!(false);
    let reply = json!({ "ok": false, "admitted": null, "error": "uncertain", "cause": "x", "paste": failed });
    assert!(matches!(
        admission(&Sent::from_reply(&reply), "no", false),
        Admission::Uncertain { paste: Some(paste), .. } if !paste.entered
    ));
    // An older host: none, and the answer reads as it did.
    assert_eq!(Sent::from_reply(&json!({ "ok": true })).paste, None);
    // A report with a word this does not know is none, and the paste is still admitted.
    let mut unknown = report;
    unknown["body"] = json!("x");
    let sent = Sent::from_reply(&json!({ "ok": true, "paste": unknown }));
    assert!(sent.ok && sent.paste.is_none());
}

/// The pane host's answer to a paste that went in with no Enter (T-2649), with `fields` changed.
fn unechoed(paste: Value) -> Value {
    json!({
        "ok": false, "admitted": true, "error": "unechoed",
        "cause": "the window drew nothing of the paste: no Enter was written",
        "paste": paste,
    })
}

fn unechoed_report(enter: &str, entered: bool) -> Value {
    let mut report = json!({
        "bytes": 7302, "enter": enter, "waitedMs": 5003, "pendingMs": 0,
        "printedWhileWritten": 0, "printed": 0, "firstPrintMs": null, "quietMs": 5003,
        "boxChanged": false, "read": 48213377,
    });
    if !entered {
        report["entered"] = json!(false);
    }
    report
}

/// A paste that got no Enter is `Unentered` only where the host's code says `unechoed` and its
/// report says `enter: unechoed` and `entered: false`: either without the other is uncertain, and
/// held as a paste that may have gone.
#[test]
fn an_unechoed_answer_is_unentered_and_either_half_alone_is_uncertain() {
    let read = |reply: Value| admission(&Sent::from_reply(&reply), "refused", false);
    let reason = "the window drew nothing of the paste: no Enter was written".to_owned();
    let report: PasteReport = serde_json::from_value(unechoed_report("unechoed", false)).unwrap();
    assert_eq!(
        read(unechoed(unechoed_report("unechoed", false))),
        Admission::Unentered {
            reason: reason.clone(),
            paste: report,
        }
    );
    // The code with no report, or with a report of an Enter that went or of another reason.
    let uncertain = |paste: Option<Value>| {
        let mut reply = unechoed(json!(null));
        match paste {
            Some(paste) => reply["paste"] = paste,
            None => {
                reply.as_object_mut().unwrap().remove("paste");
            }
        }
        read(reply)
    };
    for paste in [
        None,
        Some(unechoed_report("unechoed", true)),
        Some(unechoed_report("cap", false)),
        Some(unechoed_report("cap", true)),
    ] {
        assert!(
            matches!(uncertain(paste.clone()), Admission::Uncertain { .. }),
            "{paste:?}"
        );
    }
    // The report with another code: an Enter whose write failed is uncertain.
    let mut failed = unechoed(unechoed_report("unechoed", false));
    failed["error"] = json!("uncertain");
    failed["admitted"] = json!(null);
    assert!(matches!(read(failed), Admission::Uncertain { .. }));
}

/// T-2654 finding 2: an unechoed answer reads as `Unentered` only where every proof field says it.
/// Any contradiction (the paste said gone, nothing said admitted, something printed, the screen
/// not looked at or changed) is uncertain, and an answer that says nothing went in but carries an
/// unechoed report is uncertain too, never a refusal.
#[test]
fn an_unechoed_answer_that_contradicts_itself_is_uncertain() {
    let read = |reply: Value| admission(&Sent::from_reply(&reply), "refused", false);
    let whole = || unechoed(unechoed_report("unechoed", false));
    assert!(matches!(read(whole()), Admission::Unentered { .. }));
    type Change = Box<dyn Fn(&mut Value)>;
    let changes: Vec<(&str, Change)> = vec![
        ("ok true", Box::new(|reply| reply["ok"] = json!(true))),
        (
            "admitted missing",
            Box::new(|reply| {
                reply.as_object_mut().unwrap().remove("admitted");
            }),
        ),
        (
            "admitted null",
            Box::new(|reply| reply["admitted"] = json!(null)),
        ),
        (
            "admitted a word",
            Box::new(|reply| reply["admitted"] = json!("true")),
        ),
        ("admitted 1", Box::new(|reply| reply["admitted"] = json!(1))),
        (
            "admitted false",
            Box::new(|reply| reply["admitted"] = json!(false)),
        ),
        (
            "printed",
            Box::new(|reply| reply["paste"]["printed"] = json!(62)),
        ),
        (
            "printed while written",
            Box::new(|reply| reply["paste"]["printedWhileWritten"] = json!(3)),
        ),
        (
            "box changed",
            Box::new(|reply| reply["paste"]["boxChanged"] = json!(true)),
        ),
        (
            "box not looked at",
            Box::new(|reply| reply["paste"]["boxChanged"] = json!(null)),
        ),
        (
            "box missing",
            Box::new(|reply| {
                reply["paste"].as_object_mut().unwrap().remove("boxChanged");
            }),
        ),
    ];
    for (name, change) in changes {
        let mut reply = whole();
        change(&mut reply);
        let outcome = read(reply);
        assert!(
            matches!(outcome, Admission::Uncertain { .. }),
            "{name}: {outcome:?}"
        );
    }
    // A refusal before the hand-over that carries no unechoed word is a refusal still.
    assert!(matches!(
        read(json!({ "ok": false, "admitted": false, "error": "stale" })),
        Admission::Refused { .. }
    ));
}

/// T-2657 finding 2: the host's proof is its literal words. An `ok` missing, null, a number or a
/// word, a code that is not the string `unechoed`, and a report that says `unechoed` but is not
/// one this reads are each uncertain: never `Unentered`, which pastes again, nor `Admitted`.
#[test]
fn an_unechoed_answer_is_read_only_on_the_hosts_literal_words() {
    let read = |reply: Value| admission(&Sent::from_reply(&reply), "refused", false);
    let whole = || unechoed(unechoed_report("unechoed", false));
    type Change = Box<dyn Fn(&mut Value)>;
    let changes: Vec<(&str, Change)> = vec![
        (
            "ok missing",
            Box::new(|reply| {
                reply.as_object_mut().unwrap().remove("ok");
            }),
        ),
        ("ok null", Box::new(|reply| reply["ok"] = json!(null))),
        ("ok 0", Box::new(|reply| reply["ok"] = json!(0))),
        ("ok a word", Box::new(|reply| reply["ok"] = json!("false"))),
        (
            "error an array",
            Box::new(|reply| reply["error"] = json!(["unechoed"])),
        ),
        (
            "a report this reads not, with ok true and no code",
            Box::new(|reply| {
                reply["ok"] = json!(true);
                reply.as_object_mut().unwrap().remove("error");
                reply["paste"]["boxChanged"] = json!("false");
            }),
        ),
        (
            "a report this reads not",
            Box::new(|reply| reply["paste"]["boxChanged"] = json!("false")),
        ),
        (
            "the code with a report this reads not and ok true",
            Box::new(|reply| {
                reply["ok"] = json!(true);
                reply["paste"]["printed"] = json!("none");
            }),
        ),
    ];
    for (name, change) in changes {
        let mut reply = whole();
        change(&mut reply);
        let outcome = read(reply);
        assert!(
            matches!(outcome, Admission::Uncertain { .. }),
            "{name}: {outcome:?}"
        );
    }
    // The whole proof is unentered still, and a success that says nothing of it a success.
    assert!(matches!(read(whole()), Admission::Unentered { .. }));
    assert!(matches!(
        read(json!({ "ok": true, "paste": unechoed_report("cap", true) })),
        Admission::Admitted { .. }
    ));
}
