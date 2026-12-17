#!/usr/bin/env node
// Writes fixtures/relay-e2ee-contract.json: the end-to-end sealing of media and file bytes on the
// relay (docs/architecture/relay-e2ee.md). `--check` never writes; it fails when the file differs.
// TEST ONLY: every secret, salt and id below is public and deterministic.
import * as crypto from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";

const target = new URL("../../fixtures/relay-e2ee-contract.json", import.meta.url);
const deviceKeys = JSON.parse(readFileSync(new URL("../../fixtures/device-keys-contract.json", import.meta.url), "utf8"));

const hex = value => Buffer.from(value, "hex");
const utf8 = value => Buffer.from(value, "utf8");
const sha256 = bytes => crypto.createHash("sha256").update(bytes).digest();
const hkdf = (ikm, salt, info) => Buffer.from(crypto.hkdfSync("sha256", ikm, salt, utf8(info), 32));

const PREFIX = 16;
const CHUNK = 65488;
const MAGIC = utf8("BPE1");
const TYPE = { open: 0, video: 1, audio: 2 };

const nonce = counter => {
  const out = Buffer.alloc(12);
  out.writeBigUInt64BE(BigInt(counter), 4);
  return out;
};
function seal(key, counter, aad, plaintext) {
  const cipher = crypto.createCipheriv("aes-256-gcm", key, nonce(counter));
  cipher.setAAD(aad);
  return Buffer.concat([cipher.update(plaintext), cipher.final(), cipher.getAuthTag()]);
}
function prefix(type, counter) {
  const out = Buffer.alloc(PREFIX);
  MAGIC.copy(out, 0);
  out[4] = type;
  out.writeBigUInt64BE(BigInt(counter), 8);
  return out;
}
const rootKey = (shared, transcript, channel, direction) =>
  hkdf(shared, transcript, `bubbleplay-e2e-v1 ${channel} ${direction}`);
const mediaKey = (root, salt) => hkdf(root, salt, "bubbleplay-e2e-v1 media-stream");
const fileKey = (root, salt, batchId, index) => hkdf(root, salt, `bubbleplay-e2e-v1 file-stream ${batchId} ${index}`);
function fileHeader(type, transferId, seq) {
  const out = Buffer.alloc(16);
  utf8("BPF1").copy(out, 0);
  out[4] = type;
  out.writeUInt32LE(transferId, 8);
  out.writeUInt32LE(seq, 12);
  return out;
}

const shared = hex(deviceKeys.handshake.sharedSecretHex);
const transcript = hex(deviceKeys.handshake.transcriptHashHex);
const otherTranscript = hex(deviceKeys.phase2.hexEpochHandshake.transcriptHashHex);

const roots = {};
for (const [channel, direction] of [["video", "pc-to-viewer"], ["audio", "pc-to-viewer"], ["file", "pc-to-viewer"], ["file", "viewer-to-pc"]]) {
  roots[`${channel} ${direction}`] = rootKey(shared, transcript, channel, direction);
}

// Media socket: one open record, then sealed video and audio packets with their own counters.
const mediaSalt = sha256(utf8("relay-e2ee test media salt"));
const videoKey = mediaKey(roots["video pc-to-viewer"], mediaSalt);
const audioKey = mediaKey(roots["audio pc-to-viewer"], mediaSalt);
// The open record is authenticated: tag = HMAC-SHA256(open key, prefix || salt), where the open
// key is HKDF(ikm = the pc-to-viewer video root, salt = empty, info = OPEN_INFO).
const OPEN_INFO = "bubbleplay-e2e-v1 media-open";
const openKey = hkdf(roots["video pc-to-viewer"], Buffer.alloc(0), OPEN_INFO);
const openHead = Buffer.concat([prefix(TYPE.open, 0), mediaSalt]);
const openTag = crypto.createHmac("sha256", openKey).update(openHead).digest();
const open = Buffer.concat([openHead, openTag]);
const tamperedOpen = Buffer.from(open);
tamperedOpen[open.length - 1] ^= 1;
const videoPlain = [
  // BPV4 header (keyframe, H.264, generation 1, seq 0, 1920x1080) and a short Annex-B payload.
  hex("4250563404010100000000010000000000000000000f424007800438" + "0000000167640028acd940780227e5c0"),
  hex("4250563404000100000000010000000100000000000f6a1407800438" + "00000001419a246c41"),
];
const audioPlain = [
  // BPA1 header (Opus, stereo, 48 kHz, packet 0, 480 samples) and a short Opus payload.
  hex("42504131010001020000bb800000000000000000000f424001e00000" + "fc7f9e"),
];
function media(type, key, counter, plaintext) {
  const head = prefix(TYPE[type], counter);
  return { type, counter, plaintextHex: plaintext.toString("hex"), recordHex: Buffer.concat([head, seal(key, counter, head, plaintext)]).toString("hex") };
}
const mediaRecords = [
  media("video", videoKey, 0, videoPlain[0]),
  media("audio", audioKey, 0, audioPlain[0]),
  media("video", videoKey, 1, videoPlain[1]),
];

// File socket: one upload of 70000 bytes in two DATA chunks, the last padded to CHUNK.
const fileSalt = sha256(utf8("relay-e2ee test file salt"));
const batchId = "0123456789abcdef0123456789abcdef";
const batchIndex = 1;
const transferId = 7;
const size = 70000;
const content = Buffer.from(Array.from({ length: size }, (_, i) => i % 251));
const uploadKey = fileKey(roots["file viewer-to-pc"], fileSalt, batchId, batchIndex);
const chunks = [];
for (let seq = 0; seq < Math.max(1, Math.ceil(size / CHUNK)); seq += 1) {
  const plain = Buffer.alloc(CHUNK);
  content.copy(plain, 0, seq * CHUNK, Math.min(size, (seq + 1) * CHUNK));
  const header = fileHeader(3, transferId, seq);
  const sealed = seal(uploadKey, seq, header, plain);
  const payload = seq === 0 ? Buffer.concat([fileSalt, sealed]) : sealed;
  chunks.push({ seq, headerHex: header.toString("hex"), payloadLength: payload.length, payloadSha256Hex: sha256(payload).toString("hex"), payloadHeadHex: payload.subarray(0, 64).toString("hex") });
}

