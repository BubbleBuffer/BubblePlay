// Endpoint authentication for one admitted signaling socket. The receiver owns sockets,
// peer connections and presentation; this module grants access only after the wire checks.
import { beginViewerHandshake } from "./dk-handshake.js";
import { parseSdpFingerprint, signBind, verifyBind } from "./dk-crypto.js";
import { MAX_E2EE_REFUSALS, MEDIA_AEAD_CAP, createMediaE2e, encryptionLabel } from "./e2ee-media.js";
import { createFileReceiver, createFileSender } from "./file-sealed.js";

export const VIEWER_CAPS = Object.freeze(["control-aead-v1", "dtls-bind-v1"]);
// Optional caps: advertised in the hello but never required of the PC.
export const LOGS_CAP = "client-logs-v1";
export const PREVIEWS_CAP = "monitor-previews-v1";
// The PC may ask its owner before admitting this browser; see docs/architecture/device-access.md.
export const APPROVAL_CAP = "approval-v1";
export const VIEWER_HELLO_CAPS = Object.freeze([...VIEWER_CAPS, LOGS_CAP, PREVIEWS_CAP, APPROVAL_CAP]);
// Relay end-to-end sealing of the WSS media socket (docs/architecture/relay-e2ee.md). The browser
// lists media-aead-v1 and opens sealed media; tests choose it with the announceMediaAead option of
// createViewerSession.
export const ANNOUNCE_MEDIA_AEAD = true;
// The same for file transfers on /file-ws (file-aead-v1); announceFileAead is the test option.
export const FILE_AEAD_CAP = "file-aead-v1";
export const ANNOUNCE_FILE_AEAD = true;
// Which app this is, for the PC's own log.
const CLIENT_KIND = "web";
const APPROVAL_STATES = new Set(["allowed", "waiting", "denied", "timeout"]);
// ctl the viewer may send before the PC allowed it: leaving, and keep-alives.
const PRE_APPROVAL_TYPES = new Set(["bye", "ping", "pong"]);
// ctl messages of the log and report upload; delivered to onLogMessage only when both sides
// negotiated client-logs-v1, ignored otherwise.
const LOG_TYPES = new Set(["logs-state", "logs-ack", "feedback-ack"]);
// Host monitor snapshots: delivered to onPreviewMessage only when both sides negotiated
// monitor-previews-v1, ignored otherwise.
const PREVIEW_TYPES = new Set(["monitor-preview"]);
export const AUTH_TIMEOUT_MS = 10_000;
const BINARY_KINDS = new Set(["cursor", "input"]);

export function browserDeviceName(nav = globalThis.navigator) {
  const ua = nav?.userAgent || "";
  const brands = nav?.userAgentData?.brands || [];
  const browser = brands.some(b => /Microsoft Edge/i.test(b.brand)) || /Edg\//.test(ua) ? "Edge"
    : brands.some(b => /Google Chrome/i.test(b.brand)) || /Chrome\//.test(ua) ? "Chrome"
    : /Firefox\//.test(ua) ? "Firefox" : /Safari\//.test(ua) ? "Safari" : "Browser";
  const platform = nav?.userAgentData?.platform || "";
  const os = /Android/i.test(platform + ua) ? "Android" : /iPhone|iPad|iPod/i.test(ua) ? "iOS"
    : /Windows/i.test(platform + ua) ? "Windows" : /Mac/i.test(platform + ua) ? "macOS"
    : /CrOS/i.test(ua) ? "ChromeOS" : /Linux/i.test(platform + ua) ? "Linux" : "";
  return (os ? `${browser} on ${os}` : browser).slice(0, 64);
}

// Local viewer log (dk-log.js). Absent in tests and when the log script is blocked.
const blog = (level, msg, fields) => { try { globalThis.BPLog?.log(level, "dk-session", msg, fields); } catch { /* logging never breaks a session */ } };
const describe = error => {
  if (error === undefined || error === null) return "";
  return `${error.name || "Error"}: ${String(error.message ?? error)}`.slice(0, 160);
};

