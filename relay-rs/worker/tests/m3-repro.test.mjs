// TEMPORARY repro of the m3 approval-after-hold flake. Not for merge.
import { after, before, test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { startNtfy, startRelay } from './m3-support.mjs';
import { decide, expectDropped, freshClientIp, heldNavigation, reportRelayLog } from './m3-browser.mjs';

let relay; let ntfy; let persistDir;
before(async () => {
  persistDir = mkdtempSync(path.join(tmpdir(), 'bp-relay-repro-'));
  ntfy = await startNtfy();
  relay = await startRelay({ persistDir, ntfy, gateHoldMs: 4_000 });
  reportRelayLog(() => relay?.log() ?? '');
});
after(async () => {
  if (relay) await relay.stop();
  if (ntfy) await ntfy.stop();
  rmSync(persistDir, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
});

async function one() {
  const ip = freshClientIp();
  const before = ntfy.count();
  const first = heldNavigation(relay.port, { path: '/', ip });
  first.catch(() => {});
  const prefix = `${ip.split('.').slice(0, 3).join('.')}.0/24`;
  const publish = await ntfy.waitFor(before, (p) => p.body?.message === `Browser navigation awaiting approval from client prefix ${prefix}`);
  await expectDropped(first);
  const approve = publish.body.actions[0].headers.Authorization.replace(/^Bearer /, '');
  await decide(relay.port, approve, 'approve', ip);
}

for (let round = 0; round < 14; round += 1) {
  test(`m3 repro round ${round}`, { timeout: 120_000 }, async () => {
    const results = await Promise.allSettled(Array.from({ length: round < 6 ? 1 : 12 }, one));
    const failed = results.filter((r) => r.status === 'rejected').map((r) => String(r.reason.message));
    assert.deepEqual(failed, []);
  });
}
