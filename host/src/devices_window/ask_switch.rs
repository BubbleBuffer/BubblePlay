//! The per-row "Ask first" switch of the Devices window: a checkbox in every device row that
//! sends [`DevicesCommand::SetAccess`]. The row shows the device's current access; the host
//! answers every change with a fresh list, which rebuilds the rows.

use super::*;
use crate::access_prompt::ignore;
use crate::devices_ui_api::Access;

/// Child ID of the switch in row 0; row `n` is `ID_ASK_BASE + n`.
pub(super) const ID_ASK_BASE: i32 = 30_000;
const BS_AUTOCHECKBOX_: u32 = 0x3;
const BST_CHECKED_: usize = 1;
const BST_UNCHECKED_: usize = 0;
const SWITCH_LABEL: &str = "Ask first";

impl Model {
    /// Whether the device in row `index` makes the PC ask first.
    pub(super) fn row_asks(&self, index: usize) -> Option<bool> {
        self.rows.get(index).map(|row| row.access == Access::Ask)
    }

    /// The command that sets row `index` to ask (`true`) or open access; `None` when the row
    /// already has that setting or does not exist.
    pub(super) fn access_command(&self, index: usize, ask: bool) -> Option<DevicesCommand> {
        let row = self.rows.get(index)?;
        let access = if ask { Access::Ask } else { Access::Open };
        (row.access != access).then(|| DevicesCommand::SetAccess(row.id.clone(), access))
    }
}

