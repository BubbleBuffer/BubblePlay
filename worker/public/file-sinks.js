// Download sinks (browser only): where a download's bytes go. A sink keeps them out of reach until
// close(): the File System Access writable is a temporary file that only close() commits, and the
// blob sink hands nothing to the user before close().
import { FT_BLOB_DOWNLOAD_MAX_BYTES } from "./file-transfer.js";

const MAX_NAME_TRIES = 1000;
const REVOKE_AFTER_MS = 60_000;
const PART_SUFFIX = ".bubbleplay-part";
// Chrome drops, without an error, every save a page starts after the tenth within one second.
const SAVES_PER_WINDOW = 10;
const SAVE_WINDOW_MS = 1_100;
let recentSaves = [];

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
        return async () => fsaSink(handle, { discard: () => handle.remove?.() }); // where the browser cannot remove it, the file the picker made stays empty
      }
      const directory = await globalThis.showDirectoryPicker({ mode: "readwrite", id: "bubbleplay-downloads" });
      return async item => directorySink(directory, await freeName(directory, item.name));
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

// A file in a chosen folder is written under a temporary name and only renamed to its final name once the
// download verified, so a failed or cut-off download leaves nothing under the final name. A browser that
// cannot rename gets the final name up front and the entry is removed on every failure path.
async function directorySink(directory, name) {
  const temporary = await directory.getFileHandle(`${name}${PART_SUFFIX}`, { create: true });
  if (typeof temporary.move === "function") {
    return fsaSink(temporary, { commit: () => temporary.move(directory, name), discard: () => directory.removeEntry(temporary.name) });
  }
  await directory.removeEntry(temporary.name);
  return fsaSink(await directory.getFileHandle(name, { create: true }), { discard: () => directory.removeEntry(name) });
}

async function fsaSink(handle, { commit = async () => {}, discard = async () => {} } = {}) {
  const quietly = async step => { try { await step(); } catch { /* best effort: the failure being handled is the one that counts */ } };
  let writable;
  try { writable = await handle.createWritable(); } catch (error) { await quietly(discard); throw error; }
  return {
    write: bytes => writable.write(bytes),
    // close() commits the swap file; the final name appears only here.
    close: async () => {
      try { await writable.close(); await commit(); } catch (error) { await quietly(discard); throw error; }
    },
    // Discards the swap file and whatever was created for it; nothing partial is left behind.
    abort: async () => { await quietly(() => writable.abort()); await quietly(discard); },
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

/** Waits until the browser will take another save. */
async function saveSlot() {
  for (;;) {
    const now = performance.now();
    recentSaves = recentSaves.filter(at => now - at < SAVE_WINDOW_MS);
    if (recentSaves.length < SAVES_PER_WINDOW) { recentSaves.push(now); return; }
    await new Promise(resolve => setTimeout(resolve, SAVE_WINDOW_MS - (now - recentSaves[0])));
  }
}

function blobSink(name) {
  let parts = [];
  return {
    write: async bytes => { parts.push(bytes); },
    close: async () => {
      await saveSlot();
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
