import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createViewerSession, VIEWER_HELLO_CAPS } from "../public/dk-session.js";
import { createCtlChannel } from "../public/dk-crypto.js";
import { createMediaE2e, deriveE2eRoots } from "../public/e2ee-media.js";
import { createWssMediaSocket } from "../public/wss-media-socket.js";

// The browser side of relay end-to-end media sealing (docs/architecture/relay-e2ee.md), driven by
// the shared vectors in fixtures/relay-e2ee-contract.json.
const fx = JSON.parse(readFileSync(new URL("../../fixtures/relay-e2ee-contract.json", import.meta.url), "utf8"));
const { handshake: hs } = JSON.parse(readFileSync(new URL("../../fixtures/device-keys-contract.json", import.meta.url)));
const hex = value => new Uint8Array(Buffer.from(value, "hex"));
const toHex = bytes => Buffer.from(bytes).toString("hex");
const buf = value => hex(value).buffer;
const media = fx.media;
const open = buf(media.openRecordHex);
const record = index => buf(media.records[index].recordHex);
const plain = index => media.records[index].plaintextHex;

const rootsFor = (transcriptHex = fx.inputs.transcriptHashHex) => deriveE2eRoots(hex(fx.inputs.sharedSecretHex), hex(transcriptHex));

// Runs messages through one sealed handler. Returns what was delivered and the check that refused.
async function run(messages, e2e) {
  e2e ??= createMediaE2e({ roots: await rootsFor(), sealed: true });
  const out = { delivered: [], refused: null, e2e };
  const handler = e2e.packetHandler({ deliver: data => out.delivered.push(toHex(new Uint8Array(data))), refuse: check => { out.refused = check; } });
  for (const message of messages) handler.receive(message);
  await handler.whenIdle();
  return out;
}

test("the sealed media socket opens the contract's records in order and refuses everything else, naming the check", async () => {
  const flipped = new Uint8Array(record(0));
  flipped[flipped.length - 1] ^= 1;
  const movedCounter = new Uint8Array(record(0));
  movedCounter[15] = 1;
  const asVideo = new Uint8Array(record(1));
  asVideo[4] = 1;

  // Delivered back to back, so the ordered chain is what keeps the counters straight.
  const good = await run([open, record(0), record(1), record(2)]);
  assert.equal(good.refused, null);
  assert.deepEqual(good.delivered, [plain(0), plain(1), plain(2)]);

  const cases = [
    ["tampered", [open, flipped.buffer], "e2ee-open"],
    ["tampered-prefix", [open, movedCounter.buffer], "e2ee-counter"],
    ["replayed", [open, record(0), record(1), record(0)], "e2ee-counter"],
    ["reordered", [open, record(2)], "e2ee-counter"],
    ["plain-when-agreed", [open, buf(plain(0))], "e2ee-plain"],
    ["plain-before-open", [buf(plain(0))], "e2ee-plain"],
    ["second-open", [open, record(0), open], "e2ee-open"],
    ["wrong-channel", [open, asVideo.buffer], "e2ee-open"],
  ];
  for (const [name, messages, check] of cases) {
    const result = await run(messages);
    assert.equal(result.refused, check, name);
  }
  // A refused socket is finished: the record that would have opened next is not delivered.
  assert.deepEqual((await run([open, flipped.buffer, record(0)])).delivered, []);

  const crossSession = await run([open, record(0)], createMediaE2e({ roots: await rootsFor(fx.inputs.otherSessionTranscriptHashHex), sealed: true }));
  assert.equal(crossSession.refused, "e2ee-open", "cross-session");
  assert.deepEqual(crossSession.delivered, []);

  // Sealed records that arrive before this socket's open record are left over from the host's
  // previous socket: dropped, not a refusal.
  const early = await run([record(0), record(1), open, record(0), record(1), record(2)]);
  assert.equal(early.refused, null);
  assert.deepEqual(early.delivered, [plain(0), plain(1), plain(2)]);

  // The same salt on another media socket of the session is refused.
  const first = await run([open, record(0)]);
  const reused = await run([open], first.e2e);
  assert.equal(reused.refused, "e2ee-salt", "salt-reused");
});

// A session whose handshake used the fixture keys, with the PC's first caps already received.
async function sessionWith(pcCaps, { announceMediaAead = true, onFailure = () => {} } = {}) {
  const sent = [];
  const key = text => crypto.subtle.importKey("raw", hex(text), "AES-GCM", false, ["encrypt", "decrypt"]);
  const pcCtl = createCtlChannel({ sendKey: await key(hs.controlKeys.pcToViewerHex), recvKey: await key(hs.controlKeys.viewerToPcHex) });
  const privateKey = await crypto.subtle.importKey("pkcs8", hex("302e020100300506032b657004220420" + hs.viewer.seedHex), "Ed25519", false, ["sign"]);
  const session = createViewerSession({
    identity: { id: hs.viewer.id, publicRaw: new Uint8Array(Buffer.from(hs.viewer.public, "base64url")), privateKey },
    pcId: hs.pc.id, pinnedPublic: new Uint8Array(Buffer.from(hs.pc.public, "base64url")), relayOrigin: hs.relayOrigin, epoch: hs.sessionEpoch,
    transport: "wss", helloOptions: { nonce: new Uint8Array(Buffer.from(hs.viewer.nonce, "base64url")), ephemeralSeed: hex(hs.viewer.ephemeralPrivateHex) },
    send: message => { sent.push(message); return true; }, onFailure, announceMediaAead, schedule: () => 0, cancel() {},
  });
  await session.start();
  await session.receive(hs.messages.authHost);
  const viewerCaps = await pcCtl.openJson(sent.find(message => message.type === "ctl"));
  const hostCaps = async caps => session.receive(await pcCtl.sealJson({ type: "caps", caps }));
  if (pcCaps) await hostCaps(pcCaps);
  return { session, viewerCaps, hostCaps };
}
const hostCaps = ["control-aead-v1", "media-aead-v1"];

