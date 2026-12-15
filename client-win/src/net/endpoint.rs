//! Host messages that only change what the session screen shows: the monitor list and error,
//! the kind of desktop on screen, and the input warning. They are read as `receiver.js` reads them
//! (`handleMonitorList`, `handleDesktopState`, the `input-status` case).

use serde_json::Value;

use super::controls::SessionControls;
use super::input::InputLink;
use super::protocol::{parse_monitor_error, parse_monitor_list};
use crate::model::SessionNotice;

/// Apply `monitor-list` or `monitor-error` from the `/ws` socket of `wire`.
/// Returns false only for a malformed `monitor-list`. An explicit `epoch` that is
/// not `wire` (including a non-string one) is ignored and still counts as handled,
/// so a stale error never clears the pending pick. A message with no `epoch`
/// belongs to the current socket.
pub(super) fn monitor_message(controls: &SessionControls, wire: &str, value: &Value) -> bool {
    if value
        .get("epoch")
        .is_some_and(|epoch| epoch.as_str() != Some(wire))
    {
        return true;
    }
    match value["type"].as_str() {
        Some("monitor-list") => match parse_monitor_list(value) {
            Some(monitors) => {
                controls.apply_monitor_list(monitors, wire);
                controls.live().host_follow(value["follow"].as_bool());
                true
            }
            None => false,
        },
        Some("monitor-error") => {
            controls.apply_monitor_error(parse_monitor_error(value), wire);
            true
        }
        _ => false,
    }
}

/// `host-capabilities` (Follow active window and file transfer), the PC's clipboard chunks and
/// the file transfer messages.
pub(super) fn host_message(controls: &SessionControls, value: &Value) {
    match value["type"].as_str() {
        Some("host-capabilities") => {
            controls.live().host_capabilities(&value["followWindow"]);
            controls.live().files().set_capable(&value["fileTransfer"]);
        }
        Some("file-offer") => controls.live().files().on_offer(value),
        Some("file-batch-ack") => controls.live().files().on_batch_ack(value),
        _ => controls.live().clipboard().receive(value),
    }
}

/// `input-capabilities`: what the host takes from native input, and whether it syncs the clipboard.
pub(super) fn input_capabilities(
    controls: &SessionControls,
    input: Option<&InputLink>,
    value: &Value,
) {
    let version_1 = value["protocol"] == 1;
    let clipboard = version_1 && value["clipboard"] == true;
    controls.live().clipboard().set_capable(clipboard);
    if let Some(input) = input {
        input.capabilities(version_1 && value["scancode"] == true);
    }
}

/// `desktop-state`: the host says which desktop is on screen. A value other than `default`,
/// `secure` or `none` leaves the last one in place.
pub(super) fn desktop_kind(controls: &SessionControls, value: &Value) {
    if let Some(kind @ ("default" | "secure" | "none")) = value["desktop"].as_str() {
        controls.set_secure_desktop(kind == "secure");
    }
}

/// `input-status`: the host's warning about input. Only an explicit `reason` changes it, and
/// an explicit null clears it; the receipt counters in the same message are not used here.
/// Returns false for a reason this client does not know, so it is counted as rejected.
pub(super) fn input_status(controls: &SessionControls, value: &Value) -> bool {
    let Some(reason) = value.get("reason") else {
        return true;
    };
    let warning = match reason.as_str() {
        None if reason.is_null() => None,
        Some("admin-required") => Some(SessionNotice::AdminRequired),
        Some("admin-unavailable") => Some(SessionNotice::AdminUnavailable),
        _ => return false,
    };
    controls.set_input_warning(warning);
    true
}

/// An admitted `first-frame` report: the RTP timestamp and the generation it carries.
pub(super) fn admitted_frame(value: &Value) -> Option<(Option<u32>, Option<u32>)> {
    let word = |v: &Value| v.as_u64().and_then(|v| u32::try_from(v).ok());
    (value["phase"] == "admitted").then(|| (word(&value["rtpTimestamp"]), word(&value["generation"])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_secure_desktop_and_the_admin_warning_reach_the_snapshot() {
        let controls = SessionControls::new();
        desktop_kind(&controls, &json!({ "state": "active", "desktop": "secure" }));
        assert_eq!(controls.snapshot().notice, Some(SessionNotice::SecureDesktop));
        // A message with an unknown desktop leaves it; `default` clears it.
        desktop_kind(&controls, &json!({ "desktop": "elsewhere" }));
        assert_eq!(controls.snapshot().notice, Some(SessionNotice::SecureDesktop));
        desktop_kind(&controls, &json!({ "desktop": "default" }));
        assert_eq!(controls.snapshot().notice, None);

        assert!(input_status(&controls, &json!({ "reason": "admin-required" })));
        assert_eq!(controls.snapshot().notice, Some(SessionNotice::AdminRequired));
        // A receipt without a reason keeps the warning; an explicit null clears it.
        assert!(input_status(&controls, &json!({ "receivedPackets": 3 })));
        assert_eq!(controls.snapshot().notice, Some(SessionNotice::AdminRequired));
        assert!(input_status(&controls, &json!({ "reason": null })));
        assert_eq!(controls.snapshot().notice, None);
        assert!(!input_status(&controls, &json!({ "reason": "other" })));
    }
}
