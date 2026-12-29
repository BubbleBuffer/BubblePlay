// File transfer v1, web client side: the `/file-ws` socket, uploads
// (browser -> PC) and offer downloads (PC -> browser). DOM-free apart from
// the optional download sinks at the bottom, so any UI can drive it.
// Intent: docs/architecture/file-transfer.md; wire: fixtures/file-transfer-contract.json.
//
// API (FileTransferClient extends EventTarget, fires "change"):
//   new FileTransferClient({ socketUrl, socketTicket, sendControl, sealing })   callbacks -> URL / optional session ticket / sealed control send / how a transfer started now is sealed (dk-session.js fileSealing; null: no session)
//   client.onBatchAck(message)              control `file-batch-ack` from the PC (see file-announce.js)
//   client.transfers                        snapshot rows (see snapshot())
//   client.offer                            { offerId, items, source } | null
//   client.setOffer(fileOfferMessage)       signaling `file-offer` (items [] withdraws)
//   client.upload(files, "save"|"paste"|"drop", dropPoint?) one batch; returns the row ids
//   client.download(items, sinkFor, offerId) sinkFor(item) -> Promise<sink>; sink = { write(bytes), close(), abort() }
//   client.cancel(id) / client.dismiss(id) / client.clearFinished()
//   client.reset(reason)                    epoch or capability gone: fail everything, drop the offer
import {
  FT, FT_IDLE_CLOSE_MS, FT_FILES_PER_MESSAGE, FT_MAX_DATA_BYTES, FT_MAX_FILE_BYTES, FT_MAX_NAME_BYTES,
  FT_ACK_EVERY_BYTES, FT_ACK_EVERY_MS, FT_WINDOW_BYTES, bytesToHex, encodeFilePacket,
  FileIncoming, FileSendWindow, Sha256, decodeFilePacket, encodeAccept, encodeAck, encodeCancel, encodeData,
  encodeDone, encodeOffer, encodeRequest, validDropPoint, validFileOffer, validFileOfferMore, validOfferMeta,
  FT_PROTOCOL, fileRequestMessage, randomId128, validBatchAck,
} from "./file-transfer.js";
import { ensureAnnounced, settleBatch } from "./file-announce.js";
import { RESULT_WAIT_MS, armResultTimer, clearResult, keepForResult, onSealedResult, sendResult } from "./file-result.js";
import { describeFileError } from "./file-errors.js";
import { FILE_CHUNK_BYTES, FileRefusal, isPlaceholderOffer, placeholderOffer, sealedWireBytes } from "./file-sealed.js";

const PING_MS = 15_000;
const HASH_BYTES = 32;
const PEER_WAIT_MS = 10_000;
const READ_BLOCK_BYTES = 1024 * 1024;
/** Keep at most this much queued in the browser's socket buffer. */
const SOCKET_BUFFER_BYTES = 2 * 1024 * 1024;
const TERMINAL = new Set(["done", "failed", "cancelled"]);
const nameEncoder = new TextEncoder();

class TransferAborted extends Error {}

export { describeFileError, FT_PROTOCOL };

export class FileTransferClient extends EventTarget {
  constructor({ socketUrl, socketTicket = () => null, sendControl = () => false, sealing = () => ({ sealed: false }), WebSocketImpl = globalThis.WebSocket, now = () => Date.now(), resultWaitMs = RESULT_WAIT_MS } = {}) {
    super();
    this.sendControl = sendControl; this.resultWaitMs = resultWaitMs;
    this.sealing = sealing;
    this.batchAcks = new Map();
    this.announcing = new Map();
    this.socketUrl = socketUrl;
    this.socketTicket = socketTicket;
    this.WebSocketImpl = WebSocketImpl;
    this.now = now;
    this.rows = [];
    this.nextRowId = 1;
    this.currentOffer = null;
    this.ws = null;
    this.socketState = "closed"; // closed | opening | waiting-peer | ready
    this.nextTransferId = 1;
    this.byTransferId = new Map();
    this.waiters = new Set();
    this.uploadRunning = this.downloadRunning = false; this.takesParts = false;
    this.idleTimer = this.pingTimer = this.ackTimer = this.peerTimer = null;
  }

