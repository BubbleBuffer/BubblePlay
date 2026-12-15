//! The client log and feedback upload as the host protocol serves it.

use super::*;

impl HostProtocol {
    /// The viewer's ctl `caps` may advertise `client-logs-v1` (the cap is also read from its
    /// auth-hello). Turning it on queues `logs-state`.
    pub(super) fn note_viewer_caps(&mut self, json: &str) {
        if let Some(caps) = serde_json::from_str::<Value>(json)
            .ok()
            .and_then(|value| value["caps"].as_array().cloned())
        {
            for cap in caps.iter().filter_map(Value::as_str) {
                if !self.viewer_caps.iter().any(|known| known == cap) {
                    self.viewer_caps.push(cap.to_owned());
                }
            }
        }
        let offered = serde_json::from_str::<Value>(json)
            .ok()
            .and_then(|value| value["caps"].as_array().cloned())
            .is_some_and(|caps| caps.iter().any(|cap| cap.as_str() == Some(CAP_CLIENT_LOGS)));
        if offered && self.session.is_established() && !self.peer_pairing && self.gate.admitted() {
            if let Some(upload) = self.upload.as_mut() {
                upload.offer();
            }
        }
    }

    /// One upload ctl message from the authenticated viewer. Answers that need no disk work are
    /// queued here, the rest come from `drain_upload`.
    pub(super) fn upload_message(&mut self, kind: &str, json: &str) {
        if self.peer_pairing || !self.session.is_established() {
            self.record_drop("client log message before authentication");
            return;
        }
        let Some(upload) = self.upload.as_mut() else {
            self.record_drop("client log message while the upload is off");
            return;
        };
        match upload.on_message(kind, json) {
            Ok(replies) => self.send_upload(replies),
            Err(reason) => self.record_drop(reason),
        }
    }

    /// Worker results, a deferred `logs-state` and feedback timeouts. Never blocks.
    pub(super) fn drain_upload(&mut self) {
        let Some(upload) = self.upload.as_mut() else {
            return;
        };
        let replies = upload.poll();
        if !replies.is_empty() {
            self.send_upload(replies);
        }
    }

    /// Seals upload answers as ctl messages. They are allowed before the transport latch: like `caps`
    /// they are ours, small and need no media.
    fn send_upload(&mut self, replies: Vec<Value>) {
        for reply in replies {
            if !self.session.is_established() || self.peer_pairing {
                return;
            }
            let Some(kind) = reply["type"].as_str().map(str::to_owned) else {
                continue;
            };
            match self.session.seal_text(&kind, &reply.to_string()) {
                Ok(envelope) => match serde_json::from_str(&envelope) {
                    Ok(value) => self.effects.push(Effect::Send(value)),
                    Err(error) => tracing::warn!(%error, "sealed upload answer is not JSON"),
                },
                Err(error) => {
                    tracing::warn!(%error, "sealing a client log answer failed; ending the viewer");
                    self.terminate();
                    return;
                }
            }
        }
    }
}
