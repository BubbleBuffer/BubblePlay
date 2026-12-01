// Gate and relay budgets on the local workerd relay: the shared auth-failure budget, the
// pre-auth frame limit, the ntfy publish budget and the navigation fetch-metadata check. Each
// case name carries the `m3 ` prefix.
import { after, before, test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import {
  ADMIN,
  CASE_TIMEOUT_MS,
  RESTART_TIMEOUT_MS,
  httpRequest,
  identity,
  openOk,
  sleep,
  startNtfy,
  startRelay,
} from './m3-support.mjs';
import { freshClientIp } from './m3-browser.mjs';

let relay = null;
let ntfy = null;
let persistDir = '';

before(async () => {
  persistDir = mkdtempSync(path.join(tmpdir(), 'bp-relay-m3-budgets-'));
  ntfy = await startNtfy();
  relay = await startRelay({ persistDir, ntfy });
});

after(async () => {
  if (relay) await relay.stop();
  if (ntfy) await ntfy.stop();
  if (persistDir) rmSync(persistDir, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
});

// Runs `fn` on its own instance and persist directory, so the shared one is untouched.
async function withRelay(dir, fn, options = {}) {
  const instance = await startRelay({ persistDir: dir, ...options });
  try {
    return await fn(instance);
  } finally {
    await instance.stop();
  }
}

test('m3 health and admin bearer failures share one prefix budget and never block a correct bearer', { timeout: CASE_TIMEOUT_MS }, async () => {
  const ip = freshClientIp();
  const targets = ['/healthz', '/__gate/manage/pcs', '/healthz', '/__gate/manage/pcs', '/healthz'];
  for (const target of targets) {
    assert.equal((await httpRequest(relay.port, {
      path: target, ip, headers: { Authorization: 'Bearer wrong' },
    })).status, 404);
  }
  for (const target of ['/healthz', '/__gate/manage/pcs']) {
    assert.equal((await httpRequest(relay.port, {
      path: target, ip, headers: { Authorization: `Bearer ${ADMIN}` },
    })).status, 200, 'a correct credential passes whatever the failure count');
  }
  const other = await httpRequest(relay.port, {
    path: '/healthz', ip: freshClientIp(), headers: { Authorization: `Bearer ${ADMIN}` },
  });
  assert.equal(other.status, 200, 'an independent prefix is unaffected');
});

test('m3 unauthenticated frames over 64 KiB close before hello processing', { timeout: CASE_TIMEOUT_MS }, async () => {
  for (const kind of ['text', 'binary']) {
    const socket = await openOk(relay.port, `/ws?pc=${identity(111).id}`);
    if (kind === 'text') socket.sendRawText('x'.repeat(64 * 1024 + 1));
    else socket.sendBinary(Buffer.alloc(64 * 1024 + 1));
    assert.deepEqual(await socket.expectClose(10_000), { code: 1009, reason: 'message too large' });
    socket.close();
  }
});

test('m3 the ntfy publish budget limits prompts across client prefixes', { timeout: RESTART_TIMEOUT_MS }, async () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'bp-relay-m3-ntfy-budget-'));
  try {
    await withRelay(dir, async (instance) => {
      const before = ntfy.count();
      for (let prompt = 0; prompt < 2; prompt += 1) {
        const ip = freshClientIp();
        const response = await httpRequest(instance.port, {
          path: '/', ip, headers: { 'Sec-Fetch-Dest': 'document', 'Sec-Fetch-Mode': 'navigate' },
        });
        assert.equal(response.status, 302);
        assert.ok(response.headers['set-cookie'].some((value) => value.startsWith('__Host-bp_wait=')));
        const prefix = `${ip.split('.').slice(0, 3).join('.')}.0/24`;
        await ntfy.waitFor(before, (publish) => publish.body?.message?.includes(prefix));
      }
      const rejected = await httpRequest(instance.port, {
        path: '/', ip: freshClientIp(), headers: { 'Sec-Fetch-Dest': 'document', 'Sec-Fetch-Mode': 'navigate' },
      });
      assert.equal(rejected.status, 403);
      assert.equal(rejected.headers['set-cookie'], undefined);
      assert.equal(ntfy.count() - before, 2);
    }, { ntfy, vars: { NTFY_PUBLISH_LIMIT: 2 } });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('m3 configured ntfy tokens are redacted from structured relay logs', { timeout: RESTART_TIMEOUT_MS }, async () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'bp-relay-m3-ntfy-redaction-'));
  try {
    // Use a literal that a normal refusal log contains, to exercise the registration net
    // through the production config loader and console sink without logging peer messages.
    await withRelay(dir, async (instance) => {
      const socket = await openOk(instance.port, `/ws?pc=${identity(117).id}`);
      socket.sendRawText('{');
      await socket.expectClose(10_000);
      socket.close();
      let lines = [];
      const deadline = Date.now() + 10_000;
      while (Date.now() < deadline) {
        lines = instance.log().split('\n').filter((line) => line.includes('"class":"hello.malformed"'));
        if (lines.length) break;
        await sleep(50);
      }
      assert.ok(lines.length, 'a production refusal reached the structured console sink');
      for (const line of lines) {
        assert.ok(!line.includes('invalid hello'), 'the configured ntfy token never leaves the logger');
        assert.ok(line.includes('[redacted]'));
      }
    }, { ntfy, vars: { NTFY_TOKEN: 'invalid hello' } });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('m3 only navigate mode and document destination can open an approval', { timeout: CASE_TIMEOUT_MS }, async () => {
  const before = ntfy.count();
  for (const headers of [
    { 'Sec-Fetch-Dest': 'document' },
    { 'Sec-Fetch-Dest': 'document', 'Sec-Fetch-Mode': 'cors' },
    { 'Sec-Fetch-Dest': 'empty', 'Sec-Fetch-Mode': 'navigate' },
  ]) {
    const response = await httpRequest(relay.port, { path: '/', ip: freshClientIp(), headers });
    assert.equal(response.status, 403);
    assert.equal(response.headers['set-cookie'], undefined);
  }
  assert.equal(ntfy.count(), before);
});
