// Prints a fresh, unprotected device key file (format bubblebuffer-device-key) for a test host.
// The key exists only for one run: it is generated here, handed to the host in an environment variable and never stored.
// Usage: node make-key.mjs <label>
import * as crypto from "node:crypto";

const alphabet = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const b64 = bytes => Buffer.from(bytes).toString("base64url");

const { publicKey, privateKey } = crypto.generateKeyPairSync("ed25519");
const pub = publicKey.export({ format: "der", type: "spki" }).subarray(-32);
const seed = privateKey.export({ format: "der", type: "pkcs8" }).subarray(-32);

// The device id: the first 80 bits of SHA-256 of the public key, as 16 base32 symbols in groups of four.
let bits = BigInt(`0x${crypto.createHash("sha256").update(pub).digest().subarray(0, 10).toString("hex")}`);
let id = "";
for (let i = 0; i < 16; i++) {
  id = alphabet[Number(bits & 31n)] + id;
  bits >>= 5n;
}
id = id.match(/.{4}/g).join("-");

const file = {
  aead: null,
  created: new Date().toISOString().replace(/\.\d+Z$/, "Z"),
  format: "bubblebuffer-device-key",
  id,
  kdf: null,
  label: process.argv[2] ?? "e2e host",
  private: b64(seed),
  public: b64(pub),
  type: "ed25519",
  version: 1,
};
process.stdout.write(JSON.stringify(file));