const contract = {
  notes: "Relay end-to-end sealing (docs/architecture/relay-e2ee.md). Inputs come from device-keys-contract.json handshake. Generated by tools/relay-e2ee/gen-contract.mjs. TEST ONLY: all secrets, salts and ids are public.",
  caps: { media: "media-aead-v1", file: "file-aead-v1" },
  inputs: {
    sharedSecretHex: shared.toString("hex"),
    transcriptHashHex: transcript.toString("hex"),
    otherSessionTranscriptHashHex: otherTranscript.toString("hex"),
  },
  rootKeys: Object.entries(roots).map(([label, key]) => {
    const [channel, direction] = label.split(" ");
    return { channel, direction, info: `bubbleplay-e2e-v1 ${channel} ${direction}`, keyHex: key.toString("hex") };
  }),
  otherSessionVideoRootKeyHex: rootKey(shared, otherTranscript, "video", "pc-to-viewer").toString("hex"),
  media: {
    prefixBytes: PREFIX,
    magic: "BPE1",
    types: TYPE,
    streamInfo: "bubbleplay-e2e-v1 media-stream",
    saltHex: mediaSalt.toString("hex"),
    videoKeyHex: videoKey.toString("hex"),
    audioKeyHex: audioKey.toString("hex"),
    openKeyInfo: OPEN_INFO,
    openKeyHex: openKey.toString("hex"),
    openTagHex: openTag.toString("hex"),
    openRecordBytes: open.length,
    openRecordHex: open.toString("hex"),
    tamperedTagOpenRecordHex: tamperedOpen.toString("hex"),
    records: mediaRecords,
  },
  file: {
    chunkPlaintextBytes: CHUNK,
    streamInfo: `bubbleplay-e2e-v1 file-stream ${batchId} ${batchIndex}`,
    direction: "viewer-to-pc",
    batchId,
    batchIndex,
    transferId,
    size,
    contentRule: "byte i is i % 251",
    contentSha256Hex: sha256(content).toString("hex"),
    saltHex: fileSalt.toString("hex"),
    keyHex: uploadKey.toString("hex"),
    placeholderOffer: { name: "file", size: 0, mime: "", mtimeMs: 0, purpose: "save", batchId, batchIndex, batchCount: 2 },
    doneHex: "00".repeat(32),
    chunks,
  },
  refuse: [
    { case: "tampered", base: "media.records[0]", change: "flip the last byte (tag)" },
    { case: "tampered-prefix", base: "media.records[0]", change: "set the counter in the prefix to 1" },
    { case: "replayed", base: "media.records[0]", change: "deliver records 0, 1, 0" },
    { case: "reordered", base: "media.records[2]", change: "deliver records 2 before 0" },
    { case: "plain-when-agreed", base: "media.records[0].plaintextHex", change: "send the BPV4 message without a record" },
    { case: "second-open", base: "media.openRecordHex", change: "send the open record again after record 0" },
    { case: "open-tag-tampered", base: "media.tamperedTagOpenRecordHex", change: "flip the last byte of the tag: refused as e2ee-open before the salt is read" },
    { case: "open-salt-tampered", base: "media.openRecordHex", change: "flip a salt byte: the tag no longer matches, refused as e2ee-open" },
    { case: "open-unauthenticated", base: "media.openRecordHex", change: "the 48-byte record without a tag: refused as e2ee-open" },
    { case: "pre-open-timeout", base: "media.records[0]", change: "a sealed record before the open record starts a 5-second timer; no valid open record by then closes the socket as e2ee-open (app level)" },
    { case: "salt-reused", base: "media.openRecordHex", change: "open a second media socket in the session with the same salt" },
    { case: "cross-session", base: "media.records[0]", change: "open with otherSessionVideoRootKeyHex" },
    { case: "wrong-channel", base: "media.records[1]", change: "type byte 1 (video key) on the audio record" },
    { case: "file-swapped", base: "file.chunks[0]", change: "open with batchIndex 0" },
    { case: "file-truncated", base: "file.chunks", change: "DONE after chunk 0; nothing is left under the final name" },
    { case: "file-cut-off", base: "file.chunks", change: "the socket closes after chunk 0, before DONE; nothing is left under the final name" },
    { case: "file-salt-reused", base: "file.chunks[0]", change: "a second transfer in the session starts with the same salt" },
    { case: "salt-reused-across-channels", base: "media.saltHex", change: "a file transfer starts with a salt already seen on a media socket of the session" },
    { case: "before-caps", base: "media.openRecordHex", change: "media or file bytes arrive before the peer's ctl caps" },
    { case: "caps-lowered", base: "caps", change: "a second ctl caps without media-aead-v1, then an unsealed BPV4 message" },
  ],
};

const text = `${JSON.stringify(contract, null, 2)}\n`;
if (process.argv.includes("--check")) {
  if (readFileSync(target, "utf8").replace(/\r\n/g, "\n") !== text) {
    console.error("fixtures/relay-e2ee-contract.json is out of date; run node tools/relay-e2ee/gen-contract.mjs");
    process.exit(1);
  }
  console.log("relay-e2ee-contract.json is current");
} else {
  writeFileSync(target, text);
  console.log("wrote fixtures/relay-e2ee-contract.json");
}
