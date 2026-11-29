use super::*;
use serde_json::json;

/// The refusal on a system whose version is `running`.
fn refusal(document: &Value, platform: Platform, running: &str) -> Option<String> {
    super::refusal(document, platform, Some(running))
}

fn feed(minimum: Value) -> Value {
    json!({"version": "3.0.8", "consensflow": {"minimum_system": minimum}})
}

#[test]
fn a_mac_below_the_minimum_refuses_with_both_versions_named() {
    let said = refusal(&feed(json!({"macos": "15.4"})), MACOS, "14.6");
    assert_eq!(
        said.as_deref(),
        Some("This update needs macOS 15.4 or later. This Mac has macOS 14.6.")
    );
}

#[test]
fn a_mac_at_or_above_the_minimum_installs() {
    for running in ["15.4", "15.4.0", "15.5", "26.0", "26.1.2", "27"] {
        assert_eq!(
            refusal(&feed(json!({"macos": "15.4"})), MACOS, running),
            None,
            "{running}"
        );
    }
    assert!(refusal(&feed(json!({"macos": "15.4"})), MACOS, "15.3.9").is_some());
    assert!(refusal(&feed(json!({"macos": "15.4"})), MACOS, "15").is_some());
}

#[test]
fn a_feed_without_the_field_refuses_nothing() {
    assert_eq!(refusal(&json!({"version": "3.0.8"}), MACOS, "10.15"), None);
    assert_eq!(refusal(&feed(json!({})), MACOS, "10.15"), None);
    assert_eq!(
        refusal(
            &json!({"consensflow": {"verified_harnesses": {}}}),
            MACOS,
            "10.15"
        ),
        None
    );
}

#[test]
fn a_declared_minimum_that_cannot_be_read_refuses_the_update() {
    let wrong = [
        json!({"macos": "fifteen"}),
        json!({"macos": 15.4}),
        json!({"macos": null}),
        json!({"macos": "15.4-beta"}),
        json!({"macos": "+15"}),
        json!({"macos": ""}),
        json!({"macos": ["15", "4"]}),
        json!({"macos": "99999999999999999999999"}),
        json!("15.4"),
        json!(["macos"]),
    ];
    for minimum in wrong {
        let said = refusal(&feed(minimum.clone()), MACOS, "26.0");
        let said = said.unwrap_or_else(|| panic!("{minimum} was let through"));
        assert!(
            said.contains("could not be read") && said.contains("releases/tag/v3.0.8"),
            "{said}"
        );
    }
}

#[test]
fn a_feed_that_names_no_minimum_for_this_platform_refuses_nothing() {
    assert_eq!(refusal(&json!({"version": "3.0.8"}), MACOS, "10.15"), None);
    assert_eq!(refusal(&feed(json!({})), MACOS, "10.15"), None);
    assert_eq!(
        refusal(&feed(json!({"windows": "10.0.1"})), MACOS, "10.15"),
        None
    );
    assert_eq!(refusal(&feed(json!({"macos": 5})), WINDOWS, "10.0.1"), None);
}

#[test]
fn a_version_with_a_suffix_is_compared_by_its_numbers() {
    assert!(refusal(&feed(json!({"macos": "15.4"})), MACOS, "14.6-beta").is_some());
    assert_eq!(
        refusal(&feed(json!({"macos": "15.4"})), MACOS, "15.4-beta"),
        None
    );
}

#[test]
fn a_version_that_has_no_numbers_refuses_the_update() {
    for running in ["", "beta", ".", "-1"] {
        let said = refusal(&feed(json!({"macos": "15.4"})), MACOS, running)
            .unwrap_or_else(|| panic!("{running:?} was let through"));
        assert!(
            said.contains("could not be read") && said.contains("releases/tag/v3.0.8"),
            "{said}"
        );
    }
}

#[test]
fn each_platform_reads_its_own_minimum() {
    let both = feed(json!({"macos": "15.4", "windows": "10.0.19045"}));
    assert_eq!(refusal(&both, MACOS, "26.0"), None);
    assert_eq!(
        refusal(&both, WINDOWS, "10.0.17763").as_deref(),
        Some("This update needs Windows 10.0.19045 or later. This PC has Windows 10.0.17763.")
    );
    assert_eq!(refusal(&both, WINDOWS, "10.0.22631"), None);
    assert_eq!(
        refusal(&feed(json!({"macos": "99"})), WINDOWS, "10.0.1"),
        None
    );
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn this_system_names_its_version_in_numbers_the_check_compares() {
    let version = running_version().expect("the system's version");
    let parts = running_numbers(&version).unwrap_or_else(|| panic!("not numbers: {version}"));
    assert!(parts[0] >= 10, "{version}");
    assert_eq!(
        refusal(
            &json!({"consensflow": {"minimum_system": {THIS.key: "1"}}}),
            THIS,
            &version
        ),
        None
    );
}
