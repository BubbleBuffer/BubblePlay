//! Reading one HTTP response head (as curl writes it with `-D`) and deciding the next hop.
//!
//! The client fetches by hand, one hop at a time, so every address, redirects included, passes `check_url` before
//! a connection is made.

use crate::{check_url, Refusal};

/// Redirects followed before giving up.
pub const MAX_HOPS: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hop {
    /// The response is the final one (status 200); its body is the answer.
    Done,
    /// Fetch this (already checked) address next.
    Redirect(String),
}

/// The last response head in `head` (earlier blocks are proxy or `100 Continue` heads).
fn last_block(head: &str) -> &str {
    head.split("\r\n\r\n")
        .flat_map(|part| part.split("\n\n"))
        .filter(|block| block.trim_start().starts_with("HTTP/"))
        .last()
        .unwrap_or("")
}

/// Decide what the head of a response from `current` means.
pub fn next_hop(current: &str, head: &str) -> Result<Hop, Refusal> {
    let block = last_block(head);
    let mut lines = block.lines();
    let status_line = lines.next().unwrap_or("").trim();
    let code: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .ok_or(Refusal::HttpStatus(0))?;
    match code {
        200 => Ok(Hop::Done),
        301 | 302 | 303 | 307 | 308 => {
            let location = lines
                .filter_map(|line| line.split_once(':'))
                .find(|(name, _)| name.trim().eq_ignore_ascii_case("location"))
                .map(|(_, value)| value.trim())
                .ok_or(Refusal::HttpStatus(code))?;
            let next = resolve(current, location);
            check_url(&next)?;
            Ok(Hop::Redirect(next))
        }
        other => Err(Refusal::HttpStatus(other)),
    }
}

/// An absolute-path Location stays on the current host; anything else is taken as written and checked.
fn resolve(current: &str, location: &str) -> String {
    if location.starts_with('/') && !location.starts_with("//") {
        let rest = current.strip_prefix("https://").unwrap_or(current);
        let host = rest.split(['/', '?', '#']).next().unwrap_or("");
        return format!("https://{host}{location}");
    }
    location.to_string()
}
