# Relay end-to-end encryption

This design seals picture, sound and file bytes that travel through the relay end to end, with AES-256-GCM under keys only the host and the viewer hold. The relay keeps the few header bytes it needs to route, pace and validate, and cannot read or change anything else. It is built in steps, and a side announces support only when it is complete (see [Rollout](#rollout)); until a session has both caps, these bytes pass the relay readable.

The control channel (`ctl` on `/ws`) is already sealed ([device keys](device-keys.md#phase-2-relay-protocol)); this page reuses its handshake, key schedule and nonce layout for the media and file sockets. WebRTC media is unchanged: DTLS-SRTP already encrypts it end to end.

## What the relay sees

| Socket | Message | Today | With this design | Why it stays clear |
| --- | --- | --- | --- | --- |
| `/ws`, `/host-ws` | hello, register, `auth-*`, `pair-*`, `admit`, ping, `bye` | clear | clear | routing, pairing and the handshake itself |
| `/ws`, `/host-ws` | `ctl`: input, clipboard, cursor, monitor previews and list, window list, file announcements and offers, logs, feedback, approval, media start | sealed | sealed | |
| media | BPV4 video (28-byte header + Annex B) | clear | sealed record | |
| media | BPA1 audio (28-byte header + Opus) | clear | sealed record | |
| media | viewer `ack`, `keyframe`, ping | clear | clear | the relay parses this allowlist; frame indices and timing only |
| file | OFFER JSON: name, size, mime, mtime, purpose, drop point | clear | placeholders | the relay validates the JSON; the real values are in the sealed `file-batch` / `file-offer` |
| file | DATA bytes | clear | sealed chunks | |
| file | DONE SHA-256 | clear | 32 zero bytes | the sealed announcement carries the hash |
| file | ACCEPT, ACK, CANCEL, RESULT, REQUEST | clear | clear | the relay validates them; byte counts, reasons and ids only |

The relay still sees sizes and timing: the length and arrival time of every video frame and audio packet, when sound is on, how many files a batch has, and each file's size rounded up to 64 KiB.

## Capabilities

- `media-aead-v1` (media socket) and `file-aead-v1` (file socket). Each side lists them in its sealed `ctl` `caps` message, which is the first `ctl` message in each direction, so a relay cannot strip them.
- A channel is sealed when both sides list its cap. Then the receiver refuses every unsealed frame on that channel, and the sender never sends one.
- A side that lacks a cap (an installed alpha.2 host, for example) gets today's unsealed frames. Both apps show whether the session is fully encrypted: WebRTC, or WSS with both caps.

## Keys

- Root keys per session, channel and direction: `K = HKDF-SHA256(ikm = X25519 shared secret, salt = H, info = "bubbleplay-e2e-v1 <video|audio|file> <pc-to-viewer|viewer-to-pc>")`, 32 bytes. H is the handshake transcript hash, so every session has its own keys.
- Each stream gets a fresh key from a 32-byte random salt chosen by the sender:
  - media socket: `HKDF(ikm = K, salt, info = "bubbleplay-e2e-v1 media-stream")`, one salt per media socket for both video and audio;
  - file transfer: `HKDF(ikm = K, salt, info = "bubbleplay-e2e-v1 file-stream <batchId> <index>")`, one salt per transfer, so a key belongs to one announced file (`batchId` and file index of a `file-batch`; for downloads the offer id and item id).
- Nonce: 4 zero bytes, then the record counter as u64 big-endian, as in `ctl`. Each stream key starts at counter 0. Reconnects, new media sockets, stream generations, encoder restarts, retries and parallel files all start a new stream with a new salt, so a nonce never repeats under a key.
- The browser keeps every key as a non-extractable `CryptoKey`.

## Media records

Every binary message on the media socket starts with a 16-byte clear prefix: `BPE1`, type u8, three zero bytes, counter u64 BE. The relay reads none of it; it forwards host binary messages longer than 28 bytes.

- Type 0, open: prefix with counter 0, then the 32-byte salt. It is the first binary message on the socket and appears once.
- Type 1 video and type 2 audio: prefix, then AES-256-GCM over the whole BPV4 or BPA1 message, with the prefix as associated data. Video and audio have their own keys and counters.
- The host seals right before the socket write, after any queue that may drop frames, so counters have no gaps. The relay never drops a forwarded media frame: the native server closes a slow peer, and the Cloudflare adapter never drops or closes one for backpressure.
- The BPV4 payload limit shrinks by 32 bytes, so a sealed frame still fits the relay's 8 MiB + 28 limit.

The viewer accepts a record only when it is the exact next counter of its type, opens under the socket's key, and comes after one open record whose salt it has not seen before in this session. Anything else (a tampered, replayed, reordered or unsealed frame, a second open record, a reused salt) closes the media socket; the usual media reconnect follows with a new salt. Three such closes in one session end the session.

## File chunks

When both sides list `file-aead-v1`:

- The OFFER carries placeholders: `name: "file"`, `size: 0`, `mime: ""`, `mtimeMs: 0`, `purpose: "save"`, no `drop`, and the real `batchId`, `batchIndex` and `batchCount`. The receiver takes name, size, mime, mtime, purpose, drop point and SHA-256 only from the sealed `file-batch` or `file-offer`, which already carry them ([file transfer](file-transfer.md#authorization)).
- The file is cut into chunks of 65,488 bytes; the last one is padded with zeros to full size, and a file has at least one chunk. DATA `seq` n carries AES-256-GCM of chunk n with the counter n and the 16-byte BPF1 header as associated data. Chunk 0 is preceded by the salt. Every DATA payload stays within the relay's 64 KiB limit.
- DONE carries 32 zero bytes. ACK counts DATA payload bytes as sent on the wire, so it does not reveal the exact size.
- The receiver refuses a reused salt, a chunk that does not open, a missing or extra chunk, and a content hash that differs from the sealed one; the transfer fails with `hash-mismatch`.

## Rollout

1. Shared Rust code in `bp-device-key` and the vectors in [`relay-e2ee-contract.json`](../../fixtures/relay-e2ee-contract.json).
2. Host and Windows app, then the browser viewer, then Android, then files. A cap is announced only when the host and that viewer both handle it.
3. Unsealed relay media is dropped altogether only in a final, separate change.

## Limits

- The browser viewer loads its code from the relay. A hostile relay operator can serve code that leaks the keys, so this protects a browser viewer only from a relay that serves the real code. The Windows and Android apps carry their own code and are protected.
- Sizes and timing stay visible (above). Opus at a variable bit rate leaks speech patterns through packet sizes; the host can switch to a constant bit rate on sealed WSS sessions.
- A relay can still drop, delay or cut off traffic.
