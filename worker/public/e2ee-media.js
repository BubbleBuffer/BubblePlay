// Relay end-to-end sealing of the WSS media socket, viewer side (docs/architecture/relay-e2ee.md).
//
// Whether a session seals its media is decided once, from the caps, when the session is created
// (createMediaE2e). The media socket then gets a packet handler of one kind only: a sealed handler
// holds nothing but an opener, a plain handler passes bytes through. There is no per-frame cap
// check a code path could skip. Logs name the check that refused, never content.
export const MEDIA_AEAD_CAP = "media-aead-v1";
// Refusals one handshake session may take; each earlier one closes the media socket (the usual
// reconnect follows), the last one ends the session.
export const MAX_E2EE_REFUSALS = 3;
// A sealed record that arrives before the open record starts this clock (ms); the open record must come within it.
export const PRE_OPEN_MS = 5_000;

const PREFIX_BYTES = 16;
const TAG_BYTES = 16;
const SALT_BYTES = 32, OPEN_TAG_BYTES = 32;
const OPEN_SIGNED_BYTES = PREFIX_BYTES + SALT_BYTES;
const TYPE_OPEN = 0, TYPE_VIDEO = 1, TYPE_AUDIO = 2;
const FIRST_COUNTER = 0n;
const COUNTER_AT = 8; // u64 big-endian in the prefix
const NONCE_BYTES = 12, NONCE_COUNTER_AT = 4; // 4 zero bytes, then the counter
const KEY_BYTES = 32, KEY_BITS = 256;
const HEX_RADIX = 16, HEX_DIGITS = 2;
const STREAM_INFO = new TextEncoder().encode("bubbleplay-e2e-v1 media-stream");
const OPEN_INFO = new TextEncoder().encode("bubbleplay-e2e-v1 media-open");
const MAGIC = new TextEncoder().encode("BPE1");

class Refusal extends Error {
  constructor(check) { super(check); this.check = check; }
}
const refuse = check => { throw new Refusal(check); };

const subtle = () => globalThis.crypto.subtle;
const hexOf = bytes => Array.from(bytes, byte => byte.toString(HEX_RADIX).padStart(HEX_DIGITS, "0")).join("");
const counterOf = bytes => new DataView(bytes.buffer, bytes.byteOffset).getBigUint64(COUNTER_AT);
const asBytes = data => (data instanceof ArrayBuffer ? new Uint8Array(data) : new Uint8Array(data.buffer, data.byteOffset, data.byteLength));

export function nonce(counter) {
  const out = new Uint8Array(NONCE_BYTES);
  new DataView(out.buffer).setBigUint64(NONCE_COUNTER_AT, BigInt(counter));
  return out;
}

// A sealed-looking record: BPE1 prefix, type video or audio. Not the open record, not plain.
const isRecord = bytes => bytes.length >= PREFIX_BYTES && MAGIC.every((value, index) => bytes[index] === value);

// The open key is HKDF(ikm = the pc-to-viewer video root, salt = empty, info = OPEN_INFO); the tag is HMAC-SHA256 over prefix and salt.
async function openTagValid(videoRoot, bytes) {
  const key = await subtle().deriveKey({ name: "HKDF", hash: "SHA-256", salt: new Uint8Array(0), info: OPEN_INFO }, videoRoot,
    { name: "HMAC", hash: "SHA-256", length: KEY_BITS }, false, ["verify"]);
  return subtle().verify("HMAC", key, bytes.subarray(OPEN_SIGNED_BYTES), bytes.subarray(0, OPEN_SIGNED_BYTES));
}

// Opens one sealed video or audio record under the socket's keys, in exact counter order.
async function openRecord(keys, next, bytes, kind) {
  if (bytes[5] || bytes[6] || bytes[7] || bytes.length < PREFIX_BYTES + TAG_BYTES) refuse("e2ee-open");
  if (counterOf(bytes) !== BigInt(next[kind])) refuse("e2ee-counter");
  let plain;
  try {
    plain = await subtle().decrypt({ name: "AES-GCM", iv: nonce(next[kind]), additionalData: bytes.subarray(0, PREFIX_BYTES) },
      keys[kind], bytes.subarray(PREFIX_BYTES));
  } catch { refuse("e2ee-open"); }
  next[kind] += 1;
  return plain;
}

/**
 * The state of one handshake session. `roots` are the non-extractable HKDF root keys the handshake
 * derived ("video pc-to-viewer", "audio pc-to-viewer"); `sealed` is fixed here, once.
 * `refusals` is a `{ count }` the caller owns: it outlives this handshake, so automatic reconnects
 * (new handshakes) keep counting and only a connect the user starts resets it. `onRefused(check,
 * count)` is told of every refusal with the running total.
 */
