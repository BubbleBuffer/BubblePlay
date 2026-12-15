//! What a popup looks like: the heading, the ID line and the countdown painted on the window,
//! and the two owner-drawn buttons. The name is measured with the real font and cut to fit, and
//! it is drawn in its own clipped rectangle, so whatever a device calls itself can neither push
//! the buttons out nor reorder the text around it.

use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreatePen, DeleteDC, DrawTextW,
    EndPaint, ExtTextOutW, GetStockObject, GetTextExtentPoint32W, RoundRect, SelectObject,
    COLOR_BTNFACE, COLOR_BTNTEXT, COLOR_HIGHLIGHT, DT_CENTER, DT_SINGLELINE, DT_VCENTER,
    ETO_CLIPPED, NULL_BRUSH, PAINTSTRUCT, PS_SOLID, SRCCOPY,
};
use windows::Win32::UI::Controls::{ODS_FOCUS, ODS_SELECTED};
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;

use super::*;
use crate::access_prompt::text::fit;
use crate::devices_window::{RGB_APRICOT, RGB_CLOTH, RGB_CREAM, RGB_RAISED, RGB_SOFT, RGB_TAUPE};

/// The words after the device name in the heading.
const HEADING_TAIL: &str = " wants to connect";
const DARK_FACE: (u8, u8, u8) = (0x40, 0x43, 0x4B);
const DARK_FACE_PRESSED: (u8, u8, u8) = (0x4C, 0x4F, 0x58);

unsafe fn text_width(dc: HDC, text: &str) -> i32 {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut size = SIZE::default();
    ignore(GetTextExtentPoint32W(dc, &units, &mut size));
    size.cx
}

/// `text` at `(x, y)`, never drawn outside `clip`.
unsafe fn draw_clipped(dc: HDC, x: i32, y: i32, clip: &RECT, text: &str) {
    let units: Vec<u16> = text.encode_utf16().collect();
    ignore(ExtTextOutW(
        dc,
        x,
        y,
        ETO_CLIPPED,
        Some(clip as *const RECT),
        PCWSTR(units.as_ptr()),
        units.len() as u32,
        None,
    ));
}

/// Whether a button wears the focus ring. Deny wears it unless Allow was tabbed to, so the safe
/// answer is the one that shows as selected, also in a window that is not active.
pub(super) fn ring(button: i32, focused: bool, allow_focused: bool) -> bool {
    if button == ID_DENY {
        !allow_focused
    } else {
        focused
    }
}

impl Ui {
    fn rect_of(&self, id: i32) -> RECT {
        let [x, y, width, height] = place(id);
        RECT {
            left: self.px(x),
            top: self.px(y),
            right: self.px(x + width),
            bottom: self.px(y + height),
        }
    }

    /// The device name cut to what fits in the heading beside [`HEADING_TAIL`], its width and the
    /// room it had.
    /// Measured in the heading font, which this selects into `dc`.
    pub(super) unsafe fn heading_name(&self, dc: HDC, id: &str) -> (String, i32, i32) {
        let old = SelectObject(dc, self.hfont(FontKind::Semi20).into());
        let room = self.px(place(ID_NAME)[2]) - text_width(dc, HEADING_TAIL);
        let name = self.model.borrow().name_text(id);
        let fitted = fit(&name, room, &|text| text_width(dc, text));
        let width = text_width(dc, &fitted);
        SelectObject(dc, old);
        (fitted, width, room)
    }

    pub(super) unsafe fn paint(&self, hwnd: HWND) {
        let mut paint = PAINTSTRUCT::default();
        let target = BeginPaint(hwnd, &mut paint);
        let mut client = RECT::default();
        ignore(GetClientRect(hwnd, &mut client));
        let (width, height) = (client.right - client.left, client.bottom - client.top);
        let dc = CreateCompatibleDC(Some(target));
        let bitmap = CreateCompatibleBitmap(target, width.max(1), height.max(1));
        let old = SelectObject(dc, bitmap.into());
        FillRect(dc, &client, self.brush(self.colours().0));
        if let Some(id) = self.id_of(hwnd) {
            self.paint_texts(dc, &id);
        }
        ignore(BitBlt(target, 0, 0, width, height, Some(dc), 0, 0, SRCCOPY));
        SelectObject(dc, old);
        ignore(DeleteObject(bitmap.into()));
        ignore(DeleteDC(dc));
        ignore(EndPaint(hwnd, &paint));
    }

