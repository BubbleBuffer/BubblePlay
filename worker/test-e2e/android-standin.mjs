// The PC side of the Android emulator run (.github/workflows/android-sealed-emulator.yml): the real bp-relay, a fake PC
// that seals with node:crypto (the same one the browser proof uses: harness.mjs and e2ee-pc.mjs), and the app's
// instrumentation test (app/android/app/src/androidTest/.../SealedRunTest.kt) started through adb. The app reaches the relay
// on its own 127.0.0.1 through `adb reverse`. The PC sends sealed picture (H.264 from android-clip.json) and sound (Opus),
// takes a file from the app and offers one back, both with the sealed file-result before the clear RESULT, and once both
// files are done it tampers one media record. The app's side is asserted by the instrumentation test; this script asserts
// what the PC saw, and exits 1 when either side fails. Output goes to $EMU_OUT (default ./emulator-out).
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import WebSocket from "ws";
import { FT, decodeFilePacket, encodeAccept, encodeAck, encodeData, encodeDone, encodeOffer, encodeResult } from "../public/file-transfer.js";
import { encodeFrameV4 } from "../public/media-v4.js";
import {
  BPF1_HEADER, CAPS, CHUNK, SALT, chunksOf, dataHeader, e2eRootsFor, fileKey, mediaSealer, openGcm, sealGcm,
} from "./e2ee-pc.mjs";
import {
  Mailbox, answerAuth, controlFor, delay, fixture, loadIdentity, openDataSocket, openHost, startRelay,
} from "./harness.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const out = process.env.EMU_OUT || join(process.cwd(), "emulator-out");
mkdirSync(out, { recursive: true });
const adb = process.env.ADB || "adb";
const clip = JSON.parse(readFileSync(join(here, "android-clip.json"), "utf8"));
const frames = clip.video.frames.map(frame => ({ key: frame.key, data: Buffer.from(frame.data, "base64") }));
const opus = clip.audio.packets.map(packet => Buffer.from(packet, "base64"));
const OFFER_ID = "0123456789abcdef0123456789abcdef";
const STEP = 5 * 60_000; // one wait never lasts longer than the job
const DOWN_NAME = "bp-emu-down.bin";

const logLines = [];
const log = text => { const line = `[${new Date().toISOString()}] ${text}`; logLines.push(line); console.log(line); };
const pattern = (size, step) => Buffer.from(Array.from({ length: size }, (_, i) => (i * step + 7) & 0xff));

// Everything a socket gets or sends, as bytes, to search what crossed the relay for what must not be there.
function record(socket, wire) {
  socket.on("message", data => wire.push(Buffer.from(data)));
  const send = socket.send.bind(socket);
  socket.send = (data, ...rest) => { wire.push(Buffer.from(typeof data === "string" ? Buffer.from(data) : data)); return send(data, ...rest); };
}

// The app's instrumentation test, started through adb.
function startInstrument(port, PC, VIEWER) {
  const output = [];
  const viewerSeed = fixture.ids.find(entry => entry.name === "viewer").seedHex;
  const child = spawn(adb, ["shell", "am", "instrument", "-w",
    "-e", "relayPort", port, "-e", "pcId", PC.id, "-e", "pcPublic", PC.publicB64,
    "-e", "viewerId", VIEWER.id, "-e", "viewerSeed", viewerSeed,
    "-e", "class", "de.bubblebuffer.bubbleplay.SealedRunTest",
    "de.bubblebuffer.bubbleplay.test/androidx.test.runner.AndroidJUnitRunner"], { stdio: ["ignore", "pipe", "pipe"] });
  child.stdout.on("data", chunk => { output.push(chunk.toString()); });
  child.stderr.on("data", chunk => { output.push(chunk.toString()); });
  const done = new Promise(resolve => child.on("close", code => resolve(code)));
  return { child, output, done };
}