impl Ui {
    /// Makes the switch of row `index` inside the list container, set to the row's access.
    pub(super) unsafe fn make_ask_switch(
        &self,
        container: HWND,
        instance: HINSTANCE,
        index: usize,
    ) -> Option<HWND> {
        let asks = self.model.borrow().row_asks(index)?;
        let text = wide(SWITCH_LABEL);
        let switch = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("BUTTON"),
            PCWSTR(text.as_ptr()),
            WS_CHILD
                | WS_VISIBLE
                | WS_CLIPSIBLINGS
                | WINDOW_STYLE(BS_AUTOCHECKBOX_ | BS_NOTIFY_ | WS_TABSTOP.0),
            0,
            0,
            0,
            0,
            Some(container),
            Some(HMENU((ID_ASK_BASE + index as i32) as usize as *mut _)),
            Some(instance),
            None,
        )
        .ok()?;
        let font = self.fonts.borrow().get(FontKind::Message).0 as usize;
        ignore(SendMessageW(
            switch,
            WM_SETFONT,
            Some(WPARAM(font)),
            Some(LPARAM(0)),
        ));
        let state = if asks { BST_CHECKED_ } else { BST_UNCHECKED_ };
        ignore(SendMessageW(
            switch,
            BM_SETCHECK,
            Some(WPARAM(state)),
            Some(LPARAM(0)),
        ));
        Some(switch)
    }

    /// Puts the switch in its column of the row whose top edge is `row_top`.
    pub(super) unsafe fn place_ask_switch(&self, switch: HWND, row_top: i32) {
        ignore(MoveWindow(
            switch,
            self.px(352),
            row_top + self.px(12),
            self.px(84),
            self.px(20),
            true,
        ));
    }

    /// A click on a row's switch sends its new setting. Returns true for the switch's own IDs.
    pub(super) unsafe fn on_ask_command(&self, id: i32, notify: u32) -> bool {
        if !(ID_ASK_BASE..ID_ASK_BASE + 4096).contains(&id) {
            return false;
        }
        let index = (id - ID_ASK_BASE) as usize;
        if notify == BN_SETFOCUS {
            self.ensure_row_visible(index);
        } else if notify == BN_CLICKED {
            let Ok(switch) = GetDlgItem(Some(self.rows_hwnd.get()), id) else {
                return true;
            };
            let state = SendMessageW(switch, BM_GETCHECK, None, None).0 as usize;
            let command = self
                .model
                .borrow()
                .access_command(index, state == BST_CHECKED_);
            if let Some(command) = command {
                self.shared.send(command);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::shots::{capture, settle};
    use super::super::tests::{info, row};
    use super::*;

    fn rows() -> Vec<DeviceRow> {
        let mut asking = row("B7QK-2M9X-H4PD-R8TN", "Pixel 8", None, true);
        asking.access = Access::Ask;
        vec![
            asking,
            row("3FWD-8NCH-QX2J-V6LA", "Work laptop", None, false),
            row("M2ZT-5PRE-9KGY-C4HW", "", None, false),
        ]
    }

    fn shared(commands: Sender<DevicesCommand>) -> Arc<Shared> {
        Arc::new(Shared {
            info: info(true),
            commands,
            inner: Mutex::new(Inner {
                slot: Slot::Closed,
                queue: VecDeque::new(),
            }),
        })
    }

    /// The switch sends the other setting, and nothing when the row already has it.
    #[test]
    fn switch_command_flips_the_row_access() {
        let mut model = Model::new(&info(true));
        model.apply(DevicesEvent::List(rows()));
        assert_eq!(model.row_asks(0), Some(true));
        assert_eq!(model.row_asks(1), Some(false));
        assert_eq!(
            model.access_command(1, true),
            Some(DevicesCommand::SetAccess(
                "3FWD-8NCH-QX2J-V6LA".into(),
                Access::Ask
            ))
        );
        assert_eq!(
            model.access_command(0, false),
            Some(DevicesCommand::SetAccess(
                "B7QK-2M9X-H4PD-R8TN".into(),
                Access::Open
            ))
        );
        assert_eq!(model.access_command(0, true), None);
        assert_eq!(model.access_command(9, true), None);
    }

    /// Through the real window: each row's check box shows its access and a click on it sends
    /// `SetAccess`.
    #[test]
    fn switch_shows_the_access_and_a_click_sends_it() {
        let (commands, received) = std::sync::mpsc::channel();
        // SAFETY: the window is created, driven and destroyed on this thread.
        unsafe {
            let ui = Ui::new(shared(commands));
            ui.offscreen.set(true);
            let window = ui.create().expect("window");
            ui.model.borrow_mut().apply(DevicesEvent::List(rows()));
            ui.sync();
            settle();
            let rows_hwnd = ui.rows_hwnd.get();
            let state = |index: i32| {
                let switch = GetDlgItem(Some(rows_hwnd), ID_ASK_BASE + index).expect("switch");
                (
                    switch,
                    SendMessageW(switch, BM_GETCHECK, None, None).0 as usize,
                )
            };
            assert_eq!(state(0).1, BST_CHECKED_);
            assert_eq!(state(1).1, BST_UNCHECKED_);
            ignore(SendMessageW(state(1).0, BM_CLICK, None, None));
            assert_eq!(
                received.try_recv().expect("a command"),
                DevicesCommand::SetAccess("3FWD-8NCH-QX2J-V6LA".into(), Access::Ask)
            );
            ignore(DestroyWindow(window));
            settle();
            ui.release_resources();
        }
    }

    /// Writes the list with an ask row, for the README and design review. Runs headless in CI;
    /// `BP_SCREENSHOT_DIR` picks the folder, the temp folder is the default.
    #[test]
    fn ask_rows_screenshot() {
        let dir = std::env::var_os("BP_SCREENSHOT_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("bp-screenshots"));
        std::fs::create_dir_all(&dir).expect("screenshot dir");
        let (commands, _unused) = std::sync::mpsc::channel();
        // SAFETY: the window is created, captured and destroyed on this thread.
        unsafe {
            ignore(SetThreadDpiAwarenessContext(
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
            ));
            let ui = Ui::new(shared(commands));
            ui.offscreen.set(true);
            let window = ui.create().expect("window");
            ignore(ShowWindow(window, SW_SHOWNOACTIVATE));
            ui.model.borrow_mut().apply(DevicesEvent::List(rows()));
            ui.sync();
            settle();
            capture(window, &dir.join("devices-list-ask-first.bmp"));
            ignore(DestroyWindow(window));
            settle();
            ui.release_resources();
        }
    }
}
