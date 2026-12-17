// Per-device "ask first" on the viewer: nothing but caps, ping and bye leaves before the PC allowed
// the viewer in; the in-page resume token; the three waiting screens. docs/architecture/device-access.md
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createViewerSession } from "../public/dk-session.js";
import { createApprovalFlow, APPROVAL_TITLES } from "../public/approval.js";
import { createCtlChannel } from "../public/dk-crypto.js";

const { handshake: hs } = JSON.parse(readFileSync(new URL("../../fixtures/device-keys-contract.json", import.meta.url)));
const bytes = value => new Uint8Array(Buffer.from(value, "base64url"));
const hex = value => new Uint8Array(Buffer.from(value, "hex"));
const pcCaps = ["control-aead-v1", "dtls-bind-v1", "approval-v1"];
const until = async condition => { for (let i = 0; i < 500 && !condition(); i++) await new Promise(resolve => setTimeout(resolve, 5)); };

async function harness(overrides = {}) {
  const timers = new Map();
  let nextTimer = 0;
  const events = { sent: [], failures: [], authenticated: 0, ready: 0, approvals: [] };
  const privateKey = await crypto.subtle.importKey("pkcs8", hex("302e020100300506032b657004220420" + hs.viewer.seedHex), "Ed25519", false, ["sign"]);
  const key = text => crypto.subtle.importKey("raw", hex(text), "AES-GCM", false, ["encrypt", "decrypt"]);
  const pcCtl = createCtlChannel({ sendKey: await key(hs.controlKeys.pcToViewerHex), recvKey: await key(hs.controlKeys.viewerToPcHex) });
  const session = createViewerSession({
    identity: { id: hs.viewer.id, publicRaw: bytes(hs.viewer.public), privateKey },
    pcId: hs.pc.id, pinnedPublic: bytes(hs.pc.public), relayOrigin: hs.relayOrigin, epoch: hs.sessionEpoch, transport: "wss",
    name: "Firefox on Linux", helloOptions: { nonce: bytes(hs.viewer.nonce), ephemeralSeed: hex(hs.viewer.ephemeralPrivateHex) },
    send: message => { events.sent.push(message); return true; },
    onFailure: (refusal, reason) => events.failures.push({ ...refusal, reason }),
    onAuthenticated: () => events.authenticated++, onMediaReady: () => events.ready++,
    onApproval: note => events.approvals.push(note),
    schedule: (fn, delay) => { const id = ++nextTimer; timers.set(id, { fn, delay }); return id; },
    announceMediaAead: false, announceFileAead: false,   // about the approval step: the sealing caps are not listed here
    cancel: id => timers.delete(id), ...overrides,
  });
  await session.start();
  await session.receive(hs.messages.authHost);
  const firstCaps = await pcCtl.openJson(events.sent.find(message => message.type === "ctl"));
  const say = async message => session.receive(await pcCtl.sealJson(message));
  await say({ type: "caps", caps: pcCaps });
  return { session, events, timers, pcCtl, firstCaps, say };
}

const sentKinds = events => events.sent.filter(message => message.type === "ctl").map(message => message.kind);

test("before allowed only caps, ping and bye leave the viewer, and the waiting PC trips no timer", async () => {
  const h = await harness();
  assert.equal(h.firstCaps.caps.at(-1), "approval-v1");
  assert.equal("resume" in h.firstCaps, false);
  assert.equal(h.events.authenticated, 0);
  assert.equal(h.session.controlReady, false);
  for (const type of ["offer", "media-control", "clipboard", "stream-mode"]) assert.equal(h.session.sendControl({ type }), false, type);
  assert.equal(h.session.sendInput(new Uint8Array([1])), false);
  assert.equal(h.session.sendControl({ type: "ping" }), true);
  await h.say({ type: "approval", state: "waiting", seconds: 30 });
  assert.deepEqual(h.events.approvals, [{ state: "waiting", seconds: 30 }]);
  assert.deepEqual([...h.timers.values()], [], "neither the caps timer nor the approval timer runs while the PC waits for its owner");
  assert.deepEqual(h.events.failures, []);
  await until(() => sentKinds(h.events).length >= 2);
  assert.deepEqual(sentKinds(h.events), ["caps", "ping"]);
  await h.say({ type: "approval", state: "allowed", resume: "token-1" });
  assert.equal(h.events.authenticated, 1);
  assert.equal(h.events.approvals.at(-1).resume, "token-1");
  assert.equal(h.session.sendControl({ type: "offer", sdp: "x" }), true);
  assert.equal(h.session.mediaReady, true);
  h.session.close();
});

