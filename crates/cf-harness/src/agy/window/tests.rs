use super::*;

#[test]
fn the_conversation_is_the_first_an_event_names_at_its_top_or_in_its_payload() {
    assert_eq!(conversation_in(""), None);
    assert_eq!(
        conversation_in("{\"event\":\"Stop\",\"payload\":\"x\"}\n{\"event\":\"SessionStart\",\"payload\":{\"conversation_id\":\"c-1\"}}\n"),
        Some("c-1".to_owned())
    );
    assert_eq!(
        conversation_in(
            "{\"event\":\"SessionStart\",\"conversationId\":\"c-2\",\"payload\":{}}\nnot json\n"
        ),
        Some("c-2".to_owned())
    );
    assert_eq!(
        conversation_in("{\"event\":\"SessionStart\",\"payload\":{\"conversation_id\":\"\"}}"),
        None
    );
}

fn screen(text: &str) -> Vec<String> {
    text.lines().map(str::to_owned).collect()
}

/// The last rows of `live/trust`, as agy drew them.
const TRUST_ON_YES: &str = "Accessing workspace:\n\n/work/proj\n\nDo you trust the contents of this project?\n\nAntigravity CLI requires permission to read, edit, and execute files here.\n\n> Yes, I trust this folder\n  No, exit\n\n  ↑/↓ Navigate · enter Confirm";

#[test]
fn the_trust_dialog_is_answered_toward_yes_by_the_key_its_choice_needs() {
    assert_eq!(
        trust_question(&screen(TRUST_ON_YES)),
        Some(Question::Toward(ENTER))
    );
    let on_no = TRUST_ON_YES
        .replace("> Yes, I trust", "  Yes, I trust")
        .replace("  No, exit", "> No, exit");
    assert_eq!(
        trust_question(&screen(&on_no)),
        Some(Question::Toward(DOWN))
    );
    assert_eq!(trust_question(&screen("> hello\n? for shortcuts")), None);
}

/// The footers of `live/ok`: at rest `? for shortcuts`, at work `esc to cancel` over the
/// spinner's line.
#[test]
fn a_window_is_at_rest_by_its_footer_and_not_while_it_works_or_asks_to_trust() {
    let rest = "──────\n>\n──────\n? for shortcutsauto · GPT-OSS 120B (Medium)";
    let work = "⣷  Generating...\n──────\n>\n──────\nesc to cancelauto · GPT-OSS 120B (Medium)";
    assert!(at_rest(&screen(rest)));
    assert!(!at_rest(&screen(work)));
    // A redraw caught halfway can show both footers: the work sign wins.
    assert!(!at_rest(&screen(&format!("{work}\n{rest}"))));
    assert!(!at_rest(&screen(TRUST_ON_YES)));
    assert!(!at_rest(&[]));
}