// The handshake as the browser proof does it, then the PC's caps and host-capabilities. Every sealed message from the
// app is opened in order: first-frame is answered here, the rest goes to ctlBox.
async function handshake(relay, host, PC) {
  const joined = await host.box.take(message => message.type === "peer-joined", "peer-joined", STEP);
  const authHello = await host.box.take(message => message.type === "auth-hello", "auth-hello", STEP);
  const answer = await answerAuth(host, authHello, joined.mediaEpoch);
  await host.box.take(message => message.type === "auth-finish", "auth-finish", STEP);
  const pcControl = await controlFor(answer);
  const ctlBox = new Mailbox("app ctl");
  const sendCtl = message => host.socket.send(JSON.stringify(pcControl.seal(message)));
  const pump = async () => {
    for (;;) {
      const envelope = await host.box.take(message => message.type === "ctl", "ctl", 10 * STEP);
      const message = pcControl.open(envelope);
      if (message.type === "first-frame" && message.phase === "request") {
        sendCtl({ type: "first-frame", protocol: 1, phase: "ready", requestId: message.requestId });
      } else ctlBox.push(message);
    }
  };
  pump().catch(error => log(`ctl pump ended: ${error.message}`));
  const caps = await ctlBox.take(message => message.type === "caps", "the app's caps", STEP);
  assert.ok(caps.caps.includes("media-aead-v1") && caps.caps.includes("file-aead-v1"), "the app lists both caps");
  sendCtl({ type: "caps", caps: CAPS });
  sendCtl({ type: "host-capabilities", fileTransfer: 3, audio: 1 });
  log("handshake done, both caps agreed");
  return { ctlBox, sendCtl, root: await e2eRootsFor(answer), epoch: joined.mediaEpoch, relay, host, PC };
}

// One sealed video record (30 a second) and the sound packets due (50 a second).
function sendTick(sock, sealer, state) {
  const index = state.videoSeq % frames.length;
  sock.socket.send(sealer.seal("video", Buffer.from(encodeFrameV4({
    key: frames[index].key, codec: 2, generation: state.generation, seq: state.videoSeq, captureTsUs: BigInt(state.videoSeq) * 33_333n,
    width: clip.video.width, height: clip.video.height, data: frames[index].data,
  }))));
  state.videoSeq += 1; state.sent.video += 1;
  while (state.audioSeq * 20 <= state.tick * 33) {
    const header = Buffer.alloc(28);
    header.write("BPA1"); header[4] = 1; header[6] = 1; header[7] = 2;
    header.writeUInt32BE(48_000, 8); header.writeUInt32BE(state.audioSeq, 12); header.writeBigUInt64BE(BigInt(state.audioSeq) * 20_000n, 16);
    header.writeUInt16BE(960, 24);
    sock.socket.send(sealer.seal("audio", Buffer.concat([header, opus[state.audioSeq % opus.length]])));
    state.audioSeq += 1; state.sent.audio += 1;
  }
}

// One viewer media socket: a fresh salt, then records until the viewer goes away. After the tamper flag is up, one record
// is flipped and nothing more is sent on this socket.
function streamTo(sock, ctx, generation) {
  const sealer = mediaSealer(ctx.root);
  sock.socket.send(sealer.open);
  const state = { generation, videoSeq: 0, audioSeq: 0, tick: 0, sent: ctx.sent };
  return new Promise(resolve => {
    let poisoned = false;
    const finish = () => { clearInterval(timer); resolve(state); };
    const timer = setInterval(() => {
      if (ctx.stopped || sock.socket.readyState !== WebSocket.OPEN) return finish();
      state.tick += 1;
      if (ctx.tamper && !ctx.results.tampered) {
        const bad = Buffer.from(sealer.seal("video", Buffer.from("tampered")));
        bad[bad.length - 1] ^= 1;
        sock.socket.send(bad);
        ctx.results.tampered = true;
        poisoned = true;
        log("tampered one video record");
      } else if (!poisoned) sendTick(sock, sealer, state);
    }, 33);
    sock.socket.once("close", finish);
    sock.box.take(message => message.type === "media-peer" && message.present === false, "viewer gone", 10 * STEP).then(finish, () => {});
  });
}

// A host media socket, reopened when the relay closes it; one stream per present viewer media socket.
async function mediaLoop(ctx) {
  let sock = null;
  while (!ctx.stopped) {
    try {
      if (!sock) {
        sock = await openDataSocket(ctx.relay, "/host-media-ws", ctx.PC.id, ctx.epoch, { type: "hello", role: "media-host", ticket: ctx.host.ticket });
        record(sock.socket, ctx.mediaWire);
      }
      const present = await sock.box.take(message => message.type === "media-peer", "media-peer", 10 * STEP);
      if (!present.present) continue;
      ctx.mediaSockets += 1;
      if (ctx.results.tampered) ctx.results.reconnected = true;
      const state = await streamTo(sock, ctx, ctx.mediaSockets);
      log(`media socket ${ctx.mediaSockets} ended after ${state.videoSeq} pictures and ${state.audioSeq} sound packets`);
      if (sock.socket.readyState !== WebSocket.OPEN) sock = null;
    } catch (error) {
      if (!ctx.stopped && !ctx.results.reconnected) log(`media loop: ${error.message}`);
      sock = null;
      await delay(300);
    }
  }
}

