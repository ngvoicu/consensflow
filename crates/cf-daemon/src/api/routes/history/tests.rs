//! `GET /api/history`: a page of what the chief before this one said, which
//! only a chief reads and which writes down that it was read. Where a test says
//! what Node answered, it is what the real API answered the same request (the
//! probe that printed those answers went with Node's API).

use cf_ledger::ChiefSwitch;
use hyper::Method;
use serde_json::{json, Value};

use super::written_page;
use crate::api::routes::tests::support::api;
use crate::testing::{scene, Scene};

async fn history(scene: &Scene, token: &str, query: &str) -> (u16, Value) {
    api(
        scene,
        Method::GET,
        &format!("/api/history{query}"),
        token,
        "",
    )
    .await
}

/// What the ledger wrote down of reads of the history, as events.
fn reads(scene: &Scene) -> Vec<Value> {
    scene
        .context
        .ledger
        .borrow()
        .events(scene.project.id, 0, 500)
        .unwrap()
        .into_iter()
        .filter(|event| event.kind == "chief.history.read")
        .map(|event| event.data)
        .collect()
}

/// A chief that was switched out, with what it said and what the human said.
fn switched(scene: &Scene) {
    let mut ledger = scene.context.ledger.borrow_mut();
    let project = ledger.project(scene.project.id).unwrap().unwrap();
    let chief = project
        .participants
        .iter()
        .find(|p| p.handle == "chief")
        .unwrap();
    let old = ledger.start_conversation(chief.id, "claude-code").unwrap();
    ledger
        .copy_transcript(
            old.id,
            &[
                json!({ "id": "u1", "role": "user", "text": "Build the parser", "complete": true }),
                json!({ "id": "a1", "role": "assistant", "text": "On it. The codeword is plum.", "complete": true }),
                json!({ "id": "t1", "role": "tool", "text": "ls -la output", "complete": true }),
            ],
            0,
        )
        .unwrap();
    ledger
        .switch_chief(
            scene.project.id,
            &ChiefSwitch {
                harness: "claude-code".to_owned(),
                model: "other".to_owned(),
                effort: None,
                cut: false,
                model_name: None,
            },
        )
        .unwrap();
}

/// A line of a page names a message by its header, and is read out with its
/// gist: while the project is closed, a message no window was handed yet (here
/// zeus's question, which still waits for the chief) is read out with none of its
/// text (round 6's look at every route that says a message's text).
#[tokio::test]
async fn while_the_project_is_closed_a_page_reads_out_none_of_a_message_no_window_was_handed() {
    let scene = scene();
    {
        let mut ledger = scene.context.ledger.borrow_mut();
        let chief = ledger
            .project(scene.project.id)
            .unwrap()
            .unwrap()
            .participants
            .into_iter()
            .find(|p| p.handle == "chief")
            .unwrap();
        let old = ledger.start_conversation(chief.id, "claude-code").unwrap();
        let named = format!(
            "[ConsensFlow m-{} · question from @zeus]",
            scene.question.id
        );
        ledger
            .copy_transcript(
                old.id,
                &[json!({ "id": "u1", "role": "user", "text": named, "complete": true })],
                0,
            )
            .unwrap();
        ledger
            .switch_chief(
                scene.project.id,
                &ChiefSwitch {
                    harness: "claude-code".to_owned(),
                    model: "other".to_owned(),
                    effort: None,
                    cut: false,
                    model_name: None,
                },
            )
            .unwrap();
        ledger
            .set_project_state(scene.project.id, "suspended")
            .unwrap();
    }

    let (status, said) = history(&scene, &scene.chief, "").await;

    assert_eq!(status, 200);
    let text = said["text"].as_str().unwrap();
    assert!(
        text.contains(&format!(
            "(m-{} waits until the human resumes the project: it comes to you then)",
            scene.question.id
        )),
        "{text}"
    );
    assert!(!text.contains("Which?"), "{text}");
}

#[tokio::test]
async fn only_a_chief_reads_the_history_and_a_member_is_told_before_anything_is_read() {
    let scene = scene();
    switched(&scene);
    let said = history(&scene, &scene.zeus, "?page=abc&find=x").await;
    assert_eq!(
        said,
        (
            403,
            json!({ "error": "not-the-chief", "message": "the chief's history is the chief's to read" })
        )
    );
    assert!(reads(&scene).is_empty());
}

