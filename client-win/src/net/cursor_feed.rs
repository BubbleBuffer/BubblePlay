//! The PC's cursor on its own light path to the shell: the newest sample only, and a wake that
//! fires once per sample burst, only while the shell wants it (the view is zoomed and follows
//! the cursor). The full state snapshot keeps its own, slower rhythm.
use std::sync::{
    atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering},
    Arc, Mutex,
};

const SHOWN: u64 = 1 << 32;
/// What keeps the view still: a mouse button is down, or files are dragged over the picture.
const BUTTON: u8 = 1;
const DRAG: u8 = 2;
const DROP: u8 = 4;

type Hook = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
pub struct CursorFeed {
    /// `SHOWN`, x and y of the newest sample (Q16 over the desktop).
    latest: AtomicU64,
    wanted: AtomicBool,
    /// A mouse button is down or files are dragged over the picture: the view stands still, so
    /// the release lands where the press did and a drop where its preview showed.
    held: AtomicU8,
    /// A wake went out and [`Self::take`] has not read since.
    pending: AtomicBool,
    hook: Mutex<Option<Hook>>,
}

impl CursorFeed {
    /// The function woken when a new position is waiting. It may run on any thread.
    pub fn set_hook(&self, hook: Hook) {
        *self.hook.lock().unwrap_or_else(|e| e.into_inner()) = Some(hook);
    }

    /// A mouse button went down or came up. While one is down no wake goes out; the newest
    /// position is kept and wakes the shell once on release.
    pub fn hold(&self, on: bool) {
        self.set_held(BUTTON, on);
    }

    /// Files are dragged over the picture (or the drag ended, was dropped or cancelled): the same
    /// stillness as a held button.
    pub fn hold_drag(&self, on: bool) {
        self.set_held(DRAG, on);
    }

    /// Files were dropped and are on their way to the PC, which checks the view they were dropped
    /// in when the first offer arrives: the view stays still until then.
    pub fn hold_drop(&self, on: bool) {
        self.set_held(DROP, on);
    }

    fn set_held(&self, bit: u8, on: bool) {
        let before = if on {
            self.held.fetch_or(bit, Ordering::AcqRel)
        } else {
            self.held.fetch_and(!bit, Ordering::AcqRel)
        };
        if on || before & bit == 0 || before & !bit != 0 {
            return;
        }
        if self.wanted.load(Ordering::Acquire) && !self.pending.swap(true, Ordering::AcqRel) {
            let hook = self.hook.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if let Some(hook) = hook {
                hook();
            }
        }
    }

    /// Whether the shell wants wakes at all.
    pub fn want(&self, on: bool) {
        self.wanted.store(on, Ordering::Release);
        if !on {
            self.pending.store(false, Ordering::Release);
        }
    }

    /// A sample from the PC. Wakes the shell unless it is not wanted, the position is the one
    /// already held, or a wake is still unread.
    pub(crate) fn publish(&self, x: u16, y: u16, shown: bool) {
        let value = (u64::from(x) << 16) | u64::from(y) | if shown { SHOWN } else { 0 };
        if self.latest.swap(value, Ordering::AcqRel) == value
            || !self.wanted.load(Ordering::Acquire)
            || self.held.load(Ordering::Acquire) != 0
            || self.pending.swap(true, Ordering::AcqRel)
        {
            return;
        }
        let hook = self.hook.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(hook) = hook {
            hook();
        }
    }

    /// The newest position as fractions of the desktop, or None while the PC shows no cursor on
    /// the picture. Re-arms the wake.
    pub fn take(&self) -> Option<(f32, f32)> {
        self.pending.store(false, Ordering::Release);
        let value = self.latest.load(Ordering::Acquire);
        (value & SHOWN != 0).then(|| {
            (
                ((value >> 16) & 0xFFFF) as f32 / 65535.0,
                (value & 0xFFFF) as f32 / 65535.0,
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn counted(feed: &CursorFeed) -> Arc<AtomicUsize> {
        let wakes = Arc::new(AtomicUsize::new(0));
        let seen = wakes.clone();
        feed.set_hook(Arc::new(move || {
            seen.fetch_add(1, Ordering::SeqCst);
        }));
        wakes
    }

    #[test]
    fn a_burst_wakes_once_and_reads_the_newest_position() {
        let feed = CursorFeed::default();
        let wakes = counted(&feed);
        feed.want(true);
        for step in 1..=20u16 {
            feed.publish(step * 1000, 100, true);
        }
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        assert_eq!(feed.take(), Some((20000.0 / 65535.0, 100.0 / 65535.0)));
        feed.publish(65535, 0, true);
        assert_eq!(wakes.load(Ordering::SeqCst), 2, "reading re-arms the wake");
    }

    #[test]
    fn a_held_button_keeps_the_view_still_until_release() {
        let feed = CursorFeed::default();
        let wakes = counted(&feed);
        feed.want(true);
        feed.hold(true);
        feed.publish(100, 100, true);
        feed.publish(200, 100, true);
        assert_eq!(
            wakes.load(Ordering::SeqCst),
            0,
            "no wake while a button is down"
        );
        feed.hold(false);
        assert_eq!(wakes.load(Ordering::SeqCst), 1, "one wake on release");
        assert_eq!(feed.take(), Some((200.0 / 65535.0, 100.0 / 65535.0)));
    }

    #[test]
    fn files_dragged_over_the_picture_keep_the_view_still_until_the_drag_ends() {
        let feed = CursorFeed::default();
        let wakes = counted(&feed);
        feed.want(true);
        feed.hold_drag(true);
        feed.hold(true);
        feed.publish(100, 100, true);
        feed.hold(false);
        feed.publish(200, 100, true);
        assert_eq!(wakes.load(Ordering::SeqCst), 0, "drag holds");
        feed.hold_drop(true);
        feed.hold_drag(false);
        assert_eq!(wakes.load(Ordering::SeqCst), 0, "a drop on its way holds");
        feed.hold_drop(false);
        assert_eq!(wakes.load(Ordering::SeqCst), 1, "one wake");
        assert_eq!(feed.take(), Some((200.0 / 65535.0, 100.0 / 65535.0)));
    }

    #[test]
    fn nothing_wakes_while_unwanted_or_when_the_cursor_stands_still() {
        let feed = CursorFeed::default();
        let wakes = counted(&feed);
        feed.publish(10, 10, true);
        assert_eq!(wakes.load(Ordering::SeqCst), 0, "not zoomed");
        feed.want(true);
        feed.publish(10, 10, true);
        assert_eq!(wakes.load(Ordering::SeqCst), 0, "same position");
        feed.publish(11, 10, false);
        assert_eq!(feed.take(), None, "a hidden cursor has no position");
    }
}
