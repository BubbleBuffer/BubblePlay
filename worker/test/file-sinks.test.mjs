import test from "node:test";
import assert from "node:assert/strict";
import { chooseDownloadTarget } from "../public/file-sinks.js";

// Chrome silently drops the eleventh save a page starts within a second, so a long download must be spaced out.
test("no more than ten saves start within a second, and none is left out", async t => {
  // The cleanup a minute after each save must not keep the test alive.
  const start = globalThis.setTimeout;
  t.mock.method(globalThis, "setTimeout", (run, ms) => { const timer = start(run, ms); if (ms > 10_000) timer.unref(); return timer; });
  const saves = [];
  globalThis.document = {
    body: { append() {} },
    createElement: () => ({ click() { saves.push({ name: this.download, at: performance.now() }); }, remove() {} }),
  };
  try {
    const items = Array.from({ length: 12 }, (_, index) => ({ name: `f${index}`, size: 1 }));
    const sinkFor = await chooseDownloadTarget(items);
    for (const item of items) await (await sinkFor(item)).close();
    assert.deepEqual(saves.map(save => save.name), items.map(item => item.name));
    for (let index = 10; index < saves.length; index += 1) assert.ok(saves[index].at - saves[index - 10].at > 1_000);
  } finally { delete globalThis.document; }
});
