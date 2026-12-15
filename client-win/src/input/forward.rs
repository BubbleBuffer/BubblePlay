//! Window messages of a child window, offered to the capture as the top-level window's own.
//!
//! The Flutter app shows its view in a child window of the top-level window. Windows delivers
//! mouse and keyboard messages to that child, never to its parent, so a capture that listens on
//! the top-level window alone sees nothing. [`attach`] subclasses the child and hands the
//! messages the capture cares about to a handler, with the top-level window's handle. Client
//! coordinates need no change: the child fills the parent's client area.
//!
//! The handler answers like a window procedure: `Some(result)` consumes the message, `None`
//! passes it on to the child's own procedure (Flutter). A mouse move is passed on even when it
//! is consumed, so the app's hover state follows the pointer.
use std::cell::RefCell;
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

/// The handler for forwarded messages: `(top-level window, message, wparam, lparam)`.
pub type Handler = Box<dyn FnMut(HWND, u32, WPARAM, LPARAM) -> Option<LRESULT>>;

const SUBCLASS_ID: usize = 0x4250_4657; // "BPFW"

struct State {
    top: HWND,
    handler: RefCell<Handler>,
}

/// The subclass on a child window; dropping it removes the subclass.
pub struct Forwarder {
    child: HWND,
    state: *mut State,
}

/// Starts forwarding the child's mouse, keyboard, focus and cursor messages. Call on the thread
/// that owns the child window.
pub fn attach(top: HWND, child: HWND, handler: Handler) -> anyhow::Result<Forwarder> {
    let state = Box::into_raw(Box::new(State {
        top,
        handler: RefCell::new(handler),
    }));
    let installed = unsafe { SetWindowSubclass(child, Some(subclass), SUBCLASS_ID, state as usize) };
    if !installed.as_bool() {
        drop(unsafe { Box::from_raw(state) });
        anyhow::bail!("SetWindowSubclass failed");
    }
    Ok(Forwarder { child, state })
}

impl Drop for Forwarder {
    fn drop(&mut self) {
        unsafe {
            // False when the window is already gone and took the subclass with it.
            RemoveWindowSubclass(self.child, Some(subclass), SUBCLASS_ID).as_bool();
            drop(Box::from_raw(self.state));
        }
    }
}

/// The message the capture is offered in place of `msg`: a double click is a second press.
fn forwarded(msg: u32) -> Option<u32> {
    match msg {
        WM_LBUTTONDBLCLK => Some(WM_LBUTTONDOWN),
        WM_RBUTTONDBLCLK => Some(WM_RBUTTONDOWN),
        WM_MBUTTONDBLCLK => Some(WM_MBUTTONDOWN),
        WM_XBUTTONDBLCLK => Some(WM_XBUTTONDOWN),
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP
        | WM_MBUTTONDOWN | WM_MBUTTONUP | WM_XBUTTONDOWN | WM_XBUTTONUP | WM_MOUSEWHEEL
        | WM_MOUSEHWHEEL | WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP | WM_CHAR
        | WM_SYSCHAR | WM_DEADCHAR | WM_SYSDEADCHAR | WM_SETCURSOR | WM_KILLFOCUS => Some(msg),
        _ => None,
    }
}

