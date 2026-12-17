// Relay end-to-end encryption through the native relay (docs/architecture/relay-e2ee.md): the real bp-relay binary, the
// real viewer modules, and a fake PC whose sealing is written here with node:crypto, so it is a second implementation.
// Both sides list media-aead-v1 and file-aead-v1. Everything that crossed the relay is recorded on the sockets' ends
// and searched for what must not be there; tampering is injected from the PC side, since the relay forwards blindly.
import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { createCipheriv, createDecipheriv, createHash, createHmac, hkdfSync, randomBytes } from "node:crypto";
import WebSocket from "ws";
import { FileTransferClient } from "../public/file-client.js";
import { FT, decodeFilePacket, encodeAccept, encodeAck, encodeData, encodeDone, encodeOffer, encodeResult } from "../public/file-transfer.js";
import { encodeFrameV4, parseFrameV4 } from "../public/media-v4.js";
import {
  answerAuth, closeSocket, controlFor, delay, loadIdentity, openDataSocket, openHost,
  openSessionViewer, startRelay,
} from "./harness.mjs";

const CHUNK = 65_488, TAG = 16, SALT = 32, PREFIX = 16;
const CAPS = ["control-aead-v1", "media-aead-v1", "file-aead-v1"];
const OFFER_ID = "0123456789abcdef0123456789abcdef";
const TIMEOUT = 40_000;

let relay = null;
let PC = null;
let VIEWER = null;

before(async () => {
  PC = await loadIdentity("pc");
  VIEWER = await loadIdentity("viewer");
  relay = await startRelay();
});

after(async () => {
  await relay?.stop();
  relay = null;
});

// The PC's relay end-to-end root keys (docs/architecture/relay-e2ee.md): HKDF over the same shared secret, salted with H,
// one per channel and direction. Returns the 32-byte root key as a Buffer.
async function e2eRootsFor(answer) {
  const peer = await crypto.subtle.importKey("raw", answer.viewerEphemeral, { name: "X25519" }, false, []);
  const shared = Buffer.from(await crypto.subtle.deriveBits({ name: "X25519", public: peer }, answer.pcPrivate, 256));
  return (channel, direction) => Buffer.from(hkdfSync("sha256", shared, answer.H, Buffer.from(`bubbleplay-e2e-v1 ${channel} ${direction}`, "utf8"), 32));
}

// ---- a signed-in session with both caps agreed ----

async function sealedSession() {
  const host = await openHost(relay, PC, [VIEWER.id]);
  const viewer = openSessionViewer(relay, VIEWER, PC.publicRaw, PC, null, { announceMediaAead: true, announceFileAead: true });
  const hello = await viewer.raw.take(message => message.type === "hello-ok", "viewer hello-ok");
  const joined = await host.box.take(message => message.type === "peer-joined", "peer-joined");
  const authHello = await host.box.take(message => message.type === "auth-hello", "auth-hello");
  const answer = await answerAuth(host, authHello, joined.mediaEpoch);
  await host.box.take(message => message.type === "auth-finish", "auth-finish");
  const pcControl = await controlFor(answer);
  const viewerCaps = pcControl.open(await host.box.take(message => message.type === "ctl" && message.kind === "caps", "viewer caps"));
  assert.ok(viewerCaps.caps.includes("media-aead-v1") && viewerCaps.caps.includes("file-aead-v1"), "the viewer lists both caps");
  host.socket.send(JSON.stringify(pcControl.seal({ type: "caps", caps: CAPS })));
  await viewer.events.take(event => event.type === "authenticated", "viewer authenticated");
  const sockets = [];
  return {
    host, viewer, pcControl, root: await e2eRootsFor(answer), epoch: hello.mediaEpoch, ticket: hello.ticket, sockets,
    session: () => viewer.session(),
    async close() {
      for (const socket of sockets) await closeSocket(socket);
      await closeSocket(viewer.socket);
      await closeSocket(host.socket);
    },
  };
}

