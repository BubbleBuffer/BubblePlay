//! The caps a viewer's first ctl message fixes for the session.

use serde_json::Value;

/// The caps of the viewer's first ctl message: its `caps` list, or none when that message is of
/// another kind or its shape is not a list of strings, which is the safe side: nothing is sealed.
pub(super) fn listed(kind: &str, plain: &[u8]) -> Vec<String> {
    if kind != "caps" {
        return Vec::new();
    }
    serde_json::from_slice::<Value>(plain)
        .ok()
        .and_then(|value| {
            value
                .get("caps")?
                .as_array()?
                .iter()
                .map(|cap| cap.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
        })
        .unwrap_or_default()
}
