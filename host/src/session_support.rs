//! Small per-session helpers of the serve loop: local clipboard polling and the session log
//! markers. Moved out of `main.rs` unchanged.
use super::{info, Duration, InputSink, Instant, Signaling};
use bubbleplay_host::clipboard::{chunk_text, ClipboardContent, HOST_CHUNK_BYTES};

/// Host-to-browser clipboard sync for the unprivileged local host. Text
/// copied while no viewer is live is never sent: each gap re-baselines.
#[derive(Default)]
pub(super) struct LocalClipboardPoll {
    next_poll: Option<Instant>,
    live: bool,
    id: u32,
}

impl LocalClipboardPoll {
    const INTERVAL: Duration = Duration::from_millis(300);

    pub(super) fn poll(
        &mut self,
        viewer_live: bool,
        now: Instant,
        input: &mut InputSink,
        signaling: &mut Signaling,
    ) {
        if !viewer_live {
            self.live = false;
            return;
        }
        if self.live && self.next_poll.is_some_and(|at| now < at) {
            // Between polls only the notice goes: the viewer hears of a copy as soon as the
            // worker has seen it. The content waits for the next poll.
            let copied = input.take_clipboard_copied();
            let out = self.outgoing(copied, None);
            Self::send(out, signaling);
            return;
        }
        let reset = !std::mem::replace(&mut self.live, true);
        self.next_poll = Some(now + Self::INTERVAL);
        let content = input.poll_clipboard(reset);
        let copied = input.take_clipboard_copied();
        let out = self.outgoing(copied, content);
        Self::send(out, signaling);
    }

    fn send(outgoing: Vec<Outgoing>, signaling: &mut Signaling) {
        for out in outgoing {
            match out {
                Outgoing::Copied => signaling.send_clipboard_copied(),
                Outgoing::Chunk {
                    id,
                    index,
                    count,
                    text,
                    png,
                } => {
                    signaling.send_clipboard_content_chunk(id, index, count, &text, png);
                }
            }
        }
    }

    /// What one poll sends: the copy notice first, before the content's chunks (and alone for a
    /// copy that has no text or image, such as files).
    fn outgoing(&mut self, copied: bool, content: Option<ClipboardContent>) -> Vec<Outgoing> {
        let mut out = Vec::new();
        if copied {
            out.push(Outgoing::Copied);
        }
        let Some(content) = content else {
            return out;
        };
        self.id = self.id.wrapping_add(1);
        let (png, text) = content.wire();
        let chunks = chunk_text(&text, HOST_CHUNK_BYTES);
        let count = chunks.len() as u16;
        for (index, chunk) in chunks.into_iter().enumerate() {
            out.push(Outgoing::Chunk {
                id: self.id,
                index: index as u16,
                count,
                text: chunk.to_owned(),
                png,
            });
        }
        out
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Outgoing {
    Copied,
    Chunk {
        id: u32,
        index: u16,
        count: u16,
        text: String,
        png: bool,
    },
}

/// Clears the log's active session id when the serve loop ends, however it ends.
pub(super) struct SessionLogScope;

impl Drop for SessionLogScope {
    fn drop(&mut self) {
        bubbleplay_host::logging::set_session(None);
    }
}

/// One info line per viewer session that used monitor previews.
pub(super) fn log_preview_summary(stats: bubbleplay_host::monitor_preview_capture::ServiceStats) {
    info!(
        sent = stats.sender.sent,
        bytes = stats.sender.bytes,
        skipped_unchanged = stats.sender.skipped_unchanged,
        skipped_gated = stats.sender.skipped_gated,
        skipped_budget = stats.sender.skipped_budget,
        capture_failures = stats.capture_failures,
        max_capture_ms = stats.max_capture_ms,
        "monitor previews: session summary"
    );
}

/// Logs the tray's viewer markers: "viewer session started" once a viewer's
/// media transport (RTC or WSS) is first up in this session, and "viewer
/// session ended" when the session ends by any path (peer left, error). The
/// tray uses these edges for lifecycle logging; current admin demand is
/// published independently so filtering INFO cannot suppress startup.
#[derive(Default)]
pub(super) struct ViewerSessionLog {
    live: bool,
}

impl ViewerSessionLog {
    pub(super) fn observe(&mut self, connected: bool) {
        if connected && !self.live {
            self.live = true;
            info!(
                "{}",
                bubbleplay_host::admin_agent::client::VIEWER_STARTED_MARKER
            );
        } else if !connected && self.live {
            self.live = false;
            info!(
                "{}",
                bubbleplay_host::admin_agent::client::VIEWER_ENDED_MARKER
            );
        }
    }
}

impl Drop for ViewerSessionLog {
    fn drop(&mut self) {
        if self.live {
            info!(
                "{}",
                bubbleplay_host::admin_agent::client::VIEWER_ENDED_MARKER
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The viewer hears of a PC copy before its content, and a copy without text or image (files)
    /// is still announced.
    #[test]
    fn the_copy_notice_comes_before_the_content_and_files_get_only_the_notice() {
        let mut poll = LocalClipboardPoll::default();
        let out = poll.outgoing(true, Some(ClipboardContent::Text("hi".into())));
        assert_eq!(out.len(), 2);
        assert_eq!(out[0], Outgoing::Copied);
        assert!(matches!(
            &out[1],
            Outgoing::Chunk {
                index: 0,
                count: 1,
                png: false,
                ..
            }
        ));
        assert_eq!(poll.outgoing(true, None), vec![Outgoing::Copied]);
        assert!(poll.outgoing(false, None).is_empty());
    }
}
