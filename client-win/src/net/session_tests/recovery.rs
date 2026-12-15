//! Video recovery: decoder errors and keyframe requests.

use super::*;
use crate::net::input::InputLink;

#[test]
fn decode_error_resets_the_decoder_and_requests_a_sanitized_keyframe() {
    let steps = vec![key(1), Step::Pause(Duration::from_millis(300))];
    let mut first = scenario(EPOCH_A, steps);
    first.host_present = true;
    let input = InputLink::new(Arc::new(|| {}));
    let link = input.clone();
    let h = start_config(vec![first], timing(), 8, |config| {
        config.input = Some(input)
    });
    let _ = until_frame(&h.events);
    let presented = DecoderFeedback::Presented {
        local_epoch: 1,
        generation: 7,
        seq: 1,
    };
    h.feedback.send(presented).unwrap();
    wait_for(|| link.snapshot().ready);
    let closes = link.snapshot().gate_closes;
    h.feedback
        .send(DecoderFeedback::DecodeError {
            local_epoch: 1,
            reason: "bad codec!".to_owned(),
        })
        .unwrap();
    assert_eq!(next_event(&h.events), reset(1, "bad-codec-"));
    wait_for(|| h.stats.snapshot().keyframe_requests >= 1);
    // Video recovery never closes input: a held key survives a decoder error or a lost packet.
    assert!(link.snapshot().ready && link.snapshot().gate_closes == closes);
    let seen = collect_until(&h.relay.log, |item| match item {
        Logged::Text { path, text } if path == "/media-ws" => serde_json::from_str::<Value>(text)
            .is_ok_and(|message| {
                message["type"] == "keyframe" && message["reason"] == "bad-codec-"
            }),
        _ => false,
    });
    assert_eq!(keyframe_reasons(&seen), vec!["bad-codec-".to_owned()]);
    h.finish().expect("clean stop");
}

#[test]
fn keyframe_requests_are_throttled_and_repeat_while_the_gate_waits() {
    let steps = vec![
        key(1),
        delta(3),
        Step::Pause(Duration::from_millis(100)),
        delta(5),
        Step::Pause(Duration::from_millis(100)),
        delta(7),
        Step::Pause(Duration::from_millis(400)),
    ];
    let h = start(vec![scenario(EPOCH_A, steps)], timing(), 16);
    let _ = until_frame(&h.events);
    wait_for(|| h.stats.snapshot().keyframe_requests >= 1);
    thread::sleep(Duration::from_millis(100));
    assert_eq!(
        h.stats.snapshot().keyframe_requests,
        1,
        "a second request inside 250 ms is throttled"
    );
    // The repeat timer can fire before the last delta arrives: await both outcomes.
    wait_for(|| {
        let snapshot = h.stats.snapshot();
        snapshot.keyframe_requests >= 2 && snapshot.gate_drops >= 3
    });
    assert!(h.stats.snapshot().gate_drops >= 3);
    h.finish().expect("clean stop");
}
