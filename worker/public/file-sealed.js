// Relay end-to-end sealing of the file socket, viewer side (docs/architecture/relay-e2ee.md, "File
// chunks"). The mode is a property of one transfer, fixed from the session caps when it starts: a
// sealed transfer holds a sender or a receiver from here and nothing else. Refusals name the check
// (e2ee-open, e2ee-counter, e2ee-salt, e2ee-plain), never content.
import { nonce } from "./e2ee-media.js";

export const FILE_CHUNK_BYTES = 65_488;
const TAG_BYTES = 16;
const SALT_BYTES = 32;
const KEY_BITS = 256;
const BLOCK = FILE_CHUNK_BYTES + TAG_BYTES;

// A refusal ends that one transfer with a plain error; the log names the check, never content.
export class FileRefusal extends Error {
  constructor(check) {
    super(check);
    this.check = check;
    this.code = "e2ee-refused";
    try { globalThis.BPLog?.log("warn", "file-sealed", "file refused", { check }); } catch { /* logging never breaks a transfer */ }
  }
}
const refuse = check => { throw new FileRefusal(check); };
const subtle = () => globalThis.crypto.subtle;

/** Chunks of a file: at least one, the last padded with zeros to a full chunk. */
export const sealedChunkCount = size => Math.max(1, Math.ceil(size / FILE_CHUNK_BYTES));
/** DATA payload bytes on the wire for the whole file (the ACK counts these). */
export const sealedWireBytes = size => sealedChunkCount(size) * BLOCK + SALT_BYTES;

/** The OFFER of a sealed transfer: placeholders and the routing fields only. */
export function placeholderOffer(meta) {
  return { name: "file", size: 0, mime: "", mtimeMs: 0, purpose: "save", batchId: meta.batchId, batchIndex: meta.batchIndex, batchCount: meta.batchCount };
}

/** True when a download OFFER carries nothing but placeholders for the requested offer. */
export function isPlaceholderOffer(meta, offerId) {
  return meta.name === "file" && meta.size === 0 && meta.mime === "" && meta.mtimeMs === 0 && meta.purpose === "save" &&
    meta.drop === undefined && meta.batchId === offerId;
}

function streamKey(root, salt, batchId, index, usage) {
  const info = new TextEncoder().encode(`bubbleplay-e2e-v1 file-stream ${batchId} ${index}`);
  return subtle().deriveKey({ name: "HKDF", hash: "SHA-256", salt, info }, root, { name: "AES-GCM", length: KEY_BITS }, false, [usage]);
}

/**
 * Seals the chunks of one upload. `claimSalt(bytes)` records the session's salt (false when seen).
 * `seal(seq, header, chunk)` takes the 16-byte BPF1 header (associated data) and up to one chunk of
 * file bytes and returns the DATA payload; chunk 0 is preceded by the salt.
 */
export async function createFileSender({ root, claimSalt, batchId, index }) {
  const salt = globalThis.crypto.getRandomValues(new Uint8Array(SALT_BYTES));
  if (!claimSalt(salt)) refuse("e2ee-salt");
  const key = await streamKey(root, salt, batchId, index, "encrypt");
  return {
    async seal(seq, header, chunk) {
      const padded = new Uint8Array(FILE_CHUNK_BYTES);
      padded.set(chunk);
      const sealed = new Uint8Array(await subtle().encrypt({ name: "AES-GCM", iv: nonce(seq), additionalData: header }, key, padded));
      if (seq !== 0) return sealed;
      const out = new Uint8Array(SALT_BYTES + sealed.length);
      out.set(salt);
      out.set(sealed, SALT_BYTES);
      return out;
    },
  };
}

/**
 * Opens the chunks of one download of `size` bytes, strictly in order. `open(seq, header, payload)`
 * returns the file bytes of that chunk (the padding cut off) or throws a FileRefusal. After any
 * refusal the receiver stays dead.
 */
export function createFileReceiver({ root, claimSalt, hasSalt, batchId, index, size }) {
  const chunks = sealedChunkCount(size);
  let key = null, salt = null, next = 0, dead = false;
  return {
    async open(seq, header, payload) {
      try {
        if (dead) refuse("e2ee-open");
        if (seq !== next || seq >= chunks) refuse("e2ee-counter");
        let body = payload;
        if (seq === 0) {
          if (payload.length < SALT_BYTES) refuse("e2ee-plain");
          salt = payload.slice(0, SALT_BYTES);
          body = payload.subarray(SALT_BYTES);
          if (hasSalt(salt)) refuse("e2ee-salt");
          key = await streamKey(root, salt, batchId, index, "decrypt");
        }
        if (body.length !== BLOCK) refuse("e2ee-plain");
        let plain;
        try { plain = new Uint8Array(await subtle().decrypt({ name: "AES-GCM", iv: nonce(seq), additionalData: header }, key, body)); } catch { refuse("e2ee-open"); }
        // The salt is spent only once chunk 0 authenticated: a forged chunk 0 cannot burn one.
        if (seq === 0 && !claimSalt(salt)) refuse("e2ee-salt");
        next += 1;
        return plain.subarray(0, Math.min(FILE_CHUNK_BYTES, size - seq * FILE_CHUNK_BYTES));
      } catch (error) {
        dead = true;
        throw error;
      }
    },
    /** True once every chunk the size calls for opened (a DONE before that is a cut-off). */
    get complete() { return next === chunks; },
  };
}
