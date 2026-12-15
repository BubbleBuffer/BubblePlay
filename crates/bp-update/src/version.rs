//! Strict release versions: `MAJOR.MINOR.PATCH` with an optional `-prerelease`, ordered by the semantic
//! versioning rules (a pre-release sorts before its release; `alpha.2` before `alpha.10`). Build metadata,
//! leading zeros, signs, spaces and over-long text are refused, because the version decides what may replace what.

use std::cmp::Ordering;

use crate::Refusal;

const MAX_LEN: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    core: [u64; 3],
    pre: Vec<Ident>,
    text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Ident {
    Numeric(u64),
    Text(String),
}

impl Ord for Ident {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Ident::Numeric(a), Ident::Numeric(b)) => a.cmp(b),
            (Ident::Numeric(_), Ident::Text(_)) => Ordering::Less,
            (Ident::Text(_), Ident::Numeric(_)) => Ordering::Greater,
            (Ident::Text(a), Ident::Text(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for Ident {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn number(part: &str) -> Option<u64> {
    let ok = !part.is_empty()
        && part.len() <= 9
        && part.bytes().all(|b| b.is_ascii_digit())
        && (part == "0" || !part.starts_with('0'));
    if ok {
        part.parse().ok()
    } else {
        None
    }
}

fn ident(part: &str) -> Option<Ident> {
    if part.is_empty() || !part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return None;
    }
    if part.bytes().all(|b| b.is_ascii_digit()) {
        return number(part).map(Ident::Numeric);
    }
    Some(Ident::Text(part.to_string()))
}

impl Version {
    pub fn parse(text: &str) -> Result<Version, Refusal> {
        let bad = || Refusal::BadVersion(text.chars().take(MAX_LEN).collect());
        if text.is_empty() || text.len() > MAX_LEN {
            return Err(bad());
        }
        let (core_text, pre_text) = match text.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (text, None),
        };
        let numbers: Vec<Option<u64>> = core_text.split('.').map(number).collect();
        let [Some(major), Some(minor), Some(patch)] = numbers[..] else {
            return Err(bad());
        };
        let mut pre = Vec::new();
        if let Some(pre_text) = pre_text {
            for part in pre_text.split('.') {
                pre.push(ident(part).ok_or_else(bad)?);
            }
        }
        Ok(Version {
            core: [major, minor, patch],
            pre,
            text: text.to_string(),
        })
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.core
            .cmp(&other.core)
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.pre.cmp(&other.pre),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
