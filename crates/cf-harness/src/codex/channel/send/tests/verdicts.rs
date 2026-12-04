//! What the broker's reply, or the lack of one, makes of a message: that it
//! was taken, refused with nothing written, or is uncertain; and how the
//! answer reads to an adapter.

use super::*;
use crate::seams::loopback::BodyFailed;

fn diagnostic(kind: cf_proto::codex::DeliveryFailureKind) -> Answer {
    Answer::diagnostic(cf_proto::codex::DeliveryCause {
        kind,
        method: None,
        code: None,
        elapsed_ms: 0,
        start_code: None,
    })
}

#[test]
fn t1813_codex_hands_over_when_the_broker_request_is_written() {
    let mut stage = Stage::new();
    stage.claim_with(json!({ "ok": true }));
    stage.fakes.loopback.hold_connection("POST /deliver");
    stage.fakes.loopback.serve("POST /deliver", [Served::Held]);
    let pane = stage.pane.clone();
    stage.begin(1, Some(THREAD), pane, "brief");
    assert!(stage.driver.run().is_empty());
    assert_eq!(
        stage.host.broker_handovers(),
        0,
        "a connection waiting is not a send"
    );
    assert!(stage.fakes.loopback.connect("POST /deliver"));
    assert!(stage.driver.run().is_empty());
    assert_eq!(
        stage.host.broker_handovers(),
        1,
        "the request was handed over before its reply"
    );
}