test("the first caps fix the media mode for the session; an old host still plays plain", async () => {
  const delivered = [];
  const handle = (session, message) => {
    const handler = session.mediaPacketHandler({ deliver: data => delivered.push(toHex(new Uint8Array(data))), refuse() {} });
    handler.receive(message);
    return handler.whenIdle();
  };

  // The viewer lists the cap only when told to; the shipped default does not.
  assert.ok(!VIEWER_HELLO_CAPS.includes("media-aead-v1"));
  assert.ok(!(await sessionWith(null, { announceMediaAead: false })).viewerCaps.caps.includes("media-aead-v1"));
  const sealed = await sessionWith(null);
  assert.ok(sealed.viewerCaps.caps.includes("media-aead-v1"));

  // No media bytes are accepted before the host's caps.
  assert.equal(sealed.session.mediaPacketHandler({ deliver() {}, refuse() {} }), null);
  assert.equal(sealed.session.mediaSealed, null);
  await sealed.hostCaps(hostCaps);
  assert.equal(sealed.session.mediaSealed, true);

  // A later caps without the cap lowers nothing: an unsealed frame is still refused.
  await sealed.hostCaps(["control-aead-v1"]);
  assert.equal(sealed.session.mediaSealed, true);
  let refused = null;
  const sealedHandler = sealed.session.mediaPacketHandler({ deliver: data => delivered.push(data), refuse: check => { refused = check; } });
  sealedHandler.receive(buf(plain(0)));
  await sealedHandler.whenIdle();
  assert.equal(refused, "e2ee-plain");
  assert.deepEqual(delivered, []);

  // An old host, a host that lists the cap to a viewer that does not, and a host whose first caps lack it: plain.
  for (const old of [await sessionWith(["control-aead-v1"]), await sessionWith(hostCaps, { announceMediaAead: false })]) {
    assert.equal(old.session.mediaSealed, false);
    assert.equal(old.session.encryption, "Relay can read");
    await handle(old.session, buf(plain(0)));
    await old.hostCaps(hostCaps); // a later caps does not raise it
    assert.equal(old.session.mediaSealed, false);
  }
  assert.deepEqual(delivered, [plain(0), plain(0)]);
  assert.equal(sealed.session.encryption, "End to end");
});

test("three refusals end the session with one plain error; each earlier one closes the media socket, and the log names the check only", async () => {
  const logs = [];
  globalThis.BPLog = { log: (...args) => logs.push(JSON.stringify(args)) };
  try {
    const failures = [];
    const { session } = await sessionWith(hostCaps, { onFailure: (refusal, reason) => failures.push({ refusal, reason }) });
    const sockets = [], acks = [];
    class FakeSocket {
      constructor() { this.readyState = 1; this.sent = []; this.closed = null; sockets.push(this); }
      send(text) { this.sent.push(text); }
      close(code, reason) { this.closed = [code, reason]; this.readyState = 3; }
    }
    const wss = createWssMediaSocket({
      active: () => true, epoch: () => "e", ticket: () => (session.mediaReady ? "t" : null), url: () => "wss://relay.test/media-ws",
      now: () => 1, packetHandler: options => session.mediaPacketHandler(options), onPacket: data => acks.push(data.byteLength),
      onOpen() {}, onPeer() {}, onClosed() {}, log() {}, trace() {}, makeSocket: () => new FakeSocket(),
      setTimeout: () => 0, clearTimeout() {}, setInterval: () => 0, clearInterval() {}, random: () => 0.5,
    });
    const settle = () => new Promise(resolve => setTimeout(resolve, 20));
    for (let round = 1; round <= 3; round++) {
      wss.open();
      const socket = sockets.at(-1);
      socket.onmessage({ data: JSON.stringify({ type: "hello-ok" }) });
      socket.onmessage({ data: open });
      // The fixture has one salt: the first socket takes it, and opening with it again is refused.
      if (round === 1) {
        socket.onmessage({ data: record(0) }); // opens: reaches onPacket
        socket.onmessage({ data: buf(plain(0)) }); // unsealed on a sealed socket: refused
      }
      await settle();
      assert.deepEqual(socket.closed, [1000, "e2ee"], `socket ${round} closed`);
      assert.equal(failures.length, round === 3 ? 1 : 0, `round ${round}`);
    }
    assert.equal(acks.length, 1, "the good record before the first refusal was delivered");
    assert.equal(failures[0].reason, "e2ee-refused");
    assert.equal(failures[0].refusal.title, "Session ended");
    const refusedLogs = logs.filter(line => line.includes("media refused"));
    assert.equal(refusedLogs.length, 3);
    assert.deepEqual(refusedLogs.map(line => /e2ee-[a-z]+/.exec(line)[0]), ["e2ee-plain", "e2ee-salt", "e2ee-salt"]);
    assert.ok(!logs.some(line => line.includes(plain(0).slice(0, 16)) || line.includes(media.saltHex)), "the log has no content");
    // Once the session ended, a new media socket gets no handler: its bytes are dropped.
    assert.equal(session.mediaPacketHandler({ deliver() {}, refuse() {} }), null);
  } finally {
    delete globalThis.BPLog;
  }
});