  // ---- public ---------------------------------------------------------------

  get transfers() { return this.rows.map(snapshot); }
  get offer() { return this.currentOffer; }

  setOffer(message) {
    if (!validFileOffer(message)) return false;
    this.currentOffer = message.items.length ? { offerId: message.offerId, source: message.source, items: message.items.map(item => ({ ...item })) } : null;
    this.changed();
    return true;
  }

  addOffer(message) {
    const offer = this.currentOffer;
    if (!validFileOfferMore(message) || offer?.offerId !== message.offerId || message.from !== offer.items.length) return false;
    offer.items.push(...message.items.map(item => ({ ...item }))); this.changed();
    return true;
  }

  upload(files, purpose = "save", dropPoint) {
    const list = Array.from(files || []);
    if (!["save", "paste", "drop"].includes(purpose) || (purpose === "drop" && !validDropPoint(dropPoint))) return this.rejectUpload(list, purpose, "invalid-drop");
    if (list.length > FT_FILES_PER_MESSAGE && !this.takesParts) return this.rejectUpload(list, purpose, "version-mismatch");
    if (purpose === "drop" && list.reduce((sum, file) => sum + (file?.size ?? Infinity), 0) > FT_MAX_FILE_BYTES) return this.rejectUpload(list, purpose, "drop-too-large");
    const ids = [];
    const accepted = [];
    for (const file of list) {
      const row = this.addRow("upload", file?.name || "file", file?.size ?? 0, purpose);
      ids.push(row.id);
      if (!(file?.size <= FT_MAX_FILE_BYTES)) this.fail(row, "too-large");
      else { row.file = file; accepted.push(row); }
    }
    const batchId = randomId128();
    accepted.forEach((row, index) => {
      row.meta = {
        name: safeName(row.name), size: row.size, mime: (row.file.type || "").slice(0, 255),
        mtimeMs: Number.isSafeInteger(row.file.lastModified) && row.file.lastModified >= 0 ? row.file.lastModified : 0,
        purpose, batchId, batchIndex: index, batchCount: accepted.length,
        ...(purpose === "drop" ? { drop: { x: dropPoint.x, y: dropPoint.y,
          generation: dropPoint.generation, viewportRevision: dropPoint.viewportRevision } } : {}),
      };
    });
    this.changed();
    this.pumpUploads();
    return ids;
  }

  rejectUpload(files, purpose, error) {
    return Array.from(files || []).map(file => {
      const row = this.addRow("upload", file?.name || "file", file?.size ?? 0, purpose); this.fail(row, error);
      return row.id;
    });
  }

  download(items, sinkFor, offerId = this.currentOffer?.offerId) {
    const offer = this.currentOffer;
    if (offerId !== undefined && offer?.offerId !== offerId) {
      throw Object.assign(new Error(describeFileError("offer-replaced")), { code: "offer-replaced" });
    }
    if (!offer) return [];
    const ids = [];
    for (const asked of items) {
      const item = offer.items.find(candidate => candidate.id === asked.id); // sealed name, size and hash
      if (!item) continue;
      const row = this.addRow("download", item.name, item.size, "save");
      Object.assign(row, { offerId: offer.offerId, itemId: item.id, sealedSha256: item.sha256, sinkFor });
      ids.push(row.id);
    }
    this.changed();
    this.pumpDownloads();
    return ids;
  }

  cancel(id) {
    const row = this.rows.find(candidate => candidate.id === id);
    if (!row || TERMINAL.has(row.state)) return;
    const rows = row.purpose === "drop" ? this.rows.filter(candidate => candidate.meta?.batchId === row.meta?.batchId && candidate.purpose === "drop") : [row];
    for (const member of rows) {
      if (TERMINAL.has(member.state)) continue;
      if (member.transferId !== null && this.ws && this.socketState !== "closed") this.sendBinary(encodeCancel(member.transferId, "cancelled"));
      this.finish(member, "cancelled", null);
    }
  }

  dismiss(id) {
    const row = this.rows.find(candidate => candidate.id === id);
    if (row && TERMINAL.has(row.state)) { this.rows = this.rows.filter(candidate => candidate !== row); this.changed(); }
  }

