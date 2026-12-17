import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import * as nodeCrypto from "node:crypto";
import { chooseDownloadTarget } from "../public/file-sinks.js";
import { createViewerSession } from "../public/dk-session.js";
import { createCtlChannel } from "../public/dk-crypto.js";
import { describeFileError, FileTransferClient } from "../public/file-client.js";
import { FT, decodeFilePacket, encodeAccept, encodeAck, encodeData, encodeDone, encodeOffer, encodeResult } from "../public/file-transfer.js";

// File sealing on /file-ws, browser side (docs/architecture/relay-e2ee.md, "File chunks"), against
// the vectors of fixtures/relay-e2ee-contract.json and an independent node:crypto implementation.
const fx = JSON.parse(readFileSync(new URL("../../fixtures/relay-e2ee-contract.json", import.meta.url), "utf8"));
const { handshake: hs } = JSON.parse(readFileSync(new URL("../../fixtures/device-keys-contract.json", import.meta.url)));
const hex = value => new Uint8Array(Buffer.from(value, "hex"));
const file = fx.file;
const CHUNK = file.chunkPlaintextBytes;
const content = Buffer.from(Array.from({ length: file.size }, (_, i) => i % 251));
const rootHex = direction => fx.rootKeys.find(key => key.channel === "file" && key.direction === direction).keyHex;
const hkdf = (ikm, salt, info) => Buffer.from(nodeCrypto.hkdfSync("sha256", ikm, salt, Buffer.from(info), 32));
const nonce = seq => { const out = Buffer.alloc(12); out.writeUInt32BE(seq, 8); return out; };
const sha = bytes => nodeCrypto.createHash("sha256").update(bytes).digest();
const dataHeader = (transferId, seq) => encodeData(transferId, seq, new Uint8Array(1)).subarray(0, 16);
const keyFor = (direction, salt, batchId, index) => hkdf(hex(rootHex(direction)), salt, `bubbleplay-e2e-v1 file-stream ${batchId} ${index}`);

function seal(key, seq, header, plain) {
  const cipher = nodeCrypto.createCipheriv("aes-256-gcm", key, nonce(seq));
  cipher.setAAD(header);
  return Buffer.concat([cipher.update(plain), cipher.final(), cipher.getAuthTag()]);
}
function open(key, seq, header, sealed) {
  const decipher = nodeCrypto.createDecipheriv("aes-256-gcm", key, nonce(seq));
  decipher.setAAD(header);
  decipher.setAuthTag(sealed.subarray(sealed.length - 16));
  return Buffer.concat([decipher.update(sealed.subarray(0, sealed.length - 16)), decipher.final()]);
}
const pad = chunk => Buffer.concat([chunk, Buffer.alloc(CHUNK - chunk.length)]);
// The DATA payloads of `bytes` as a host seals them for a download.
function sealedPayloads(bytes, { salt, offerId, itemId, transferId }) {
  const key = keyFor("pc-to-viewer", salt, offerId, itemId);
  const count = Math.max(1, Math.ceil(bytes.length / CHUNK));
  return Array.from({ length: count }, (_, seq) => {
    const sealed = seal(key, seq, dataHeader(transferId, seq), pad(bytes.subarray(seq * CHUNK, (seq + 1) * CHUNK)));
    return seq === 0 ? Buffer.concat([salt, sealed]) : sealed;
  });
}

// The vector's own chunks: the reference sealing reproduces the contract's payload hashes.
test("the reference sealing reproduces the contract's file chunks", () => {
  const key = Buffer.from(file.keyHex, "hex");
  const salt = Buffer.from(file.saltHex, "hex");
  for (const chunk of file.chunks) {
    const sealed = seal(key, chunk.seq, Buffer.from(chunk.headerHex, "hex"), pad(content.subarray(chunk.seq * CHUNK, (chunk.seq + 1) * CHUNK)));
    assert.equal(sha(chunk.seq === 0 ? Buffer.concat([salt, sealed]) : sealed).toString("hex"), chunk.payloadSha256Hex);
  }
});