/// A lead reads no chief's history: its own is a later step's (leads step 14), and the chief's
/// earlier conversations hold the person's words to the chief. Refused before anything is read
/// or written down, in the words a member is told.
#[tokio::test]
async fn a_lead_does_not_read_the_chief_s_history_and_nothing_is_written_down() {
    let scene = scene();
    switched(&scene);
    let lead = scene
        .context
        .ledger
        .borrow_mut()
        .add_lead(
            scene.project.id,
            &cf_ledger::NewLead {
                harness: "claude-code".to_owned(),
                model: None,
                effort: None,
                model_name: None,
                scope: "the pages".to_owned(),
                own_hands: false,
            },
        )
        .unwrap();
    let token = scene
        .context
        .credentials
        .issue(scene.project.id, lead.id)
        .unwrap();
    for query in ["", "?page=1", "?find=plum"] {
        let said = history(&scene, &token, query).await;
        assert_eq!(
            said,
            (
                403,
                json!({ "error": "not-the-chief", "message": "the chief's history is the chief's to read" })
            ),
            "{query}"
        );
    }
    assert!(reads(&scene).is_empty(), "no read is written down");
    let (status, _) = history(&scene, &scene.chief, "?page=1").await;
    assert_eq!(status, 200, "the chief reads it");
}

#[tokio::test]
async fn a_page_is_the_page_the_text_and_how_many_pages_there_are() {
    let scene = scene();
    switched(&scene);
    let (status, said) = history(&scene, &scene.chief, "").await;
    assert_eq!(status, 200);
    assert_eq!(
        said.as_object().unwrap().keys().collect::<Vec<_>>(),
        ["page", "pages", "text"]
    );
    assert_eq!(
        (said["page"].clone(), said["pages"].clone()),
        (json!(1), json!(1))
    );
    let text = said["text"].as_str().unwrap();
    assert!(
        text.starts_with(
            "The chief's history, page 1 of 1: the most recent.\n\n── The chief on Claude Code, "
        ),
        "{text}"
    );
    assert!(
        text.ends_with(
            "; 1 tool output left out (--tools) ──\n\nHuman: Build the parser\n\nClaude Code chief: On it. The codeword is plum.\n\nThis is the oldest page."
        ),
        "{text}"
    );
    assert_eq!(
        reads(&scene),
        [json!({ "page": 1, "find": null, "tools": false })]
    );
    assert_eq!(scene.kicks.get(), 0, "a read wakes nothing");
}

#[tokio::test]
async fn tools_are_shown_only_for_exactly_1_and_a_search_is_in_any_case_and_none_when_empty() {
    let scene = scene();
    switched(&scene);
    let (_, shown) = history(&scene, &scene.chief, "?tools=1").await;
    assert!(shown["text"]
        .as_str()
        .unwrap()
        .contains("Tool output:\nls -la output"));
    for query in ["?tools=true", "?tools=0", "?tools=", "?tools=11"] {
        let (_, hidden) = history(&scene, &scene.chief, query).await;
        assert!(
            !hidden["text"].as_str().unwrap().contains("Tool output"),
            "{query}"
        );
    }
    let (_, found) = history(&scene, &scene.chief, "?find=PLUM").await;
    let text = found["text"].as_str().unwrap();
    assert!(
        text.starts_with(
            "The chief's history, entries with \"PLUM\", page 1 of 1: the most recent."
        ),
        "{text}"
    );
    assert!(text.contains("Claude Code chief: On it. The codeword is plum."));
    let (_, none) = history(&scene, &scene.chief, "?find=zzz").await;
    assert_eq!(
        none,
        json!({ "page": 0, "pages": 0, "text": "Nothing in the chief's history contains \"zzz\"." })
    );
    // An empty search is none.
    let (_, empty) = history(&scene, &scene.chief, "?find=").await;
    assert_eq!(empty["page"], 1);
    assert_eq!(
        reads(&scene).last(),
        Some(&json!({ "page": 1, "find": null, "tools": false }))
    );
}

