import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";

// Checks fixtures/relay-e2ee-contract.json with WebCrypto, the API the browser viewer uses,
// independently of the generator (which uses node:crypto).
const fixture = JSON.parse(readFileSync(new URL("../../fixtures/relay-e2ee-contract.json", import.meta.url), "utf8"));
const { subtle } = globalThis.crypto;
const hex = value => Uint8Array.from(Buffer.from(value, "hex"));
const toHex = bytes => Buffer.from(bytes).toString("hex");
const utf8 = value => new TextEncoder().encode(value);

async function derive(ikm, salt, info) {
  const base = await subtle.importKey("raw", ikm, "HKDF", false, ["deriveBits"]);
  return new Uint8Array(await subtle.deriveBits({ name: "HKDF", hash: "SHA-256", salt, info: utf8(info) }, base, 256));
}
function nonce(counter) {
  const out = new Uint8Array(12);
  new DataView(out.buffer).setBigUint64(4, BigInt(counter));
  return out;
}
async function open(keyBytes, counter, aad, sealed) {
  const key = await subtle.importKey("raw", keyBytes, "AES-GCM", false, ["decrypt"]);
  return new Uint8Array(await subtle.decrypt({ name: "AES-GCM", iv: nonce(counter), additionalData: aad }, key, sealed));
}
const inputs = { shared: hex(fixture.inputs.sharedSecretHex), transcript: hex(fixture.inputs.transcriptHashHex) };
const videoRoot = hex(fixture.rootKeys.find(k => k.channel === "video").keyHex);
const media = fixture.media;
// Opens one media record the way a receiver does: prefix is the associated data.
async function openRecord(record, key, expectedCounter) {
  const bytes = hex(record);
  const view = new DataView(bytes.buffer);
  assert.equal(Buffer.from(bytes.subarray(0, 4)).toString(), media.magic);
  assert.equal(view.getBigUint64(8), BigInt(expectedCounter), "counter is the exact next one");
  return open(key, expectedCounter, bytes.subarray(0, media.prefixBytes), bytes.subarray(media.prefixBytes));
}

test("generator output is current", () => {
  execFileSync(process.execPath, [fileURLToPath(new URL("../relay-e2ee/gen-contract.mjs", import.meta.url)), "--check"]);
});

test("root and stream keys follow the HKDF labels", async () => {
  for (const root of fixture.rootKeys) {
    assert.match(root.info, /^bubbleplay-e2e-v1 (video|audio|file) (pc-to-viewer|viewer-to-pc)$/);
    assert.equal(toHex(await derive(inputs.shared, inputs.transcript, root.info)), root.keyHex);
  }
  const other = await derive(inputs.shared, hex(fixture.inputs.otherSessionTranscriptHashHex), "bubbleplay-e2e-v1 video pc-to-viewer");
  assert.equal(toHex(other), fixture.otherSessionVideoRootKeyHex);
  assert.equal(toHex(await derive(videoRoot, hex(media.saltHex), media.streamInfo)), media.videoKeyHex);
  const fileRoot = hex(fixture.rootKeys.find(k => k.channel === "file" && k.direction === fixture.file.direction).keyHex);
  assert.equal(toHex(await derive(fileRoot, hex(fixture.file.saltHex), fixture.file.streamInfo)), fixture.file.keyHex);
});

test("media records open in order and refuse tamper, replay, reorder and other sessions", async () => {
  const open0 = hex(media.openRecordHex);
  assert.equal(open0.length, 80);
  assert.equal(media.openRecordBytes, 80);
  assert.equal(toHex(open0.subarray(media.prefixBytes, media.prefixBytes + 32)), media.saltHex);
  const keys = { video: hex(media.videoKeyHex), audio: hex(media.audioKeyHex) };
  const next = { video: 0, audio: 0 };
  for (const record of media.records) {
    assert.equal(hex(record.recordHex)[4], media.types[record.type]);
    const plain = await openRecord(record.recordHex, keys[record.type], next[record.type]);
    assert.equal(toHex(plain), record.plaintextHex);
    next[record.type] += 1;
  }
  const first = media.records[0].recordHex;
  const tampered = hex(first);
  tampered[tampered.length - 1] ^= 1;
  await assert.rejects(openRecord(toHex(tampered), keys.video, 0));
  const shifted = hex(first);
  shifted[15] = 1;
  await assert.rejects(open(keys.video, 1, shifted.subarray(0, 16), shifted.subarray(16)), "prefix is authenticated");
  await assert.rejects(openRecord(first, keys.video, 2), "a replayed record is not the next counter");
  await assert.rejects(openRecord(media.records[2].recordHex, keys.video, 0), "a reordered record is refused");
  const otherKey = await derive(hex(fixture.otherSessionVideoRootKeyHex), hex(media.saltHex), media.streamInfo);
  await assert.rejects(open(otherKey, 0, hex(first).subarray(0, 16), hex(first).subarray(16)), "other session");
  await assert.rejects(openRecord(media.records[1].recordHex, keys.video, 0), "audio record under the video key");
});

