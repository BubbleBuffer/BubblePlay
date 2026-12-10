import { test } from "node:test";
import assert from "node:assert/strict";
import { createLastFrame } from "../public/last-frame.js";

function harness() {
  const mounted = new Set();
  const lastFrame = createLastFrame({
    createCanvas: () => ({ getContext: () => ({ drawImage() {} }) }),
    mount: layer => mounted.add(layer),
    unmount: layer => mounted.delete(layer),
  });
  return { lastFrame, mounted };
}
const surface = { width: 1920, height: 1080 };

test("the picture stays until the rebuilt path presents, a second teardown does not blank it", () => {
  const { lastFrame, mounted } = harness();
  lastFrame.notePresented();
  assert.equal(lastFrame.keep(surface), true);
  assert.equal(mounted.size, 1);
  const [kept] = mounted;
  assert.equal(kept.width, 1920);
  // The new path is torn down again before it showed anything: its surface is blank.
  assert.equal(lastFrame.keep({ width: 1280, height: 720 }), false);
  assert.deepEqual([...mounted], [kept]);
  lastFrame.notePresented();
  assert.equal(mounted.size, 0);
});

test("a deliberate end drops the picture, and nothing is kept before a frame was shown", () => {
  const { lastFrame, mounted } = harness();
  assert.equal(lastFrame.keep(surface), false);
  lastFrame.notePresented();
  lastFrame.keep(surface);
  lastFrame.drop();
  assert.equal(mounted.size, 0);
  assert.equal(lastFrame.keep(surface), false);
});

test("a video surface is read by its intrinsic size", () => {
  const { lastFrame, mounted } = harness();
  lastFrame.notePresented();
  assert.equal(lastFrame.keep({ videoWidth: 640, videoHeight: 360, width: 0, height: 0 }), true);
  assert.equal([...mounted][0].height, 360);
});