#[test]
fn t1813_codex_confirms_or_retracts_after_its_broker_handover() {
    let mut stage = Stage::new();
    stage.claim_with(json!({ "ok": true }));
    stage.replies(
        409,
        r#"{"admitted":false,"bytesWritten":0,"error":"expired"}"#,
    );
    assert!(!stage.sends("first").unwrap().ok);
    assert_eq!(stage.host.reports.get(), 0);
    assert_eq!(stage.host.broker_failures(), 1);

    stage.claim_with(json!({ "ok": true }));
    stage
        .fakes
        .loopback
        .serve("POST /deliver", [Served::NoHead]);
    assert!(!stage.sends("uncertain").unwrap().ok);
    assert_eq!(
        stage.host.reports.get(),
        0,
        "an uncertain reply is not a report"
    );
    assert_eq!(
        stage.host.broker_failures(),
        1,
        "a lost reply does not prove refusal"
    );

    stage.claim_with(json!({ "ok": true }));
    stage.replies(200, r#"{"ok":true,"admitted":true}"#);
    assert!(stage.sends("second").unwrap().ok);
    assert_eq!(stage.host.reports.get(), 1, "the broker confirmed it");
    assert_eq!(stage.host.broker_failures(), 1);
}

#[test]
fn a_broker_that_gives_no_head_or_breaks_off_its_body_is_a_failure_of_the_transport() {
    let mut stage = Stage::new();
    for (served, kind) in [
        (
            Served::NoHead,
            cf_proto::codex::DeliveryFailureKind::RequestIo,
        ),
        (
            Served::Head {
                status: 200,
                body: Body::Cut,
            },
            cf_proto::codex::DeliveryFailureKind::BodyIo,
        ),
    ] {
        stage.claim_with(json!({ "ok": true }));
        stage.fakes.loopback.serve("POST /deliver", [served]);
        assert_eq!(stage.sends("x"), Ok(diagnostic(kind)));
    }
    // A body the connection broke while the test held it.
    stage.claim_with(json!({ "ok": true }));
    let held = Served::Head {
        status: 200,
        body: Body::Held,
    };
    stage.fakes.loopback.serve("POST /deliver", [held]);
    let pane = stage.pane.clone();
    stage.begin(1, Some(THREAD), pane, "x");
    assert!(stage.driver.run().is_empty());
    assert!(stage
        .fakes
        .loopback
        .release_body("POST /deliver", Err(BodyFailed::Cut)));
    assert_eq!(
        stage.driver.run(),
        [(
            1,
            Ok(diagnostic(cf_proto::codex::DeliveryFailureKind::BodyIo))
        )]
    );
}

#[test]
fn a_url_that_is_none_is_a_failure_of_the_transport_after_the_claim() {
    let mut stage = Stage::new();
    stage.channel = Channel::new(LAUNCH, "not a url".to_owned(), TOKEN.to_owned());
    stage.claim_with(json!({ "ok": true }));
    assert_eq!(
        stage.sends("x"),
        Ok(diagnostic(cf_proto::codex::DeliveryFailureKind::RequestIo))
    );
    assert_eq!(stage.host.take_asked().len(), 1, "the pane was claimed");
}

#[test]
fn a_reply_past_the_size_or_that_is_null_or_no_json_is_a_failure_of_the_transport() {
    let ok = r#"{"ok":true,"admitted":true}"#;
    let padded = |size: usize| format!("{ok}{}", " ".repeat(size - ok.len()));
    let mut stage = Stage::new();
    for (body, answer) in [
        (padded(BODY_LIMIT), admitted()),
        (
            padded(BODY_LIMIT + 1),
            diagnostic(cf_proto::codex::DeliveryFailureKind::BodyIo),
        ),
        (
            "null".to_owned(),
            diagnostic(cf_proto::codex::DeliveryFailureKind::InvalidReply),
        ),
        (
            String::new(),
            diagnostic(cf_proto::codex::DeliveryFailureKind::InvalidReply),
        ),
        (
            "{\"ok\":".to_owned(),
            diagnostic(cf_proto::codex::DeliveryFailureKind::InvalidReply),
        ),
        (format!("\u{feff}{ok}"), admitted()),
        (
            format!("\u{feff}\u{feff}{ok}"),
            diagnostic(cf_proto::codex::DeliveryFailureKind::InvalidReply),
        ),
    ] {
        stage.claim_with(json!({ "ok": true }));
        stage.replies(200, &body);
        assert_eq!(stage.sends("x"), Ok(answer));
    }
}

#[test]
fn a_reply_is_a_yes_only_in_a_success_status_with_both_flags_true() {
    for (status, body, answer) in [
        (200, r#"{"ok":true,"admitted":true}"#, admitted()),
        (201, r#"{"ok":true,"admitted":true,"extra":1}"#, admitted()),
        (299, r#"{"ok":true,"admitted":true}"#, admitted()),
        (
            199,
            r#"{"ok":true,"admitted":true}"#,
            diagnostic(cf_proto::codex::DeliveryFailureKind::InvalidReply),
        ),
        (
            300,
            r#"{"ok":true,"admitted":true}"#,
            diagnostic(cf_proto::codex::DeliveryFailureKind::InvalidReply),
        ),
        (
            500,
            r#"{"ok":true,"admitted":true}"#,
            diagnostic(cf_proto::codex::DeliveryFailureKind::InvalidReply),
        ),
        (
            200,
            r#"{"ok":true,"admitted":false}"#,
            diagnostic(cf_proto::codex::DeliveryFailureKind::InvalidReply),
        ),
        (
            200,
            r#"{"ok":false,"admitted":true}"#,
            diagnostic(cf_proto::codex::DeliveryFailureKind::InvalidReply),
        ),
        (
            200,
            r#"{"ok":true,"admitted":"yes"}"#,
            diagnostic(cf_proto::codex::DeliveryFailureKind::InvalidReply),
        ),
        (
            200,
            r#"{"ok":"true","admitted":true}"#,
            diagnostic(cf_proto::codex::DeliveryFailureKind::InvalidReply),
        ),
        (
            200,
            r#"{"ok":true}"#,
            diagnostic(cf_proto::codex::DeliveryFailureKind::InvalidReply),
        ),
        (
            200,
            "{}",
            diagnostic(cf_proto::codex::DeliveryFailureKind::InvalidReply),
        ),
        (
            200,
            "[]",
            diagnostic(cf_proto::codex::DeliveryFailureKind::InvalidReply),
        ),
        (
            200,
            "7",
            diagnostic(cf_proto::codex::DeliveryFailureKind::InvalidReply),
        ),
        (
            200,
            r#""admitted""#,
            diagnostic(cf_proto::codex::DeliveryFailureKind::InvalidReply),
        ),
        (
            200,
            "true",
            diagnostic(cf_proto::codex::DeliveryFailureKind::InvalidReply),
        ),
    ] {
        let mut stage = Stage::new();
        stage.claim_with(json!({ "ok": true }));
        stage.replies(status, body);
        assert_eq!(stage.sends("x"), Ok(answer), "{status} {body}");
    }
}

#[test]
fn a_refusal_with_nothing_written_is_the_brokers_whatever_the_status() {
    let changed =
        r#"{"ok":false,"admitted":false,"bytesWritten":0,"error":"native-session-changed"}"#;
    for (status, body, error) in [
        (200, changed, "native-session-changed"),
        (409, changed, "native-session-changed"),
        (500, changed, "native-session-changed"),
        (
            200,
            r#"{"admitted":false,"bytesWritten":0.0,"error":"x"}"#,
            "x",
        ),
        (
            200,
            r#"{"admitted":false,"bytesWritten":-0,"error":"x"}"#,
            "x",
        ),
        (200, r#"{"admitted":false,"bytesWritten":0,"error":""}"#, ""),
    ] {
        let mut stage = Stage::new();
        stage.claim_with(json!({ "ok": true }));
        stage.replies(status, body);
        assert_eq!(
            stage.sends("x"),
            Ok(refused(error, None)),
            "{status} {body}"
        );
    }
    for body in [
        r#"{"admitted":false,"bytesWritten":3,"error":"x"}"#,
        r#"{"admitted":false,"bytesWritten":"0","error":"x"}"#,
        r#"{"admitted":false,"error":"x"}"#,
        r#"{"admitted":false,"bytesWritten":0,"error":7}"#,
        r#"{"admitted":false,"bytesWritten":0}"#,
        r#"{"admitted":null,"bytesWritten":0,"error":"x"}"#,
        r#"{"admitted":"false","bytesWritten":0,"error":"x"}"#,
    ] {
        let mut stage = Stage::new();
        stage.claim_with(json!({ "ok": true }));
        stage.replies(200, body);
        assert_eq!(
            stage.sends("x"),
            Ok(diagnostic(
                cf_proto::codex::DeliveryFailureKind::InvalidReply
            )),
            "{body}"
        );
    }
}

#[test]
fn an_answer_is_read_by_an_adapter_as_it_is_in_what_became_of_the_message() {
    let reading = |answer: Answer| {
        let sent = answer.reading();
        (sent.ok, sent.refused, sent.cause, sent.error)
    };
    assert_eq!(reading(admitted()), (true, false, None, None));
    assert_eq!(
        reading(refused("expired", None)),
        (false, true, None, Some("expired".to_owned()))
    );
    assert_eq!(
        reading(refused("failed-with-zero-bytes", Some("stale"))),
        (
            false,
            true,
            Some("stale".to_owned()),
            Some("failed-with-zero-bytes".to_owned())
        )
    );
    assert_eq!(
        reading(uncertain("native-queue-transport")),
        (
            false,
            false,
            Some("native-queue-transport".to_owned()),
            Some("uncertain".to_owned())
        )
    );
}

#[test]
fn a_broker_rpc_error_reports_its_safe_structured_cause_without_secret_text() {
    let mut stage = Stage::new();
    stage.claim_with(json!({ "ok": true }));
    stage.replies(200, r#"{"ok":false,"admitted":null,"error":"uncertain","cause":{"kind":"rpc-error","method":"thread/queue/add","code":-32600}}"#);
    let result = stage.sends("secret prompt").unwrap();
    assert_eq!(result.admitted, None);
    let cause = result.cause.unwrap();
    assert!(cause.contains("thread/queue/add"), "{cause}");
    assert!(cause.contains("-32600"), "{cause}");
    assert!(!cause.contains("secret prompt"), "{cause}");
}

#[test]
fn a_head_timeout_and_a_body_timeout_have_distinct_safe_causes_and_elapsed_time() {
    for (served, expected) in [
        (Served::Held, "request-timeout"),
        (
            Served::Head {
                status: 200,
                body: Body::Held,
            },
            "body-timeout",
        ),
    ] {
        let mut stage = Stage::new();
        stage.claim_with(json!({ "ok": true }));
        stage.fakes.loopback.serve("POST /deliver", [served]);
        let pane = stage.pane.clone();
        stage.begin(0, Some(THREAD), pane, "private brief");
        assert!(stage.driver.run().is_empty());
        assert!(stage.fakes.time.fire_next(EPOCH_MS + 12_000));
        let answer = stage.driver.run().remove(0).1.unwrap();
        assert_eq!(answer.admitted, None);
        let cause = answer.cause.unwrap();
        assert!(cause.contains(expected), "{cause}");
        assert!(cause.contains("12000"), "{cause}");
        assert!(!cause.contains("private brief"));
    }
}

#[test]
fn a_broker_error_cannot_put_free_text_or_unrecognized_codes_in_the_cause() {
    let mut stage = Stage::new();
    stage.claim_with(json!({ "ok": true }));
    stage.replies(200, r#"{"ok":false,"admitted":null,"error":"uncertain","cause":{"kind":"rpc-error","method":"turn/start","code":123456789,"message":"private prompt"}}"#);
    let cause = stage.sends("private brief").unwrap().cause.unwrap();
    assert!(!cause.contains("private"), "{cause}");
    assert!(!cause.contains("123456789"), "{cause}");
}

#[test]
fn a_connection_that_opens_after_the_broker_deadline_is_not_handed_over() {
    let mut stage = Stage::new();
    stage.claim_with(json!({ "ok": true }));
    stage.fakes.loopback.hold_connection("POST /deliver");
    stage.fakes.loopback.serve("POST /deliver", [Served::Held]);
    let pane = stage.pane.clone();
    stage.begin(0, Some(THREAD), pane, "brief");
    assert!(stage.driver.run().is_empty());
    stage.fakes.time.settle_at(EPOCH_MS + 10_001);
    assert!(stage.fakes.loopback.connect("POST /deliver"));
    assert_eq!(stage.driver.run(), [(0, Ok(refused("expired", None)))]);
    assert_eq!(stage.host.broker_handovers(), 0);
    assert!(stage.fakes.loopback.take_asked().is_empty());
}