export function createMediaE2e({ roots, sealed, refusals = { count: 0 }, onRefused = () => {} }) {
  const seenSalts = new Set();
  if (sealed && !(roots?.["video pc-to-viewer"] && roots["audio pc-to-viewer"])) throw new TypeError("sealed media needs the video and audio root keys");

  // One set of salts for the whole session: every media and file socket, both directions.
  function claimSalt(salt) {
    const id = hexOf(salt);
    if (seenSalts.has(id)) return false;
    seenSalts.add(id);
    return true;
  }

  const hasSalt = salt => seenSalts.has(hexOf(salt));

  function noteRefusal(check) {
    refusals.count += 1;
    onRefused(check, refusals.count);
  }

  function sealedHandler({ deliver, refuse: closeSocket, active = () => true, setTimer = setTimeout, clearTimer = clearTimeout }) {
    let chain = Promise.resolve(), dead = false, keys = null, preOpenTimer = null;
    const next = { video: 0, audio: 0 };

    async function openSocket(bytes) {
      // The tag is checked first, in constant time (WebCrypto verify), before anything in the record is read.
      if (bytes.length !== OPEN_SIGNED_BYTES + OPEN_TAG_BYTES) refuse("e2ee-open");
      if (!await openTagValid(roots["video pc-to-viewer"], bytes)) refuse("e2ee-open");
      if (bytes[5] || bytes[6] || bytes[7]) refuse("e2ee-open");
      if (counterOf(bytes) !== FIRST_COUNTER) refuse("e2ee-counter");
      const salt = bytes.slice(PREFIX_BYTES, OPEN_SIGNED_BYTES);
      if (!claimSalt(salt)) refuse("e2ee-salt");
      const stream = root => subtle().deriveKey({ name: "HKDF", hash: "SHA-256", salt, info: STREAM_INFO }, root,
        { name: "AES-GCM", length: KEY_BITS }, false, ["decrypt"]);
      keys = { video: await stream(roots["video pc-to-viewer"]), audio: await stream(roots["audio pc-to-viewer"]) };
      clearTimer(preOpenTimer);
    }

    // The first leftover record starts a clock: no valid open record within PRE_OPEN_MS is a refusal.
    function startPreOpenTimer() {
      preOpenTimer ??= setTimer(() => {
        if (keys || dead || !active()) return;
        dead = true;
        noteRefusal("e2ee-open");
        closeSocket("e2ee-open");
      }, PRE_OPEN_MS);
    }

    async function step(data) {
      const bytes = asBytes(data);
      if (!isRecord(bytes)) refuse("e2ee-plain");
      const type = bytes[4];
      if (!keys) {
        // A sealed record before this socket's open record is left over from the host's previous
        // socket; without its salt it cannot be opened, and it is not an attack. Dropped quietly.
        if (type === TYPE_VIDEO || type === TYPE_AUDIO) { startPreOpenTimer(); return; }
        if (type !== TYPE_OPEN) refuse("e2ee-open");
        await openSocket(bytes);
        return;
      }
      if (type !== TYPE_VIDEO && type !== TYPE_AUDIO) refuse("e2ee-open"); // a second open record, or an unknown type
      deliver(await openRecord(keys, next, bytes, type === TYPE_VIDEO ? "video" : "audio"));
    }

    return {
      sealed: true,
      /** Settles when every packet received so far has been handled (tests wait on it). */
      whenIdle: () => chain,
      // Records are opened strictly in arrival order, and a frame reaches `deliver` (and so its
      // ACK) only after it opened.
      receive(data) {
        chain = chain.then(async () => {
          if (dead) return;
          try { await step(data); } catch (error) {
            dead = true;
            clearTimer(preOpenTimer);
            const check = error instanceof Refusal ? error.check : "e2ee-open";
            noteRefusal(check);
            closeSocket(check);
          }
        });
      },
    };
  }

  return {
    get sealed() { return sealed; },
    claimSalt,
    hasSalt,
    get refusals() { return refusals.count; },
    /** A handler for one media socket; deliver(arrayBuffer) gets each BPV4 or BPA1 message. */
    packetHandler({ deliver, refuse: closeSocket, ...clock }) {
      return sealed ? sealedHandler({ deliver, refuse: closeSocket, ...clock }) : { sealed: false, whenIdle: () => Promise.resolve(), receive: data => deliver(data) };
    },
  };
}

/**
 * Root keys of one handshake: one per channel and direction, HKDF(ikm = shared secret, salt = H).
 * Each root is a non-extractable HKDF base key and its bytes are wiped.
 * @returns {Promise<Record<string, CryptoKey>>} keyed "<channel> <direction>"
 */
export async function deriveE2eRoots(shared, hash, channels = [["video", "pc-to-viewer"], ["audio", "pc-to-viewer"], ["file", "pc-to-viewer"], ["file", "viewer-to-pc"]]) {
  if (shared.length !== KEY_BYTES || hash.length !== KEY_BYTES) throw new TypeError("shared secret and H are 32 bytes");
  const base = await subtle().importKey("raw", shared, "HKDF", false, ["deriveBits"]);
  const roots = {};
  for (const [channel, direction] of channels) {
    const bits = new Uint8Array(await subtle().deriveBits(
      { name: "HKDF", hash: "SHA-256", salt: hash, info: new TextEncoder().encode(`bubbleplay-e2e-v1 ${channel} ${direction}`) }, base, KEY_BITS));
    try {
      roots[`${channel} ${direction}`] = await subtle().importKey("raw", bits, "HKDF", false, ["deriveKey"]);
    } finally {
      bits.fill(0);
    }
  }
  return roots;
}

/** The stats row: "End to end" when media is protected (WebRTC, or sealed on WSS) and file sealing is agreed, otherwise "Relay can read". */
export function encryptionLabel({ wss, sealed, files }) {
  return (!wss || sealed) && files ? "End to end" : "Relay can read";
}