test("a PC that never answers the approval question ends the session after ten seconds", async () => {
  const h = await harness();
  const [timer] = [...h.timers.values()];
  assert.equal(timer.delay, 10_000);
  timer.fn();
  assert.equal(h.events.failures[0].reason, "auth-timeout");
});

test("the resume token is kept for the next automatic reconnect and ends with Cancel", async () => {
  const flow = createApprovalFlow({ gate: () => null, leave() {}, retry() {}, end() {}, bye: async () => {} });
  const first = await harness({ onApproval: note => flow.handle(note) });
  await first.say({ type: "approval", state: "allowed", resume: "token-1" });
  assert.equal(flow.resume(), "token-1");
  const again = await harness({ resumeToken: flow.resume });
  assert.equal(again.firstCaps.resume, "token-1");
  await flow.cancel();
  assert.equal(flow.resume(), null);
  const fresh = await harness({ resumeToken: flow.resume });
  assert.equal("resume" in fresh.firstCaps, false);
  for (const h of [first, again, fresh]) h.session.close();
});

// A screen host that records what the flow draws.
function fakeGate() {
  const screens = [];
  let current = null;
  const gate = {
    screens,
    frame(title) { current = { title, buttons: [], append() {} }; return current; },
    el: () => ({ append() {}, setAttribute() {} }),
    line: () => ({}),
    button(label, kind, onClick) { const b = { label, kind, onClick }; current.buttons.push(b); return b; },
    actionRow: (...buttons) => buttons,
    run: task => task(),
    show(panel) { screens.push(panel); },
    showBusy(text) { screens.push({ busy: text }); },
  };
  return gate;
}

test("denied and no answer end the session and each shows its own screen with Try again; Cancel says bye", async () => {
  for (const state of ["denied", "timeout"]) {
    const gate = fakeGate();
    const calls = [];
    const flow = createApprovalFlow({ gate: () => gate, leave: () => calls.push("leave"), retry: () => calls.push("retry"),
      end: refusal => calls.push(["end", refusal.title]), bye: async () => calls.push("bye") });
    flow.handle({ state: "waiting", seconds: 30 });
    const waiting = gate.screens.at(-1);
    assert.equal(waiting.title, "Waiting for the PC to allow this");
    assert.deepEqual(waiting.buttons.map(button => button.label), ["Cancel"]);
    waiting.buttons[0].onClick();
    await until(() => calls.includes("leave"));
    assert.deepEqual(calls, ["bye", "leave"]);
    calls.length = 0;
    flow.handle({ state, retryInSecs: 15 });
    const screen = gate.screens.at(-1);
    assert.equal(screen.title, APPROVAL_TITLES[state]);
    assert.notEqual(screen.title, APPROVAL_TITLES.waiting);
    assert.deepEqual(calls, [["end", APPROVAL_TITLES[state]]]);
    screen.buttons.find(button => button.label === "Try again").onClick();
    assert.deepEqual(calls.at(-1), "retry");
  }
});

test("Cancel puts a real bye on the wire before the session closes", async () => {
  const h = await harness();
  assert.equal(await h.session.bye(), true);
  const envelope = h.events.sent.filter(message => message.type === "ctl").at(-1);
  assert.equal(envelope.kind, "bye");
  assert.deepEqual(await h.pcCtl.openJson(envelope), { type: "bye" });
  h.session.close();
});

test("the PC's cap-missing refusal still ends the session while waiting for approval", async () => {
  const h = await harness();
  await h.say({ type: "error", code: "cap-missing", message: "x" });
  assert.equal(h.events.failures[0].title, "PC refused the session");
});