// Every message a socket gets or sends, as bytes (text as its UTF-8).
function record(socket, log) {
  socket.on("message", data => log.push(Buffer.from(data)));
  const send = socket.send.bind(socket);
  socket.send = (data, ...rest) => { log.push(Buffer.from(typeof data === "string" ? Buffer.from(data) : data)); return send(data, ...rest); };
  return log;
}
async function until(check, what) {
  for (let waited = 0; waited < 8_000; waited += 10) {
    if (check()) return;
    await delay(10);
  }
  assert.fail(`timed out waiting for ${what}`);
}

// ---- the fake PC's sealing, from the design note ----

const hkdf = (root, salt, info) => Buffer.from(hkdfSync("sha256", root, salt, Buffer.from(info), 32));
const nonceOf = counter => { const out = Buffer.alloc(12); out.writeBigUInt64BE(BigInt(counter), 4); return out; };
function sealGcm(key, counter, aad, plain) {
  const cipher = createCipheriv("aes-256-gcm", key, nonceOf(counter));
  cipher.setAAD(aad);
  return Buffer.concat([cipher.update(plain), cipher.final(), cipher.getAuthTag()]);
}
function openGcm(key, counter, aad, sealed) {
  const decipher = createDecipheriv("aes-256-gcm", key, nonceOf(counter));
  decipher.setAAD(aad);
  decipher.setAuthTag(sealed.subarray(sealed.length - TAG));
  return Buffer.concat([decipher.update(sealed.subarray(0, sealed.length - TAG)), decipher.final()]);
}

// The authenticated open record: prefix, salt, then HMAC-SHA256 under the open key from the video root.
function signedOpen(root, head, salt) {
  const signed = Buffer.concat([head, salt]);
  return Buffer.concat([signed, createHmac("sha256", hkdf(root("video", "pc-to-viewer"), Buffer.alloc(0), "bubbleplay-e2e-v1 media-open")).update(signed).digest()]);
}

// One media socket's records: the open record with a fresh salt, then video and audio with their own counters.
function mediaSealer(root, salt = randomBytes(SALT)) {
  const keys = { video: hkdf(root("video", "pc-to-viewer"), salt, "bubbleplay-e2e-v1 media-stream"), audio: hkdf(root("audio", "pc-to-viewer"), salt, "bubbleplay-e2e-v1 media-stream") };
  const next = { video: 0, audio: 0 };
  const prefix = (type, counter) => { const out = Buffer.alloc(PREFIX); out.write("BPE1"); out[4] = type; out.writeBigUInt64BE(BigInt(counter), 8); return out; };
  return {
    open: signedOpen(root, prefix(0, 0), salt),
    seal(kind, plain, counter = next[kind]++) {
      const header = prefix(kind === "video" ? 1 : 2, counter);
      return Buffer.concat([header, sealGcm(keys[kind], counter, header, plain)]);
    },
  };
}

// A /host-media-ws and a /media-ws on the session, the viewer's socket feeding the session's packet handler as the
// page does. `refused` collects the checks; a refusal closes the viewer's socket as the page does.
async function mediaPair(s) {
  const pc = await openDataSocket(relay, "/host-media-ws", PC.id, s.epoch, { type: "hello", role: "media-host", ticket: s.host.ticket });
  const viewer = await openDataSocket(relay, "/media-ws", PC.id, s.epoch, { type: "hello", role: "media-viewer", ticket: s.ticket });
  s.sockets.push(pc.socket, viewer.socket);
  const log = record(viewer.socket, []);
  await pc.box.take(message => message.type === "media-peer" && message.present === true, "viewer present");
  const delivered = [], refused = [];
  const handler = s.session().mediaPacketHandler({
    deliver: data => delivered.push(Buffer.from(data)),
    refuse: check => { refused.push(check); viewer.socket.close(1000, "e2ee"); },
  });
  viewer.socket.on("message", (data, isBinary) => { if (isBinary) handler.receive(new Uint8Array(data)); });
  return {
    delivered, refused, log,
    send: bytes => pc.socket.send(bytes),
    async settle(count) { await until(() => log.filter(item => item.length > 2 && item[0] !== 0x7b).length >= count, `${count} records at the viewer`); await handler.whenIdle(); },
  };
}