const filePacket = (fileHost, type, what) => fileHost.box.take(message => message.binary && decodeFilePacket(message.binary).type === type, what, STEP);

// The app's upload: the PC opens every chunk, checks the file, sends the sealed file-result, then the clear RESULT.
async function upload(ctx, fileHost) {
  const up = pattern(150_000, 31);
  const batch = await ctx.ctlBox.take(message => message.type === "file-batch", "file-batch", STEP);
  assert.deepEqual([batch.files.length, batch.files[0].size, batch.files[0].sha256], [1, up.length, createHash("sha256").update(up).digest("hex")], "the batch announces the file");
  ctx.sendCtl({ type: "file-batch-ack", protocol: 3, batchId: batch.batchId, ok: true });
  const offer = decodeFilePacket((await filePacket(fileHost, FT.OFFER, "the upload's OFFER")).binary);
  assert.deepEqual([offer.json.name, offer.json.size], ["file", 0], "placeholders only on the file socket");
  fileHost.socket.send(encodeAccept(offer.transferId));
  let received = Buffer.alloc(0), wireBytes = 0, key = null;
  for (let seq = 0; seq < chunksOf(up.length); seq += 1) {
    const data = (await filePacket(fileHost, FT.DATA, `upload DATA ${seq}`)).binary;
    const payload = data.subarray(BPF1_HEADER);
    if (seq === 0) key = fileKey(ctx.root("file", "viewer-to-pc"), payload.subarray(0, SALT), batch.batchId, offer.json.batchIndex);
    received = Buffer.concat([received, openGcm(key, seq, data.subarray(0, BPF1_HEADER), seq === 0 ? payload.subarray(SALT) : payload)]);
    wireBytes += payload.length;
    fileHost.socket.send(encodeAck(offer.transferId, wireBytes));
  }
  const done = decodeFilePacket((await filePacket(fileHost, FT.DONE, "the upload's DONE")).binary);
  assert.deepEqual(Buffer.from(done.sha256 ?? done.payload), Buffer.alloc(32), "DONE carries zeros");
  assert.ok(received.subarray(0, up.length).equals(up), "the PC opened the upload to the app's file");
  ctx.sendCtl({ type: "file-result", protocol: 3, batchId: batch.batchId, index: offer.json.batchIndex, ok: true });
  fileHost.socket.send(encodeResult(offer.transferId, true));
  log("upload verified, sealed file-result sent before the clear RESULT");
}

// An offer to the app: the PC seals every chunk, then expects the app's sealed file-result and its clear RESULT.
async function download(ctx, fileHost) {
  const down = pattern(130_000, 17);
  ctx.sendCtl({ type: "file-offer", protocol: 3, offerId: OFFER_ID, source: "sendto",
    items: [{ id: 1, name: DOWN_NAME, size: down.length, mime: "application/octet-stream", mtimeMs: 0, sha256: createHash("sha256").update(down).digest("hex") }] });
  const request = await ctx.ctlBox.take(message => message.type === "file-request", "file-request", STEP);
  assert.equal(request.offerId, OFFER_ID);
  const requestPacket = decodeFilePacket((await filePacket(fileHost, FT.REQUEST, "REQUEST")).binary);
  const downId = requestPacket.transferId;
  fileHost.socket.send(encodeOffer(downId, { name: "file", size: 0, mime: "", mtimeMs: 0, purpose: "save", batchId: OFFER_ID, batchIndex: 0, batchCount: 1 }));
  await filePacket(fileHost, FT.ACCEPT, "the download's ACCEPT");
  const salt = randomBytes(SALT);
  const key = fileKey(ctx.root("file", "pc-to-viewer"), salt, requestPacket.json.offerId, requestPacket.json.id);
  for (let seq = 0; seq < chunksOf(down.length); seq += 1) {
    const chunk = Buffer.alloc(CHUNK);
    down.copy(chunk, 0, seq * CHUNK, (seq + 1) * CHUNK);
    const sealed = sealGcm(key, seq, dataHeader(downId, seq), chunk);
    fileHost.socket.send(encodeData(downId, seq, seq === 0 ? Buffer.concat([salt, sealed]) : sealed));
  }
  fileHost.socket.send(encodeDone(downId, new Uint8Array(32)));
  const result = await ctx.ctlBox.take(message => message.type === "file-result", "the app's sealed file-result", STEP);
  assert.deepEqual([result.batchId, result.index, result.ok], [OFFER_ID, 1, true], "the app's sealed result names the offer and item");
  await filePacket(fileHost, FT.RESULT, "the app's clear RESULT");
  log("download delivered, the app's sealed file-result arrived");
}

