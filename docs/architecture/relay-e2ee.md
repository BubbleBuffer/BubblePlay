# Relay end-to-end encryption

This design seals picture, sound and file bytes that travel through the relay end to end, with AES-256-GCM under keys only the host and the viewer hold. The relay keeps the few header bytes it needs to route, pace and validate, and cannot read or change anything else. The host and all apps announce support for it (see [Rollout](#rollout)). With a version from before that on either side, these bytes still pass the relay readable.

The control channel (`ctl` on `/ws`) is already sealed ([device keys](device-keys.md#phase-2-relay-protocol)); this page reuses its handshake, key schedule and nonce layout for the media and file sockets. WebRTC media is unchanged: DTLS-SRTP already encrypts it end to end.

## What the relay sees

| Socket | Message | Not sealed (an older version on one side) | Sealed | Why it stays clear |
| --- | --- | --- | --- | --- |
| `/ws`, `/host-ws` | hello, register, `auth-*`, `pair-*`, `admit`, ping, `bye` | clear | clear | routing, pairing and the handshake itself |
| `/ws`, `/host-ws` | `ctl`: input, clipboard, cursor, monitor previews and list, window list, file announcements, offers and results, logs, feedback, approval, media start | sealed | sealed | |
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
- A side that lacks a cap (an installed alpha.2 host, for example) gets unsealed frames.
- Caps are fixed for the session by the first `ctl` `caps` message in each direction. A later `caps` message cannot lower or raise them.
- Sealed or not is a property of each channel, set once from the caps when the session's caps are known and handed to the code that reads and writes that socket. There is no per-frame cap check that a code path could skip: a sealed channel's reader only has an opener, and its writer only a sealer.
- The stream stats panel of every viewer (Windows app, browser, Android) has one row, **Encryption**: "End to end" on WebRTC or when every relay channel in use is sealed, otherwise "Relay can read". No banner and no helper text.

### Start order

- The host sends no media and no file bytes before it has the viewer's `caps`, and a viewer accepts no media or file bytes before it has the host's `caps`. Media starts only after the viewer's sealed `media-control` start, which follows its `caps` in the ordered `ctl` stream; file bytes only after a sealed `file-batch` or `file-request`. So no unsealed frame can slip in at the start of a session meant to be sealed.
- The alpha.2 host already keeps this order: its first `ctl` message is its `caps` (without the new caps), and it starts media only on the viewer's `media-control` start.

## Keys

- Root keys per session, channel and direction: `K = HKDF-SHA256(ikm = X25519 shared secret, salt = H, info = "bubbleplay-e2e-v1 <video|audio|file> <pc-to-viewer|viewer-to-pc>")`, 32 bytes. H is the handshake transcript hash, so every session has its own keys.
- Each stream gets a fresh key from a 32-byte random salt chosen by the sender:
  - media socket: `HKDF(ikm = K, salt, info = "bubbleplay-e2e-v1 media-stream")`, one salt per media socket for both video and audio;
  - file transfer: `HKDF(ikm = K, salt, info = "bubbleplay-e2e-v1 file-stream <batchId> <index>")`, one salt per transfer, so a key belongs to one announced file (`batchId` and file index of a `file-batch`; for downloads the offer id and item id).
- Nonce: 4 zero bytes, then the record counter as u64 big-endian, as in `ctl`. Each stream key starts at counter 0. Reconnects, new media sockets, stream generations, encoder restarts, retries and parallel files all start a new stream with a new salt, so a nonce never repeats under a key.
- The media open record is authenticated with its own key: `HKDF(ikm = the pc-to-viewer video root K, salt = empty, info = "bubbleplay-e2e-v1 media-open")`, 32 bytes. It only ever authenticates open records, never media.
- The browser keeps every key as a non-extractable `CryptoKey`.
- Each receiver keeps the set of salts it has seen for as long as the handshake's keys live: across every media and file socket of the session, in both directions. A salt seen before is refused.

## Media records

Every binary message on the media socket starts with a 16-byte clear prefix: `BPE1`, type u8, three zero bytes, counter u64 BE. The relay reads none of it; it forwards host binary messages longer than 28 bytes.

- Type 0, open: prefix with counter 0, the 32-byte salt, then a 32-byte tag, 80 bytes in all. The tag is `HMAC-SHA256(key = open key, message = prefix || salt)`. It is the first binary message on the socket and appears once.
- Type 1 video and type 2 audio: prefix, then AES-256-GCM over the whole BPV4 or BPA1 message, with the prefix as associated data. Video and audio have their own keys and counters.
- The host seals right before the socket write, after any queue that may drop frames, so counters have no gaps. The relay never drops a forwarded media frame: the native server closes a slow peer, and the Cloudflare adapter never drops or closes one for backpressure.
- The BPV4 payload limit shrinks by 32 bytes, so a sealed frame still fits the relay's 8 MiB + 28 limit.

The viewer checks an open record's length and tag, in constant time, before it looks at the salt. A bad tag or a wrong length (a 48-byte record, for example) is refusal `e2ee-open`, like every other refusal below; a valid tag with a salt seen before is `e2ee-salt`. The viewer accepts a media record only when it is the exact next counter of its type, opens under the socket's key, and comes after one valid open record whose salt it has not seen before in this session. A sealed video or audio record (`BPE1`, type 1 or 2) that arrives on a new media socket before its open record is dropped silently and is not a refusal: without the salt it cannot be accepted, and it is a leftover of the host's previous socket. The first such record starts a 5-second timer; if no valid open record has arrived when it fires, the socket closes as refusal `e2ee-open`. These leftovers never count as media liveness: they do not feed the media watchdog or the stream stats. Anything else (a tampered, replayed, reordered or unsealed frame, a second open record, a reused salt) closes the media socket; the usual media reconnect follows with a new salt. Three such closes in one session end the session (the count spans automatic reconnects and resets only when the user starts a new connection): the user sees one plain error, and the log names the check that failed (`e2ee-open`, `e2ee-counter`, `e2ee-salt`, `e2ee-plain`), never content.

## File chunks

When both sides list `file-aead-v1`:

- The OFFER carries placeholders: `name: "file"`, `size: 0`, `mime: ""`, `mtimeMs: 0`, `purpose: "save"`, no `drop`, and the real `batchId`, `batchIndex` and `batchCount`. The receiver takes name, size, mime, mtime, purpose, drop point and SHA-256 only from the sealed `file-batch` or `file-offer`, which already carry them ([file transfer](file-transfer.md#authorization)).
- The file is cut into chunks of 65,488 bytes; the last one is padded with zeros to full size, and a file has at least one chunk. DATA `seq` n carries AES-256-GCM of chunk n with the counter n and the 16-byte BPF1 header as associated data. Chunk 0 is preceded by the salt. Every DATA payload stays within the relay's 64 KiB limit.
- DONE carries 32 zero bytes. ACK counts DATA payload bytes as sent on the wire, so it does not reveal the exact size.
- The receiver refuses a reused salt, a chunk that does not open, a missing or extra chunk, and a content hash that differs from the sealed one; the transfer fails with `hash-mismatch`.
- **Sealed result.** When both sides list `file-aead-v1`, the receiver sends the sender a sealed `ctl` message after its final check of each transfer, in both directions: `{"type":"file-result","protocol":3,"batchId":id128,"index":u32,"ok":bool,"error"?:<the RESULT error codes>}`. Uploads use the batch id and `batchIndex`; downloads use the offer id and item id: the same pair as the file stream key's info. The receiver sends it before the clear RESULT. The sender counts a transfer as succeeded only on a matching sealed `file-result` with `ok: true`. A clear RESULT can only end a transfer as failed: RESULT `ok: false` and CANCEL fail it, and RESULT `ok: true` is only a hint. If no sealed result has arrived 30 seconds after the clear RESULT `ok: true` (or after the socket closes after DONE), the transfer ends as "Not confirmed", shown with exactly that text in every client, never as success, and logged as `e2ee-result`. A sealed `ok: false` fails the transfer with its error. A batch succeeds only when every file has a sealed `ok: true`. An unmatched or duplicate `file-result` is ignored (debug log).
- A cut-off file never counts as complete: a DONE before the last chunk, or a socket that closes before DONE, fails the transfer, and the receiver writes to a temporary name and deletes it, so nothing partial is left under the final name.

## Cost

Measured added cost per frame or packet (sealing or opening):

| Platform | Audio | 50-100 KiB delta | 400 KiB keyframe | 1 MiB keyframe | Budget |
| --- | --- | --- | --- | --- | --- |
| Rust, CI runners with AES-NI | 0.4 µs | 43-88 µs | 0.34 ms | 0.88 ms | under 1 ms |
| Chromium WebCrypto, paced 1080p30/60, arrival to opened | p95 0.3-0.6 ms | p95 0.3-0.6 ms | up to 1.1 ms | | p95 under 2 ms |
| Android JCA, low-end TV under load | 0.12 ms | 0.7-1.2 ms (p95 1.2-2.1) | 3.6 ms | 8.6 ms | delta p95 under 3 ms; keyframes under 10 ms, off the UI thread, no stall |

Benchmarks: `crates/bp-device-key/examples/media_seal_bench.rs` and `tools/e2ee-bench/`.

## Rollout

1. Shared Rust code in `bp-device-key` and the vectors in [`relay-e2ee-contract.json`](../../fixtures/relay-e2ee-contract.json).
2. Host and Windows app, then the browser viewer, then Android, then files. A cap is announced only when the host and that viewer both handle it. All four announce both caps (`ANNOUNCE_MEDIA_AEAD`, `ANNOUNCE_FILE_AEAD` in the host, the Windows app, `dk-session.js` and `SessionWire.kt`); a side without the cap still works unsealed.
3. Unsealed relay media is dropped altogether only in a final, separate change.

## Limits

- The browser viewer loads its code from the relay. A hostile relay operator can serve code that leaks the keys, so this protects a browser viewer only from a relay that serves the real code. The Windows and Android apps carry their own code and are protected.
- Sizes and timing stay visible (above). Opus at a variable bit rate leaks speech patterns through packet sizes, so on sealed WSS sessions the host encodes at a constant bit rate, at the average rate of the variable one; nothing else about sound changes.
- A relay can still drop, delay or cut off traffic.
- The messages the relay validates stay clear and are not authenticated end to end: the file socket's ACCEPT, ACK, CANCEL and RESULT, and the viewer's media acks, keyframe requests and pings. A relay can forge them: it can report a finished upload as successful, cancel a transfer, or ask for extra keyframes. It cannot read or change file or media content.
- The media open record is authenticated (its tag), so a relay cannot inject a false one. It can still replay or drop one: a replayed open record fails as a reused salt, and either way the effect is the same as cutting the traffic off.
- A stream has no authenticated end-of-stream marker: a relay can end a media socket or a file's DATA early and the receiver cannot tell it from a normal close, except that a file never counts as complete without its last chunk and a sealed `file-result`.
- Viewer keyframe requests are clear, so a relay can send extra ones; the host merges keyframe requests that come within 200 ms of the last keyframe it forced into one, forced when the 200 ms end (delayed, never dropped); the viewers wait 250 ms between their own requests, so normal recovery never meets it.