  clearFinished() {
    this.rows = this.rows.filter(row => !TERMINAL.has(row.state));
    this.changed();
  }

  reset(reason = "disconnected") {
    this.currentOffer = null;
    this.announcing.clear();
    this.batchAcks.clear();
    for (const row of this.rows) if (!TERMINAL.has(row.state)) this.finish(row, "failed", reason);
    this.closeSocket();
    this.changed();
  }

  // ---- rows -------------------------------------------------------------------

  addRow(direction, name, size, purpose) {
    const row = {
      id: this.nextRowId++, direction, name, size, purpose, state: "queued", error: null,
      bytes: 0, startedAt: null, finishedAt: null, transferId: null,
      file: null, meta: null, offerId: null, itemId: null, sealedSha256: null, sinkFor: null, sink: null,
    };
    this.rows.push(row);
    return row;
  }

  fail(row, code) { this.finish(row, "failed", code); }

  finish(row, state, error) {
    if (TERMINAL.has(row.state)) return;
    row.state = state;
    row.error = error;
    row.finishedAt = this.now();
    if (row.transferId !== null) this.byTransferId.delete(row.transferId);
    if (row.sink && state !== "done") { const sink = row.sink; row.sink = null; Promise.resolve().then(() => sink.abort?.()).catch(() => { /* a sink that cannot abort has nothing left to release */ }); }
    row.file = null; clearTimeout(row.resultTimer); settleBatch(this, row, TERMINAL);
    this.wake();
    this.changed();
    this.scheduleIdleClose();
  }

  changed() { this.dispatchEvent(new Event("change")); }

  // ---- waiting ----------------------------------------------------------------

  wake() { for (const waiter of [...this.waiters]) waiter(); }

  /** Resolve once `predicate()` is true; re-checked on every socket event and every 15 ms. */
  until(row, predicate) {
    return new Promise((resolve, reject) => {
      let timer = null;
      const check = () => {
        if (row && TERMINAL.has(row.state)) { cleanup(); reject(new TransferAborted()); return; }
        let value;
        try { value = predicate(); } catch (error) { cleanup(); reject(error); return; }
        if (value) { cleanup(); resolve(value); }
      };
      const cleanup = () => { this.waiters.delete(check); clearInterval(timer); };
      this.waiters.add(check);
      timer = setInterval(check, 15);
      check();
    });
  }

  // ---- socket -----------------------------------------------------------------

  async ensureSocket(row) {
    if (this.socketState === "closed") this.openSocket();
    await this.until(row, () => {
      if (this.socketState === "closed") throw Object.assign(new Error("no-peer"), { code: this.socketError || "no-peer" });
      return this.socketState === "ready";
    });
  }

  openSocket() {
    const url = this.socketUrl?.();
    this.socketError = null;
    if (!url || !this.WebSocketImpl) { this.socketState = "closed"; this.socketError = "no-peer"; return; }
    const ws = new this.WebSocketImpl(url);
    ws.binaryType = "arraybuffer";
    this.ws = ws;
    this.socketState = "opening";
    this.nextTransferId = 1;
    ws.onopen = () => {
      if (this.ws !== ws) return;
      const ticket = this.socketTicket();
      if (!ticket) { this.socketError = "no-peer"; this.onSocketClosed(); this.wake(); return; }
      ws.send(JSON.stringify({ type: "hello", role: "file-viewer", ticket }));
    };
    ws.onmessage = event => { if (this.ws === ws) this.onMessage(event.data); };
    ws.onclose = () => { if (this.ws === ws) this.onSocketClosed(); };
    ws.onerror = () => {};
    clearInterval(this.pingTimer);
    this.pingTimer = setInterval(() => { if (this.ws === ws && ws.readyState === 1) ws.send(JSON.stringify({ type: "ping" })); }, PING_MS);
    clearTimeout(this.peerTimer);
    this.peerTimer = setTimeout(() => {
      if (this.ws === ws && this.socketState !== "ready") { this.socketError = "no-peer"; this.closeSocket(); this.wake(); }
    }, PEER_WAIT_MS);
  }