unsafe extern "system" fn subclass(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    data: usize,
) -> LRESULT {
    let state = unsafe { &*(data as *const State) };
    if msg == WM_NCDESTROY {
        unsafe {
            RemoveWindowSubclass(hwnd, Some(subclass), SUBCLASS_ID).as_bool();
        }
    } else if let Some(offered) = forwarded(msg) {
        // The handler can cause messages to this window (SetCapture, ClipCursor); those go
        // straight on.
        let answer = state
            .handler
            .try_borrow_mut()
            .ok()
            .and_then(|mut handler| (*handler)(state.top, offered, wparam, lparam));
        if let Some(result) = answer {
            if msg != WM_MOUSEMOVE {
                return result;
            }
        }
    }
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surface::InputCapture;
    use std::{cell::RefCell, rc::Rc};
    use windows::{
        core::w,
        Win32::System::LibraryLoader::GetModuleHandleW,
    };

    /// A capture that only records what it is offered.
    #[derive(Default)]
    struct Recorder {
        seen: Vec<(HWND, u32, usize, isize)>,
        answer: Option<isize>,
    }
    impl InputCapture for Recorder {
        fn on_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
            self.seen.push((hwnd, msg, wp.0, lp.0));
            self.answer.map(LRESULT)
        }
        fn captured(&self) -> bool {
            false
        }
        fn on_frame(&mut self, _: HWND, _: Option<crate::surface::Rect>) {}
    }

    unsafe extern "system" fn test_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    struct Windows {
        top: HWND,
        child: HWND,
    }
    impl Windows {
        fn create() -> Self {
            unsafe {
                let module = GetModuleHandleW(None).unwrap();
                let class = WNDCLASSW {
                    hInstance: module.into(),
                    lpfnWndProc: Some(test_proc),
                    lpszClassName: w!("BubblePlay.ForwardTest"),
                    ..Default::default()
                };
                RegisterClassW(&class);
                let make = |style, parent: Option<HWND>| {
                    CreateWindowExW(
                        WINDOW_EX_STYLE::default(),
                        class.lpszClassName,
                        w!("forward test"),
                        style,
                        0,
                        0,
                        300,
                        200,
                        parent,
                        None,
                        Some(module.into()),
                        None,
                    )
                    .unwrap()
                };
                let top = make(WS_OVERLAPPEDWINDOW, None);
                let child = make(WS_CHILD, Some(top));
                Self { top, child }
            }
        }
    }
    impl Drop for Windows {
        fn drop(&mut self) {
            unsafe {
                if let Err(e) = DestroyWindow(self.top) {
                    eprintln!("test window cleanup failed: {e}");
                }
            }
        }
    }

    fn point(x: i32, y: i32) -> LPARAM {
        LPARAM(((y as isize) << 16) | (x as isize & 0xffff))
    }

    fn attach_recorder(windows: &Windows, recorder: &Rc<RefCell<Recorder>>) -> Forwarder {
        let recorder = recorder.clone();
        attach(
            windows.top,
            windows.child,
            Box::new(move |hwnd, msg, wp, lp| recorder.borrow_mut().on_message(hwnd, msg, wp, lp)),
        )
        .unwrap()
    }

    #[test]
    fn a_mouse_message_posted_to_the_child_reaches_the_capture_as_the_top_windows() {
        let windows = Windows::create();
        let recorder = Rc::new(RefCell::new(Recorder::default()));
        let forwarder = attach_recorder(&windows, &recorder);
        unsafe {
            SendMessageW(windows.child, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(point(40, 30)));
            // A double click is a press again.
            SendMessageW(windows.child, WM_LBUTTONDBLCLK, Some(WPARAM(1)), Some(point(41, 31)));
            // Messages the capture does not handle stay with the child.
            SendMessageW(windows.child, WM_USER, None, None);
        }
        assert_eq!(
            recorder.borrow().seen,
            vec![
                (windows.top, WM_LBUTTONDOWN, 1, point(40, 30).0),
                (windows.top, WM_LBUTTONDOWN, 1, point(41, 31).0),
            ]
        );
        drop(forwarder);
        unsafe {
            SendMessageW(windows.child, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(point(1, 1)));
        }
        assert_eq!(recorder.borrow().seen.len(), 2, "nothing after the forwarder is dropped");
    }

    #[test]
    fn a_message_the_capture_consumes_does_not_reach_the_child() {
        let windows = Windows::create();
        let recorder = Rc::new(RefCell::new(Recorder::default()));
        let _forwarder = attach_recorder(&windows, &recorder);
        recorder.borrow_mut().answer = Some(7);
        let result = unsafe {
            SendMessageW(windows.child, WM_KEYDOWN, Some(WPARAM(0x41)), Some(LPARAM(0)))
        };
        assert_eq!(result.0, 7);
        // Declined: the child's own procedure answers (DefWindowProc returns 0).
        recorder.borrow_mut().answer = None;
        let result = unsafe {
            SendMessageW(windows.child, WM_KEYDOWN, Some(WPARAM(0x41)), Some(LPARAM(0)))
        };
        assert_eq!(result.0, 0);
    }
}
