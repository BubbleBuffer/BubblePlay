// The fake PC's relay end-to-end sealing (docs/architecture/relay-e2ee.md), written here with node:crypto from the design
// note, so it is a second implementation. Shared by relay-e2ee.e2e.test.mjs and the Android emulator run (android-standin.mjs).
import { createCipheriv, createDecipheriv, createHmac, hkdfSync, randomBytes } from "node:crypto";
import { encodeData } from "../public/file-transfer.js";

export const CHUNK = 65_488, TAG = 16, SALT = 32, PREFIX = 16, BPF1_HEADER = 16;
export const CAPS = ["control-aead-v1", "media-aead-v1", "file-aead-v1"];

// The PC's relay end-to-end root keys: HKDF over the same shared secret, salted with H, one per channel and direction.
// Returns (channel, direction) => the 32-byte root key as a Buffer.
export async function e2eRootsFor(answer) {
  const peer = await crypto.subtle.importKey("raw", answer.viewerEphemeral, { name: "X25519" }, false, []);
  const shared = Buffer.from(await crypto.subtle.deriveBits({ name: "X25519", public: peer }, answer.pcPrivate, 256));
  return (channel, direction) => Buffer.from(hkdfSync("sha256", shared, answer.H, Buffer.from(`bubbleplay-e2e-v1 ${channel} ${direction}`, "utf8"), 32));
}

export const hkdf = (root, salt, info) => Buffer.from(hkdfSync("sha256", root, salt, Buffer.from(info), 32));
export const nonceOf = counter => { const out = Buffer.alloc(12); out.writeBigUInt64BE(BigInt(counter), 4); return out; };
export function sealGcm(key, counter, aad, plain) {
  const cipher = createCipheriv("aes-256-gcm", key, nonceOf(counter));
  cipher.setAAD(aad);
  return Buffer.concat([cipher.update(plain), cipher.final(), cipher.getAuthTag()]);
}
export function openGcm(key, counter, aad, sealed) {
  const decipher = createDecipheriv("aes-256-gcm", key, nonceOf(counter));
  decipher.setAAD(aad);
  decipher.setAuthTag(sealed.subarray(sealed.length - TAG));
  return Buffer.concat([decipher.update(sealed.subarray(0, sealed.length - TAG)), decipher.final()]);
}

// The authenticated open record: prefix, salt, then HMAC-SHA256 under the open key from the video root.
export function signedOpen(root, head, salt) {
  const signed = Buffer.concat([head, salt]);
  return Buffer.concat([signed, createHmac("sha256", hkdf(root("video", "pc-to-viewer"), Buffer.alloc(0), "bubbleplay-e2e-v1 media-open")).update(signed).digest()]);
}

// One media socket's records: the open record with a fresh salt, then video and audio with their own counters.
export function mediaSealer(root, salt = randomBytes(SALT)) {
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

// The 16-byte BPF1 header of a DATA packet, which is the associated data of its chunk.
export const dataHeader = (transferId, seq) => Buffer.from(encodeData(transferId, seq, new Uint8Array(0)).subarray(0, BPF1_HEADER));
export const fileKey = (root, salt, batchId, index) => hkdf(root, salt, `bubbleplay-e2e-v1 file-stream ${batchId} ${index}`);
export const chunksOf = size => Math.max(1, Math.ceil(size / CHUNK));
