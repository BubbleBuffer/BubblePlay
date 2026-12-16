// Download sinks (browser only): where a download's bytes go. A sink keeps them out of reach until
// close(): the File System Access writable is a temporary file that only close() commits, and the
// blob sink hands nothing to the user before close().
import { FT_BLOB_DOWNLOAD_MAX_BYTES } from "./file-transfer.js";

const MAX_NAME_TRIES = 1000;
const REVOKE_AFTER_MS = 60_000;

/** True when the File System Access API can save straight to disk. */
export function canSaveToDisk() {
  return typeof globalThis.showSaveFilePicker === "function" && typeof globalThis.showDirectoryPicker === "function";
}

/**
 * Choose where downloads go, inside the click handler (pickers need a user
 * gesture). Returns `sinkFor(item)` for FileTransferClient.download, or null
 * when the user dismissed the picker.
 */
export async function chooseDownloadTarget(items) {
  if (canSaveToDisk()) {
    try {
      if (items.length === 1) {
        const handle = await globalThis.showSaveFilePicker({ suggestedName: items[0].name });
        return async () => fsaSink(handle);
      }
      const directory = await globalThis.showDirectoryPicker({ mode: "readwrite", id: "bubbleplay-downloads" });
      return async item => fsaSink(await directory.getFileHandle(await freeName(directory, item.name), { create: true }));
    } catch (error) {
      if (error?.name === "AbortError") return null;
      throw error;
    }
  }
  return async item => {
    if (item.size > FT_BLOB_DOWNLOAD_MAX_BYTES) throw Object.assign(new Error(), { code: "blob-too-large" });
    return blobSink(item.name);
  };
}

async function fsaSink(handle) {
  const writable = await handle.createWritable();
  return {
    write: bytes => writable.write(bytes),
    close: () => writable.close(),
    // Discards the temporary file; nothing partial is left behind.
    abort: () => writable.abort(),
  };
}

async function freeName(directory, name) {
  const dot = name.lastIndexOf(".");
  const stem = dot > 0 ? name.slice(0, dot) : name;
  const extension = dot > 0 ? name.slice(dot) : "";
  for (let n = 0; n < MAX_NAME_TRIES; n += 1) {
    const candidate = n === 0 ? name : `${stem} (${n})${extension}`;
    try { await directory.getFileHandle(candidate); } catch { return candidate; }
  }
  return name;
}

function blobSink(name) {
  let parts = [];
  return {
    write: async bytes => { parts.push(bytes); },
    close: async () => {
      const url = URL.createObjectURL(new Blob(parts));
      parts = [];
      const link = document.createElement("a");
      link.href = url;
      link.download = name;
      link.rel = "noopener";
      document.body.append(link);
      link.click();
      link.remove();
      setTimeout(() => URL.revokeObjectURL(url), REVOKE_AFTER_MS);
    },
    abort: async () => { parts = []; },
  };
}