// What crossed the relay: no file name or content run, no media header.
function checkWire(ctx) {
  const up = pattern(150_000, 31), down = pattern(130_000, 17);
  const hide = (wire, needles, what) => {
    const bytes = Buffer.concat(wire);
    for (const needle of needles) assert.ok(!bytes.includes(needle), `${what}: nothing of ${needle.subarray(0, 8).toString("hex")} on the wire`);
  };
  const hashes = [up, down].map(file => createHash("sha256").update(file).digest());
  hide(ctx.fileWire, [Buffer.from("bp-emu-up.bin"), Buffer.from(DOWN_NAME), up.subarray(777, 793), up.subarray(100_000, 100_016), down.subarray(777, 793), ...hashes], "file socket");
  hide(ctx.mediaWire, [Buffer.from("BPV4"), Buffer.from("BPA1")], "media socket");
}

// One refused frame, then the app's next media socket.
async function refuseOne(ctx) {
  await delay(1000);
  ctx.tamper = true;
  const deadline = Date.now() + 90_000;
  while (!ctx.results.reconnected && Date.now() < deadline) await delay(100);
  assert.ok(ctx.results.tampered, "a record was tampered");
  assert.ok(ctx.results.reconnected, "the app reconnected its media socket after the refusal");
  await delay(3000); // some pictures on the new socket
}

async function scenario(ctx, instrument) {
  const fileHost = await openDataSocket(ctx.relay, "/host-file-ws", ctx.PC.id, ctx.epoch, { type: "hello", role: "file-host", ticket: ctx.host.ticket });
  record(fileHost.socket, ctx.fileWire);
  ctx.mediaDone = mediaLoop(ctx);
  await upload(ctx, fileHost);
  await download(ctx, fileHost);
  ctx.results.filesDone = true;
  checkWire(ctx);
  await refuseOne(ctx);
  const code = await instrument.done;
  const text = instrument.output.join("");
  writeFileSync(join(out, "instrumentation.txt"), text);
  log(`instrumentation exit ${code}`);
  console.log(text.split("\n").slice(-40).join("\n"));
  assert.equal(code, 0, "am instrument exited");
  assert.ok(/OK \(1 test\)/.test(text), "the instrumentation test passed");
  log(`PASS: ${ctx.sent.video} pictures and ${ctx.sent.audio} sound packets sealed, ${ctx.mediaSockets} media sockets`);
}

async function main() {
  const PC = await loadIdentity("pc");
  const VIEWER = await loadIdentity("viewer");
  const relay = await startRelay();
  const port = new URL(relay.origin).port;
  log(`relay at ${relay.origin}`);
  const host = await openHost(relay, PC, [VIEWER.id]);
  let instrument = null;
  const ctx = { stopped: false, tamper: false, mediaSockets: 0, sent: { video: 0, audio: 0 }, mediaWire: [], fileWire: [],
    results: { filesDone: false, tampered: false, reconnected: false } };
  try {
    const reverse = spawnSync(adb, ["reverse", `tcp:${port}`, `tcp:${port}`], { encoding: "utf8" });
    assert.equal(reverse.status, 0, `adb reverse: ${reverse.stderr}`);
    instrument = startInstrument(port, PC, VIEWER);
    Object.assign(ctx, await handshake(relay, host, PC));
    await scenario(ctx, instrument);
  } finally {
    ctx.stopped = true;
    if (instrument && instrument.child.exitCode === null) instrument.child.kill();
    writeFileSync(join(out, "standin.log"), logLines.join("\n"));
    const logcat = spawnSync(adb, ["logcat", "-d", "-t", "4000"], { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
    writeFileSync(join(out, "logcat.txt"), logcat.stdout ?? "");
    await relay.stop();
  }
}

main().then(() => process.exit(0), error => { console.error(error); log(`FAIL: ${error.message}`); process.exit(1); });
