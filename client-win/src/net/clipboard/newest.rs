//! Which copy is the newest, this computer's or the PC's, so Ctrl+V pastes the one made last.
//!
//! This computer's clipboard sequence number is remembered whenever a PC copy becomes known (and
//! after the app's own writes of the PC's clipboard); a local copy made after that has a different
//! sequence and is the newer one. A Ctrl+C or Ctrl+X sent to the PC counts as a PC copy at once,
//! for [`TENTATIVE`], until the host's notice confirms it: a host that sends notices then lets an
//! unconfirmed one lapse.

use std::time::{Duration, Instant};

/// How long a copy key sent to the PC counts as a PC copy before its notice has to confirm it.
pub(super) const TENTATIVE: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(super) struct Newest {
    /// This computer's clipboard sequence when the PC's last copy became known.
    remembered: Option<u32>,
    /// A copy key went to the PC at this time; the value before it, to go back to.
    tentative: Option<(Instant, Option<u32>)>,
    /// The host announces its copies with `clipboard-copied`.
    pub notice: bool,
    /// The host takes the fresh flag on clipboard text.
    pub recency: bool,
}

impl Newest {
    /// The connection to the same PC restarted: the copy order stays, what the host advertised
    /// is advertised again.
    pub fn reconnected(&mut self) {
        self.notice = false;
        self.recency = false;
    }

    /// A PC copy is known: the local clipboard as it is now is older.
    pub fn pc_copied(&mut self, sequence: u32) {
        self.remembered = Some(sequence);
        self.tentative = None;
    }

    /// The PC's clipboard content or file offer arrived. A host with notices already said so, and
    /// the content may be older than a copy made here since.
    pub fn content_seen(&mut self, sequence: u32) {
        if !self.notice {
            self.pc_copied(sequence);
        }
    }

    /// A plain Ctrl+C or Ctrl+X went to the PC.
    pub fn copy_sent(&mut self, now: Instant, sequence: u32) {
        let before = self.tentative.map_or(self.remembered, |(_, before)| before);
        self.tentative = Some((now, before));
        self.remembered = Some(sequence);
    }

    /// Whether this computer's clipboard, at `sequence`, was copied after the PC's last copy.
    pub fn local_is_newest(&mut self, now: Instant, sequence: u32) -> bool {
        if let Some((at, before)) = self.tentative {
            if now.saturating_duration_since(at) > TENTATIVE {
                self.tentative = None;
                if self.notice {
                    self.remembered = before;
                }
            }
        }
        self.remembered != Some(sequence)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether Ctrl+V pastes this computer's clipboard (true) or the PC's (false).
    #[test]
    fn local_wins_only_when_copied_after_the_pcs_last_copy() {
        let t0 = Instant::now();
        let after = |ms| t0 + Duration::from_millis(ms);
        for notice in [true, false] {
            let mut n = Newest {
                notice,
                ..Newest::default()
            };
            // Nothing known about the PC: the local copy is pasted.
            assert!(n.local_is_newest(t0, 5));
            // A PC copy became known at sequence 5: local is older until it changes.
            n.pc_copied(5);
            assert!(!n.local_is_newest(t0, 5));
            assert!(n.local_is_newest(t0, 6), "copied here afterwards");
            // The PC copies again; local is older again, also at its newer sequence.
            n.pc_copied(6);
            assert!(!n.local_is_newest(t0, 6));
            // Ctrl+C sent to the PC, Ctrl+V before the notice: the PC's copy.
            n.copy_sent(t0, 6);
            assert!(!n.local_is_newest(after(200), 6));
            // The notice confirms it, so it stays past the second.
            n.pc_copied(6);
            assert!(!n.local_is_newest(after(5000), 6));
            // A copy key that is never confirmed: kept without notices, dropped with them.
            n.copy_sent(after(6000), 6);
            n.copy_sent(after(6100), 6);
            assert!(!n.local_is_newest(after(6900), 6));
            assert!(
                !n.local_is_newest(after(7200), 6),
                "back to the sequence before it"
            );
        }
        // The same, from a state where the local copy was newer.
        let mut with_notice = Newest {
            notice: true,
            ..Newest::default()
        };
        with_notice.pc_copied(1);
        assert!(with_notice.local_is_newest(t0, 2));
        with_notice.copy_sent(t0, 2);
        assert!(!with_notice.local_is_newest(after(100), 2));
        assert!(
            with_notice.local_is_newest(after(1500), 2),
            "no notice: the local copy is newer again"
        );
        let mut old_host = Newest::default();
        old_host.pc_copied(1);
        old_host.copy_sent(t0, 2);
        assert!(
            !old_host.local_is_newest(after(1500), 2),
            "no notices to wait for: kept"
        );
        // A reconnect to the same PC keeps the order: older local text does not win over its copy.
        let mut again = Newest { notice: true, ..Newest::default() };
        again.pc_copied(4);
        again.reconnected();
        assert!(!again.local_is_newest(t0, 4) && again.local_is_newest(t0, 5));
        assert!(!again.notice && !again.recency);
        // A host with notices ignores content that arrives after a copy made here.
        with_notice.content_seen(9);
        assert!(with_notice.local_is_newest(after(1500), 9));
        old_host.content_seen(9);
        assert!(!old_host.local_is_newest(after(1500), 9));
    }
}