export function sessionRefusal(reason, message = "") {
  if (reason === "pc-key-changed") return { title: "PC key changed", body: "This PC answered with a different key than the one this browser paired with. The session was closed before anything was sent. If the PC was reinstalled, remove it from the list and pair again." };
  if (reason === "auth-timeout") return { title: "PC not reachable", body: "This PC is not reachable." };
  if (reason === "e2ee-refused") return { title: "Session ended", body: "The media from the relay failed its encryption checks, so the session was closed." };
  if (reason.startsWith("missing-cap:")) return { title: "PC needs an update", body: `This PC does not offer ${reason.slice(12)}. Update BubblePlay on the PC.` };
  if (reason === "dtls-bind-required" || reason === "cap-missing") {
    const body = reason === "dtls-bind-required"
      ? "The PC requires a verified WebRTC connection (dtls-bind-v1) that this browser did not offer."
      : "This browser lacks a capability the PC requires.";
    return { title: "PC refused the session", body: body + (typeof message === "string" && message ? ` ${message.slice(0, 200)}` : "") };
  }
  const body = {
    "bind-failed": "The PC's connection could not be verified, so the session was closed.",
    "handshake-failed": "The PC's reply could not be verified, so the session was closed.",
    "unexpected-message": "The PC sent a message this browser did not expect, so the session was closed.",
    "socket-ended": "The connection to the PC dropped while the session was starting.",
    "start-failed": "This browser could not start the secure session. Reload and try again.",
  }[reason];
  return { title: "Session ended", body: body || "A control message failed its integrity check, so the session was closed." };
}

/** `send` must return false if the socket is no longer current. Call receive in wire order.
 * authTimeoutMs is the wait for auth-host (10 s; shorter for a recycled session). helloOptions and timers are test seams; production always generates fresh hello material.
 */
