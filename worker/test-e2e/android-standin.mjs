// The PC side of the Android emulator run (.github/workflows/android-sealed-emulator.yml): the real bp-relay, a fake PC
// that seals with node:crypto (the same one the browser proof uses: harness.mjs and e2ee-pc.mjs), and the app's
// instrumentation test (android/app/src/androidTest/.../SealedRunTest.kt) started through adb. The app reaches the relay
// on its own 127.0.0.1 through `adb reverse`. The PC sends sealed picture (H.264 from android-clip.json) and sound (Opus),
// takes a file from the app and offers one back, both with the sealed file-result before the clear RESULT, and once both
// files are done it tampers one media record. The app's side is asserted by the instrumentation test; this script asserts
// what the PC saw, and exits 1 when either side fails. Output goes to $EMU_OUT (default ./emulator-out).
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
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
import { randomBytes } from "node:crypto";

const here = dirname(fileURLToPath(import.meta.url));
const out = process.env.EMU_OUT || join(process.cwd(), "emulator-out");
mkdirSync(out, { recursive: true });
const adb = process.env.ADB || "adb";
const clip = JSON.parse(readFileSync(join(here, "android-clip.json"), "utf8"));
const frames = clip.video.frames.map(frame => ({ key: frame.key, data: Buffer.from(frame.data, "base64") }));
const opus = clip.audio.packets.map(packet => Buffer.from(packet, "base64"));
const OFFER_ID = "0123456789abcdef0123456789abcdef";
const STEP = 5 * 60_000; // one wait never lasts longer than the job

const logLines = [];
const log = text => { const line = `[${new Date().toISOString()}] ${text}`; logLines.push(line); console.log(line); };
const pattern = (size, step) => Buffer.from(Array.from({ length: size }, (_, i) => (i * step + 7) & 0xff));

// Everything a socket gets or sends, as bytes, to search what crossed the relay for what must not be there.
function record(socket, wire) {
  socket.on("message", data => wire.push(Buffer.from(data)));
  const send = socket.send.bind(socket);
  socket.send = (data, ...rest) => { wire.push(Buffer.from(typeof data === "string" ? Buffer.from(data) : data)); return send(data, ...rest); };
}