    unsafe fn paint_texts(&self, dc: HDC, id: &str) {
        ignore(SetBkMode(dc, TRANSPARENT));
        let old = SelectObject(dc, self.hfont(FontKind::Semi20).into());
        // Heading: the name in its own rectangle, then the words that follow it.
        let area = self.rect_of(ID_NAME);
        let (name, name_width, _) = self.heading_name(dc, id);
        ignore(SetTextColor(dc, self.text_colour()));
        let name_clip = RECT {
            right: (area.left + name_width).min(area.right),
            ..area
        };
        draw_clipped(dc, area.left, area.top, &name_clip, &name);
        let tail_clip = RECT {
            left: name_clip.right,
            ..area
        };
        draw_clipped(dc, name_clip.right, area.top, &tail_clip, HEADING_TAIL);
        // The ID as the Devices list shows it, then the time left to answer.
        SelectObject(dc, self.hfont(FontKind::Message).into());
        ignore(SetTextColor(dc, self.quiet_colour()));
        let (id_text, count) = {
            let model = self.model.borrow();
            (
                model.id_text(id),
                model.countdown_text(id, SystemTime::now()),
            )
        };
        let line = self.rect_of(ID_IDLINE);
        let id_text = fit(&id_text, line.right - line.left, &|text| {
            text_width(dc, text)
        });
        draw_clipped(dc, line.left, line.top, &line, &id_text);
        let line = self.rect_of(ID_COUNT);
        draw_clipped(dc, line.left, line.top, &line, &count);
        SelectObject(dc, old);
    }

    fn quiet_colour(&self) -> COLORREF {
        if self.high_contrast.get() {
            return self.text_colour();
        }
        colorref(if self.dark() { RGB_CREAM } else { RGB_TAUPE })
    }

    /// Face, border, text and accent colours of a button, as `COLORREF`s.
    unsafe fn button_colours(&self, pressed: bool) -> (COLORREF, COLORREF, COLORREF, COLORREF) {
        let high = self.high_contrast.get();
        if high {
            (
                COLORREF(GetSysColor(COLOR_BTNFACE)),
                COLORREF(GetSysColor(COLOR_BTNTEXT)),
                COLORREF(GetSysColor(COLOR_BTNTEXT)),
                COLORREF(GetSysColor(COLOR_HIGHLIGHT)),
            )
        } else if self.dark() {
            let face = if pressed {
                DARK_FACE_PRESSED
            } else {
                DARK_FACE
            };
            (
                colorref(face),
                colorref(RGB_TAUPE),
                colorref(RGB_MILK),
                colorref(RGB_APRICOT),
            )
        } else {
            let face = if pressed { RGB_CLOTH } else { RGB_RAISED };
            (
                colorref(face),
                colorref(RGB_SOFT),
                colorref(RGB_INK),
                colorref(RGB_APRICOT),
            )
        }
    }

    /// An owner-drawn Allow or Deny. The button with the ring is the one that Enter answers or
    /// that Space presses: Deny until the owner tabs to Allow.
    pub(super) unsafe fn draw_button(&self, item: &DRAWITEMSTRUCT) {
        let dc = item.hDC;
        let button = item.CtlID as i32;
        let pressed = item.itemState.0 & ODS_SELECTED.0 != 0;
        let focused = item.itemState.0 & ODS_FOCUS.0 != 0;
        let allow_focused = GetParent(item.hwndItem)
            .ok()
            .and_then(|parent| GetDlgItem(Some(parent), ID_ALLOW).ok())
            .is_some_and(|allow| GetFocus() == allow);
        let on = ring(button, focused, allow_focused);
        let (face, border, text, accent) = self.button_colours(pressed);
        FillRect(dc, &item.rcItem, self.brush(self.colours().0));
        let radius = self.px(8);
        let none = GetStockObject(NULL_BRUSH);
        let face_brush = CreateSolidBrush(face);
        let old_brush = SelectObject(dc, face_brush.into());
        // The ring: a strong outer line in the text colour and an accent line inside it.
        let first = if on {
            (text, self.px(2))
        } else {
            (border, self.px(1))
        };
        let rings = [Some(first), on.then_some((accent, self.px(2)))];
        let mut inset = 0;
        for (colour, line) in rings.into_iter().flatten() {
            let pen = CreatePen(PS_SOLID, line, colour);
            let old_pen = SelectObject(dc, pen.into());
            let half = line / 2;
            let rect = item.rcItem;
            ignore(RoundRect(
                dc,
                rect.left + inset + half,
                rect.top + inset + half,
                rect.right - inset - half,
                rect.bottom - inset - half,
                radius,
                radius,
            ));
            SelectObject(dc, old_pen);
            ignore(DeleteObject(pen.into()));
            // Only the first line fills; the next draws over the face as an outline.
            SelectObject(dc, none);
            inset += line;
        }
        SelectObject(dc, old_brush);
        ignore(DeleteObject(face_brush.into()));
        ignore(SetBkMode(dc, TRANSPARENT));
        ignore(SetTextColor(dc, text));
        SelectObject(dc, self.hfont(FontKind::Message).into());
        let mut label: Vec<u16> = if button == ID_ALLOW { "Allow" } else { "Deny" }
            .encode_utf16()
            .collect();
        let mut area = item.rcItem;
        DrawTextW(
            dc,
            &mut label,
            &mut area,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
    }
}