  closeSocket() {
    const ws = this.ws;
    this.ws = null;
    this.socketState = "closed";
    clearInterval(this.pingTimer);
    clearInterval(this.ackTimer);
    clearTimeout(this.peerTimer);
    clearTimeout(this.idleTimer);
    this.ackTimer = null;
    if (ws) { try { ws.close(1000, "idle"); } catch { /* already closed */ } }
  }

  onSocketClosed() {
    const wasReady = this.socketState === "ready";
    this.closeSocket();
    for (const row of this.rows) {
      if (TERMINAL.has(row.state) || keepForResult(this, row)) continue;
      // A drop cancels the active transfers (no resume in v1); queued ones wait for a new socket.
      if (row.transferId !== null || !wasReady) this.fail(row, wasReady ? "disconnected" : (this.socketError || "no-peer"));
    }
    this.wake();
    this.pumpUploads();
    this.pumpDownloads();
  }

  scheduleIdleClose() {
    clearTimeout(this.idleTimer);
    if (this.rows.some(row => !TERMINAL.has(row.state)) || !this.ws) return;
    this.idleTimer = setTimeout(() => {
      if (!this.rows.some(row => !TERMINAL.has(row.state))) this.closeSocket();
    }, FT_IDLE_CLOSE_MS);
  }

  sendBinary(bytes) {
    if (!this.ws || this.ws.readyState !== 1) return false;
    this.ws.send(bytes);
    return true;
  }

  onMessage(data) {
    if (typeof data === "string") {
      let message;
      try { message = JSON.parse(data); } catch { return; }
      if (message.type === "file-peer") {
        if (message.present === true) { this.socketState = "ready"; clearTimeout(this.peerTimer); }
        else if (this.socketState !== "ready") this.socketState = "waiting-peer";
        this.wake();
      }
      return;
    }
    const packet = decodeFilePacket(data);
    if (!packet.ok) return;
    const row = this.byTransferId.get(packet.transferId);
    if (!row) return;
    if (row.direction === "upload") this.onUploadPacket(row, packet);
    else this.onDownloadPacket(row, packet);
    this.wake();
  }

  takeTransferId() {
    const id = this.nextTransferId;
    this.nextTransferId = (this.nextTransferId + 1) >>> 0 || 1;
    return id;
  }

  // ---- uploads ----------------------------------------------------------------

  async pumpUploads() {
    if (this.uploadRunning) return;
    this.uploadRunning = true;
    try {
      for (;;) {
        const row = this.rows.find(candidate => candidate.direction === "upload" && candidate.state === "queued");
        if (!row) break;
        if (row.purpose === "drop") {
          const batch = this.rows.filter(candidate => candidate.direction === "upload" && candidate.state === "queued" && candidate.meta.batchId === row.meta.batchId);
          await this.runDropBatch(batch).catch(error => {
            for (const member of batch) {
              if (TERMINAL.has(member.state)) continue;
              if (member.transferId !== null) this.sendBinary(encodeCancel(member.transferId, "drop-cancelled"));
              this.fail(member, error?.code || "drop-cancelled");
            }
          });
        } else {
          await this.runUpload(row).catch(error => {
            if (!(error instanceof TransferAborted)) this.fail(row, error?.code || "disconnected");
          });
        }
      }
    } finally {
      this.uploadRunning = false;
      this.scheduleIdleClose();
    }
  }

  async runUpload(row) {
    await ensureAnnounced(this, row, TERMINAL, TransferAborted);
    await this.offerUpload(row);
    await this.until(row, () => row.accepted);
    await this.sendUpload(row);
    await this.completeUpload(row);
  }

  async runDropBatch(batch) {
    await ensureAnnounced(this, batch[0], TERMINAL, TransferAborted);
    // Publish the complete descriptor set before any file contents, so Windows
    // can start the virtual drag while the bounded upload is still in progress.
    for (const row of batch) await this.offerUpload(row);
    for (const row of batch) await this.until(row, () => row.accepted);
    for (const row of batch) {
      if (batch.some(member => TERMINAL.has(member.state))) throw new TransferAborted();
      await this.sendUpload(row);
    }
    for (const row of batch) await this.completeUpload(row);
  }

  /** The PC's `file-batch-ack` control message. */
  onFileResult(message) { onSealedResult(this, message); }

