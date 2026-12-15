//! How a paired device connects: on its own, or only after the PC asked its owner.

use serde::{Deserialize, Deserializer, Serialize};

/// Whether a paired device may connect on its own or the PC asks its owner first.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// Connects without asking. What every device did before the setting existed.
    #[default]
    Open,
    /// The PC shows a popup each time and waits for the owner.
    Ask,
}

impl Access {
    pub fn is_open(&self) -> bool {
        matches!(self, Self::Open)
    }

    /// The wire and file spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Ask => "ask",
        }
    }

    /// `open` and `ask` only; anything else is `None`.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "open" => Some(Self::Open),
            "ask" => Some(Self::Ask),
            _ => None,
        }
    }
}

/// A stored value that is not exactly `"open"` (an unknown word, another type) reads as `Ask`:
/// a value this build cannot understand must never let a device in unattended. A missing field
/// is `Open` through `serde(default)`.
pub(super) fn from_file<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Access, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value
        .as_str()
        .and_then(Access::parse)
        .unwrap_or(Access::Ask))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    struct Probe {
        #[serde(default, deserialize_with = "from_file")]
        access: Access,
    }

    fn read(json: &str) -> Access {
        serde_json::from_str::<Probe>(json).expect("probe").access
    }

    #[test]
    fn a_missing_access_reads_open_and_an_unknown_one_reads_ask() {
        assert_eq!(read("{}"), Access::Open);
        assert_eq!(read(r#"{"access":"open"}"#), Access::Open);
        for unknown in [r#""always""#, r#""OPEN""#, "7", "null", "[]", r#""""#] {
            assert_eq!(
                read(&format!(r#"{{"access":{unknown}}}"#)),
                Access::Ask,
                "{unknown}"
            );
        }
    }
}
