#!/usr/bin/env node
// Front contract checks against a running native root: a WebSocket upgrade, a
// large attachment round trip, and optionally a second request during a wake
// from idle sleep. The checks speak to the phone-facing front and need a live
// ntfy behind it.
//
// The awake checks prove the front is a byte tunnel for an upgrade and for a
// body far larger than one buffer. --wake additionally requires the backend to
// be asleep (idleMinutes elapsed); it proves both writes survive the wake and
// that another connection is answered while the first is held.

import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { createHash, randomBytes } from 'node:crypto';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(here, '..');
const DEFAULT_BASE_URL = process.platform === 'win32' ? 'http://[::1]:8810' : 'http://127.0.0.1:8810';
const DEFAULT_TOPIC = 'e2e-front';
const DEFAULT_TIMEOUT_MS = 120000;
const DEFAULT_SIZE_MB = 16;
const DEFAULT_ASLEEP_MS = 120000;
const OUT_TAG = 'oc-out';

function usage() {
  console.log(`usage: node front.mjs [options]

  --base-url <url>    front URL (env NTFY_BASE_URL, default ${DEFAULT_BASE_URL})
  --token-file <path> bearer token file (env NTFY_TOKEN_FILE, else the relay root)
  --topic <name>      test topic (default ${DEFAULT_TOPIC})
  --size-mb <n>       attachment size in MiB (default ${DEFAULT_SIZE_MB})
  --timeout <ms>      per-request timeout (default ${DEFAULT_TIMEOUT_MS})
  --wake              also test the wake path; requires an asleep backend
  --asleep-timeout <ms>  wait for the asleep state (default ${DEFAULT_ASLEEP_MS})
  --help              print this text`);
}

function parseArgs(argv) {
  const options = {
    baseUrl: process.env.NTFY_BASE_URL || DEFAULT_BASE_URL,
    tokenFile: process.env.NTFY_TOKEN_FILE || '',
    topic: DEFAULT_TOPIC,
    timeoutMs: DEFAULT_TIMEOUT_MS,
    sizeMb: DEFAULT_SIZE_MB,
    wake: false,
    asleepTimeoutMs: DEFAULT_ASLEEP_MS,
  };
  const value = (index, flag) => {
    const raw = argv[index];
    if (raw === undefined || raw.startsWith('--')) {
      throw new Error(`${flag} needs a value`);
    }
    return raw;
  };
  const positive = (raw, flag) => {
    const parsed = Number.parseInt(raw, 10);
    if (!Number.isFinite(parsed) || parsed <= 0) {
      throw new Error(`${flag} must be a positive number, got ${raw}`);
    }
    return parsed;
  };
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    if (arg === '--help' || arg === '-h') {
      usage();
      process.exit(0);
    } else if (arg === '--base-url') {
      options.baseUrl = value((index += 1), arg);
    } else if (arg === '--token-file') {
      options.tokenFile = value((index += 1), arg);
    } else if (arg === '--topic') {
      options.topic = value((index += 1), arg);
    } else if (arg === '--size-mb') {
      options.sizeMb = positive(value((index += 1), arg), arg);
    } else if (arg === '--timeout') {
      options.timeoutMs = positive(value((index += 1), arg), arg);
    } else if (arg === '--asleep-timeout') {
      options.asleepTimeoutMs = positive(value((index += 1), arg), arg);
    } else if (arg === '--wake') {
      options.wake = true;
    } else {
      throw new Error(`unknown argument ${arg}`);
    }
  }
  const base = new URL(options.baseUrl);
  if (base.protocol !== 'http:') {
    throw new Error(`front checks need a plain http loopback URL, got ${base.protocol}`);
  }
  if (base.search || base.hash || base.pathname !== '/') {
    throw new Error('base URL must be a bare origin without a path, query, or fragment');
  }
  options.baseUrl = base.origin;
  if (!/^[A-Za-z0-9_-]{1,64}$/.test(options.topic)) {
    throw new Error(`invalid topic ${options.topic}`);
  }
  if (options.sizeMb > 40) {
    throw new Error('--size-mb above the 40 MiB server limit');
  }
  return options;
}

function tokenFileDefault() {
  if (process.env.NTFY_TOKEN_FILE) return path.resolve(process.env.NTFY_TOKEN_FILE);
  if (process.env.NTFY_RELAY_HOME) {
    return path.join(process.env.NTFY_RELAY_HOME, 'ntfy-token.txt');
  }
  if (process.env.LOCALAPPDATA) {
    return path.join(process.env.LOCALAPPDATA, 'ntfy-relay', 'ntfy-token.txt');
  }
  return path.join(repoRoot, 'bin', 'ntfy-relay', 'ntfy-token.txt');
}

function readToken(file) {
  const resolved = file || tokenFileDefault();
  let raw;
  try {
    raw = fs.readFileSync(resolved, 'utf8');
  } catch (error) {
    throw new Error(`cannot read token file ${resolved}: ${error.code || error.message}`);
  }
  const token = raw.trim();
  if (!token || /\s/.test(token)) {
    throw new Error(`token file ${resolved} is empty or holds whitespace`);
  }
  return token;
}

