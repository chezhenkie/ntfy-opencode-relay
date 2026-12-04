// Sleeper front. Holds [::1]:8810, authenticates, wakes through the bridge,
// and proxies to the upstream on 8811 without buffering.
import http from 'node:http';
import net from 'node:net';
import { existsSync, readFileSync } from 'node:fs';
import {
  CONTROL_TOPIC,
  FRONT_PORT,
  OPENCODE_FILE,
  UPSTREAM_PORT,
  endToEndHeaders,
  httpJson,
  json,
  listen,
  log,
  pidAlive,
  readBody,
  sleep,
  tokenMatches,
  watchParent,
} from './common.mjs';

const bridgeUrl = process.env.MOCK_BRIDGE_URL;
if (!bridgeUrl) {
  console.error('MOCK_BRIDGE_URL is required');
  process.exit(2);
}
const bridgePort = Number(new URL(bridgeUrl).port);
const WAKE_CAP_MS = Number(process.env.MOCK_WAKE_CAP_MS || 10000);
const STATS_MS = Number(process.env.MOCK_STATS_MS || 2000);

let wakePromise = null;
let lastStats = null;

function startOfWake() {
  return Date.now();
}

function remaining(started) {
  return Math.max(1, WAKE_CAP_MS - (Date.now() - started));
}

async function upstreamHealthy(timeoutMs = 700) {
  try {
    const res = await httpJson({ port: UPSTREAM_PORT, path: '/v1/health', timeoutMs });
    return res.status === 200 && res.json && res.json.healthy === true;
  } catch {
    return false;
  }
}

async function bridgeEvent(event, timeoutMs) {
  const res = await httpJson({
    host: '127.0.0.1',
    port: bridgePort,
    method: 'POST',
    path: '/v1/relay/event',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify(event),
    timeoutMs,
  });
  return res.json || { decision: 'reject', reason: 'invalid bridge reply' };
}

function ensureAwake(info) {
  if (wakePromise) return wakePromise;
  const started = startOfWake();
  wakePromise = (async () => {
    const outcome = await Promise.race([
      bridgeEvent({ event: 'publish', at: new Date().toISOString(), request: info, stats: lastStats }, remaining(started) + 1000),
      sleep(remaining(started)).then(() => ({ decision: 'reject', reason: 'wake cap' })),
    ]);
    if (outcome.decision !== 'forward') throw new Error(outcome.reason || 'wake refused');
    while (Date.now() - started < WAKE_CAP_MS) {
      if (await upstreamHealthy(400)) return;
      await sleep(100);
    }
    throw new Error('upstream health timeout');
  })().finally(() => {
    wakePromise = null;
  });
  return wakePromise;
}

function proxy(req, res, url) {
  const headers = endToEndHeaders(req.headers);
  const upstream = http.request(
    { hostname: '::1', port: UPSTREAM_PORT, method: req.method, path: req.url, headers },
    (answer) => {
      if (res.headersSent) {
        answer.destroy();
        return;
      }
      res.writeHead(answer.statusCode || 502, endToEndHeaders(answer.headers));
      answer.pipe(res);
    },
  );
  upstream.on('error', (err) => {
    if (!res.headersSent) {
      json(res, 503, { error: 'upstream', reason: err.message }, { 'retry-after': '30' });
    } else {
      res.destroy();
    }
  });
  req.pipe(upstream);
}

async function handlePublish(req, res, url) {
  if (!tokenMatches(req.headers.authorization)) {
    json(res, 401, { error: 'unauthorized' });
    return;
  }
  const info = {
    method: req.method,
    path: url.pathname,
    topic: url.pathname === '/' ? null : decodeURIComponent(url.pathname.slice(1)),
    kind: 'message',
  };
  req.pause();
  try {
    await ensureAwake(info);
  } catch (err) {
    json(res, 503, { error: 'asleep', reason: err.message }, { 'retry-after': '30' });
    return;
  }
  proxy(req, res, url);
}

