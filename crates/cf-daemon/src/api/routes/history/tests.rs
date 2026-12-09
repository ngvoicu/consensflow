//! `GET /api/history`: a page of what the calling coordinator's earlier windows
//! said, which only a coordinator reads, its own alone, and which writes down
//! that it was read. Where a test says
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

/// D1. Each coordinator reads its own history and no other's: a lead the person switched reads
/// what it said, never the chief's words, and the chief reads its own, never the lead's. A member
/// is refused in the words it has always been told, and nothing is written down for it.
#[tokio::test]
async fn a_lead_reads_its_own_history_and_the_chief_its_own_and_a_member_none() {
    let scene = scene();
    switched(&scene);
    let (lead, token) = a_lead(&scene, "the pages");
    lead_switched(&scene, lead.id, "The lead's codeword is fig.");

    let (status, said) = history(&scene, &token, "").await;
    assert_eq!(status, 200);
    let text = said["text"].as_str().unwrap();
    assert!(text.contains("fig"), "{text}");
    assert!(!text.contains("plum"), "the chief's words: {text}");
    let (status, said) = history(&scene, &scene.chief, "").await;
    assert_eq!(status, 200);
    let text = said["text"].as_str().unwrap();
    assert!(text.contains("plum"), "{text}");
    assert!(!text.contains("fig"), "the lead's words: {text}");

    let before = all_reads(&scene).len();
    for query in ["", "?page=1", "?find=plum"] {
        let said = history(&scene, &scene.zeus, query).await;
        assert_eq!(
            said,
            (
                403,
                json!({ "error": "not-the-chief", "message": "the chief's history is the chief's to read" })
            ),
            "{query}"
        );
    }
    assert_eq!(all_reads(&scene).len(), before, "no read is written down");
}

/// D2. Nothing in the request names whose history is read: a field naming the chief, another
/// lead or any participant changes no word of the page a lead reads, nor the chief's.
#[tokio::test]
async fn no_field_of_the_request_names_another_s_history() {
    let scene = scene();
    switched(&scene);
    let (lead, token) = a_lead(&scene, "the pages");
    let (other, _) = a_lead(&scene, "the docs");
    lead_switched(&scene, lead.id, "The lead's codeword is fig.");
    lead_switched(&scene, other.id, "The other lead's codeword is kiwi.");
    let chief = scene
        .context
        .ledger
        .borrow()
        .project(scene.project.id)
        .unwrap()
        .unwrap()
        .participants
        .into_iter()
        .find(|p| p.handle == "chief")
        .unwrap();
    let (_, own) = history(&scene, &token, "").await;
    let (_, chiefs) = history(&scene, &scene.chief, "").await;
    for query in [
        "?handle=chief".to_owned(),
        format!("?who={}", chief.id),
        format!("?participant={}", chief.id),
        format!("?participant={}", other.id),
        format!("?lead={}", other.id),
        "?handle=lead-2".to_owned(),
    ] {
        assert_eq!(
            history(&scene, &token, &query).await,
            (200, own.clone()),
            "{query}"
        );
        assert_eq!(
            history(&scene, &scene.chief, &query).await,
            (200, chiefs.clone()),
            "{query}"
        );
    }
}

/// D4. Whose history the route reads is the caller's, by its token's participant id, and no
/// product code reads a coordinator's history, open work or switch by the handle `chief`.
#[test]
fn the_route_reads_the_caller_s_own_history_and_no_product_code_reads_it_by_handle() {
    let route = include_str!("../history.rs");
    let code = route.split("#[cfg(test)]").next().unwrap();
    let mut params: Vec<&str> = code
        .split(".param(\"")
        .skip(1)
        .map(|rest| rest.split('"').next().unwrap())
        .collect();
    params.sort_unstable();
    params.dedup();
    assert_eq!(
        params,
        ["cf", "find", "page", "tools"],
        "the params it reads"
    );
    assert!(
        code.contains(".coordinator_history(project, caller.participant.id)"),
        "{code}"
    );
    for never in ["read_history", "whose", "participant_by_handle"] {
        assert!(!code.contains(never), "{never} in the route");
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found = Vec::new();
    for crate_src in ["cf-engine/src", "cf-daemon/src"] {
        walk(&root.join(crate_src), &mut |path, text| {
            for call in [
                ".chief_history(",
                ".chief_open_work(",
                ".last_switch(",
                ".history_read(",
            ] {
                if text.contains(call) {
                    found.push(format!("{} calls {call}", path.display()));
                }
            }
        });
    }
    assert_eq!(found, Vec::<String>::new());
}

/// Each `.rs` file under `dir`, tests and the `testing` helpers left out.
fn walk(dir: &std::path::Path, each: &mut dyn FnMut(&std::path::Path, &str)) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "tests" && name != "testing" {
                walk(&path, each);
            }
        } else if name.ends_with(".rs") && name != "tests.rs" && name != "testing.rs" {
            let text = std::fs::read_to_string(&path).unwrap();
            let code = text.split("#[cfg(test)]").next().unwrap();
            each(&path, code);
        }
    }
}

