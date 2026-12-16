use super::*;

#[test]
fn monitor_list_carries_follow_as_in_the_fixture() {
    let fixture = follow_fixture();
    let text = fixture["signaling"]["monitorList"]["text"]
        .as_str()
        .unwrap();
    let parsed: SignalMsg = serde_json::from_str(text).unwrap();
    let SignalMsg::MonitorList { monitors, follow } = parsed else {
        panic!("not a monitor-list");
    };
    assert_eq!(follow, Some(true));
    let message = SignalMsg::MonitorList {
        monitors: monitors.clone(),
        follow: Some(true),
    };
    assert_eq!(serde_json::to_string(&message).unwrap(), text);
    // Without the capability the list is serialized as before.
    let legacy = serde_json::to_value(SignalMsg::MonitorList {
        monitors,
        follow: None,
    })
    .unwrap();
    assert!(!legacy.as_object().unwrap().contains_key("follow"));
}
