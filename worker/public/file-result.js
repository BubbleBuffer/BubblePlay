// The sealed file result (docs/architecture/file-transfer.md, "file-result"): when files are sealed, the receiver
// tells the sender the outcome of its final check on the sealed control channel, before the clear RESULT. A sender
// counts success only on a matching sealed ok; a clear RESULT can only fail a transfer, and a clear ok without a
// sealed one within RESULT_WAIT_MS ends as "Not confirmed" (logged as e2ee-result).
import { encodeResult, validId128, FT_PROTOCOL } from "./file-transfer.js";

export const RESULT_WAIT_MS = 30_000;
const MAX_ERROR_CHARS = 256;
const MAX_UINT32 = 0xffff_ffff;

const log = (level, event, detail) => { try { globalThis.BPLog?.log(level, "file-result", event, detail); } catch { /* logging never breaks a transfer */ } };

export function fileResultMessage(batchId, index, ok, error) {
  return { type: "file-result", protocol: FT_PROTOCOL, batchId, index, ok, ...(error ? { error } : {}) };
}

function validFileResult(m) {
  return m?.type === "file-result" && m.protocol === FT_PROTOCOL && validId128(m.batchId) && Number.isInteger(m.index) && m.index >= 0 && m.index <= MAX_UINT32 &&
    typeof m.ok === "boolean" && (m.error === undefined || (typeof m.error === "string" && m.error.length <= MAX_ERROR_CHARS));
}

/** Receiver: the sealed result (sealed transfers only), then the clear RESULT. */
export function sendResult(client, row, ok, error) {
  if (row.seal?.sealed) client.sendControl(fileResultMessage(row.offerId, row.itemId, ok, error));
  client.sendBinary(encodeResult(row.transferId, ok, error));
}

/** Sender: no sealed result 30 seconds after the clear ok (or the socket's close after DONE) is "Not confirmed". */
function armResultTimer(client, row) {
  if (row.resultTimer || row.result) return;
  row.resultTimer = setTimeout(() => {
    if (row.result) return;
    log("warn", "file not confirmed", { check: "e2ee-result" });
    row.result = { ok: false, error: "not-confirmed" };
    client.wake();
  }, client.resultWaitMs);
}

/** Sender: the clear RESULT of an upload that sent DONE. Sealed, it can fail the transfer; ok is only a hint. */
export function clearResult(client, row, json) {
  if (!row.seal?.sealed) row.result = { ok: json.ok, error: json.error ?? null };
  else if (!json.ok) row.result = { ok: false, error: json.error ?? null };
  else row.result = { ok: true, error: null };
}

/** Sender: a socket that closed after DONE of a sealed upload keeps the row, waiting for the sealed result. */
export function keepForResult(client, row) {
  if (row.direction !== "upload" || !row.seal?.sealed || row.state !== "verifying" || row.result) return false;
  armResultTimer(client, row);
  return true;
}

/** Sender: the sealed `file-result` from the PC. An unmatched, duplicate or early one is ignored. */
export function onSealedResult(client, message) {
  const row = validFileResult(message) && client.rows.find(other => other.direction === "upload" && other.seal?.sealed && other.state === "verifying" &&
    other.meta?.batchId === message.batchId && other.meta.batchIndex === message.index);
  if (!row || row.sealedSeen) { log("debug", "file-result ignored", {}); return; }
  row.sealedSeen = true;
  row.result = message.ok ? { ok: true, error: null } : { ok: false, error: message.error ?? "failed" };
  client.wake();
}
