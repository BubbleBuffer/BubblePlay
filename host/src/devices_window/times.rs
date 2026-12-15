//! RFC 3339 timestamps and the "Last seen" wording of the Devices window.

use crate::devices_ui_api::DeviceRow;

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// Unix seconds of an RFC 3339 timestamp such as `2026-10-27T22:14:03Z`. Fractions are ignored.
pub fn parse_rfc3339(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() < 20 || !text.is_ascii() {
        return None;
    }
    let number = |range: std::ops::Range<usize>| text.get(range)?.parse::<i64>().ok();
    let separators = bytes[4] == b'-'
        && bytes[7] == b'-'
        && matches!(bytes[10], b'T' | b't' | b' ')
        && bytes[13] == b':'
        && bytes[16] == b':';
    if !separators {
        return None;
    }
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let mut index = 19;
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        while bytes.get(index).is_some_and(u8::is_ascii_digit) {
            index += 1;
        }
    }
    let offset = match bytes.get(index) {
        Some(b'Z' | b'z') if index + 1 == bytes.len() => 0,
        Some(sign @ (b'+' | b'-')) if bytes.len() == index + 6 && bytes[index + 3] == b':' => {
            let seconds = number(index + 1..index + 3)? * 3600 + number(index + 4..index + 6)? * 60;
            if *sign == b'-' {
                -seconds
            } else {
                seconds
            }
        }
        _ => return None,
    };
    Some(days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second - offset)
}

/// The "Last seen" cell: `now · connected`, or how long ago the stored time was.
pub fn last_seen_text(row: &DeviceRow, now_unix: i64) -> String {
    if row.connected {
        return "now \u{b7} connected".to_owned();
    }
    let Some(text) = row.last_seen.as_deref() else {
        return "Never".to_owned();
    };
    let Some(seen) = parse_rfc3339(text) else {
        return "Unknown".to_owned();
    };
    let age = now_unix.saturating_sub(seen);
    match age {
        i64::MIN..=59 => "just now".to_owned(),
        60..=3599 => format!("{} min ago", age / 60),
        3600..=86_399 => format!("{} h ago", age / 3600),
        86_400..=172_799 => "yesterday".to_owned(),
        _ => format!("{} days ago", age / 86_400),
    }
}
