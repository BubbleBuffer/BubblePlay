import { test } from "node:test";
import assert from "node:assert/strict";
import { FileTransferClient } from "../public/file-client.js";
import { dropAnswered } from "../public/file-answered.js";

test("a drop counts as answered at the PC's first ACCEPT, or when it ends", async () => {
  const client = new FileTransferClient({ socketUrl: () => "wss://x/file-ws", WebSocketImpl: class { send() {} close() {} } });
  client.pumpUploads = () => {};
  const [accepted] = client.upload([new File(["a"], "a.txt")], "drop", { x: 1, y: 2, generation: 1, viewportRevision: 1 });
  const [ended] = client.upload([new File(["b"], "b.txt")], "drop", { x: 1, y: 2, generation: 1, viewportRevision: 1 });
  let answered = 0;
  const first = dropAnswered(client, [accepted]).then(() => answered++);
  const second = dropAnswered(client, [ended]).then(() => answered++);
  await new Promise(resolve => setTimeout(resolve, 60));
  assert.equal(answered, 0, "held while the PC has not answered");
  client.rows.find(row => row.id === accepted).accepted = true;
  await first;
  assert.equal(answered, 1);
  client.finish(client.rows.find(row => row.id === ended), "failed", "drop-not-ready");
  await second;
  assert.equal(answered, 2);
  client.reset();
});
