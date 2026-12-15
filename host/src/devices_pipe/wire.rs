//! The messages of the Devices pipe: server to client (borrowing the events they carry) and
//! client to server.

use std::fmt;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::devices_ui_api::{DeviceRow, DevicesCommand, DevicesEvent};

// ---------------------------------------------------------------------------
// Wire types
// ---------------------------------------------------------------------------

/// One device of a `list` message.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WireDevice<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub last_seen: Option<&'a str>,
    pub connected: bool,
    /// `open` or `ask`. Older apps ignore it; an older host sends none, which reads as `open`.
    pub access: &'static str,
}

impl<'a> From<&'a DeviceRow> for WireDevice<'a> {
    fn from(row: &'a DeviceRow) -> Self {
        Self {
            id: &row.id,
            name: &row.name,
            last_seen: row.last_seen.as_deref(),
            connected: row.connected,
            access: row.access.as_str(),
        }
    }
}

/// Server to client. Deliberately no `Debug` derive: the manual impl prints
/// only the message type.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ServerMessage<'a> {
    #[serde(rename_all = "camelCase")]
    Hello {
        protocol: u32,
        pc_name: &'a str,
        pc_id: &'a str,
        relay_origin: &'a str,
        relay_online: bool,
    },
    Relay {
        online: bool,
    },
    List {
        devices: Vec<WireDevice<'a>>,
    },
    #[serde(rename_all = "camelCase")]
    PairWaiting {
        code_display: &'a str,
        qr_uri: &'a str,
        pc_id: &'a str,
        expires_at_ms: u64,
    },
    PairExpired,
    PairStopped,
    PairFailed,
    PairDenied,
    #[serde(rename_all = "camelCase")]
    PairRequest {
        id: &'a str,
        name: &'a str,
        sas_display: &'a str,
    },
    PairDone {
        id: &'a str,
        name: &'a str,
    },
    SaveError {
        message: &'a str,
    },
    #[serde(rename_all = "camelCase")]
    AccessRequest {
        id: &'a str,
        name: &'a str,
        expires_at_ms: u64,
    },
    AccessEnded {
        id: &'a str,
    },
    Show,
    OpenFeedback,
}

impl ServerMessage<'_> {
    /// The `type` value, safe to log.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Hello { .. } => "hello",
            Self::Relay { .. } => "relay",
            Self::List { .. } => "list",
            Self::PairWaiting { .. } => "pairWaiting",
            Self::PairExpired => "pairExpired",
            Self::PairStopped => "pairStopped",
            Self::PairFailed => "pairFailed",
            Self::PairDenied => "pairDenied",
            Self::PairRequest { .. } => "pairRequest",
            Self::PairDone { .. } => "pairDone",
            Self::SaveError { .. } => "saveError",
            Self::AccessRequest { .. } => "accessRequest",
            Self::AccessEnded { .. } => "accessEnded",
            Self::Show => "show",
            Self::OpenFeedback => "openFeedback",
        }
    }
}

impl fmt::Debug for ServerMessage<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ServerMessage({})", self.kind())
    }
}

fn unix_ms(time: SystemTime) -> u64 {
    time.duration_since(SystemTime::UNIX_EPOCH)
        .map(|elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

impl<'a> From<&'a DevicesEvent> for ServerMessage<'a> {
    fn from(event: &'a DevicesEvent) -> Self {
        match event {
            DevicesEvent::List(rows) => Self::List {
                devices: rows.iter().map(WireDevice::from).collect(),
            },
            DevicesEvent::PairWaiting {
                code_display,
                qr_uri,
                pc_id,
                expires_at,
            } => Self::PairWaiting {
                code_display,
                qr_uri,
                pc_id,
                expires_at_ms: unix_ms(*expires_at),
            },
            DevicesEvent::PairExpired => Self::PairExpired,
            DevicesEvent::PairStopped => Self::PairStopped,
            DevicesEvent::PairFailed => Self::PairFailed,
            DevicesEvent::PairDenied => Self::PairDenied,
            DevicesEvent::PairRequest {
                id,
                name,
                sas_display,
            } => Self::PairRequest {
                id,
                name,
                sas_display,
            },
            DevicesEvent::PairDone { id, name } => Self::PairDone { id, name },
            DevicesEvent::SaveError(message) => Self::SaveError { message },
            DevicesEvent::AccessRequest {
                id,
                name,
                expires_at,
            } => Self::AccessRequest {
                id,
                name,
                expires_at_ms: unix_ms(*expires_at),
            },
            DevicesEvent::AccessEnded { id } => Self::AccessEnded { id },
        }
    }
}

/// Client to server. `AccessAllow` and `AccessDeny` answer an `accessRequest`, as the popup does.
#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ClientMessage {
    Open,
    Revoke { id: String },
    StartPairing,
    CancelPairing,
    Allow { id: String },
    Deny { id: String },
    SetAccess { id: String, access: AccessWire },
    AccessAllow { id: String },
    AccessDeny { id: String },
}

/// The two values of `setAccess`. Anything else fails to decode, so the command is dropped.
#[derive(Debug, Deserialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub enum AccessWire {
    Open,
    Ask,
}

impl From<ClientMessage> for DevicesCommand {
    fn from(message: ClientMessage) -> Self {
        match message {
            ClientMessage::Open => Self::Open,
            ClientMessage::Revoke { id } => Self::Revoke(id),
            ClientMessage::StartPairing => Self::StartPairing,
            ClientMessage::CancelPairing => Self::CancelPairing,
            ClientMessage::Allow { id } => Self::Allow(id),
            ClientMessage::Deny { id } => Self::Deny(id),
            ClientMessage::AccessAllow { id } => Self::AccessAllow(id),
            ClientMessage::AccessDeny { id } => Self::AccessDeny(id),
            ClientMessage::SetAccess { id, access } => Self::SetAccess(
                id,
                match access {
                    AccessWire::Open => crate::devices_ui_api::Access::Open,
                    AccessWire::Ask => crate::devices_ui_api::Access::Ask,
                },
            ),
        }
    }
}

pub(super) const CLIENT_TYPES: [&str; 9] = [
    "open",
    "revoke",
    "startPairing",
    "cancelPairing",
    "allow",
    "deny",
    "setAccess",
    "accessAllow",
    "accessDeny",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_access_answers_decode_like_the_popups_buttons() {
        for (line, command) in [
            (
                r#"{"type":"accessAllow","id":"ABCD"}"#,
                DevicesCommand::AccessAllow("ABCD".into()),
            ),
            (
                r#"{"type":"accessDeny","id":"ABCD"}"#,
                DevicesCommand::AccessDeny("ABCD".into()),
            ),
        ] {
            let message: ClientMessage = serde_json::from_str(line).expect(line);
            assert_eq!(DevicesCommand::from(message), command);
        }
    }
}
