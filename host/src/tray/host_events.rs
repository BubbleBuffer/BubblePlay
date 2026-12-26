//! The host's lifecycle as the tray sees it: events read from the lines the host prints.

/// Host lifecycle events observed by the supervisor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostEvent {
    Started,
    /// The host logged its signaling registration line.
    Registered,
    /// The host logged that this registration is over; it registers again by itself.
    Unregistered,
    /// The host logged that a viewer's media transport is up.
    ViewerStarted,
    /// The host logged that the viewer session ended.
    ViewerEnded,
    Exited,
}

/// What the host (`main.rs`) logs right after it marks the relay offline: the connection failed, or it was given
/// back after a session.
const SERVE_FAILED_MARKER: &str = "serve session failed — retrying";
const SERVE_ENDED_MARKER: &str = "session ended — waiting for next client";

/// The event a host output line signals, if any.
pub fn line_event(line: &[u8]) -> Option<HostEvent> {
    use bubbleplay_host::admin_agent::client::{VIEWER_ENDED_MARKER, VIEWER_STARTED_MARKER};
    [
        (
            bubbleplay_host::signaling::REGISTERED_MARKER,
            HostEvent::Registered,
        ),
        (VIEWER_STARTED_MARKER, HostEvent::ViewerStarted),
        (VIEWER_ENDED_MARKER, HostEvent::ViewerEnded),
        (SERVE_FAILED_MARKER, HostEvent::Unregistered),
        (SERVE_ENDED_MARKER, HostEvent::Unregistered),
    ]
    .into_iter()
    .find(|(marker, _)| {
        line.windows(marker.len())
            .any(|window| window == marker.as_bytes())
    })
    .map(|(_, event)| event)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_lines_map_to_events() {
        let line = |text: &str| line_event(text.as_bytes());
        assert_eq!(
            line(&format!(
                "2026-09-30T10:00:00Z  INFO bubbleplay_host::signaling: {}\n",
                bubbleplay_host::signaling::REGISTERED_MARKER
            )),
            Some(HostEvent::Registered)
        );
        assert_eq!(
            line("2026-09-30T10:00:01Z  INFO bubbleplay_host: viewer session started\n"),
            Some(HostEvent::ViewerStarted)
        );
        assert_eq!(
            line("2026-09-30T10:00:02Z  INFO bubbleplay_host: viewer session ended\n"),
            Some(HostEvent::ViewerEnded)
        );
        // Both lines are the host's own text, with the target and level the log puts before them.
        let host = include_str!("../main.rs");
        for marker in [SERVE_FAILED_MARKER, SERVE_ENDED_MARKER] {
            assert!(host.contains(marker), "the host logs {marker:?}");
            assert_eq!(
                line(&format!(
                    "2026-09-30T10:00:03Z  INFO bubbleplay_host: {marker}\n"
                )),
                Some(HostEvent::Unregistered)
            );
        }
        assert_eq!(line(""), None);
    }
}
