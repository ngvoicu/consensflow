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
