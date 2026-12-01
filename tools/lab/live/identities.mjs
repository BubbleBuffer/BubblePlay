// Fresh Ed25519 device identities for the live acceptance lab, in the plain .bpkey format
// (docs/architecture/device-keys.md). Not a key store: the lab writes them to its scratch directory.
import { createHash, generateKeyPairSync } from "node:crypto";

const CROCKFORD = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const b64url = buffer => Buffer.from(buffer).toString("base64url");

export function deviceIdOf(publicRaw) {
  const digest = createHash("sha256").update(publicRaw).digest();
  let bits = 0n;
  for (const byte of digest.subarray(0, 10)) bits = (bits << 8n) | BigInt(byte);
  let text = "";
  for (let index = 0n; index < 16n; index += 1n) text += CROCKFORD[Number((bits >> (75n - 5n * index)) & 31n)];
  return text.match(/.{4}/g).join("-");
}

export function makeIdentity(label) {
  const { publicKey, privateKey } = generateKeyPairSync("ed25519");
  const seed = privateKey.export({ format: "der", type: "pkcs8" }).subarray(-32);
  const publicRaw = publicKey.export({ format: "der", type: "spki" }).subarray(-32);
  const id = deviceIdOf(publicRaw);
  return {
    id,
    public: b64url(publicRaw),
    keyFile: {
      aead: null,
      created: new Date().toISOString().replace(/\.\d+Z$/, "Z"),
      format: "bubblebuffer-device-key",
      id,
      kdf: null,
      label,
      private: b64url(seed),
      public: b64url(publicRaw),
      type: "ed25519",
      version: 1,
    },
  };
}