const video = (seq, payload) => Buffer.from(encodeFrameV4({ key: seq === 0, codec: 1, generation: 1, seq, data: payload }));
const audio = payload => Buffer.concat([Buffer.from("BPA1"), Buffer.from("010001020000bb800000000000000000000f4240", "hex"), payload]);

test("sealed media crosses the relay without a BPV4 or BPA1 header or frame bytes, and the viewer decodes it in order", { timeout: TIMEOUT }, async () => {
  const s = await sealedSession();
  try {
    const media = await mediaPair(s);
    const sealer = mediaSealer(s.root);
    const payloads = [randomBytes(900), randomBytes(700), randomBytes(500)];
    const plain = [video(0, payloads[0]), audio(payloads[1]), video(1, payloads[2])];
    media.send(sealer.open);
    media.send(sealer.seal("video", plain[0]));
    media.send(sealer.seal("audio", plain[1]));
    media.send(sealer.seal("video", plain[2]));
    await media.settle(4);
    assert.deepEqual(media.refused, []);
    assert.deepEqual(media.delivered, plain, "opened in order");
    assert.deepEqual([plain[0], plain[2]].map(frame => parseFrameV4(frame).seq), [0, 1]);

    const wire = Buffer.concat(media.log);
    for (const marker of ["BPV4", "BPA1"]) assert.ok(!wire.includes(marker), `no ${marker} header on the wire`);
    for (const payload of payloads) for (let at = 0; at + 16 <= payload.length; at += 16) assert.ok(!wire.includes(payload.subarray(at, at + 16)), "no frame bytes on the wire");
  } finally { await s.close(); }
});

const refusalCase = async (s, label, steps, expectedCheck, expectedDelivered) => {
  const media = await mediaPair(s);
  steps(media, mediaSealer(s.root));
  await until(() => media.refused.length > 0, `${label} refused`);
  assert.deepEqual(media.refused, [expectedCheck], label);
  assert.equal(media.delivered.length, expectedDelivered, `${label}: nothing past the refusal was delivered`);
};

test("a flipped byte, a replayed record and swapped records are refused with their checks, and the third refusal ends the session", { timeout: TIMEOUT }, async () => {
  const s = await sealedSession();
  try {
    const frame = video(0, randomBytes(300));
    await refusalCase(s, "flipped byte", (media, sealer) => {
      const record0 = sealer.seal("video", frame);
      const flipped = Buffer.from(sealer.seal("video", video(1, randomBytes(300))));
      flipped[flipped.length - 1] ^= 1;
      media.send(sealer.open); media.send(record0); media.send(flipped);
    }, "e2ee-open", 1);
    await refusalCase(s, "replayed record", (media, sealer) => {
      const record0 = sealer.seal("video", frame);
      media.send(sealer.open); media.send(record0); media.send(record0);
    }, "e2ee-counter", 1);
    assert.equal(s.viewer.events.items.some(event => event.type === "failure"), false, "two refusals leave the session up");
    await refusalCase(s, "swapped records", (media, sealer) => {
      const first = sealer.seal("video", frame), second = sealer.seal("video", video(1, randomBytes(300)));
      media.send(sealer.open); media.send(second); media.send(first);
    }, "e2ee-counter", 0);
    const failure = await s.viewer.events.take(event => event.type === "failure", "the session ends");
    assert.equal(failure.reason, "e2ee-refused");
  } finally { await s.close(); }
});

test("an unsealed BPV4 when sealing is agreed and a record of an earlier session are refused", { timeout: TIMEOUT }, async () => {
  const earlier = await sealedSession();
  const earlierRoot = earlier.root;
  await earlier.close();
  const s = await sealedSession();
  try {
    await refusalCase(s, "unsealed BPV4", (media, sealer) => {
      media.send(sealer.open); media.send(video(0, randomBytes(300)));
    }, "e2ee-plain", 0);
    // The open record is this session's; the frame is sealed under the earlier session's root with the same salt.
    await refusalCase(s, "record of an earlier session", (media, sealer) => {
      const salt = sealer.open.subarray(PREFIX, PREFIX + SALT);
      media.send(sealer.open); media.send(mediaSealer(earlierRoot, salt).seal("video", video(0, randomBytes(300))));
    }, "e2ee-open", 0);
  } finally { await s.close(); }
});