const sealedResult = (meta, ok = true, extra = {}) => ({ type: "file-result", protocol: 3, batchId: meta.batchId, index: meta.batchIndex, ok, ...extra });
const hostCaps = ["control-aead-v1", "file-aead-v1"];
async function sessionWith(pcCaps, options = {}) {
  const sent = [];
  const key = text => crypto.subtle.importKey("raw", hex(text), "AES-GCM", false, ["encrypt", "decrypt"]);
  const pcCtl = createCtlChannel({ sendKey: await key(hs.controlKeys.pcToViewerHex), recvKey: await key(hs.controlKeys.viewerToPcHex) });
  const privateKey = await crypto.subtle.importKey("pkcs8", hex("302e020100300506032b657004220420" + hs.viewer.seedHex), "Ed25519", false, ["sign"]);
  const failures = [];
  const session = createViewerSession({
    identity: { id: hs.viewer.id, publicRaw: new Uint8Array(Buffer.from(hs.viewer.public, "base64url")), privateKey },
    pcId: hs.pc.id, pinnedPublic: new Uint8Array(Buffer.from(hs.pc.public, "base64url")), relayOrigin: hs.relayOrigin, epoch: hs.sessionEpoch,
    transport: "wss", helloOptions: { nonce: new Uint8Array(Buffer.from(hs.viewer.nonce, "base64url")), ephemeralSeed: hex(hs.viewer.ephemeralPrivateHex) },
    send: message => { sent.push(message); return true; }, onFailure: (refusal, reason) => failures.push(reason),
    schedule: () => 0, cancel() {}, announceFileAead: true, ...options,
  });
  await session.start();
  await session.receive(hs.messages.authHost);
  if (pcCaps) await session.receive(await pcCtl.sealJson({ type: "caps", caps: pcCaps }));
  return { session, failures };
}

// A fake relay and PC for /file-ws: opens what the viewer uploads and serves downloads on request.
class FakeHost {
  constructor({ serve = null, plainOffer = null, earlyResult = false, clear = "ok" } = {}) {
    this.clear = clear; // the clear RESULT after DONE: "ok", "fail" or "none"
    this.afterDone = null; // (meta, ws) after DONE: where a PC would send its sealed result
    this.events = []; this.controls = [];
    this.earlyResult = earlyResult; // a RESULT before DONE, which no PC sends
    this.plainOffer = plainOffer; // an old host: the OFFER carries the real size
    this.serve = serve; // (transferId, send) => void: what the PC sends after ACCEPT
    this.announced = new Map();
    this.offers = []; this.uploads = new Map(); this.done = []; this.sockets = [];
    const host = this;
    this.WebSocket = class {
      constructor() { this.readyState = 0; this.bufferedAmount = 0; host.sockets.push(this); setTimeout(() => { this.readyState = 1; this.onopen?.(); }, 0); }
      send(data) { host.receive(this, data); }
      close() { if (this.readyState !== 3) { this.readyState = 3; setTimeout(() => this.onclose?.({}), 0); } }
    };
  }
  client(sealing, options = {}) {
    const client = new FileTransferClient({ socketUrl: () => "wss://x", socketTicket: () => "t", WebSocketImpl: this.WebSocket, sealing, ...options,
      sendControl: message => {
        this.controls.push(message); this.events.push(message.type);
        if (message.type === "file-batch") {
          this.announced.set(message.batchId, message);
          setTimeout(() => client.onBatchAck({ type: "file-batch-ack", protocol: 3, batchId: message.batchId, ok: true }), 0);
        }
        return true;
      } });
    return client;
  }
  deliver(ws, data) {
    const bytes = data instanceof Uint8Array ? data : new TextEncoder().encode(data);
    setTimeout(() => { if (ws.readyState === 1) ws.onmessage?.({ data: typeof data === "string" ? data : bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) }); }, 0);
  }
  receive(ws, data) {
    if (typeof data === "string") {
      if (JSON.parse(data).type === "hello") { this.deliver(ws, JSON.stringify({ type: "hello-ok" })); this.deliver(ws, JSON.stringify({ type: "file-peer", present: true })); }
      return;
    }
    const packet = decodeFilePacket(data);
    const id = packet.transferId;
    switch (packet.type) {
      case FT.OFFER: if (this.earlyResult) this.deliver(ws, encodeResult(id, false, "hash-mismatch")); this.offers.push(packet.json); this.uploads.set(id, { meta: packet.json, payloads: [], acked: 0 }); this.deliver(ws, encodeAccept(id)); break;
      case FT.DATA: {
        const upload = this.uploads.get(id);
        upload.payloads.push(Buffer.from(packet.payload));
        upload.acked += packet.payload.byteLength; // the ACK counts wire bytes
        this.deliver(ws, encodeAck(id, upload.acked));
        break;
      }
      case FT.DONE: {
        this.done.push(Buffer.from(packet.sha256));
        if (this.clear !== "none") this.deliver(ws, this.clear === "ok" ? encodeResult(id, true) : encodeResult(id, false, "hash-mismatch"));
        const meta = this.uploads.get(id)?.meta;
        setTimeout(() => this.afterDone?.(meta, ws), 0);
        break;
      }
      case FT.RESULT: this.events.push("RESULT"); break;
      case FT.REQUEST: this.pending = { id, offerId: packet.json.offerId, itemId: packet.json.id };
        this.deliver(ws, encodeOffer(id, { name: this.plainOffer?.name ?? "file", size: this.plainOffer?.size ?? 0, mime: "", mtimeMs: 0, purpose: "save", batchId: packet.json.offerId, batchIndex: 0, batchCount: 1 }));
        break;
      case FT.ACCEPT: this.serve(this.pending, payload => this.deliver(ws, payload), ws); break;
      default: break;
    }
  }
}

