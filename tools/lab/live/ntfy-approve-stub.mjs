// Test double for the ntfy server behind the relay's site gate: auto-approves every navigation.
// The relay POSTs a JSON body whose actions[0] is the Approve action (an http action with url,
// Authorization header and body). The stub answers 200 and then performs that action, which is
// exactly what a person tapping "Approve" in ntfy does. The relay's gate code is not changed.
// Usage: node ntfy-approve-stub.mjs <port> [relayBase]   (relayBase rewrites the action URL's origin)
import { createServer } from "node:http";

const port = Number(process.argv[2] || 19999);
const relayBase = process.argv[3] || "";

createServer((req, res) => {
  const chunks = [];
  req.on("data", c => chunks.push(c));
  req.on("end", () => {
    res.writeHead(200, { "content-type": "application/json" });
    res.end("{}");
    let msg;
    try { msg = JSON.parse(Buffer.concat(chunks).toString("utf8")); } catch { return; }
    const approve = msg?.actions?.[0];
    if (!approve?.url) return;
    const url = relayBase ? relayBase + new URL(approve.url).pathname : approve.url;
    fetch(url, { method: approve.method || "POST", headers: approve.headers || {}, body: approve.body })
      .then(r => console.log(`approved navigation: ${r.status}`))
      .catch(e => console.log(`approve failed: ${e.message}`));
  });
}).listen(port, "127.0.0.1", () => console.log(`ntfy approve stub on 127.0.0.1:${port}`));
