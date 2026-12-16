use super::*;

#[test]
fn ignored_window_classes_match_the_fixture() {
    let fixture = follow_fixture();
    for class in fixture["ignoredWindowClasses"].as_array().unwrap() {
        assert!(crate::follow_window::is_shell_class(
            class.as_str().unwrap()
        ));
    }
    assert_eq!(
        fixture["sampleIntervalMs"],
        crate::follow_window::SAMPLE_INTERVAL.as_millis() as u64
    );
    assert_eq!(
        fixture["minSwitchIntervalMs"],
        crate::follow_window::MIN_SWITCH_INTERVAL.as_millis() as u64
    );
}