const settled = (client, predicate = rows => rows.every(row => ["done", "failed", "cancelled"].includes(row.state))) => new Promise(resolve => {
  const check = () => { if (predicate(client.transfers)) { client.removeEventListener("change", check); resolve(client.transfers); } };
  client.addEventListener("change", check); check();
});
function memorySink() {
  const sink = { parts: [], closed: false, aborted: false };
  sink.write = async bytes => { sink.parts.push(Buffer.from(bytes)); };
  sink.close = async () => { sink.closed = true; };
  sink.abort = async () => { sink.aborted = true; };
  return sink;
}

test("a sealed upload sends placeholders and sealed chunks, and the PC opens them to the file", async () => {
  const { session } = await sessionWith(hostCaps);
  const host = new FakeHost({ earlyResult: true }); // an early RESULT is ignored
  const client = host.client(() => session.fileSealing);
  host.afterDone = meta => client.onFileResult(sealedResult(meta));
  const marker = Buffer.from("PLAINTEXT-MARKER-0123456789");
  const bytes = Buffer.concat([marker, content.subarray(marker.length)]);
  client.upload([new File([bytes], "secret-name.txt", { type: "text/plain" })], "save");
  const [row] = await settled(client);
  assert.equal(row.state, "done");
  const [offer] = host.offers;
  assert.deepEqual({ ...offer, batchId: undefined }, { name: "file", size: 0, mime: "", mtimeMs: 0, purpose: "save", batchId: undefined, batchIndex: 0, batchCount: 1 });
  assert.equal(host.announced.get(offer.batchId).files[0].name, "secret-name.txt", "the real name travels only in the sealed announcement");
  const [upload] = host.uploads.values();
  assert.deepEqual(upload.payloads.map(payload => payload.length), [CHUNK + 16 + 32, CHUNK + 16]);
  assert.deepEqual(host.done[0], Buffer.alloc(32), "DONE carries zeros");
  const salt = upload.payloads[0].subarray(0, 32);
  const key = keyFor("viewer-to-pc", salt, offer.batchId, offer.batchIndex);
  const opened = upload.payloads.map((payload, seq) => open(key, seq, dataHeader(1, seq), seq === 0 ? payload.subarray(32) : payload));
  assert.ok(Buffer.concat(opened).subarray(0, bytes.length).equals(bytes));
  assert.ok(!upload.payloads.some(payload => payload.includes(marker)), "no plaintext on the wire");
  // Another file is another stream: a new salt.
  client.upload([new File([bytes], "b.txt")], "save");
  await settled(client, rows => rows.length === 2 && rows.every(r => r.state === "done"));
  assert.notDeepEqual([...host.uploads.values()][1].payloads[0].subarray(0, 32), salt);
  client.reset();
});

