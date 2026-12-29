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

/// The message types `host_message` handles.
pub(super) fn is_host_message(kind: &str) -> bool {
    matches!(
        kind,
        "host-capabilities"
            | "secure-action-result"
            | "clipboard"
            | "clipboard-image"
            | "clipboard-copied"
            | "file-offer"
            | "file-offer-more"
            | "file-batch-ack"
            | "file-result"
            | "media-view"
    )
}

/// `host-capabilities` (Follow active window and file transfer), the PC's clipboard chunks, the
/// file transfer messages, `secure-action-result` (the host's answer to Deny) and `media-view`
/// (the crop the host sends).
pub(super) fn host_message(controls: &SessionControls, kind: &str, value: &Value) {
    match kind {
        "host-capabilities" => {
            controls.live().host_capabilities(&value["followWindow"]);
            let files = controls.live().files();
            files.set_capable(
                &value["fileTransfer"],
                &value["fileDrop"],
                &value["fileDropPreview"],
            );
        }
        "media-view" => controls.sharp_media_view(value),
        "file-offer" => {
            let offered = value["source"] == "clipboard"
                && value["items"].as_array().is_some_and(|i| !i.is_empty());
            if offered {
                controls.live().clipboard().pc_offered();
            }
            controls.live().files().on_offer(value);
        }
        "file-batch-ack" => controls.live().files().on_batch_ack(value),
        "file-offer-more" => controls.live().files().on_offer_more(value),
        "file-result" => controls.live().files().on_file_result(value),
        "clipboard" | "clipboard-image" => controls.live().clipboard().receive(value),
        "clipboard-copied" if value["protocol"] == 1 => controls.live().clipboard().pc_copied(),
        _ if value["action"] == "deny" => {
            let ok = value["ok"].as_bool().unwrap_or(false);
            controls.secure_deny_answer(ok, value["reason"].as_str());
        }
        _ => {}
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
    let flag = |name: &str| clipboard && value[name] == true;
    controls
        .live()
        .clipboard()
        .set_copy_flags(flag("copyNotice"), flag("recency"));
    if let Some(input) = input {
        input.capabilities(version_1 && value["scancode"] == true);
    }
}

/// The Deny request. The host accepts exactly these two keys and nothing else.
pub(crate) fn deny_message() -> String {
    r#"{"type":"secure-action","action":"deny"}"#.to_owned()
}

/// `desktop-state`: the host says which desktop is on screen and, for a secure one, which kind and
/// what this viewer may do there. A `desktop` other than `default`, `secure` or `none` leaves the
/// last one in place.
pub(super) fn desktop_kind(controls: &SessionControls, value: &Value) {
    let capabilities: Option<Vec<String>> = value["secureCapabilities"].as_array().map(|all| {
        all.iter()
            .filter_map(|name| name.as_str().map(str::to_owned))
            .collect()
    });
    controls.secure_desktop_state(
        value["desktop"].as_str(),
        value["secureKind"].as_str(),
        capabilities.as_deref(),
    );
    // The PC's clipboard is not taken while a secure desktop is on screen.
    let secure = controls.snapshot().secure.is_some();
    controls.live().clipboard().set_secure(secure);
    controls.live().files().set_secure(secure);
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
    (value["phase"] == "admitted")
        .then(|| (word(&value["rtpTimestamp"]), word(&value["generation"])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The host's answer to a viewport request is a `media-view`; when it was not routed here
    /// every zoom transition timed out and a file drop could never settle on a view.
    #[test]
    fn every_message_host_message_reads_is_routed_to_it() {
        for kind in [
            "host-capabilities",
            "secure-action-result",
            "media-view",
            "file-offer",
            "file-offer-more",
            "file-batch-ack",
            "file-result",
            "clipboard",
            "clipboard-image",
            "clipboard-copied",
        ] {
            assert!(is_host_message(kind), "{kind}");
        }
    }

    #[test]
    fn the_secure_desktop_and_the_admin_warning_reach_the_snapshot() {
        let controls = SessionControls::new();
        desktop_kind(
            &controls,
            &json!({ "state": "active", "desktop": "secure" }),
        );
        assert_eq!(
            controls.snapshot().notice,
            Some(SessionNotice::SecureDesktop)
        );
        // A message with an unknown desktop leaves it; `default` clears it.
        desktop_kind(&controls, &json!({ "desktop": "elsewhere" }));
        assert_eq!(
            controls.snapshot().notice,
            Some(SessionNotice::SecureDesktop)
        );
        desktop_kind(&controls, &json!({ "desktop": "default" }));
        assert_eq!(controls.snapshot().notice, None);

        assert!(input_status(
            &controls,
            &json!({ "reason": "admin-required" })
        ));
        assert_eq!(
            controls.snapshot().notice,
            Some(SessionNotice::AdminRequired)
        );
        // A receipt without a reason keeps the warning; an explicit null clears it.
        assert!(input_status(&controls, &json!({ "receivedPackets": 3 })));
        assert_eq!(
            controls.snapshot().notice,
            Some(SessionNotice::AdminRequired)
        );
        assert!(input_status(&controls, &json!({ "reason": null })));
        assert_eq!(controls.snapshot().notice, None);
        assert!(!input_status(&controls, &json!({ "reason": "other" })));
    }

    #[test]
    fn the_secure_kind_the_capabilities_and_the_answer_to_deny_are_read_as_the_web_reads_them() {
        let controls = SessionControls::new();
        desktop_kind(
            &controls,
            &json!({
                "state": "active", "desktop": "secure", "secureKind": "lock",
                "secureCapabilities": ["view", "input", 7, "other"],
            }),
        );
        let secure = controls.snapshot().secure;
        assert_eq!(
            secure.map(|s| (s.kind, s.view, s.deny, s.input)),
            Some((crate::model::secure::SecureKind::Lock, true, false, true))
        );
        // Only the two-key message the host accepts.
        assert_eq!(
            serde_json::from_str::<Value>(&deny_message()).ok(),
            Some(json!({ "type": "secure-action", "action": "deny" }))
        );
        // A refusal without a reason reads "failed"; another action's answer is ignored.
        desktop_kind(
            &controls,
            &json!({ "desktop": "secure", "secureKind": "uac", "secureCapabilities": ["view", "deny"] }),
        );
        assert!(controls.deny_secure_prompt());
        host_message(
            &controls,
            "secure-action-result",
            &json!({ "action": "other", "ok": false }),
        );
        assert!(controls.snapshot().secure.is_some_and(|s| s.deny_pending));
        host_message(
            &controls,
            "secure-action-result",
            &json!({ "action": "deny", "ok": false }),
        );
        let error = controls.snapshot().secure.and_then(|s| s.deny_error);
        assert_eq!(error.as_deref(), Some("failed"));
    }
}