  onBatchAck(message) {
    if (!validBatchAck(message)) return false;
    this.batchAcks.set(message.batchId, { ok: message.ok, error: message.error ?? null });
    this.wake();
    return true;
  }

  async offerUpload(row) {
    row.state = "connecting";
    this.changed();
    await this.ensureSocket(row);
    // Sealed or not is fixed here, from the session caps, for the whole transfer.
    row.seal = this.sealing();
    if (!row.seal) throw Object.assign(new Error(), { code: "disconnected" });
    row.transferId = this.takeTransferId();
    this.byTransferId.set(row.transferId, row);
    row.window = new FileSendWindow();
    row.accepted = false;
    row.result = null;
    this.sendBinary(encodeOffer(row.transferId, row.seal.sealed ? placeholderOffer(row.meta) : row.meta));
  }

  async sendUpload(row) {
    row.state = "active";
    row.startedAt = this.now();
    this.changed();
    const sealed = row.seal.sealed;
    const sender = sealed ? await row.seal.sender(row.meta.batchId, row.meta.batchIndex) : null;
    const chunkBytes = sealed ? FILE_CHUNK_BYTES : FT_MAX_DATA_BYTES;
    const blockBytes = Math.floor(READ_BLOCK_BYTES / chunkBytes) * chunkBytes;
    const hash = new Sha256();
    let seq = 0;
    let lastChange = 0;
    let plainSent = 0;
    const sendChunk = async chunk => {
      // A sealed DATA payload is the sealed chunk (salt first on chunk 0); the window counts wire bytes.
      const payload = sealed ? await sender.seal(seq, encodeFilePacket(FT.DATA, row.transferId, seq), chunk) : chunk;
      await this.until(row, () => row.window.canSend(payload.byteLength) &&
        (this.ws?.bufferedAmount ?? 0) < SOCKET_BUFFER_BYTES);
      if (!sealed) hash.update(chunk);
      if (!this.sendBinary(encodeData(row.transferId, seq, payload))) throw Object.assign(new Error(), { code: "disconnected" });
      seq += 1;
      plainSent += chunk.byteLength;
      row.window.onSent(payload.byteLength);
    };
    for (let offset = 0; offset < row.size; offset += blockBytes) {
      const block = new Uint8Array(await row.file.slice(offset, Math.min(row.size, offset + blockBytes)).arrayBuffer());
      if (TERMINAL.has(row.state)) throw new TransferAborted();
      for (let at = 0; at < block.byteLength; at += chunkBytes) await sendChunk(block.subarray(at, Math.min(block.byteLength, at + chunkBytes)));
      const now = this.now();
      if (now - lastChange > 100) { lastChange = now; this.changed(); }
    }
    if (sealed && seq === 0) await sendChunk(new Uint8Array(0)); // a file has at least one chunk
    if (plainSent !== row.size) throw Object.assign(new Error(), { code: "size-mismatch" });
    this.sendBinary(encodeDone(row.transferId, sealed ? new Uint8Array(HASH_BYTES) : hash.finish()));
    row.state = "verifying"; if (sealed) armResultTimer(this, row); // a relay that drops the result and the close must not leave the row waiting
    this.changed();
  }

  async completeUpload(row) {
    const result = await this.until(row, () => row.result);
    if (result.ok) { row.bytes = row.size; this.finish(row, "done", null); }
    else this.fail(row, result.error || "failed");
  }

  onUploadPacket(row, packet) {
    switch (packet.type) {
      case FT.ACCEPT: row.accepted = true; break;
      case FT.ACK:
        if (!row.window?.onAck(packet.total)) { this.sendBinary(encodeCancel(row.transferId, "unexpected")); this.fail(row, "unexpected"); break; }
        row.bytes = Math.min(row.size, packet.total); // sealed: the ACK counts wire bytes, a little more than the file
        break;
      case FT.RESULT: if (row.state === "verifying") clearResult(this, row, packet.json); break;
      case FT.CANCEL: this.fail(row, packet.json.reason || "cancelled"); break;
      default: break;
    }
  }

  // ---- downloads --------------------------------------------------------------