export function createViewerSession({ identity, pcId, pinnedPublic, relayOrigin, epoch,
  transport = "webrtc", name = browserDeviceName(), send, onAuthenticated = () => {},
  resumeToken = () => null, onApproval = () => {},
  onMessage = () => {}, onLogMessage = () => {}, onPreviewMessage = () => {}, onBinary = () => {}, onMediaReady = () => {}, onFailure = () => {},
  schedule = setTimeout, cancel = clearTimeout, helloOptions, authTimeoutMs = AUTH_TIMEOUT_MS, announceMediaAead = ANNOUNCE_MEDIA_AEAD, announceFileAead = ANNOUNCE_FILE_AEAD, e2eeRefusals }) {
  let ended = false, started = false, authenticated = false, capsReceived = false;
  // approved: the PC let this viewer in (always true when the PC does not ask first).
  let approved = false, approvalOffered = false, approvalTimer = null, approvalRefused = false;
  let handshake = null, ctl = null, H = null, pcPublic = null, e2eRoots = null;
  // Fixed by the PC's first caps; a later caps changes nothing.
  let mediaE2e = null, fileSealed = false;
  let timer = null, bindTimer = null, localBindSent = false, remoteBindVerified = false;
  let fingerprints = null, pendingBind = null, peerRevision = 0, bindWork = null;
  let readyNotified = false, logsNegotiated = false, previewsNegotiated = false;
  let incoming = Promise.resolve();
  const mediaReady = () => !ended && capsReceived && approved && (transport === "wss" || (localBindSent && remoteBindVerified));
  const sendWire = message => !ended && send(message) !== false;
  const clearTimers = () => { cancel(timer); cancel(bindTimer); cancel(approvalTimer); timer = bindTimer = approvalTimer = null; };
  function fail(reason = "control-failed", message, cause) {
    if (ended) return;
    ended = true;
    blog("warn", "session ended", { reason, cause: describe(cause) || undefined, authenticated });
    clearTimers();
    ctl = handshake = e2eRoots = null;
    onFailure(sessionRefusal(reason, message), reason);
  }
  function notifyReady() {
    if (!mediaReady() || readyNotified) return;
    readyNotified = true;
    cancel(bindTimer); bindTimer = null;
    onMediaReady();
  }
  async function sendSealed(message, binaryKind) {
    const channel = ctl;
    if (!channel || ended) return false;
    try {
      const envelope = binaryKind ? await channel.seal(binaryKind, message) : await channel.sealJson(message);
      if (ended || ctl !== channel) return false;
      if (!sendWire(envelope)) throw new Error("socket ended");
      return true;
    } catch (error) { fail(error?.message === "socket ended" ? "socket-ended" : "control-failed", undefined, error); return false; }
  }
  async function checkBind(revision = peerRevision) {
    if (!fingerprints || !pendingBind || ended) return;
    const signature = pendingBind.signature;
    const { local, remote } = fingerprints;
    let valid = false;
    let verifyError = null;
    try { valid = await verifyBind(pcPublic, H, remote, local, signature); } catch (error) { verifyError = error; }
    if (ended || revision !== peerRevision) return;
    if (!valid) return fail("bind-failed", undefined, verifyError ?? new Error("signature did not verify"));
    remoteBindVerified = true;
    notifyReady();
  }
  function admitted() {
    approved = true;
    cancel(approvalTimer); approvalTimer = null;
    blog("info", "session authenticated", { transport });
    onAuthenticated();
    notifyReady();
  }
  // The PC's answer to "may this browser in". Nothing but caps, ping and bye leaves before allowed.
  function handleApproval(inner) {
    if (!approvalOffered || approved || approvalRefused || !APPROVAL_STATES.has(inner.state)) return;
    cancel(approvalTimer); approvalTimer = null;
    blog("info", "approval", { state: inner.state });
    const note = { state: inner.state };
    if (inner.state === "allowed" && typeof inner.resume === "string" && /^[\x21-\x7e]{1,128}$/.test(inner.resume)) note.resume = inner.resume;
    if (inner.state === "waiting" && Number.isFinite(inner.seconds)) note.seconds = inner.seconds;
    if ((inner.state === "denied" || inner.state === "timeout") && Number.isFinite(inner.retryInSecs)) note.retryInSecs = inner.retryInSecs;
    if (inner.state === "denied" || inner.state === "timeout") approvalRefused = true;
    try { onApproval(note); } catch { /* the label never breaks a session */ }
    if (inner.state === "allowed") admitted();
  }
  async function receiveNow(message) {
    if (ended) return;
    if (message?.type === "auth-host") {
      if (!handshake || authenticated) return fail("unexpected-message", undefined, new Error("auth-host out of order"));
      // The deadline is for receiving auth-host. Verification may yield after
      // a reply that arrived just before the ten-second boundary.
      cancel(timer); timer = null;
      try {
        const result = await handshake.handleAuthHost(message);
        if (ended) return;
        ({ H, pcPublic, ctl, e2e: e2eRoots } = result);
        authenticated = true;
        // No endpoint traffic can precede the viewer's caps at sequence zero.
        if (!await sendSealed({ type: "caps", caps: [...VIEWER_HELLO_CAPS, ...(announceMediaAead ? [MEDIA_AEAD_CAP] : []), ...(announceFileAead ? [FILE_AEAD_CAP] : [])], name: String(name).replace(/[\x00-\x1f\x7f]/g, "").slice(0, 64), client: CLIENT_KIND,
          ...(typeof resumeToken() === "string" && resumeToken() ? { resume: resumeToken() } : {}) })) return;
        timer = schedule(() => fail("missing-cap:control-aead-v1"), AUTH_TIMEOUT_MS);
      } catch (error) { fail(error?.reason === "pc-key-changed" ? error.reason : "handshake-failed", undefined, error); }
      return;
    }
    if (message?.type === "auth-bind") {
      // An RTC attempt may finish its bind after the viewer selected WSS.
      if (transport === "wss") return;
      if (!authenticated || pendingBind ||
          Object.keys(message).sort().join(",") !== "signature,type" || typeof message.signature !== "string") return fail("bind-failed");
      pendingBind = message;
      await checkBind();
      return;
    }
    if (message?.type !== "ctl") return fail("unexpected-message", undefined, new Error(`unexpected ${String(message?.type).slice(0, 40)}`));
    // No ctl key exists before auth-host, so this ctl was sealed for an earlier session of the
    // same pair: the PC had not yet noticed the viewer's reconnect and the relay forwarded its
    // last messages to the new socket. It cannot be opened and must not end the new handshake.
    if (!ctl) { blog("debug", "ctl before auth-host dropped"); return; }
    try {
      if (BINARY_KINDS.has(message.kind)) {
        const bytes = await ctl.open(message);
        if (!ended && capsReceived && mediaReady()) onBinary(message.kind, bytes);
        else if (!capsReceived) fail("unexpected-message", undefined, new Error("binary before caps"));
        return;
      }
      const inner = await ctl.openJson(message);
      if (ended) return;
      if (inner.type === "error" && ["dtls-bind-required", "cap-missing"].includes(inner.code)) return fail(inner.code, inner.message);
      if (!capsReceived) {
        if (inner.type !== "caps" || !Array.isArray(inner.caps) || !inner.caps.every(cap => typeof cap === "string")) return fail("unexpected-message", undefined, new Error("first message was not caps"));
        const required = transport === "wss" ? ["control-aead-v1"] : VIEWER_CAPS;
        const missing = required.find(cap => !inner.caps.includes(cap));
        if (missing) return fail(`missing-cap:${missing}`);
        mediaE2e = createMediaE2e({ roots: e2eRoots, sealed: announceMediaAead && inner.caps.includes(MEDIA_AEAD_CAP), refusals: e2eeRefusals,
          onRefused: (check, count) => {
            blog("warn", "media refused", { check });
            if (count >= MAX_E2EE_REFUSALS) queueMicrotask(() => fail("e2ee-refused"));
          } });
        fileSealed = announceFileAead && inner.caps.includes(FILE_AEAD_CAP);
        capsReceived = true;
        logsNegotiated = inner.caps.includes(LOGS_CAP);
        previewsNegotiated = inner.caps.includes(PREVIEWS_CAP);
        cancel(timer); timer = null;
        approvalOffered = inner.caps.includes(APPROVAL_CAP);
        if (approvalOffered) { approvalTimer = schedule(() => fail("auth-timeout"), AUTH_TIMEOUT_MS); return; }
        admitted();
        return;
      }
      if (inner.type === "approval") return handleApproval(inner);
      if (!approved) return;
      if (LOG_TYPES.has(inner.type)) {
        if (logsNegotiated) { try { onLogMessage(inner); } catch { /* upload never breaks a session */ } }
        return;
      }
      if (PREVIEW_TYPES.has(inner.type)) {
        if (previewsNegotiated) { try { onPreviewMessage(inner); } catch { /* a picture never breaks a session */ } }
        return;
      }
      // The message is authentic (it opened and was in order). A handler that throws on malformed
      // content costs that message, not the session; only integrity failures above end it.
      try { await onMessage(inner); } catch (error) { blog("warn", "control message dropped", { type: String(inner?.type).slice(0, 40), cause: describe(error) }); }
    } catch (error) { fail("control-failed", undefined, error); }
  }
  return {
    get authenticated() { return authenticated && !ended; },
    get controlReady() { return capsReceived && approved && !ended; },
    /** True while the PC has not yet allowed this viewer in. */
    get awaitingApproval() { return capsReceived && !approved && !ended; },
    /** True once both sides advertised client-logs-v1 (known after the PC's caps arrived). */
    get logsNegotiated() { return logsNegotiated && !ended; },
    /** True once both sides advertised monitor-previews-v1. */
    get previewsNegotiated() { return previewsNegotiated && !ended; },
    get mediaReady() { return mediaReady(); },
    /** True once the PC's first caps fixed media as sealed, false when fixed as plain, null before them. */
    get mediaSealed() { return mediaE2e ? mediaE2e.sealed : null; },
    /**
     * How a file transfer started now is handled, fixed by the PC's first caps: { sealed: false }, or
     * { sealed: true, sender(batchId, index), receiver(batchId, index, size) }; null before the caps.
     */
    get fileSealing() {
      if (!mediaE2e || ended) return null;
      if (!fileSealed) return { sealed: false };
      const claimSalt = salt => mediaE2e.claimSalt(salt), hasSalt = salt => mediaE2e.hasSalt(salt);
      return { sealed: true,
        sender: (batchId, index) => createFileSender({ root: e2eRoots["file viewer-to-pc"], claimSalt, batchId, index }),
        receiver: (batchId, index, size) => createFileReceiver({ root: e2eRoots["file pc-to-viewer"], claimSalt, hasSalt, batchId, index, size }) };
    },
    /** The stats row "Encryption": "End to end" with protected media (WebRTC, or sealed on WSS) and sealed files, otherwise "Relay can read". */
    get encryption() { return encryptionLabel({ wss: transport === "wss", sealed: mediaE2e?.sealed === true, files: fileSealed }); },
    /** The handler for one new media socket, in the mode the first caps fixed; null before them. */
    mediaPacketHandler(options) { return mediaE2e && !ended ? mediaE2e.packetHandler(options) : null; },
    get rtcReady() { return !ended && capsReceived && localBindSent && remoteBindVerified; },
    async start() {
      if (started || ended) return;
      started = true;
      if (!(pinnedPublic instanceof Uint8Array) || pinnedPublic.length !== 32 || typeof epoch !== "string" || !/^[\x20-\x7e]{1,64}$/.test(epoch)) return fail("start-failed", undefined, new Error("bad pinned key or epoch"));
      timer = schedule(() => fail("auth-timeout"), authTimeoutMs);
      try {
        handshake = await beginViewerHandshake({ identity, pcId, pinnedPublic, relayOrigin, epoch, helloOptions,
          send: message => { if (!sendWire(message)) throw new Error("socket ended"); } });
      } catch (error) { fail("start-failed", undefined, error); }
    },
    receive(message) {
      const work = incoming.then(() => receiveNow(message));
      incoming = work.catch(error => fail("control-failed", undefined, error));
      return incoming;
    },
    sendControl(message) {
      if (!capsReceived || ended || (!approved && !PRE_APPROVAL_TYPES.has(message?.type))) return false;
      void sendSealed(message);
      return true;
    },
    /** Leaving on purpose: tells the PC to forget the resume token. Resolves once it is on the wire. */
    async bye() { return !!ctl && !ended && sendSealed({ type: "bye" }); },
    sendInput(bytes) {
      if (!mediaReady()) return false;
      const copy = bytes instanceof ArrayBuffer ? new Uint8Array(bytes.slice(0))
        : new Uint8Array(bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength));
      void sendSealed(copy, "input");
      return true;
    },
    bindPeer({ localSdp, remoteSdp }) {
      if (ended || !capsReceived || !approved || transport === "wss") return Promise.resolve();
      if (bindWork) return bindWork;
      const revision = peerRevision;
      bindTimer = schedule(() => fail("bind-failed"), AUTH_TIMEOUT_MS);
      bindWork = (async () => {
        try {
          const local = parseSdpFingerprint(localSdp);
          const remote = parseSdpFingerprint(remoteSdp);
          if (!local || !remote) {
            // Decision 23: no sha-256 fingerprint ends the session with a ctl error to the PC.
            await sendSealed({ type: "error", code: "dtls-bind-required", message: "no sha-256 DTLS fingerprint in the SDP" });
            if (revision === peerRevision) fail("bind-failed");
            return;
          }
          fingerprints = { local, remote };
          const signature = await signBind(identity.privateKey, H, fingerprints.local, fingerprints.remote);
          if (ended || revision !== peerRevision) return;
          if (!sendWire({ type: "auth-bind", signature })) return fail("bind-failed");
          localBindSent = true;
          await checkBind(revision);
          notifyReady();
        } catch (error) { if (revision === peerRevision) fail("bind-failed", undefined, error); }
      })();
      return bindWork;
    },
    resetPeer() {
      peerRevision++;
      fingerprints = pendingBind = bindWork = null;
      localBindSent = remoteBindVerified = readyNotified = false;
      cancel(bindTimer); bindTimer = null;
    },
    useWss() {
      transport = "wss";
      cancel(bindTimer); bindTimer = null;
      notifyReady();
    },
    close() { ended = true; clearTimers(); ctl = handshake = null; },
  };
}
