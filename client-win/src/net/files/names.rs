//! File names that come from the PC, made safe to create on this computer.
//!
//! The rules are the host's `sanitize_file_name` (`host/src/file_transfer.rs`), because the
//! name arrives from the other side of the link and is only a suggestion: it can carry a path,
//! reserved characters, a device name or a right-to-left override that disguises an extension.

use std::path::Path;
use std::time::UNIX_EPOCH;

/// Make `name` safe as a single Windows file name: no path separators or control and reserved
/// characters, no reserved device names, no trailing dots or spaces, at most 200 UTF-16 units.
/// Never returns an empty name.
pub(crate) fn sanitize_file_name(name: &str) -> String {
    // A sender may put a path into the name: keep only the last part.
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let mut out: String = base.chars().map(safe_char).collect();
    let trimmed_len = out.trim_end_matches(['.', ' ']).len();
    out.truncate(trimmed_len);
    let trimmed_start = out.len() - out.trim_start_matches(' ').len();
    out.drain(..trimmed_start);
    if out.is_empty() || out.chars().all(|ch| ch == '.') {
        out = "file".to_string();
    }
    if is_reserved_device(&out) {
        out.insert(0, '_');
    }
    truncate_utf16(&out, 200)
}

fn safe_char(ch: char) -> char {
    match ch {
        '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
        ch if (ch as u32) < 0x20 || ch == '\u{7f}' => '_',
        // Bidi overrides can disguise an extension (for example "fdp.exe").
        '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => '_',
        ch => ch,
    }
}

/// CON, PRN, AUX, NUL, CONIN$, CONOUT$ and COM0-9 / LPT0-9 (also with the superscript digits
/// Windows reserves), with or without an extension.
fn is_reserved_device(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    const RESERVED: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix).is_some_and(|rest| {
            let mut chars = rest.chars();
            matches!(
                (chars.next(), chars.next()),
                (Some('0'..='9' | '\u{b9}' | '\u{b2}' | '\u{b3}'), None)
            )
        })
    };
    RESERVED.contains(&stem.as_str()) || numbered("COM") || numbered("LPT")
}

/// Shorten to at most `max_units` UTF-16 units, keeping an extension of at most 16 units.
fn truncate_utf16(name: &str, max_units: usize) -> String {
    let units = |text: &str| text.encode_utf16().count();
    if units(name) <= max_units {
        return name.to_string();
    }
    let (stem, ext) = match name.rfind('.') {
        Some(dot) if dot > 0 && units(&name[dot..]) <= 16 => (&name[..dot], &name[dot..]),
        _ => (name, ""),
    };
    let budget = max_units - units(ext);
    let mut kept = String::new();
    let mut used = 0;
    for ch in stem.chars() {
        if used + ch.len_utf16() > budget {
            break;
        }
        used += ch.len_utf16();
        kept.push(ch);
    }
    let kept = kept.trim_end_matches(['.', ' ']).to_string();
    format!("{kept}{ext}")
}

/// The n-th collision variant: "name (n).ext".
pub(crate) fn collision_name(name: &str, n: u32) -> String {
    match name.rfind('.') {
        Some(dot) if dot > 0 => format!("{} ({n}){}", &name[..dot], &name[dot..]),
        _ => format!("{name} ({n})"),
    }
}

/// The name sent to the PC: the file's own name, no control characters, within the wire limit.
pub(super) fn upload_name(path: &Path) -> String {
    let raw = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned());
    let mut name: String = raw
        .unwrap_or_default()
        .chars()
        .filter(|ch| !ch.is_control())
        .collect();
    while name.len() > 1024 {
        name.pop();
    }
    if name.trim().is_empty() {
        "file".to_owned()
    } else {
        name
    }
}

pub(super) fn modified_ms(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every name the PC could send ends up as one safe file name in the chosen folder, and a
    /// name that is already taken becomes "name (n).ext" (the host's `names_are_sanitised`).
    #[test]
    fn names_from_the_pc_are_made_safe() {
        let long = format!("{}.txt", "x".repeat(400));
        let cases = [
            ("report.pdf", "report.pdf"),
            ("..\\..\\Windows\\evil.exe", "evil.exe"),
            ("a/b/c.txt", "c.txt"),
            ("what?.txt", "what_.txt"),
            ("CON", "_CON"),
            ("con.txt", "_con.txt"),
            ("LPT1.log", "_LPT1.log"),
            ("COM10.txt", "COM10.txt"),
            ("trailing. . ", "trailing"),
            ("  lead.txt", "lead.txt"),
            ("...", "file"),
            ("", "file"),
            ("..", "file"),
            ("tab\there.txt", "tab_here.txt"),
            ("gnp\u{202e}.exe", "gnp_.exe"),
            ("a:b|c<d>e\"f*g", "a_b_c_d_e_f_g"),
        ];
        for (name, want) in cases {
            assert_eq!(sanitize_file_name(name), want, "{name:?}");
        }
        let cut = sanitize_file_name(&long);
        assert_eq!(cut.encode_utf16().count(), 200);
        assert!(cut.ends_with(".txt"));
        assert_eq!(collision_name("a.txt", 2), "a (2).txt");
        assert_eq!(collision_name("README", 3), "README (3)");
        assert_eq!(collision_name(".env", 1), ".env (1)");
    }
}
