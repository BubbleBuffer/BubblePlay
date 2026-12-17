//! The host-to-viewer side of the clipboard: polling the worker and applying its completions.

use super::*;

impl InputSink {
    /// New host clipboard text since the previous poll (never echoes text
    /// this sink set from the browser). `reset` starts a new baseline.
    pub fn poll_clipboard(&mut self, reset: bool) -> Option<clipboard::ClipboardContent> {
        if self.secure_desktop {
            return None;
        }
        if reset {
            // Establish an outgoing baseline without cancelling clipboard
            // writes already accepted from this viewer. Session/release gates
            // invalidate their own epochs separately.
            let sync = self.clipboard.as_mut()?;
            sync.content = None;
            sync.copied = false;
            sync.reset_pending = true;
        }
        self.finish_clipboard();
        let sync = self.clipboard.as_mut()?;
        if !sync.poll_pending {
            sync.poll_pending = sync.worker.as_ref().is_some_and(|worker| {
                worker.submit(ClipboardCommand::Poll {
                    epoch: sync.epoch,
                    reset: sync.reset_pending,
                })
            });
            if sync.poll_pending {
                sync.reset_pending = false;
            }
        }
        sync.content.take()
    }

    /// Whether a PC copy the host did not make was seen since the last call (never on the secure
    /// desktop, never after a reset). The viewer is told right away, before the copy's content.
    pub fn take_clipboard_copied(&mut self) -> bool {
        self.finish_clipboard();
        let secure = self.secure_desktop;
        self.clipboard
            .as_mut()
            .is_some_and(|sync| std::mem::take(&mut sync.copied) && !secure)
    }

    /// Only nonblocking queue reads run on the input owner. A delayed clipboard
    /// renderer must never prevent clicking another window or pressing Alt+Tab.
    pub fn finish_clipboard(&mut self) {
        self.finish_clipboard_with_identity(foreground_identity);
    }

    pub(super) fn finish_clipboard_with_identity(&mut self, foreground: impl Fn() -> (isize, u32)) {
        let mut paste = false;
        if let Some(sync) = self.clipboard.as_mut() {
            while let Some(completion) = sync.worker.as_ref().and_then(ClipboardWorker::try_recv) {
                match completion {
                    Completion::Polled {
                        epoch,
                        content,
                        copied,
                    } if epoch == sync.epoch => {
                        sync.poll_pending = false;
                        if !sync.reset_pending {
                            sync.content = content;
                            sync.copied |= copied;
                        }
                    }
                    Completion::Written { epoch, id, success } if epoch == sync.epoch => {
                        if sync.paste.as_ref().is_some_and(|pending| pending.id == id) {
                            let pending = sync.paste.take().unwrap();
                            paste = success
                                && Instant::now() < pending.expires
                                && pending.foreground.0 != 0
                                && foreground() == pending.foreground;
                            if !paste {
                                debug!("delayed clipboard paste cancelled (write, expiry or focus changed)");
                            }
                        }
                        if !success {
                            warn!("host clipboard write failed; paste cancelled");
                        }
                    }
                    _ => {}
                }
            }
        }
        if paste && !self.secure_desktop && !crate::native_file_drop::drag_active() {
            self.paste_with_operation("clipboard-paste");
        }
    }
}
