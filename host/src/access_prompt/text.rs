//! What the popup may show of a device-supplied string: one clean line that is cut to fit.
//! No Win32 here; the width comes in as a function.

const ELLIPSIS: char = '\u{2026}';

/// Format characters (Unicode Cf): bidi controls, zero-width marks, joiners, tags and the like.
fn is_format(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{0600}'..='\u{0605}' | '\u{061C}' | '\u{06DD}' | '\u{070F}'
        | '\u{08E2}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206F}' | '\u{FEFF}'
        | '\u{FFF9}'..='\u{FFFB}' | '\u{110BD}' | '\u{1BCA0}'..='\u{1BCA3}'
        | '\u{1D173}'..='\u{1D17A}' | '\u{E0001}' | '\u{E0020}'..='\u{E007F}')
}

/// One line of plain text: line breaks and tabs become a space, other control and format
/// characters are dropped, runs of spaces collapse. Nothing in the result can start a new line
/// or change the direction of the text around it.
pub fn one_line(text: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    for c in text.chars() {
        if c.is_whitespace() || matches!(c, '\u{0085}' | '\u{2028}' | '\u{2029}') {
            gap = true;
        } else if !c.is_control() && !is_format(c) {
            if gap && !out.is_empty() {
                out.push(' ');
            }
            gap = false;
            out.push(c);
        }
    }
    out
}

/// `text` cut after the most characters that still fit `max` with an ellipsis, where `width`
/// measures a string in the font it will be drawn in. Text that fits is returned unchanged.
pub fn fit(text: &str, max: i32, width: &dyn Fn(&str) -> i32) -> String {
    if width(text) <= max {
        return text.to_owned();
    }
    let ends: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
    if ends.is_empty() {
        return text.to_owned();
    }
    let candidate = |count: usize| {
        let head = text[..ends[count]].trim_end();
        format!("{head}{ELLIPSIS}")
    };
    // The largest count whose cut still fits; widths only grow with the count.
    let (mut low, mut high) = (0, ends.len() - 1);
    while low < high {
        let mid = (low + high).div_ceil(2);
        if width(&candidate(mid)) <= max {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    candidate(low)
}