/// D6. A read through the route is written down for its reader: the chief's as it always was,
/// a lead's with whose it was.
#[tokio::test]
async fn each_read_is_written_down_for_its_reader() {
    let scene = scene();
    switched(&scene);
    let (lead, token) = a_lead(&scene, "the pages");
    lead_switched(&scene, lead.id, "The lead's codeword is fig.");
    let (status, _) = history(&scene, &scene.chief, "?page=1&find=plum&tools=1").await;
    assert_eq!(status, 200);
    let (status, _) = history(&scene, &token, "?page=1&find=fig").await;
    assert_eq!(status, 200);
    assert_eq!(
        all_reads(&scene),
        [
            (
                "chief.history.read".to_owned(),
                json!({ "page": 1, "find": "plum", "tools": true })
            ),
            (
                "lead.history.read".to_owned(),
                json!({ "participant": lead.id, "handle": "lead-1", "page": 1, "find": "fig", "tools": false })
            ),
        ]
    );
}

/// Every read of a history the ledger wrote down, the chief's and a lead's, with its data.
fn all_reads(scene: &Scene) -> Vec<(String, Value)> {
    scene
        .context
        .ledger
        .borrow()
        .events(scene.project.id, 0, 500)
        .unwrap()
        .into_iter()
        .filter(|event| event.kind.ends_with(".history.read"))
        .map(|event| (event.kind, event.data))
        .collect()
}

/// A lead that said `words` in a window the person then switched to another harness.
fn lead_switched(scene: &Scene, lead: i64, words: &str) {
    let mut ledger = scene.context.ledger.borrow_mut();
    let old = ledger.start_conversation(lead, "claude-code").unwrap();
    ledger
        .copy_transcript(
            old.id,
            &[
                json!({ "id": "u1", "role": "user", "text": "Plan the pages", "complete": true }),
                json!({ "id": "a1", "role": "assistant", "text": words, "complete": true }),
            ],
            0,
        )
        .unwrap();
    ledger
        .switch_coordinator(
            scene.project.id,
            lead,
            &ChiefSwitch {
                harness: "codex".to_owned(),
                model: "gpt-6.1-sol".to_owned(),
                effort: None,
                cut: false,
                model_name: None,
            },
        )
        .unwrap();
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

/// A lead of the scene's project, and a token its window would hold.
fn a_lead(scene: &Scene, scope: &str) -> (cf_ledger::ParticipantView, String) {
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
                scope: scope.to_owned(),
                own_hands: false,
            },
        )
        .unwrap();
    let token = scene
        .context
        .credentials
        .issue(scene.project.id, lead.id)
        .unwrap();
    (lead, token)
}

/// D3. A header in the chief's earlier conversation that names mail between two leads (a
/// line the person typed or pasted there) prints only that the message is no longer on record:
/// the chief neither sent nor received it, so none of its words or its sender is read out. Red
/// on main: the lookup was filtered by project alone, and printed the gist of any message.
#[tokio::test]
async fn a_header_naming_another_s_mail_prints_none_of_its_words() {
    let scene = scene();
    a_lead(&scene, "the pages");
    a_lead(&scene, "the docs");
    let mail = scene
        .context
        .ledger
        .borrow_mut()
        .note(
            scene.project.id,
            &cf_ledger::NewNote {
                from: Some("lead-1".to_owned()),
                to: "lead-2".to_owned(),
                body: "The Zanzibar keys are in the vault".to_owned(),
                task: None,
            },
        )
        .unwrap();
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
        let named = format!("[ConsensFlow m-{} · note from @lead-1]", mail.id);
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
    let (status, said) = history(&scene, &scene.chief, "").await;
    assert_eq!(status, 200);
    let text = said["text"].as_str().unwrap();
    assert!(
        text.contains(&format!(
            "· m-{}: a message ConsensFlow delivered (no longer on record)",
            mail.id
        )),
        "{text}"
    );
    assert!(!text.contains("Zanzibar"), "{text}");
    assert!(!text.contains("@lead-1"), "{text}");
}