// ---- files ----

const BPF1_HEADER = 16;
// The 16-byte BPF1 header of a DATA packet, which is the associated data of its chunk.
const dataHeader = (transferId, seq) => Buffer.from(encodeData(transferId, seq, new Uint8Array(0)).subarray(0, BPF1_HEADER));
const fileKey = (root, salt, batchId, index) => hkdf(root, salt, `bubbleplay-e2e-v1 file-stream ${batchId} ${index}`);
const chunksOf = size => Math.max(1, Math.ceil(size / CHUNK));

function leaks(log, { name, content, hash }) {
  const wire = Buffer.concat(log);
  const runs = [0, 777, CHUNK - 8, 100_000, content.length - 16].map(at => content.subarray(at, at + 16));
  return [Buffer.from(name), ...runs, hash, Buffer.from(hash.toString("hex"))].filter(needle => wire.includes(needle));
}

test("file transfers in both directions cross the relay sealed: no name, content run, size or hash, and the files arrive intact", { timeout: TIMEOUT }, async () => {
  const s = await sealedSession();
  const viewerLog = [], pcLog = [];
  const client = new FileTransferClient({
    socketUrl: () => `${relay.ws}/file-ws?pc=${PC.id}&epoch=${s.epoch}`, socketTicket: () => s.ticket,
    WebSocketImpl: class extends WebSocket { constructor(url) { super(url); record(this, viewerLog); } },
    sendControl: message => s.session().sendControl(message), sealing: () => s.session().fileSealing,
  });
  const pump = async (kind, handler) => { const event = await s.viewer.events.take(item => item.type === "message" && item.message.type === kind, kind); handler(event.message); };
  try {
    const fileHost = await openDataSocket(relay, "/host-file-ws", PC.id, s.epoch, { type: "hello", role: "file-host", ticket: s.host.ticket });
    s.sockets.push(fileHost.socket);
    record(fileHost.socket, pcLog);
    const binary = what => fileHost.box.take(message => message.binary, what).then(item => item.binary);

    // Upload.
    const upName = `quarterly-secrets-${randomBytes(4).toString("hex")}.txt`;
    const up = randomBytes(150_000);
    const upHash = createHash("sha256").update(up).digest();
    client.upload([new File([up], upName, { type: "text/plain" })], "save");
    const batch = s.pcControl.open(await s.host.box.take(message => message.type === "ctl" && message.kind === "file-batch", "file-batch"));
    assert.deepEqual([batch.files[0].name, batch.files[0].size, batch.files[0].sha256], [upName, up.length, upHash.toString("hex")], "the details travel only on the sealed control channel");
    s.host.socket.send(JSON.stringify(s.pcControl.seal({ type: "file-batch-ack", protocol: 3, batchId: batch.batchId, ok: true })));
    await pump("file-batch-ack", message => client.onBatchAck(message));
    const offer = decodeFilePacket(await binary("OFFER"));
    assert.equal(offer.type, FT.OFFER);
    assert.deepEqual([offer.json.name, offer.json.size, offer.json.mime, offer.json.mtimeMs], ["file", 0, "", 0], "placeholders only");
    const upId = offer.transferId;
    fileHost.socket.send(encodeAccept(upId));
    let received = Buffer.alloc(0), wireBytes = 0, upKey = null;
    for (let seq = 0; seq < chunksOf(up.length); seq += 1) {
      const raw = await binary(`DATA ${seq}`);
      const payload = raw.subarray(BPF1_HEADER);
      if (seq === 0) upKey = fileKey(s.root("file", "viewer-to-pc"), payload.subarray(0, SALT), batch.batchId, offer.json.batchIndex);
      received = Buffer.concat([received, openGcm(upKey, seq, raw.subarray(0, BPF1_HEADER), seq === 0 ? payload.subarray(SALT) : payload)]);
      wireBytes += payload.length;
      fileHost.socket.send(encodeAck(upId, wireBytes));
    }
    const done = decodeFilePacket(await binary("DONE"));
    assert.deepEqual(Buffer.from(done.sha256), Buffer.alloc(32), "DONE carries zeros");
    s.host.socket.send(JSON.stringify(s.pcControl.seal({ type: "file-result", protocol: 3, batchId: batch.batchId, index: offer.json.batchIndex, ok: true })));
    await pump("file-result", message => client.onFileResult(message));
    fileHost.socket.send(encodeResult(upId, true));
    assert.ok(received.subarray(0, up.length).equals(up), "the PC opens the upload to the file");
    await until(() => client.transfers.every(row => row.state === "done"), "the upload to finish");

    // Download.
    const downName = `payroll-${randomBytes(4).toString("hex")}.bin`;
    const down = randomBytes(130_000);
    const downHash = createHash("sha256").update(down).digest();
    s.host.socket.send(JSON.stringify(s.pcControl.seal({ type: "file-offer", protocol: 3, offerId: OFFER_ID, source: "sendto",
      items: [{ id: 1, name: downName, size: down.length, mime: "", mtimeMs: 0, sha256: downHash.toString("hex") }] })));
    await pump("file-offer", message => client.setOffer(message));
    const sink = { parts: [], closed: false, aborted: false, write: async bytes => { sink.parts.push(Buffer.from(bytes)); }, close: async () => { sink.closed = true; }, abort: async () => { sink.aborted = true; } };
    client.download([{ id: 1 }], async () => sink, OFFER_ID);
    s.pcControl.open(await s.host.box.take(message => message.type === "ctl" && message.kind === "file-request", "file-request"));
    const request = decodeFilePacket(await binary("REQUEST"));
    const downId = request.transferId;
    fileHost.socket.send(encodeOffer(downId, { name: "file", size: 0, mime: "", mtimeMs: 0, purpose: "save", batchId: OFFER_ID, batchIndex: 0, batchCount: 1 }));
    assert.equal(decodeFilePacket(await binary("ACCEPT")).type, FT.ACCEPT);
    const salt = randomBytes(SALT);
    const downKey = fileKey(s.root("file", "pc-to-viewer"), salt, request.json.offerId, request.json.id);
    for (let seq = 0; seq < chunksOf(down.length); seq += 1) {
      const chunk = Buffer.alloc(CHUNK);
      down.copy(chunk, 0, seq * CHUNK, (seq + 1) * CHUNK);
      const sealed = sealGcm(downKey, seq, dataHeader(downId, seq), chunk);
      fileHost.socket.send(encodeData(downId, seq, seq === 0 ? Buffer.concat([salt, sealed]) : sealed));
    }
    fileHost.socket.send(encodeDone(downId, new Uint8Array(32)));
    await until(() => client.transfers.every(row => ["done", "failed"].includes(row.state)), "the download to finish");
    assert.deepEqual(client.transfers.map(row => row.state), ["done", "done"]);
    assert.ok(Buffer.concat(sink.parts).equals(down), "the viewer saved the file");
    assert.equal(sink.closed, true);

    assert.deepEqual(leaks(viewerLog, { name: upName, content: up, hash: upHash }), [], "upload: nothing of the file at the viewer's end");
    assert.deepEqual(leaks(pcLog, { name: upName, content: up, hash: upHash }), [], "upload: nothing of the file at the PC's end");
    assert.deepEqual(leaks(viewerLog, { name: downName, content: down, hash: downHash }), [], "download: nothing of the file at the viewer's end");
    assert.deepEqual(leaks(pcLog, { name: downName, content: down, hash: downHash }), [], "download: nothing of the file at the PC's end");
  } finally {
    client.reset();
    await s.close();
  }
});
