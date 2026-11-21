use super::*;

const LISTED: &str = "Fetching available models...\n\
gemini-4-neon-xhigh            Gemini 4 Neon (XHigh)\n\
gemini-4-neon-high             Gemini 4 Neon (High)\n\
gemini-3.6-flash-medium        Gemini 3.6 Flash (Medium)\n\
...\n";

#[test]
fn each_line_of_the_list_is_a_model_with_its_slug_and_label() {
    let listing = parse(LISTED, 7).unwrap();
    let ids: Vec<&str> = listing.models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "gemini-4-neon-xhigh",
            "gemini-4-neon-high",
            "gemini-3.6-flash-medium"
        ]
    );
    assert_eq!(listing.models[1].label, "Gemini 4 Neon (High)");
    assert!(listing.models.iter().all(|m| m.efforts.is_empty()));
    assert_eq!(listing.read_at, Some(7));
}

#[test]
fn a_sign_in_refusal_or_an_empty_list_is_no_listing() {
    let refused = parse("Error: Please sign in to view available models.\n", 0).unwrap_err();
    assert_eq!(refused, "agy lists no model");
    assert!(parse("", 0).is_err());
}

#[test]
fn only_a_refusal_naming_the_asked_model_is_a_model_gone() {
    let words = "invalid model selection: model foo is not recognized as a known model or custom model in settings";
    assert!(gone(words, "foo"));
    assert!(!gone(words, "bar"));
    assert!(!gone("rate limited", "foo"));
}

#[test]
fn the_list_agy_printed_for_a_signed_in_account_names_gpt_oss_120b() {
    let file =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/agy/live/models.txt");
    let listing = parse(&std::fs::read_to_string(file).unwrap(), 1).unwrap();
    assert_eq!(listing.models.len(), 6);
    let oss = listing
        .models
        .iter()
        .find(|model| model.id == "gpt-oss-120b-medium")
        .unwrap();
    assert_eq!(oss.label, "GPT-OSS 120B (Medium)");
}
