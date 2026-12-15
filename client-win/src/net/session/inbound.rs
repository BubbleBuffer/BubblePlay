//! Reading what arrives on the session's sockets.

use super::*;

/// Map one WebSocket item to what the session needs. A closed or broken socket is
/// transient (the reconnect runs a fresh device-key handshake), except a 1008 close on the
/// signalling socket: there the relay refuses this viewer (unknown key, not admitted or no
/// longer admitted to the PC, bad proof), before or after the handshake, which is fatal.
pub(super) fn classify(
    item: Option<Result<Message, tungstenite::Error>>,
    label: &str,
    stats: &TransportStats,
) -> Result<Inbound, NetError> {
    if label == "signal" {
        // The close code as a plain number; a socket that ends without a close frame is 1006.
        match &item {
            Some(Ok(Message::Close(frame))) => stats.log_info(format!(
                "signaling down closeCode={}",
                frame.as_ref().map_or(1005, |f| u16::from(f.code))
            )),
            None | Some(Err(_)) => stats.log_info("signaling down closeCode=1006".to_owned()),
            _ => {}
        }
    }
    if let Some(Ok(Message::Close(Some(frame)))) = &item {
        if label == "signal" && frame.code == CloseCode::Policy {
            return Err(NetError::NotAdmitted);
        }
    }
    match item {
        None => Err(NetError::Socket(format!("{label} socket closed"))),
        Some(Err(error)) => Err(NetError::Socket(error.to_string())),
        Some(Ok(Message::Text(text))) => Ok(Inbound::Text(text.as_str().to_owned())),
        Some(Ok(Message::Binary(data))) => Ok(Inbound::Binary(Vec::from(data))),
        Some(Ok(Message::Close(_))) => {
            Err(NetError::Socket(format!("{label} socket closed by relay")))
        }
        Some(Ok(_)) => Ok(Inbound::Other),
    }
}

/// The message of a relay `{"type":"error"}` (the browser reads `message`).
pub(super) fn relay_error(text: &str) -> Option<String> {
    let value: Value = serde_json::from_str(text).ok()?;
    let object = value.as_object()?;
    if object.get("type")?.as_str()? != "error" {
        return None;
    }
    Some(
        object
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("relay error")
            .to_owned(),
    )
}