async function handleControlTopic(req, res) {
  if (!tokenMatches(req.headers.authorization)) {
    json(res, 401, { error: 'unauthorized' });
    return;
  }
  const text = (await readBody(req, 64 * 1024)).toString('utf8').trim();
  const command = text.split(/\s+/)[0].toLowerCase();
  if (command === '/wake') {
    const started = startOfWake();
    try {
      const outcome = await Promise.race([
        bridgeEvent({ event: 'wake', at: new Date().toISOString() }, remaining(started) + 1000),
        sleep(remaining(started)).then(() => ({ decision: 'reject', reason: 'wake cap' })),
      ]);
      if (outcome.decision === 'forward') {
        json(res, 200, { ok: true, awake: true, wakeMs: outcome.wakeMs ?? null });
        return;
      }
      json(res, 503, { ok: false, reason: outcome.reason || 'refused' }, { 'retry-after': '30' });
    } catch (err) {
      json(res, 503, { ok: false, reason: err.message }, { 'retry-after': '30' });
    }
    return;
  }
  if (command === '/status') {
    json(res, 200, {
      control: CONTROL_TOPIC,
      front: true,
      upstream: await upstreamHealthy(500),
      wakeInProgress: Boolean(wakePromise),
      stats: lastStats,
    });
    return;
  }
  if (command === '/sleep') {
    const outcome = await bridgeEvent({ event: 'sleep', at: new Date().toISOString() }, 10000)
      .catch((err) => ({ decision: 'reject', reason: err.message }));
    if (outcome.decision === 'handled') {
      json(res, 200, { ok: true, asleep: true });
    } else {
      json(res, 503, { ok: false, reason: outcome.reason || 'refused' });
    }
    return;
  }
  json(res, 400, { error: 'unknown command', commands: ['/wake', '/status', '/sleep'] });
}

const server = http.createServer(async (req, res) => {
  const url = new URL(req.url, 'http://front');
  try {
    if (url.pathname === '/v1/health') {
      if (await upstreamHealthy()) {
        proxy(req, res, url);
      } else {
        json(res, 503, { healthy: false }, { 'cache-control': 'no-store' });
      }
      return;
    }
    if (req.method === 'POST' && url.pathname === `/${CONTROL_TOPIC}`) {
      await handleControlTopic(req, res);
      return;
    }
    if (url.pathname.startsWith('/v1/')) {
      if (await upstreamHealthy(400)) {
        proxy(req, res, url);
      } else {
        json(res, 503, { error: 'asleep' }, { 'retry-after': '30', 'cache-control': 'no-store' });
      }
      return;
    }
    if (req.method === 'GET' || req.method === 'HEAD' || req.method === 'OPTIONS') {
      if (await upstreamHealthy(400)) {
        proxy(req, res, url);
      } else {
        json(res, 503, { error: 'asleep' }, { 'retry-after': '30' });
      }
      return;
    }
    await handlePublish(req, res, url);
  } catch (err) {
    log('relay', `request failed: ${err.message}`);
    if (!res.headersSent) json(res, 500, { error: err.message });
    else res.destroy();
  }
});

server.on('upgrade', async (req, socket, head) => {
  try {
    if (!(await upstreamHealthy(400))) {
      socket.write('HTTP/1.1 503 Service Unavailable\r\nRetry-After: 30\r\nContent-Length: 0\r\nConnection: close\r\n\r\n');
      socket.destroy();
      return;
    }
    const upstream = net.connect(UPSTREAM_PORT, '::1', () => {
      const lines = [`${req.method} ${req.url} HTTP/1.1`];
      for (let i = 0; i < req.rawHeaders.length; i += 2) {
        lines.push(`${req.rawHeaders[i]}: ${req.rawHeaders[i + 1]}`);
      }
      upstream.write(`${lines.join('\r\n')}\r\n\r\n`);
      if (head && head.length) upstream.write(head);
      socket.pipe(upstream).pipe(socket);
    });
    upstream.on('error', () => socket.destroy());
  } catch {
    socket.destroy();
  }
});

async function reportStats() {
  const up = await upstreamHealthy(700);
  let opencode = 'absent';
  if (existsSync(OPENCODE_FILE)) {
    try {
      const registration = JSON.parse(readFileSync(OPENCODE_FILE, 'utf8'));
      opencode = pidAlive(registration.pid) ? 'ready' : 'stale';
    } catch {
      opencode = 'unreadable';
    }
  }
  const stats = {
    container: up ? 'up' : 'down',
    health: up,
    opencode,
    at: new Date().toISOString(),
  };
  if (JSON.stringify(stats) !== JSON.stringify(lastStats)) {
    lastStats = stats;
    log('relay', `stats container=${stats.container} opencode=${opencode}`);
  }
  await httpJson({
    host: '127.0.0.1',
    port: bridgePort,
    method: 'POST',
    path: '/v1/relay/stats',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify(stats),
    timeoutMs: 1000,
  }).catch(() => {});
}

watchParent();
await listen(server, FRONT_PORT, '::1');
log('relay', `front up on [::1]:${FRONT_PORT}, upstream [::1]:${UPSTREAM_PORT}, control topic ${CONTROL_TOPIC}`);
reportStats();
setInterval(reportStats, STATS_MS).unref();

process.on('SIGTERM', () => process.exit(0));
process.on('SIGINT', () => process.exit(0));
