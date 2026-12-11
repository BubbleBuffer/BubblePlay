//! The helper's single Host slot. A host that passed admission always gets the slot: a session
//! still holding it is stale (the same trusted host only reconnects after losing its link) and
//! is told to end, with its pending pipe I/O cancelled. The slot is released by a guard, so
//! every way a session thread ends frees it.
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};
use windows::Win32::{Foundation::HANDLE, System::IO::CancelIoEx};

/// Who holds the slot: its generation, process and raw pipe handle (valid while it holds).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Holder {
    pub generation: u64,
    pub pid: u32,
    pub handle: usize,
}

#[derive(Default)]
struct State {
    last_generation: u64,
    holder: Option<Holder>,
}

#[derive(Default)]
pub struct HostSlot {
    state: Mutex<State>,
    ended: AtomicBool,
}

impl HostSlot {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Take the slot and return the new generation. `retire` runs on the replaced holder while
    /// the slot lock is held: its session cannot release, and so cannot close its pipe, until
    /// `retire` returns, so the handle it is given is still open.
    pub fn claim(&self, pid: u32, handle: usize, retire: impl FnOnce(Holder)) -> u64 {
        let mut state = self.state();
        state.last_generation += 1;
        let generation = state.last_generation;
        let previous = state.holder.replace(Holder {
            generation,
            pid,
            handle,
        });
        if let Some(old) = previous {
            retire(old);
        }
        generation
    }
    /// False once a newer host has taken the slot or the session released it.
    pub fn is_current(&self, generation: u64) -> bool {
        self.state()
            .holder
            .is_some_and(|holder| holder.generation == generation)
    }
    pub fn is_held(&self) -> bool {
        self.state().holder.is_some()
    }
    /// Free the slot if `generation` still holds it; true when it did.
    fn release(&self, generation: u64) -> bool {
        let mut state = self.state();
        if state.holder.is_some_and(|h| h.generation == generation) {
            state.holder = None;
            return true;
        }
        false
    }
    /// True once the current session has ended; the server then stops.
    pub fn ended(&self) -> bool {
        self.ended.load(Ordering::Acquire)
    }
}

/// Holds the slot for one session thread; dropping it (return, error or panic) releases the
/// slot and, if the session was still current, marks the server ended.
pub struct SlotGuard<'a> {
    slot: &'a HostSlot,
    pub generation: u64,
}

impl<'a> SlotGuard<'a> {
    /// Claim the slot for the pipe client `pid`. A replaced session's pipe I/O is cancelled so
    /// a thread blocked on it wakes and sees it is no longer current.
    pub fn take(slot: &'a HostSlot, pid: u32, pipe: HANDLE) -> Self {
        let generation = slot.claim(pid, pipe.0 as usize, |old| {
            tracing::warn!(
                old_client_pid = old.pid,
                new_client_pid = pid,
                same_process = old.pid == pid,
                "secure helper host slot taken over from a stale session"
            );
            // SAFETY: see `claim`: the old session's pipe handle is still open here.
            if let Err(error) = unsafe { CancelIoEx(HANDLE(old.handle as _), None) } {
                tracing::debug!(%error, "the stale session had no pending pipe I/O");
            }
        });
        Self { slot, generation }
    }
}

impl Drop for SlotGuard<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            tracing::error!("secure helper host session thread panicked");
        }
        if self.slot.release(self.generation) {
            self.slot.ended.store(true, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_host_replaces_the_holder_and_the_stale_release_is_inert() {
        let slot = HostSlot::default();
        let mut retired = Vec::new();
        let first = slot.claim(10, 100, |h| retired.push(h));
        assert!(retired.is_empty() && slot.is_current(first));
        let second = slot.claim(10, 200, |h| retired.push(h));
        assert_eq!(retired.iter().map(|h| h.handle).collect::<Vec<_>>(), [100]);
        assert!(!slot.is_current(first) && slot.is_current(second));
        assert!(
            !slot.release(first),
            "stale release must not free the new holder"
        );
        assert!(slot.is_held());
        assert!(slot.release(second) && !slot.is_held());
    }
}