function marker(label) {
  return `front-${label}-${Date.now().toString(36)}-${randomBytes(3).toString('hex')}`;
}

function encodeTopic(topic) {
  return encodeURIComponent(topic);
}

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

function short(value) {
  return String(value && value.message ? value.message : value)
    .replace(/\s+/g, ' ')
    .slice(0, 300);
}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

async function request(method, url, options = {}) {
  const headers = { ...(options.headers || {}) };
  if (options.token) headers.authorization = `Bearer ${options.token}`;
  let response;
  try {
    response = await fetch(url, {
      method,
      headers,
      body: options.body,
      redirect: 'manual',
      signal: AbortSignal.timeout(options.timeoutMs || DEFAULT_TIMEOUT_MS),
    });
  } catch (error) {
    throw new Error(`${method} ${url} failed: ${short(error)}`);
  }
  const bytes = new Uint8Array(await response.arrayBuffer());
  return {
    status: response.status,
    headers: response.headers,
    bytes,
    body: new TextDecoder().decode(bytes),
  };
}

async function health(ctx) {
  try {
    const response = await request('GET', `${ctx.baseUrl}/v1/health`, {
      timeoutMs: Math.min(ctx.timeoutMs, 10000),
    });
    let healthy = false;
    try {
      healthy = JSON.parse(response.body).healthy === true;
    } catch {
      healthy = false;
    }
    return { status: response.status, healthy, error: '' };
  } catch (error) {
    return { status: 0, healthy: false, error: short(error) };
  }
}

async function waitAsleep(ctx) {
  const deadline = Date.now() + ctx.asleepTimeoutMs;
  let last = null;
  while (Date.now() < deadline) {
    last = await health(ctx);
    if (last.status === 503 && !last.healthy) return last;
    await sleep(1000);
  }
  throw new Error(
    `front did not report asleep within ${ctx.asleepTimeoutMs} ms ` +
      `(last status ${last ? last.status : 0}); lower idleMinutes and let the relay idle`,
  );
}

async function waitFront(ctx) {
  const deadline = Date.now() + 15000;
  let last = { status: 0, healthy: false, error: 'no attempt' };
  while (Date.now() < deadline) {
    last = await health(ctx);
    if (last.status !== 0) return last;
    await sleep(500);
  }
  return last;
}

async function publish(ctx, body) {
  const response = await request('POST', `${ctx.baseUrl}/${encodeTopic(ctx.topic)}`, {
    token: ctx.token,
    headers: { Tags: OUT_TAG, 'content-type': 'text/plain;charset=UTF-8' },
    body,
    timeoutMs: ctx.timeoutMs,
  });
  return response;
}

async function poll(ctx) {
  const response = await request(
    'GET',
    `${ctx.baseUrl}/${encodeTopic(ctx.topic)}/json?poll=1&since=all`,
    { token: ctx.token, timeoutMs: ctx.timeoutMs },
  );
  assert(response.status === 200, `poll returned ${response.status}`);
  const rows = [];
  for (const line of response.body.split('\n')) {
    if (!line.trim()) continue;
    try {
      rows.push(JSON.parse(line));
    } catch {
      throw new Error('poll returned a non-JSON row');
    }
  }
  return rows;
}

// One raw upgrade, then wait for the marker in the server frame stream. The
// front must pass the 101 and every byte after it unchanged.
function websocket(ctx) {
  return new Promise((resolve, reject) => {
    const target = `/${encodeTopic(ctx.topic)}/ws`;
    const url = new URL(ctx.baseUrl);
    const host = url.hostname.replace(/^\[|\]$/g, '');
    const port = Number(url.port || 80);
    const key = randomBytes(16).toString('base64');
    const head = [
      `GET ${target} HTTP/1.1`,
      `Host: ${url.host}`,
      'Upgrade: websocket',
      'Connection: Upgrade',
      `Sec-WebSocket-Key: ${key}`,
      'Sec-WebSocket-Version: 13',
      `Authorization: Bearer ${ctx.token}`,
      '',
      '',
    ].join('\r\n');
    const socket = net.connect({ host, port });
    let chunks = [];
    let upgraded = false;
    let settled = false;
    const timer = setTimeout(() => finish(new Error('websocket timeout')), 15000);
    function finish(error, detail) {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      socket.destroy();
      if (error) reject(error);
      else resolve(detail);
    }
    socket.setNoDelay(true);
    socket.on('connect', () => socket.write(head));
    socket.on('error', (error) => finish(error));
    socket.on('data', (chunk) => {
      chunks.push(chunk);
      const buffer = Buffer.concat(chunks);
      if (!upgraded) {
        const end = buffer.indexOf('\r\n\r\n');
        if (end < 0) return;
        const header = buffer.subarray(0, end).toString('latin1');
        const status = header.split('\r\n')[0];
        if (!status.startsWith('HTTP/1.1 101')) {
          finish(new Error(`upgrade answered ${status}`));
          return;
        }
        upgraded = true;
        chunks = [buffer.subarray(end + 4)];
        return;
      }
      if (buffer.includes(ctx.wsMarker)) {
        finish(null, { status: '101', bytes: buffer.length });
      }
    });
  });
}