const OFFER_ID = file.batchId;
const offerOf = bytes => ({ type: "file-offer", protocol: 3, offerId: OFFER_ID, source: "sendto", items: [{ id: file.batchIndex, name: "real-name.bin", size: bytes.length, mime: "", mtimeMs: 0, sha256: sha(bytes).toString("hex") }] });

// A sealed upload of one small file where the PC answers as `clear` and `after` say. Returns the row.
async function uploadResult(clear, after) {
  const { session } = await sessionWith(hostCaps);
  const host = new FakeHost({ clear });
  const client = host.client(() => session.fileSealing, { resultWaitMs: 40 });
  host.afterDone = (meta, ws) => after?.(meta, ws, client);
  client.upload([new File([content.subarray(0, 1000)], "a.txt")], "save");
  const [row] = await settled(client);
  client.reset();
  return row;
}

test("a sealed upload succeeds only on the sealed result; a clear RESULT can only fail it", async () => {
  const cases = [
    ["forged clear ok, no sealed result", "ok", undefined, "failed", "not-confirmed"],
    ["relay drops the result and the close", "none", undefined, "failed", "not-confirmed"],
    ["socket closes after DONE", "none", (meta, ws) => ws.close(), "failed", "not-confirmed"],
    ["sealed ok for another file", "ok", (meta, ws, client) => client.onFileResult(sealedResult({ ...meta, batchIndex: 5 })), "failed", "not-confirmed"],
    ["sealed not-ok", "ok", (meta, ws, client) => client.onFileResult(sealedResult(meta, false, { error: "write-failed" })), "failed", "write-failed"],
    ["clear not-ok", "fail", undefined, "failed", "hash-mismatch"],
    ["clear ok and sealed ok", "ok", (meta, ws, client) => client.onFileResult(sealedResult(meta)), "done", null],
  ];
  for (const [name, clear, after, state, error] of cases) {
    const row = await uploadResult(clear, after);
    assert.deepEqual([row.state, row.error], [state, error], name);
  }
  assert.equal(describeFileError("not-confirmed"), "Not confirmed");
});

// One download of `bytes` where the PC sends what `shape(payloads, send)` says.
async function download({ shape, session: given, bytes = content, salt = Buffer.from(file.saltHex, "hex"), sealedHost = true }) {
  const sessionBox = given ?? await sessionWith(sealedHost ? hostCaps : ["control-aead-v1"]);
  const sink = memorySink();
  const host = new FakeHost({ plainOffer: sealedHost ? null : { name: "real-name.bin", size: bytes.length }, serve: ({ id, offerId, itemId }, send, ws) => {
    const payloads = sealedHost ? sealedPayloads(bytes, { salt, offerId, itemId, transferId: id }) : Array.from({ length: Math.ceil(bytes.length / 65536) }, (_, n) => bytes.subarray(n * 65536, (n + 1) * 65536));
    shape(payloads, packet => send(packet), id, ws);
  } });
  const client = host.client(() => sessionBox.session.fileSealing);
  client.setOffer(offerOf(bytes));
  client.download([{ id: file.batchIndex }], async () => sink, OFFER_ID);
  const [row] = await settled(client);
  client.reset();
  return { row, sink, sessionBox, host };
}
const good = (payloads, send, id) => { payloads.forEach((payload, seq) => send(encodeData(id, seq, payload))); send(encodeDone(id, new Uint8Array(32))); };