#[tokio::test]
async fn a_page_that_is_none_of_them_is_refused_whatever_it_is_read_as_and_nothing_is_written() {
    let scene = scene();
    switched(&scene);
    for query in [
        "?page=2",
        "?page=0",
        "?page=",
        "?page=abc",
        "?page=1.5",
        "?page=-1",
        "?page=Infinity",
    ] {
        let (status, said) = history(&scene, &scene.chief, query).await;
        assert_eq!(
            (status, said),
            (
                400,
                json!({ "error": "no-such-page", "message": "there is 1 page" })
            ),
            "{query}"
        );
    }
    assert!(reads(&scene).is_empty());
    // And the page is read as `Number` reads it.
    for query in ["?page=1e0", "?page=%201%20", "?page=0x1", "?page=1.0"] {
        let (status, said) = history(&scene, &scene.chief, query).await;
        assert_eq!((status, said["page"].clone()), (200, json!(1)), "{query}");
    }
    assert_eq!(reads(&scene).len(), 4);
}

#[tokio::test]
async fn a_line_may_name_any_message_number_and_only_this_project_s_are_read_out() {
    let scene = scene();
    // Message numbers run across projects: m-2 is a note of another project's
    // chief, and m-1 is the question zeus put to this one.
    {
        let mut ledger = scene.context.ledger.borrow_mut();
        let other = ledger
            .create_project(&cf_ledger::NewProject {
                directory: "/work/site".to_owned(),
                name: "site".to_owned(),
                chief: Some(cf_ledger::NewChief {
                    harness: "codex".to_owned(),
                    model: Some("mybuilder".to_owned()),
                    effort: None,
                    model_name: None,
                }),
                leads: Vec::new(),
                staff: Vec::new(),
                gate: false,
                wake_up: None,
                specs: None,
                staff_rules: None,
                compaction: None,
                advisor_tool: false,
                prompt_suggestion: false,
                own_hands: false,
            })
            .unwrap();
        let note = ledger
            .note(
                other.id,
                &cf_ledger::NewNote {
                    from: Some("chief".to_owned()),
                    to: "human".to_owned(),
                    body: "Launch code 4417".to_owned(),
                    task: None,
                },
            )
            .unwrap();
        assert_eq!(note.id, 2);
        let project = ledger.project(scene.project.id).unwrap().unwrap();
        let chief = project
            .participants
            .iter()
            .find(|p| p.handle == "chief")
            .unwrap();
        let old = ledger.start_conversation(chief.id, "claude-code").unwrap();
        ledger
            .copy_transcript(
                old.id,
                &[
                    json!({ "id": "a", "role": "user", "text": "[ConsensFlow m-2 · pasted from elsewhere]", "complete": true }),
                    json!({ "id": "b", "role": "user", "text": "[ConsensFlow m-1 · pasted from elsewhere]", "complete": true }),
                ],
                0,
            )
            .unwrap();
        ledger
            .switch_chief(
                scene.project.id,
                &ChiefSwitch {
                    harness: "claude-code".to_owned(),
                    model: "other".to_owned(),
                    effort: None,
                    cut: false,
                    model_name: None,
                },
            )
            .unwrap();
    }
    let (status, said) = history(&scene, &scene.chief, "").await;
    assert_eq!(status, 200, "{said}");
    let text = said["text"].as_str().unwrap();
    assert!(
        text.contains("· m-2: a message ConsensFlow delivered (no longer on record)"),
        "another project's message is not read out: {text}"
    );
    assert!(
        !text.contains("· m-1: a message ConsensFlow delivered (no longer on record)"),
        "this project's is: {text}"
    );
    assert!(!text.contains("4417"), "{text}");
}

#[tokio::test]
async fn a_project_with_no_earlier_chief_says_so_whatever_page_is_asked_for() {
    let scene = scene();
    for query in ["", "?page=3", "?page=abc", "?page=0"] {
        let (status, said) = history(&scene, &scene.chief, query).await;
        assert_eq!(
            (status, said),
            (
                200,
                json!({
                    "page": 0,
                    "pages": 0,
                    "text": "No earlier chief conversations: you are the first chief of this project."
                })
            ),
            "{query}"
        );
    }
    let (_, said) = history(&scene, &scene.chief, "?find=x").await;
    assert_eq!(
        said["text"],
        "Nothing in the chief's history contains \"x\"."
    );
}

