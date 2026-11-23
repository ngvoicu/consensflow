use super::*;
use serde_json::json;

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
fn a_minimum_or_a_running_version_that_cannot_be_compared_refuses_nothing() {
    assert_eq!(
        refusal(&feed(json!({"macos": "fifteen"})), MACOS, "14.6"),
        None
    );
    assert_eq!(refusal(&feed(json!({"macos": 15})), MACOS, "14.6"), None);
    assert_eq!(refusal(&feed(json!({"macos": "15.4"})), MACOS, ""), None);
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
    let parts = numbers(&version).unwrap_or_else(|| panic!("not numbers: {version}"));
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
