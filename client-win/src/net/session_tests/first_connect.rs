use super::*;

/// A first connect against a relay that never lets it in ends with the last error and not in endless
/// reconnecting; the app reads that error as "The relay could not be reached".
#[test]
fn a_first_connect_to_a_dead_relay_ends_with_its_error() {
    let refused = || Scenario {
        refuse: Some(503),
        ..Scenario::new(EPOCH_A)
    };
    let timing = Timing {
        first_connect_budget: Duration::from_millis(300),
        ..timing()
    };
    let mut h = start((0..60).map(|_| refused()).collect(), timing, 8);
    let error = h.join().expect_err("a first connect gives up");
    assert!(error.to_string().contains("503"), "{error}");
    assert_eq!(
        crate::net::classify_connect_error(&error.to_string()),
        crate::model::ConnError::RelayUnreachable
    );
}