#[tokio::test]
async fn the_page_written_down_is_the_page_asked_for_where_it_is_a_number_the_ledger_writes() {
    let scene = scene();
    for query in ["?page=3", "?page=0", "?page=-2"] {
        history(&scene, &scene.chief, query).await;
    }
    assert_eq!(
        reads(&scene),
        [
            json!({ "page": 3, "find": null, "tools": false }),
            json!({ "page": 0, "find": null, "tools": false }),
            json!({ "page": -2, "find": null, "tools": false }),
        ]
    );
}

/// Node wrote the page down as it was read, `null` for the page `abc` is and
/// `2.5` for another; the ledger writes whole numbers (`i64`), and the page of
/// an empty history, which answers whichever it is asked for, is written as the
/// page that answer is: 0. A departure, and the only one.
#[tokio::test]
async fn a_page_that_is_no_whole_number_is_written_down_as_the_page_of_the_answer() {
    let scene = scene();
    for query in ["?page=abc", "?page=2.5", "?page=1e21", "?page=Infinity"] {
        history(&scene, &scene.chief, query).await;
    }
    assert_eq!(
        reads(&scene),
        vec![json!({ "page": 0, "find": null, "tools": false }); 4]
    );
}

#[test]
fn a_page_is_written_as_a_whole_number_a_double_holds_exactly_or_as_0() {
    for (page, written) in [
        (1.0, 1),
        (0.0, 0),
        (-7.0, -7),
        (9_007_199_254_740_991.0, 9_007_199_254_740_991),
        (9_007_199_254_740_992.0, 0),
        (2.5, 0),
        (f64::NAN, 0),
        (f64::INFINITY, 0),
        (f64::NEG_INFINITY, 0),
        (1e21, 0),
    ] {
        assert_eq!(written_page(page), written, "{page}");
    }
}

/// A page names the commands that read a delivery (`cf inbox read m-N`), and the chief that
/// reads it runs them in a shell that can find another `cf` first (T-1049): `cf history` says
/// the `cf` of its window, and the page is made with it; a caller that says none reads the word
/// `cf`, as the board shows it.
#[tokio::test]
async fn a_page_names_its_commands_with_the_cf_of_the_window_that_reads_it() {
    let scene = scene();
    {
        let mut ledger = scene.context.ledger.borrow_mut();
        let chief = ledger
            .project(scene.project.id)
            .unwrap()
            .unwrap()
            .participants
            .into_iter()
            .find(|p| p.handle == "chief")
            .unwrap();
        let old = ledger.start_conversation(chief.id, "claude-code").unwrap();
        let named = format!(
            "[ConsensFlow m-{} · question from @zeus]",
            scene.question.id
        );
        ledger
            .copy_transcript(
                old.id,
                &[json!({ "id": "u1", "role": "user", "text": named, "complete": true })],
                0,
            )
            .unwrap();
        ledger
            .switch_chief(
                scene.project.id,
                &ChiefSwitch {
                    harness: "claude-code".to_owned(),
                    model: "other".to_owned(),
                    effort: None,
                    cut: false,
                    model_name: None,
                },
            )
            .unwrap();
    }
    let id = scene.question.id;
    let (_, bare) = history(&scene, &scene.chief, "").await;
    let bare = bare["text"].as_str().unwrap();
    assert!(bare.contains(&format!("(cf inbox read m-{id})")), "{bare}");
    for (query, word) in [
        ("?cf=%2Fx%2Fbin%2Fcf", "/x/bin/cf"),
        (
            "?cf=%26%20%27C%3A%2FProgram%20Files%2Fcf.exe%27",
            "& 'C:/Program Files/cf.exe'",
        ),
    ] {
        let (status, said) = history(&scene, &scene.chief, query).await;
        assert_eq!(status, 200);
        let text = said["text"].as_str().unwrap();
        assert!(
            text.contains(&format!("({word} inbox read m-{id})")),
            "{text}"
        );
        assert!(!text.contains("(cf inbox read"), "{text}");
    }
    // A word no shell could take is none.
    let (_, odd) = history(&scene, &scene.chief, "?cf=a%0Ab").await;
    assert!(odd["text"].as_str().unwrap().contains("(cf inbox read"));
}
