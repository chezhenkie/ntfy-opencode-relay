// End-to-end scenarios for the mock sleeper stack.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { readFileSync, unlinkSync, writeFileSync } from 'node:fs';
import http from 'node:http';
import { join } from 'node:path';
import {
  BRIDGE_FILE,
  CONTROL_TOPIC,
  HERE,
  OPENCODE_FILE,
  STATE_DIR,
  TOKEN_FILE,
  ensureState,
  sha256,
} from './common.mjs';

const results = [];

function request(host, port, method, path, { headers = {}, body, timeout = 15000 } = {}) {
  return new Promise((resolvePromise, reject) => {
    const req = http.request({ hostname: host, port, method, path, headers }, (res) => {
      const chunks = [];
      res.on('data', (chunk) => chunks.push(chunk));
      res.on('end', () => {
        const buffer = Buffer.concat(chunks);
        let parsed = null;
        try { parsed = JSON.parse(buffer.toString('utf8')); } catch { /* not json */ }
        resolvePromise({ status: res.statusCode, headers: res.headers, body: buffer, json: parsed });
      });
    });
    req.setTimeout(timeout, () => req.destroy(new Error(`timeout ${method} ${path}`)));
    req.on('error', reject);
    req.end(body);
  });
}

async function waitFor(check, timeoutMs, stepMs = 50) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const value = await check();
    if (value) return value;
    await new Promise((resolvePromise) => setTimeout(resolvePromise, stepMs));
  }
  throw new Error('timeout');
}

function health(base) {
  return request('::1', base, 'GET', '/v1/health', { timeout: 1500 });
}

function publish(base, token, topic, body) {
  const buffer = Buffer.isBuffer(body) ? body : Buffer.from(body ?? '');
  return request('::1', base, 'POST', topic ? `/${topic}` : '/', {
    headers: {
      authorization: `Bearer ${token}`,
      'content-type': Buffer.isBuffer(body) ? 'application/octet-stream' : 'text/plain',
    },
    body: buffer,
  });
}

function control(base, token, command) {
  return request('::1', base, 'POST', `/${CONTROL_TOPIC}`, {
    headers: { authorization: `Bearer ${token}`, 'content-type': 'text/plain' },
    body: Buffer.from(command),
  });
}

async function bridgeStatus(handle) {
  const res = await request('127.0.0.1', handle.info.port, 'GET', '/v1/bridge/status');
  return res.json;
}

async function startBridge({ base, token, args = [] }) {
  ensureState();
  try { unlinkSync(BRIDGE_FILE); } catch { /* absent */ }
  try { unlinkSync(OPENCODE_FILE); } catch { /* absent */ }
  writeFileSync(TOKEN_FILE, `${token}\n`);
  const env = {
    ...process.env,
    MOCK_FRONT_PORT: String(base),
    MOCK_UPSTREAM_PORT: String(base + 1),
    MOCK_OPENCODE_PORT: String(base + 2),
    MOCK_STATE_DIR: STATE_DIR,
    MOCK_TOKEN_FILE: TOKEN_FILE,
    MOCK_OPENCODE_FILE: OPENCODE_FILE,
    MOCK_BRIDGE_FILE: BRIDGE_FILE,
  };
  const child = spawn(process.execPath, [join(HERE, 'mock-bridge.mjs'), ...args], {
    env,
    stdio: ['ignore', 'pipe', 'pipe'],
    windowsHide: true,
  });
  const logs = [];
  child.stdout.on('data', (chunk) => logs.push(chunk.toString()));
  child.stderr.on('data', (chunk) => logs.push(chunk.toString()));
  const info = await waitFor(() => {
    try {
      const parsed = JSON.parse(readFileSync(BRIDGE_FILE, 'utf8'));
      return parsed.pid === child.pid ? parsed : false;
    } catch {
      return false;
    }
  }, 7000);
  await waitFor(async () => {
    try { await health(base); return true; } catch { return false; }
  }, 7000);
  return { child, info, base, token, logs };
}

