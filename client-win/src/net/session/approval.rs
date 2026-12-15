//! Ask-first access in the session: after the PC's caps, a PC that offers `approval-v1` may keep
//! the viewer waiting for its owner. Nothing but `caps`, `ping` and `bye` leaves meanwhile (no
//! offer, no media start, no input), and none of the session timers run yet: they start with the
//! stream, after the PC allowed it.

use super::*;
use crate::net::approval::{self as ask, Approval};

impl Session {
    /// Holds the handshake until the PC's ctl `approval` says `allowed`. A PC without
    /// `approval-v1` lets every viewer in, so there is nothing to wait for. `denied`, `timeout`
    /// and a PC that goes silent end the session (fatal: no reconnect asks the owner again).
    pub(super) async fn await_approval(
        &self,
        signal: &mut Lane,
        signal_rx: &mut Source,
        peer_caps: &[String],
    ) -> Result<(), Halt> {
        let asks = peer_caps.iter().any(|cap| cap == ask::CAP_APPROVAL);
        self.ask.set_host_asks(asks);
        if !asks {
            return Ok(());
        }
        let result = self.approval_loop(signal, signal_rx).await;
        self.stats.set_approval_wait(false);
        if matches!(result, Err(Halt::Stop)) {
            // Cancelled while the popup is up: the PC closes it on `bye`.
            self.say_bye(signal).await;
            close_lane(signal, signal_rx).await;
        }
        result
    }

    /// The viewer leaving on purpose: its token ends and a later connection asks again.
    pub(super) async fn say_bye(&self, signal: &mut Lane) {
        if self.ask.host_asks() {
            let bye = json!({"type": "bye"}).to_string();
            let _sent = timeout(SHUTDOWN_CLOSE, signal.send(bye)).await;
        }
    }

    /// Reads ctl messages until the PC decides. The first answer is due within the handshake
    /// time; once the PC says `waiting`, within its announced seconds plus [`ask::GRACE`]. The
    /// relay socket gets its heartbeat meanwhile.
    async fn approval_loop(&self, signal: &mut Lane, signal_rx: &mut Source) -> Result<(), Halt> {
        let mut deadline = Instant::now() + self.timing.handshake;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let step = left.min(self.timing.heartbeat);
            let expired = NetError::Handshake("timed out".to_owned());
            let read = self
                .within(step, expired, await_ctl(signal_rx, signal, &self.stats))
                .await;
            let opened = match read {
                Ok(opened) => opened,
                Err(Halt::Transient(NetError::Handshake(_))) if step < left => {
                    signal.send_plain(ping_message()).await?;
                    count(&self.stats.heartbeats_sent);
                    continue;
                }
                Err(Halt::Transient(NetError::Handshake(_))) => return Err(self.refused(ask::TIMED_OUT)),
                Err(halt) => return Err(halt),
            };
            if let Some(error) = p2::pc_error(&opened) {
                return Err(device_keys(error));
            }
            let Opened::Text { kind, text } = &opened else {
                continue;
            };
            if kind != "approval" {
                continue;
            }
            match ask::parse(text) {
                Some(Approval::Allowed { resume }) => {
                    self.ask.set_resume(resume);
                    return Ok(());
                }
                Some(Approval::Waiting { seconds }) => {
                    self.stats.set_approval_wait(true);
                    deadline = Instant::now() + Duration::from_secs(seconds) + ask::GRACE;
                }
                Some(Approval::Denied) => return Err(self.refused(ask::DENIED)),
                Some(Approval::TimedOut) => return Err(self.refused(ask::TIMED_OUT)),
                None => {}
            }
        }
    }

    /// The end of a connect the PC did not allow: the session's token is gone with it.
    fn refused(&self, text: &str) -> Halt {
        self.ask.set_resume(None);
        Halt::Fatal(NetError::DeviceKeys(text.to_owned()))
    }
}