  async pumpDownloads() {
    if (this.downloadRunning) return;
    this.downloadRunning = true;
    try {
      for (;;) {
        const row = this.rows.find(candidate => candidate.direction === "download" && candidate.state === "queued");
        if (!row) break;
        await this.runDownload(row).catch(error => {
          if (!(error instanceof TransferAborted)) this.fail(row, error?.code || "disconnected");
        });
      }
    } finally {
      this.downloadRunning = false;
      this.scheduleIdleClose();
    }
  }

  async runDownload(row) {
    row.state = "connecting";
    this.changed();
    try {
      row.sink = await row.sinkFor({ id: row.itemId, name: row.name, size: row.size });
    } catch (error) {
      throw Object.assign(new Error(), { code: error?.code || "save-failed" });
    }
    if (TERMINAL.has(row.state)) throw new TransferAborted();
    await this.ensureSocket(row);
    row.seal = this.sealing(); // fixed here for the whole transfer
    if (!row.seal) throw Object.assign(new Error(), { code: "disconnected" });
    row.sealRx = row.seal.sealed ? row.seal.receiver(row.offerId, row.itemId, row.size) : null;
    row.ackTotal = row.seal.sealed ? sealedWireBytes(row.size) : row.size;
    row.wireIn = 0;
    row.transferId = this.takeTransferId();
    this.byTransferId.set(row.transferId, row);
    row.incoming = null;
    row.hash = new Sha256();
    row.writes = Promise.resolve();
    row.written = 0;
    row.acked = 0;
    row.lastAckAt = this.now();
    row.doneHash = null;
    row.writeError = null;
    // Asked for over the sealed control channel first: the PC serves only what the viewer requested.
    if (!this.sendControl(fileRequestMessage(row.offerId, [row.itemId]))) throw Object.assign(new Error("disconnected"), { code: "disconnected" });
    this.sendBinary(encodeRequest(row.transferId, row.offerId, row.itemId));
    await this.until(row, () => row.incoming);
    row.state = "active";
    row.startedAt = this.now();
    this.startAckTimer();
    this.changed();
    await this.until(row, () => row.doneHash || row.writeError);
    await row.writes;
    if (row.writeError) throw Object.assign(new Error(), { code: "save-failed" });
    row.state = "verifying";
    this.changed();
    const verdict = row.seal.sealed ? this.sealedVerdict(row) : row.incoming.onDone(Array.from(row.doneHash), Array.from(row.hash.finish()), row.sealedSha256);
    if (verdict) {
      sendResult(this, row, false, verdict);
      this.fail(row, verdict);
      return;
    }
    const sink = row.sink;
    try { await sink.close(); } catch {
      sendResult(this, row, false, "save-failed");
      this.fail(row, "save-failed");
      return;
    }
    row.sink = null;
    sendResult(this, row, true);
    row.bytes = row.size;
    this.finish(row, "done", null);
  }

  onDownloadPacket(row, packet) {
    switch (packet.type) {
      case FT.OFFER: {
        const meta = packet.json;
        // Sealed: the OFFER holds placeholders; name, size and type come from the sealed offer item.
        const named = row.seal.sealed ? isPlaceholderOffer(meta, row.offerId) : meta?.size === row.size && meta.batchId === row.offerId;
        if (row.incoming || !validOfferMeta(meta) || !named) {
          this.sendBinary(encodeCancel(row.transferId, "unexpected"));
          this.fail(row, "unexpected");
          return;
        }
        row.incoming = new FileIncoming(row.transferId, { size: row.size });
        this.sendBinary(encodeAccept(row.transferId));
        break;
      }
      case FT.DATA: {
        if (!row.incoming || row.doneHash) return;
        if (row.wireIn - row.acked + packet.payload.byteLength > FT_WINDOW_BYTES) {
          this.sendBinary(encodeCancel(row.transferId, "window-exceeded"));
          this.fail(row, "window-exceeded");
          return;
        }
        row.wireIn += packet.payload.byteLength;
        if (row.seal.sealed) { this.openSealedChunk(row, packet); break; }
        const error = row.incoming.onData(packet.seq, packet.payload.byteLength);
        if (error) { this.sendBinary(encodeCancel(row.transferId, error)); this.fail(row, error); return; }
        const bytes = packet.payload.slice();
        row.hash.update(bytes);
        const sink = row.sink;
        row.writes = row.writes.then(async () => {
          if (row.writeError || TERMINAL.has(row.state)) return;
          try { await sink.write(bytes); } catch (writeError) { row.writeError = writeError; this.wake(); return; }
          row.written += bytes.byteLength;
          row.bytes = row.written;
          this.maybeAck(row);
        });
        break;
      }
      case FT.DONE: if (row.incoming) { if (row.seal.sealed && packet.sha256.some(byte => byte !== 0)) { this.sendBinary(encodeCancel(row.transferId, "unexpected")); this.fail(row, new FileRefusal("e2ee-plain").code); } else row.doneHash = packet.sha256; } break; // sealed DONE is 32 zero bytes
      case FT.CANCEL: this.fail(row, packet.json.reason || "cancelled"); break;
      default: break;
    }
  }