async function stopBridge(handle) {
  try {
    await request('127.0.0.1', handle.info.port, 'POST', '/v1/bridge/shutdown', { timeout: 3000 });
  } catch { /* already gone */ }
  try {
    await waitFor(() => handle.child.exitCode !== null, 5000, 50);
  } catch {
    try { handle.child.kill('SIGKILL'); } catch { /* gone */ }
    if (process.platform === 'win32') {
      try {
        execFileSync('taskkill', ['/PID', String(handle.child.pid), '/T', '/F'], { stdio: 'ignore' });
      } catch { /* gone */ }
    }
  }
}

async function check(name, fn) {
  try {
    await fn();
    results.push(true);
    console.log(`PASS ${name}`);
  } catch (err) {
    results.push(false);
    console.log(`FAIL ${name}: ${err.message}`);
  }
}

const handles = [];

try {
  console.log('group A: front, auth, wake, concurrency, rotation');
  const a = await startBridge({
    base: 18810,
    token: 'token-a',
    args: ['--ttl-minutes', '30', '--wake-ms', '300', '--wake-cap-ms', '8000'],
  });
  handles.push(a);

  await check('front answers 503 and healthy=false while asleep', async () => {
    const res = await health(a.base);
    assert.equal(res.status, 503);
    assert.equal(res.json.healthy, false);
  });

  await check('unauthenticated publish gets 401 and starts nothing', async () => {
    const res = await publish(a.base, 'wrong', 'proj', 'x');
    assert.equal(res.status, 401);
    const status = await bridgeStatus(a);
    assert.equal(status.counts.containerStarts, 0);
    assert.equal(status.services.container, 'down');
  });

  await check('subscription while asleep gets 503 with Retry-After and does not wake', async () => {
    const res = await request('::1', a.base, 'GET', '/v1/subscribe', {
      headers: {
        connection: 'Upgrade',
        upgrade: 'websocket',
        'sec-websocket-key': 'dGhlIHNhbXBsZSBub25jZQ==',
        'sec-websocket-version': '13',
      },
    });
    assert.equal(res.status, 503);
    assert.equal(res.headers['retry-after'], '30');
    const status = await bridgeStatus(a);
    assert.equal(status.counts.containerStarts, 0);
  });

  await check('control /status answers locally while asleep', async () => {
    const res = await control(a.base, a.token, '/status');
    assert.equal(res.status, 200);
    assert.equal(res.json.front, true);
    assert.equal(res.json.upstream, false);
  });

  await check('authenticated publish wakes, waits and is forwarded', async () => {
    const started = Date.now();
    const res = await publish(a.base, a.token, 'proj', 'hello');
    assert.equal(res.status, 200);
    assert.equal(res.json.mock, 'ntfy');
    assert.equal(res.json.bytes, 5);
    assert.ok(Date.now() - started < 8000);
    const status = await bridgeStatus(a);
    assert.equal(status.services.container, 'up');
    assert.equal(status.services.opencode, 'ready');
    assert.equal(status.counts.containerStarts, 1);
    const up = await health(a.base);
    assert.equal(up.status, 200);
    assert.equal(up.json.healthy, true);
  });

  await check('five concurrent publishes produce one container start', async () => {
    const replies = await Promise.all(
      Array.from({ length: 5 }, () => publish(a.base, a.token, 'proj', 'x')),
    );
    assert.ok(replies.every((res) => res.status === 200));
    const status = await bridgeStatus(a);
    assert.equal(status.counts.containerStarts, 1);
  });

  await check('1 MiB body crosses the front unchanged', async () => {
    const big = Buffer.alloc(1024 * 1024, 0x61);
    const res = await publish(a.base, a.token, 'proj', big);
    assert.equal(res.status, 200);
    assert.equal(res.json.bytes, big.length);
    assert.equal(res.json.sha256, sha256(big));
  });

  await check('/sleep stops the services and the front stays answerable', async () => {
    const res = await control(a.base, a.token, '/sleep');
    assert.equal(res.status, 200);
    await waitFor(async () => (await health(a.base)).status === 503, 5000);
    const status = await bridgeStatus(a);
    assert.equal(status.services.container, 'down');
    assert.equal(status.services.opencode, 'down');
    assert.equal(status.services.machine, 'stopped');
    assert.equal(status.services.relay, 'up');
    assert.equal((await health(a.base)).status, 503);
  });

  await check('a second publish wakes again', async () => {
    const res = await publish(a.base, a.token, 'proj', 'again');
    assert.equal(res.status, 200);
    const status = await bridgeStatus(a);
    assert.equal(status.counts.containerStarts, 2);
  });

  await check('token rotation takes effect without a restart', async () => {
    writeFileSync(TOKEN_FILE, 'rotated-token\n');
    assert.equal((await publish(a.base, a.token, 'proj', 'x')).status, 401);
    assert.equal((await publish(a.base, 'rotated-token', 'proj', 'x')).status, 200);
    const status = await control(a.base, 'rotated-token', '/status');
    assert.equal(status.status, 200);
    assert.equal(status.json.upstream, true);
  });

  console.log('group B: TTL idle stop');
  const b = await startBridge({ base: 18820, token: 'token-b', args: ['--ttl-minutes', '0.05'] });
  handles.push(b);

  await check('publish wakes, ttl stops the services, relay stays up', async () => {
    assert.equal((await publish(b.base, b.token, 'proj', 'x')).status, 200);
    await waitFor(async () => {
      const status = await bridgeStatus(b);
      return status.counts.idleStops === 1 && status.services.machine === 'stopped';
    }, 8000);
    const status = await bridgeStatus(b);
    assert.equal(status.services.container, 'down');
    assert.equal(status.services.opencode, 'down');
    assert.equal(status.services.machine, 'stopped');
    assert.equal(status.services.relay, 'up');
    assert.equal((await health(b.base)).status, 503);
  });

  await check('the stopped host wakes on the next publish', async () => {
    assert.equal((await publish(b.base, b.token, 'proj', 'x')).status, 200);
    const status = await bridgeStatus(b);
    assert.equal(status.services.container, 'up');
    assert.equal(status.counts.containerStarts, 2);
  });

  console.log('group C: refused wake');
  const c = await startBridge({ base: 18830, token: 'token-c', args: ['--refuse'] });
  handles.push(c);

  await check('a refused wake is 503 with Retry-After and starts nothing', async () => {
    const res = await publish(c.base, c.token, 'proj', 'x');
    assert.equal(res.status, 503);
    assert.equal(res.headers['retry-after'], '30');
    const status = await bridgeStatus(c);
    assert.equal(status.counts.containerStarts, 0);
    assert.equal(status.services.container, 'down');
  });

  console.log('group D: wake cap');
  const d = await startBridge({
    base: 18840,
    token: 'token-d',
    args: ['--wake-ms', '2000', '--wake-cap-ms', '500'],
  });
  handles.push(d);

  await check('a slow wake answers 503 past the cap, then finishes behind it', async () => {
    const started = Date.now();
    const res = await publish(d.base, d.token, 'proj', 'x');
    assert.equal(res.status, 503);
    assert.equal(res.headers['retry-after'], '30');
    assert.ok(Date.now() - started < 2000, 'the cap reply must come before the wake finishes');
    await waitFor(async () => (await health(d.base)).status === 200, 8000);
    assert.equal((await bridgeStatus(d)).services.container, 'up');
  });

  console.log('group E: shared runtime');
  const e = await startBridge({
    base: 18850,
    token: 'token-e',
    args: ['--ttl-minutes', '0.05', '--other-containers'],
  });
  handles.push(e);

  await check('idle stop keeps the machine when other containers are reported', async () => {
    assert.equal((await publish(e.base, e.token, 'proj', 'x')).status, 200);
    await waitFor(async () => {
      const status = await bridgeStatus(e);
      return status.services.container === 'down' && status.machineKept === true;
    }, 8000);
    const status = await bridgeStatus(e);
    assert.equal(status.services.machine, 'running');
    assert.equal(status.machineKept, true);
  });
} finally {
  for (const handle of handles) await stopBridge(handle);
}

const failed = results.filter((ok) => !ok).length;
console.log(`${results.length - failed}/${results.length} passed`);
process.exitCode = failed === 0 ? 0 : 1;
