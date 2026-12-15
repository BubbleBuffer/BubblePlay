//! The popup that asks the PC's owner to let a device in ("ask first" devices).
//!
//! It implements the access half of the UI side of [`crate::devices_ui_api`]:
//! [`DevicesEvent::AccessRequest`] and [`DevicesEvent::AccessEnded`] in,
//! [`DevicesCommand::AccessAllow`] and [`DevicesCommand::AccessDeny`] out. The popups are their
//! own topmost windows on their own thread, so they show with no BubblePlay window open. The
//! model is plain Rust and unit-tested; the Win32 shell is in `window`. Layout, colours and
//! wording follow the Devices window (`docs/design/devices-window-mockup.html`).

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::Duration;

use crate::devices_pipe::{DevicesPipeHandle, TeeDevicesUi};
use crate::devices_ui_api::{run_ui, DevicesCommand, DevicesEvent, DevicesUi, LogDevicesUi};
use crate::devices_window::DevicesWindow;

mod model;
#[cfg(test)]
mod tests;
mod text;
mod window;

pub use model::{popup_capacity, popup_origin, Answer, Change, Prompt, Prompts, DEFAULT_ANSWER};

/// Drops a result on purpose: a failed Win32 call here has nothing left to undo.
pub(crate) fn ignore<T>(_value: T) {}

/// The access popups. Events go in through [`DevicesUi::show`]; answers leave on the command
/// channel the Devices window uses.
pub struct AccessPrompt {
    shared: Arc<window::Shared>,
}

impl AccessPrompt {
    /// Starts the popup thread. If it cannot start, events are dropped and the host's own
    /// 30-second timeout still answers every request.
    pub fn new(commands: Sender<DevicesCommand>) -> Self {
        let shared = Arc::new(window::Shared::new(commands));
        let (ready_tx, ready_rx): (Sender<()>, Receiver<()>) = mpsc::channel();
        let thread_shared = Arc::clone(&shared);
        let spawned = std::thread::Builder::new()
            .name("access-prompt".into())
            .spawn(move || window::prompt_thread(thread_shared, ready_tx));
        if spawned.is_ok() {
            ignore(ready_rx.recv_timeout(Duration::from_secs(2)));
        }
        Self { shared }
    }

    /// Whether the popups care about this event.
    pub fn wants(event: &DevicesEvent) -> bool {
        matches!(
            event,
            DevicesEvent::AccessRequest { .. } | DevicesEvent::AccessEnded { .. }
        )
    }
}

impl DevicesUi for AccessPrompt {
    fn show(&mut self, event: DevicesEvent) {
        if Self::wants(&event) {
            self.shared.push(event);
        }
    }
}

/// Gives every event to `ui`, and the access events to the popups as well.
pub struct PromptedUi<U> {
    pub ui: U,
    pub prompt: AccessPrompt,
}

impl<U: DevicesUi> DevicesUi for PromptedUi<U> {
    fn show(&mut self, event: DevicesEvent) {
        if AccessPrompt::wants(&event) {
            self.prompt.show(event.clone());
        }
        self.ui.show(event);
    }
}

/// The host's UI loop: events go to the Devices window and the pipe (or the log when there is no
/// window), and the access events also to the popups. Returns when the host drops its end.
pub fn run_devices_ui(
    window: Option<DevicesWindow>,
    pipe: Option<DevicesPipeHandle>,
    commands: Sender<DevicesCommand>,
    events: Receiver<DevicesEvent>,
) {
    let prompt = AccessPrompt::new(commands);
    match window {
        Some(window) => run_ui(
            PromptedUi {
                ui: TeeDevicesUi { ui: window, pipe },
                prompt,
            },
            events,
        ),
        None => run_ui(
            PromptedUi {
                ui: LogDevicesUi,
                prompt,
            },
            events,
        ),
    }
}