  /**
   * A sealed chunk is opened in arrival order, then written; the ACK (wire bytes) follows the write,
   * so a frame is acknowledged only after it authenticated. Anything that does not open ends the
   * transfer and discards what was written.
   */
  openSealedChunk(row, packet) {
    const payload = packet.payload.slice();
    const header = encodeFilePacket(FT.DATA, packet.transferId, packet.seq);
    const sink = row.sink;
    row.writes = row.writes.then(async () => {
      if (row.writeError || TERMINAL.has(row.state)) return;
      let bytes;
      try {
        bytes = await row.sealRx.open(packet.seq, header, payload);
        const error = row.incoming.onData(packet.seq, bytes.byteLength);
        if (error) throw Object.assign(new Error(error), { code: error });
      } catch (error) {
        this.sendBinary(encodeCancel(row.transferId, "unexpected"));
        this.fail(row, error?.code || "e2ee-refused");
        return;
      }
      row.hash.update(bytes);
      try { await sink.write(bytes); } catch (writeError) { row.writeError = writeError; this.wake(); return; }
      row.written += payload.byteLength;
      row.bytes = row.incoming.received;
      this.maybeAck(row);
    });
  }

  /** Sealed transfers have no DONE hash: every chunk must have opened, the size must match, and the bytes must match the sealed hash. */
  sealedVerdict(row) {
    if (!row.sealRx.complete || row.incoming.received !== row.size) return "size-mismatch";
    return bytesToHex(row.hash.finish()) === row.sealedSha256 ? null : "hash-mismatch";
  }

  /** ACK what is written (not just received), so a slow disk slows the PC. */
  maybeAck(row, force = false) {
    if (TERMINAL.has(row.state) || row.written === row.acked) return;
    const now = this.now();
    if (force || row.written - row.acked >= FT_ACK_EVERY_BYTES || now - row.lastAckAt >= FT_ACK_EVERY_MS || row.written === row.ackTotal) {
      row.acked = row.written;
      row.lastAckAt = now;
      this.sendBinary(encodeAck(row.transferId, row.written));
      if (now - (row.lastChangeAt || 0) > 100) { row.lastChangeAt = now; this.changed(); }
    }
  }

  startAckTimer() {
    if (this.ackTimer) return;
    this.ackTimer = setInterval(() => {
      const active = this.rows.filter(row => row.direction === "download" && row.state === "active");
      if (!active.length) { clearInterval(this.ackTimer); this.ackTimer = null; return; }
      for (const row of active) this.maybeAck(row);
    }, 50);
  }
}

function snapshot(row) {
  return {
    id: row.id, direction: row.direction, name: row.name, size: row.size, purpose: row.purpose,
    state: row.state, error: row.error, bytes: row.bytes, startedAt: row.startedAt, finishedAt: row.finishedAt,
  };
}

/** Names go to the PC as-is (the PC sanitises them); only enforce the byte limit. */
function safeName(name) {
  let out = String(name || "file") || "file";
  while (nameEncoder.encode(out).byteLength > FT_MAX_NAME_BYTES) out = out.slice(0, -1);
  return out || "file";
}
export { canSaveToDisk, chooseDownloadTarget } from "./file-sinks.js";