async function checkWebsocket(ctx) {
  ctx.wsMarker = marker('ws');
  const subscriber = websocket(ctx);
  await sleep(500);
  const response = await publish(ctx, ctx.wsMarker);
  assert(response.status === 200, `publish returned ${response.status}`);
  const result = await subscriber;
  return `upgrade=${result.status} marker=${ctx.wsMarker} frameBytes=${result.bytes}`;
}

async function checkAttachment(ctx) {
  const size = ctx.sizeMb * 1024 * 1024;
  const payload = Buffer.alloc(size);
  for (let index = 0; index < size; index += 1) payload[index] = index & 0xff;
  const name = `front-${Date.now()}.bin`;
  const query = `filename=${encodeURIComponent(name)}&title=front-large`;
  const upload = await request(
    'PUT',
    `${ctx.baseUrl}/${encodeTopic(ctx.topic)}?${query}`,
    {
      token: ctx.token,
      headers: { 'content-type': 'application/octet-stream' },
      body: payload,
      timeoutMs: ctx.timeoutMs,
    },
  );
  assert(upload.status === 200, `upload returned ${upload.status}: ${short(upload.body)}`);
  let message;
  try {
    message = JSON.parse(upload.body);
  } catch {
    throw new Error('upload returned a non-JSON body');
  }
  const attachment = message.attachment;
  assert(attachment, 'upload response has no attachment');
  assert(attachment.size === size, `attachment size ${attachment.size} != ${size}`);
  const fileUrl = new URL(attachment.url, ctx.baseUrl).toString();
  const file = await request('GET', fileUrl, { timeoutMs: ctx.timeoutMs });
  assert(file.status === 200, `download returned ${file.status}`);
  const wanted = createHash('sha256').update(payload).digest('hex');
  const got = createHash('sha256').update(file.bytes).digest('hex');
  assert(wanted === got, 'downloaded bytes differ');
  return `size=${size} sha256=${got.slice(0, 16)}...`;
}

async function checkWake(ctx) {
  const asleep = await waitAsleep(ctx);
  const firstBody = marker('wake-first');
  const secondBody = marker('wake-second');
  const started = Date.now();
  const first = publish(ctx, firstBody);
  await sleep(100);
  const second = publish(ctx, secondBody);
  const healthAt = Date.now();
  const during = await health(ctx);
  const healthDone = Date.now();
  const firstReply = await first;
  const firstDone = Date.now();
  const secondReply = await second;
  assert(firstReply.status === 200, `first wake publish returned ${firstReply.status}`);
  assert(secondReply.status === 200, `second wake publish returned ${secondReply.status}`);
  assert(
    during.status === 503 || during.status === 200,
    `concurrent health returned ${during.status} ${during.error}`,
  );
  if (during.status === 503) {
    assert(
      healthDone <= firstDone + 50,
      `concurrent health answered after the first publish (${healthDone - started} > ${firstDone - started})`,
    );
  }
  const rows = await poll(ctx);
  for (const body of [firstBody, secondBody]) {
    assert(
      rows.some((row) => row.message === body),
      `wake publish ${body} is missing from the poll`,
    );
  }
  return (
    `asleep=${asleep.status} health=${during.status} at=${healthDone - started}ms ` +
    `first=${firstDone - started}ms second=${Date.now() - started}ms`
  );
}

async function main() {
  let ctx;
  try {
    ctx = parseArgs(process.argv.slice(2));
    ctx.token = readToken(ctx.tokenFile);
  } catch (error) {
    console.error(`FAIL setup: ${short(error)}`);
    process.exit(2);
  }

  const before = await waitFront(ctx);
  if (before.status === 0) {
    console.error(`FAIL health: ${before.error}`);
    process.exit(2);
  }
  if (!ctx.wake && !before.healthy) {
    console.error(
      `FAIL awake: front status=${before.status}; publish once to wake ntfy or run with --wake`,
    );
    process.exit(2);
  }
  console.log(`front ${ctx.baseUrl} topic=${ctx.topic} health=${before.status} healthy=${before.healthy}`);

  const checks = [];
  if (ctx.wake) checks.push(['wake-second-request', checkWake]);
  checks.push(['websocket-upgrade', checkWebsocket]);
  checks.push(['attachment-large', checkAttachment]);

  let failures = 0;
  for (const [name, run] of checks) {
    const started = Date.now();
    try {
      const detail = await run(ctx);
      console.log(`PASS ${name} ${detail} (${Date.now() - started} ms)`);
    } catch (error) {
      failures += 1;
      console.log(`FAIL ${name} ${short(error)}`);
    }
  }
  console.log(failures === 0 ? `RESULT ${checks.length} passed` : `RESULT ${failures} of ${checks.length} failed`);
  process.exitCode = failures === 0 ? 0 : 1;
}

main().catch((error) => {
  console.error(`FAIL ${short(error)}`);
  process.exit(1);
});