async function main() {
  const PC = await loadIdentity("pc");
  const VIEWER = await loadIdentity("viewer");
  const viewerSeed = fixture.ids.find(entry => entry.name === "viewer").seedHex;
  const relay = await startRelay();
  const port = new URL(relay.origin).port;
  log(`relay at ${relay.origin}`);
  const host = await openHost(relay, PC, [VIEWER.id]);
  const results = { filesDone: false, tampered: false, reconnected: false };
  let instrument = null;
  let stopped = false;
  const mediaWire = [], fileWire = [];

  try {
    const reverse = spawnSync(adb, ["reverse", `tcp:${port}`, `tcp:${port}`], { encoding: "utf8" });
    assert.equal(reverse.status, 0, `adb reverse: ${reverse.stderr}`);
    const instrumentOutput = [];
    const instrumentDone = new Promise(resolve => {
      instrument = spawn(adb, ["shell", "am", "instrument", "-w",
        "-e", "relayPort", port, "-e", "pcId", PC.id, "-e", "pcPublic", PC.publicB64,
        "-e", "viewerId", VIEWER.id, "-e", "viewerSeed", viewerSeed,
        "-e", "class", "de.bubblebuffer.bubbleplay.SealedRunTest",
        "de.bubblebuffer.bubbleplay.test/androidx.test.runner.AndroidJUnitRunner"], { stdio: ["ignore", "pipe", "pipe"] });
      instrument.stdout.on("data", chunk => { instrumentOutput.push(chunk.toString()); });
      instrument.stderr.on("data", chunk => { instrumentOutput.push(chunk.toString()); });
      instrument.on("close", code => resolve(code));
    });

    // ---- the handshake, as the browser proof does it ----
    const joined = await host.box.take(message => message.type === "peer-joined", "peer-joined", STEP);
    const authHello = await host.box.take(message => message.type === "auth-hello", "auth-hello", STEP);
    const answer = await answerAuth(host, authHello, joined.mediaEpoch);
    await host.box.take(message => message.type === "auth-finish", "auth-finish", STEP);
    const pcControl = await controlFor(answer);
    const root = await e2eRootsFor(answer);
    const epoch = joined.mediaEpoch;

    // Every sealed message from the app, opened in order; first-frame is answered here, the rest goes to ctlBox.
    const ctlBox = new Mailbox("app ctl");
    const sendCtl = message => host.socket.send(JSON.stringify(pcControl.seal(message)));
    (async () => {
      for (;;) {
        const envelope = await host.box.take(message => message.type === "ctl", "ctl", 10 * STEP);
        const message = pcControl.open(envelope);
        if (message.type === "first-frame" && message.phase === "request") {
          sendCtl({ type: "first-frame", protocol: 1, phase: "ready", requestId: message.requestId });
        } else ctlBox.push(message);
      }
    })().catch(error => { if (!stopped) log(`ctl pump ended: ${error.message}`); });

    const caps = await ctlBox.take(message => message.type === "caps", "the app's caps", STEP);
    assert.ok(caps.caps.includes("media-aead-v1") && caps.caps.includes("file-aead-v1"), "the app lists both caps");
    sendCtl({ type: "caps", caps: CAPS });
    sendCtl({ type: "host-capabilities", fileTransfer: 3, audio: 1 });
    log("handshake done, both caps agreed");

    // ---- media: a sealed socket per viewer media socket, a fresh salt each time ----
    let tamper = false;
    let mediaSockets = 0;
    const sent = { video: 0, audio: 0 };
    const mediaLoop = (async () => {
      let sock = null;
      while (!stopped) {
        try {
          if (!sock) {
            sock = await openDataSocket(relay, "/host-media-ws", PC.id, epoch, { type: "hello", role: "media-host", ticket: host.ticket });
            record(sock.socket, mediaWire);
          }
          const present = await sock.box.take(message => message.type === "media-peer", "media-peer", 10 * STEP);
          if (!present.present) continue;
          mediaSockets += 1;
          if (results.tampered) results.reconnected = true;
          const sealer = mediaSealer(root);
          sock.socket.send(sealer.open);
          const generation = mediaSockets;
          let videoSeq = 0, audioSeq = 0, tick = 0;
          await new Promise(resolve => {
            const timer = setInterval(() => {
              if (stopped || sock.socket.readyState !== WebSocket.OPEN) { clearInterval(timer); resolve(); return; }
              tick += 1;
              if (tamper && !results.tampered) {
                const bad = Buffer.from(sealer.seal("video", Buffer.from("tampered")));
                bad[bad.length - 1] ^= 1;
                sock.socket.send(bad);
                results.tampered = true;
                log("tampered one video record");
                return;
              }
              if (results.tampered && !results.reconnected) return; // wait for the app's next socket
              // 30 pictures and 50 sound packets a second, sealed under this socket's keys.
              const index = videoSeq % frames.length;
              sock.socket.send(sealer.seal("video", Buffer.from(encodeFrameV4({
                key: frames[index].key, codec: 2, generation, seq: videoSeq, captureTsUs: BigInt(videoSeq) * 33_333n,
                width: clip.video.width, height: clip.video.height, data: frames[index].data,
              }))));
              videoSeq += 1; sent.video += 1;
              while (audioSeq * 20 <= tick * 33) {
                const header = Buffer.alloc(28);
                header.write("BPA1"); header[4] = 1; header[5] = 0; header[6] = 1; header[7] = 2;
                header.writeUInt32BE(48_000, 8); header.writeUInt32BE(audioSeq, 12); header.writeBigUInt64BE(BigInt(audioSeq) * 20_000n, 16);
                header.writeUInt16BE(960, 24);
                sock.socket.send(sealer.seal("audio", Buffer.concat([header, opus[audioSeq % opus.length]])));
                audioSeq += 1; sent.audio += 1;
              }
            }, 33);
            sock.socket.once("close", () => { clearInterval(timer); resolve(); });
            // The viewer's media socket went away (it refused a record, or closed): wait for its next one.
            sock.box.take(message => message.type === "media-peer" && message.present === false, "viewer gone", 10 * STEP)
              .then(() => { clearInterval(timer); resolve(); }, () => {});
          });
          log(`media socket ${mediaSockets} ended after ${videoSeq} pictures and ${audioSeq} sound packets`);
          if (sock.socket.readyState !== WebSocket.OPEN) sock = null;
        } catch (error) {
          if (!stopped) log(`media loop: ${error.message}`);
          sock = null;
          await delay(300);
        }
      }
    })();

    // ---- files ----
    const fileHost = await openDataSocket(relay, "/host-file-ws", PC.id, epoch, { type: "hello", role: "file-host", ticket: host.ticket });
    record(fileHost.socket, fileWire);
    const packet = (type, what) => fileHost.box.take(message => message.binary && decodeFilePacket(message.binary).type === type, what, STEP)
      .then(message => decodeFilePacket(message.binary));
    const raw = (type, what) => fileHost.box.take(message => message.binary && decodeFilePacket(message.binary).type === type, what, STEP).then(message => message.binary);

    // Upload from the app.
    const up = pattern(150_000, 31);
    const upHash = createHash("sha256").update(up).digest();
    const batch = await ctlBox.take(message => message.type === "file-batch", "file-batch", STEP);
    assert.deepEqual([batch.files.length, batch.files[0].size, batch.files[0].sha256], [1, up.length, upHash.toString("hex")], "the batch announces the file");
    sendCtl({ type: "file-batch-ack", protocol: 3, batchId: batch.batchId, ok: true });
    const offer = await packet(FT.OFFER, "the upload's OFFER");
    assert.deepEqual([offer.json.name, offer.json.size], ["file", 0], "placeholders only on the file socket");
    const upId = offer.transferId;
    fileHost.socket.send(encodeAccept(upId));
    let received = Buffer.alloc(0), wireBytes = 0, upKey = null;
    for (let seq = 0; seq < chunksOf(up.length); seq += 1) {
      const data = await raw(FT.DATA, `upload DATA ${seq}`);
      const payload = data.subarray(BPF1_HEADER);
      if (seq === 0) upKey = fileKey(root("file", "viewer-to-pc"), payload.subarray(0, SALT), batch.batchId, offer.json.batchIndex);
      received = Buffer.concat([received, openGcm(upKey, seq, data.subarray(0, BPF1_HEADER), seq === 0 ? payload.subarray(SALT) : payload)]);
      wireBytes += payload.length;
      fileHost.socket.send(encodeAck(upId, wireBytes));
    }
    const done = await packet(FT.DONE, "the upload's DONE");
    assert.deepEqual(Buffer.from(done.sha256 ?? done.payload), Buffer.alloc(32), "DONE carries zeros");
    assert.ok(received.subarray(0, up.length).equals(up), "the PC opened the upload to the app's file");
    // The sealed file-result first, then the clear RESULT.
    sendCtl({ type: "file-result", protocol: 3, batchId: batch.batchId, index: offer.json.batchIndex, ok: true });
    fileHost.socket.send(encodeResult(upId, true));
    log("upload verified, sealed file-result sent before the clear RESULT");

    // Download to the app.
    const downName = "bp-emu-down.bin";
    const down = pattern(130_000, 17);
    const downHash = createHash("sha256").update(down).digest();
    sendCtl({ type: "file-offer", protocol: 3, offerId: OFFER_ID, source: "sendto",
      items: [{ id: 1, name: downName, size: down.length, mime: "application/octet-stream", mtimeMs: 0, sha256: downHash.toString("hex") }] });
    const request = await ctlBox.take(message => message.type === "file-request", "file-request", STEP);
    assert.equal(request.offerId, OFFER_ID);
    const requestPacket = await packet(FT.REQUEST, "REQUEST");
    const downId = requestPacket.transferId;
    fileHost.socket.send(encodeOffer(downId, { name: "file", size: 0, mime: "", mtimeMs: 0, purpose: "save", batchId: OFFER_ID, batchIndex: 0, batchCount: 1 }));
    await packet(FT.ACCEPT, "the download's ACCEPT");
    const salt = randomBytes(SALT);
    const downKey = fileKey(root("file", "pc-to-viewer"), salt, requestPacket.json.offerId, requestPacket.json.id);
    for (let seq = 0; seq < chunksOf(down.length); seq += 1) {
      const chunk = Buffer.alloc(CHUNK);
      down.copy(chunk, 0, seq * CHUNK, (seq + 1) * CHUNK);
      const sealed = sealGcm(downKey, seq, dataHeader(downId, seq), chunk);
      fileHost.socket.send(encodeData(downId, seq, seq === 0 ? Buffer.concat([salt, sealed]) : sealed));
    }
    fileHost.socket.send(encodeDone(downId, new Uint8Array(32)));
    const sealedResult = await ctlBox.take(message => message.type === "file-result", "the app's sealed file-result", STEP);
    assert.deepEqual([sealedResult.batchId, sealedResult.index, sealedResult.ok], [OFFER_ID, 1, true], "the app's sealed result names the offer and item");
    await packet(FT.RESULT, "the app's clear RESULT");
    log("download delivered, the app's sealed file-result arrived");
    results.filesDone = true;

    // What crossed the relay: no file name or content run, no media header.
    const hide = (wire, needles, what) => {
      const bytes = Buffer.concat(wire);
      for (const needle of needles) assert.ok(!bytes.includes(needle), `${what}: nothing of ${needle.subarray(0, 8).toString("hex")} on the wire`);
    };
    hide(fileWire, [Buffer.from("bp-emu-up.bin"), Buffer.from(downName), up.subarray(777, 793), up.subarray(100_000, 100_016), down.subarray(777, 793), upHash, downHash], "file socket");
    hide(mediaWire, [Buffer.from("BPV4"), Buffer.from("BPA1")], "media socket");

    // One refused frame, then the app's next media socket.
    await delay(1000);
    tamper = true;
    const deadline = Date.now() + 90_000;
    while (!results.reconnected && Date.now() < deadline) await delay(100);
    assert.ok(results.tampered, "a record was tampered");
    assert.ok(results.reconnected, "the app reconnected its media socket after the refusal");
    await delay(3000); // some pictures on the new socket

    const code = await instrumentDone;
    const text = instrumentOutput.join("");
    writeFileSync(join(out, "instrumentation.txt"), text);
    log(`instrumentation exit ${code}`);
    console.log(text.split("\n").slice(-40).join("\n"));
    assert.equal(code, 0, "am instrument exited");
    assert.ok(/OK \(1 test\)/.test(text), "the instrumentation test passed");
    log(`PASS: ${sent.video} pictures and ${sent.audio} sound packets sealed, ${mediaSockets} media sockets`);
  } finally {
    stopped = true;
    if (instrument && instrument.exitCode === null) instrument.kill();
    writeFileSync(join(out, "standin.log"), logLines.join("\n"));
    const logcat = spawnSync(adb, ["logcat", "-d", "-t", "4000"], { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
    writeFileSync(join(out, "logcat.txt"), logcat.stdout ?? "");
    await relay.stop();
  }
}

main().then(() => process.exit(0), error => { console.error(error); log(`FAIL: ${error.message}`); process.exit(1); });