test("a sealed download opens in order and refuses tamper, replay, reorder, plain, a reused salt and a cut-off", async () => {
  const ok = await download({ shape: good });
  assert.equal(ok.row.state, "done");
  assert.ok(Buffer.concat(ok.sink.parts).equals(content), "the padding is cut off, the bytes are the file");
  assert.equal(ok.sink.closed, true);
  const sealedOk = ok.host.controls.find(message => message.type === "file-result");
  assert.deepEqual(sealedOk, { type: "file-result", protocol: 3, batchId: OFFER_ID, index: file.batchIndex, ok: true });
  assert.deepEqual(ok.host.events.slice(-2), ["file-result", "RESULT"], "the sealed result goes before the clear RESULT");

  const cases = {
    tampered: (payloads, send, id) => { const bad = Buffer.from(payloads[1]); bad[5] ^= 1; send(encodeData(id, 0, payloads[0])); send(encodeData(id, 1, bad)); send(encodeDone(id, new Uint8Array(32))); },
    replayed: (payloads, send, id) => { send(encodeData(id, 0, payloads[0])); send(encodeData(id, 0, payloads[0])); send(encodeData(id, 1, payloads[1])); send(encodeDone(id, new Uint8Array(32))); },
    reordered: (payloads, send, id) => { send(encodeData(id, 1, payloads[1])); send(encodeData(id, 0, payloads[0])); send(encodeDone(id, new Uint8Array(32))); },
    "plain-when-agreed": (payloads, send, id) => { send(encodeData(id, 0, content.subarray(0, 65536))); send(encodeData(id, 1, content.subarray(65536))); send(encodeDone(id, new Uint8Array(32))); },
    "non-zero DONE": (payloads, send, id) => { payloads.forEach((x, seq) => send(encodeData(id, seq, x))); send(encodeDone(id, sha(content))); },
    extra: (payloads, send, id) => { payloads.forEach((x, seq) => send(encodeData(id, seq, x))); send(encodeData(id, 2, payloads[1])); send(encodeDone(id, new Uint8Array(32))); },
  };
  for (const [name, shape] of Object.entries(cases)) {
    const result = await download({ shape });
    assert.equal(result.row.state, "failed", name);
    assert.equal(result.row.error, "e2ee-refused", name);
    assert.equal(result.sink.closed, false, `${name}: nothing was published`);
    assert.equal(result.sink.aborted, true, `${name}: what was written is discarded`);
    assert.equal(result.sessionBox.failures.length, 0, `${name}: a file refusal does not count toward the media limit`);
  }

  // A forged chunk 0 does not burn its salt: the genuine transfer with that salt still opens.
  const forgedBox = await sessionWith(hostCaps);
  const forged = await download({ shape: (payloads, send, id) => { const bad = Buffer.from(payloads[0]); bad[40] ^= 1; send(encodeData(id, 0, bad)); }, session: forgedBox });
  assert.equal(forged.row.error, "e2ee-refused");
  assert.equal((await download({ shape: good, session: forgedBox })).row.state, "done");

  // The same salt in a second transfer of the session is refused.
  const box = await sessionWith(hostCaps);
  assert.equal((await download({ shape: good, session: box })).row.state, "done");
  const reused = await download({ shape: good, session: box });
  assert.equal(reused.row.error, "e2ee-refused");
  // A salt seen on a media socket of the session is refused for a file too.
  const mixed = await sessionWith(["control-aead-v1", "media-aead-v1", "file-aead-v1"], { announceMediaAead: true });
  const handler = mixed.session.mediaPacketHandler({ deliver() {}, refuse() {} });
  handler.receive(Uint8Array.from(Buffer.from(fx.media.openRecordHex, "hex")).buffer);
  await handler.whenIdle();
  const across = await download({ shape: good, session: mixed, salt: Buffer.from(fx.media.saltHex, "hex") });
  assert.equal(across.row.error, "e2ee-refused");
});