// The receiver checks the tag over prefix || salt before it looks at the salt.
async function openTagValid(record, openKey) {
  const bytes = hex(record);
  if (bytes.length !== 80) return false;
  const key = await subtle.importKey("raw", openKey, { name: "HMAC", hash: "SHA-256" }, false, ["verify"]);
  return subtle.verify("HMAC", key, bytes.subarray(48), bytes.subarray(0, 48));
}

test("the open record is authenticated with the open key", async () => {
  const openKey = await derive(videoRoot, new Uint8Array(0), media.openKeyInfo);
  assert.equal(media.openKeyInfo, "bubbleplay-e2e-v1 media-open");
  assert.equal(toHex(openKey), media.openKeyHex);
  const record = hex(media.openRecordHex);
  assert.equal(toHex(record.subarray(48)), media.openTagHex);
  assert.equal(await openTagValid(media.openRecordHex, openKey), true);
  assert.equal(await openTagValid(media.tamperedTagOpenRecordHex, openKey), false, "tampered tag");
  const salt = Uint8Array.from(record);
  salt[20] ^= 1;
  assert.equal(await openTagValid(toHex(salt), openKey), false, "tampered salt");
  assert.equal(await openTagValid(toHex(record.subarray(0, 48)), openKey), false, "48 bytes, no tag");
  const other = await derive(hex(fixture.otherSessionVideoRootKeyHex), new Uint8Array(0), media.openKeyInfo);
  assert.equal(await openTagValid(media.openRecordHex, other), false, "other session");
});

test("file chunks carry the salt once, pad to the chunk size and bind the file", async () => {
  const file = fixture.file;
  assert.equal(file.chunks.length, Math.max(1, Math.ceil(file.size / file.chunkPlaintextBytes)));
  for (const chunk of file.chunks) {
    const expected = (chunk.seq === 0 ? 32 : 0) + file.chunkPlaintextBytes + 16;
    assert.equal(chunk.payloadLength, expected);
    assert.ok(chunk.payloadLength <= 65536, "fits the relay's file payload limit");
  }
  assert.equal(file.chunks[0].payloadHeadHex.slice(0, 64), file.saltHex);
  const key = await subtle.importKey("raw", hex(file.keyHex), "AES-GCM", false, ["encrypt"]);
  const content = Uint8Array.from({ length: file.size }, (_, i) => i % 251);
  for (const chunk of file.chunks) {
    const plain = new Uint8Array(file.chunkPlaintextBytes);
    plain.set(content.subarray(chunk.seq * plain.length, (chunk.seq + 1) * plain.length));
    const sealed = new Uint8Array(await subtle.encrypt({ name: "AES-GCM", iv: nonce(chunk.seq), additionalData: hex(chunk.headerHex) }, key, plain));
    const payload = chunk.seq === 0 ? Buffer.concat([hex(file.saltHex), sealed]) : Buffer.from(sealed);
    assert.equal(toHex(await subtle.digest("SHA-256", payload)), chunk.payloadSha256Hex);
  }
  assert.deepEqual(Object.keys(file.placeholderOffer).sort(), ["batchCount", "batchId", "batchIndex", "mime", "mtimeMs", "name", "purpose", "size"]);
  assert.equal(file.doneHex, "00".repeat(32));
  const fileRoot = hex(fixture.rootKeys.find(k => k.channel === "file" && k.direction === file.direction).keyHex);
  const swapped = await derive(fileRoot, hex(file.saltHex), `bubbleplay-e2e-v1 file-stream ${file.batchId} 0`);
  assert.notEqual(toHex(swapped), file.keyHex, "another file of the batch gets another key");
});