test("a download cut off before its last chunk leaves nothing under the final name", async () => {
  // DONE after chunk 0: the sealed size says two chunks.
  const early = await download({ shape: (payloads, send, id) => { send(encodeData(id, 0, payloads[0])); send(encodeDone(id, new Uint8Array(32))); } });
  assert.equal(early.row.state, "failed");
  assert.equal(early.row.error, "size-mismatch");
  assert.equal(early.sink.closed, false);
  assert.equal(early.sink.aborted, true);
  assert.deepEqual(early.host.controls.find(message => message.type === "file-result"), { type: "file-result", protocol: 3, batchId: OFFER_ID, index: file.batchIndex, ok: false, error: "size-mismatch" });
  // The socket closes after chunk 0, before DONE.
  const cut = await download({ shape: (payloads, send, id, ws) => { send(encodeData(id, 0, payloads[0])); setTimeout(() => ws?.close(), 5); } });
  assert.equal(cut.row.state, "failed");
  assert.equal(cut.sink.closed, false);
  assert.equal(cut.sink.aborted, true);
});

// A download target in a folder or a picked file: a failed download leaves nothing under the final name.
async function sinkRun(items, finish) {
  const entries = new Map(), removed = [];
  const fileHandle = (name, parent) => ({ name, createWritable: async () => ({ write: async () => {}, close: async () => {}, abort: async () => {} }),
    ...(parent ? { move: async (_dir, to) => { entries.delete(name); entries.set(to, true); } } : {}), remove: async () => { removed.push(name); } });
  const directory = { getFileHandle: async (name, { create } = {}) => { if (!entries.has(name) && !create) throw new Error("missing"); entries.set(name, true); return fileHandle(name, true); }, removeEntry: async name => { entries.delete(name); } };
  globalThis.showSaveFilePicker = async () => fileHandle("picked.bin", false);
  globalThis.showDirectoryPicker = async () => directory;
  try {
    const sink = await (await chooseDownloadTarget(items))(items[0]);
    await sink[finish]();
    return { entries: [...entries.keys()], removed };
  } finally { delete globalThis.showSaveFilePicker; delete globalThis.showDirectoryPicker; }
}

test("a failed download in a folder leaves nothing, a verified one gets its final name, and an aborted picked file is removed", async () => {
  const two = [{ name: "a.bin", size: 1 }, { name: "b.bin", size: 1 }];
  assert.deepEqual((await sinkRun(two, "abort")).entries, []);
  assert.deepEqual((await sinkRun(two, "close")).entries, ["a.bin"]);
  assert.deepEqual((await sinkRun([two[0]], "abort")).removed, ["picked.bin"]);
});

test("a host without file-aead-v1 still transfers plain", async () => {
  const old = await sessionWith(["control-aead-v1"]);
  assert.deepEqual(old.session.fileSealing, { sealed: false });
  assert.equal(await (await sessionWith(hostCaps, { announceFileAead: false })).session.fileSealing.sealed, false);
  const plainDownload = await download({ shape: (payloads, send, id) => { payloads.forEach((payload, seq) => send(encodeData(id, seq, payload))); send(encodeDone(id, sha(content))); }, sealedHost: false });
  assert.equal(plainDownload.row.state, "done");
  assert.ok(Buffer.concat(plainDownload.sink.parts).equals(content));
  // And a plain upload carries the real name in its OFFER.
  const host = new FakeHost();
  const client = host.client(() => old.session.fileSealing);
  client.upload([new File([content], "plain-name.txt")], "save");
  const [row] = await settled(client);
  assert.equal(row.state, "done");
  assert.equal(host.offers[0].name, "plain-name.txt");
  client.reset();
});
