// Mock bridge. Owns the lifecycle of the mock services and holds the wake
// decision. Standalone; no bridge project code or schema.
import { spawn } from 'node:child_process';
import { existsSync, readFileSync, unlinkSync, writeFileSync } from 'node:fs';
import http from 'node:http';
import { join } from 'node:path';
import {
  BRIDGE_FILE,
  CONTROL_TOPIC,
  FRONT_PORT,
  HERE,
  OPENCODE_FILE,
  OPENCODE_PORT,
  STATE_DIR,
  TOKEN_FILE,
  UPSTREAM_PORT,
  ensureState,
  ensureToken,
  httpJson,
  json,
  listen,
  log,
  pidAlive,
  readBody,
  sleep,
  watchParent,
} from './common.mjs';

function parseArgs(argv) {
  const opts = {
    ttlMinutes: 35,
    wakeMs: 0,
    wakeCapMs: 10000,
    machineMs: 200,
    refuse: false,
    otherContainers: false,
    opencodeFail: false,
  };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    switch (arg) {
      case '--ttl-minutes': opts.ttlMinutes = Number(argv[i += 1]); break;
      case '--wake-ms': opts.wakeMs = Number(argv[i += 1]); break;
      case '--wake-cap-ms': opts.wakeCapMs = Number(argv[i += 1]); break;
      case '--machine-ms': opts.machineMs = Number(argv[i += 1]); break;
      case '--refuse': opts.refuse = true; break;
      case '--other-containers': opts.otherContainers = true; break;
      case '--opencode-fail': opts.opencodeFail = true; break;
      default: throw new Error(`unknown argument ${arg}`);
    }
  }
  if (!Number.isFinite(opts.ttlMinutes) || opts.ttlMinutes < 0) throw new Error('bad --ttl-minutes');
  if (!Number.isFinite(opts.wakeCapMs) || opts.wakeCapMs < 1) throw new Error('bad --wake-cap-ms');
  return opts;
}

const opts = parseArgs(process.argv.slice(2));

const state = {
  services: { machine: 'stopped', container: 'down', opencode: 'down', relay: 'up' },
  pids: { relay: null, container: null, opencode: null },
  children: { relay: null, container: null, opencode: null },
  wake: { inProgress: false, lastMs: 0 },
  counts: {
    wakes: 0,
    machineStarts: 0,
    containerStarts: 0,
    opencodeStarts: 0,
    forwards: 0,
    rejects: 0,
    idleStops: 0,
  },
  startedAt: Date.now(),
  lastActivity: Date.now(),
  lastStats: null,
  machineKept: false,
  lastReject: null,
};

let wakePromise = null;
let stopPromise = null;
let shuttingDown = false;

function output(stream, prefix) {
  let buffer = '';
  stream.on('data', (chunk) => {
    buffer += chunk.toString();
    let end = buffer.indexOf('\n');
    while (end !== -1) {
      const line = buffer.slice(0, end).trimEnd();
      if (line) log(prefix, line);
      buffer = buffer.slice(end + 1);
      end = buffer.indexOf('\n');
    }
  });
  stream.on('end', () => {
    if (buffer.trim()) log(prefix, buffer.trim());
    buffer = '';
  });
}

function spawnChild(script, env = {}) {
  const child = spawn(process.execPath, [join(HERE, script)], {
    env: { ...process.env, ...env },
    stdio: ['ignore', 'pipe', 'pipe'],
    windowsHide: true,
  });
  output(child.stdout, script.replace('.mjs', ''));
  output(child.stderr, script.replace('.mjs', ''));
  child.on('exit', (code, signal) => {
    log('bridge', `${script} exited code=${code} signal=${signal}`);
  });
  return child;
}

function waitFor(check, timeoutMs, stepMs = 50) {
  return new Promise((resolvePromise, reject) => {
    const deadline = Date.now() + timeoutMs;
    const tick = async () => {
      if (await check()) {
        resolvePromise();
        return;
      }
      if (Date.now() >= deadline) {
        reject(new Error('timeout'));
        return;
      }
      setTimeout(tick, stepMs);
    };
    tick();
  });
}

function stopChild(child, graceMs = 3000) {
  return new Promise((resolvePromise) => {
    if (!child || child.exitCode !== null || child.signalCode !== null) {
      resolvePromise();
      return;
    }
    const timer = setTimeout(() => {
      try { child.kill('SIGKILL'); } catch { /* gone */ }
      resolvePromise();
    }, graceMs);
    child.once('exit', () => {
      clearTimeout(timer);
      resolvePromise();
    });
    try { child.kill('SIGTERM'); } catch {
      clearTimeout(timer);
      resolvePromise();
    }
  });
}

async function startMachine() {
  if (state.services.machine === 'running') return;
  state.services.machine = 'starting';
  log('bridge', 'start machine');
  await sleep(opts.machineMs);
  state.services.machine = 'running';
  state.counts.machineStarts += 1;
}

async function startContainer() {
  if (state.services.container === 'up') return;
  state.services.container = 'starting';
  log('bridge', 'start container');
  const child = spawnChild('mock-ntfy.mjs');
  state.children.container = child;
  state.pids.container = child.pid;
  try {
    await waitFor(async () => {
      const res = await httpJson({ port: UPSTREAM_PORT, path: '/v1/health', timeoutMs: 500 }).catch(() => null);
      return Boolean(res && res.status === 200 && res.json && res.json.healthy === true);
    }, 5000);
  } catch (err) {
    await stopChild(child);
    state.children.container = null;
    state.pids.container = null;
    state.services.container = 'down';
    throw new Error(`container did not become healthy: ${err.message}`);
  }
  state.services.container = 'up';
  state.counts.containerStarts += 1;
  log('bridge', `container up pid=${child.pid}`);
}

async function startOpencode() {
  if (state.services.opencode === 'ready') return;
  if (opts.opencodeFail) {
    state.services.opencode = 'degraded';
    log('bridge', 'opencode failed to start; the relay treats it as a soft dependency');
    return;
  }
  log('bridge', 'start opencode');
  const child = spawnChild('mock-opencode.mjs');
  state.children.opencode = child;
  state.pids.opencode = child.pid;
  try {
    await waitFor(() => {
      try {
        const registration = JSON.parse(readFileSync(OPENCODE_FILE, 'utf8'));
        return registration.pid === child.pid && pidAlive(registration.pid);
      } catch {
        return false;
      }
    }, 3000);
  } catch (err) {
    await stopChild(child);
    state.children.opencode = null;
    state.pids.opencode = null;
    state.services.opencode = 'degraded';
    log('bridge', `opencode did not register: ${err.message}`);
    return;
  }
  state.services.opencode = 'ready';
  state.counts.opencodeStarts += 1;
}

async function stopOpencode() {
  const child = state.children.opencode;
  state.children.opencode = null;
  state.pids.opencode = null;
  if (child) await stopChild(child);
  try { unlinkSync(OPENCODE_FILE); } catch { /* absent */ }
  state.services.opencode = 'down';
}

async function stopContainer() {
  const child = state.children.container;
  state.children.container = null;
  state.pids.container = null;
  if (child) await stopChild(child);
  state.services.container = 'down';
}

function wake() {
  if (wakePromise) return wakePromise;
  const cold = state.services.machine !== 'running' || state.services.container !== 'up';
  const started = Date.now();
  state.wake.inProgress = true;
  wakePromise = (async () => {
    try {
      await startMachine();
      await startContainer();
      await startOpencode();
      if (opts.wakeMs > 0) await sleep(opts.wakeMs);
      if (cold) state.counts.wakes += 1;
      state.wake.lastMs = Date.now() - started;
      state.lastActivity = Date.now();
      log('bridge', `awake in ${state.wake.lastMs} ms`);
      return { decision: 'forward', wakeMs: state.wake.lastMs, asleep: false };
    } catch (err) {
      log('bridge', `wake failed: ${err.message}`);
      return { decision: 'reject', status: 503, retryAfter: 30, reason: err.message };
    } finally {
      state.wake.inProgress = false;
      wakePromise = null;
    }
  })();
  return wakePromise;
}

function idleStop(reason) {
  if (stopPromise) return stopPromise;
  if (state.wake.inProgress) {
    log('bridge', 'idle stop deferred: wake in progress');
    return Promise.resolve();
  }
  stopPromise = (async () => {
    if (state.services.container === 'down' && state.services.opencode === 'down' && state.services.machine === 'stopped') {
      return;
    }
    log('bridge', `idle stop (${reason})`);
    await stopOpencode();
    await stopContainer();
    if (opts.otherContainers) {
      state.machineKept = true;
      log('bridge', 'machine kept: other running containers reported');
    } else {
      await sleep(opts.machineMs);
      state.services.machine = 'stopped';
      state.machineKept = false;
    }
    state.counts.idleStops += 1;
  })().finally(() => {
    stopPromise = null;
  });
  return stopPromise;
}

async function onEvent(event) {
  if (event.event === 'publish' || event.event === 'wake') {
    if (opts.refuse) {
      state.counts.rejects += 1;
      state.lastReject = 'refused';
      return { decision: 'reject', status: 503, retryAfter: 30, reason: 'refused' };
    }
    const outcome = await wake();
    if (outcome.decision === 'forward') {
      if (event.event === 'publish') state.counts.forwards += 1;
      state.lastActivity = Date.now();
    } else {
      state.counts.rejects += 1;
      state.lastReject = outcome.reason;
    }
    return outcome;
  }
  if (event.event === 'activity') {
    state.lastActivity = Date.now();
    return { decision: 'noop' };
  }
  if (event.event === 'sleep') {
    await idleStop('request');
    return { decision: 'handled' };
  }
  return { decision: 'reject', reason: `unknown event ${event.event}` };
}

function status() {
  return {
    v: 1,
    pid: process.pid,
    startedAt: new Date(state.startedAt).toISOString(),
    ttlMinutes: opts.ttlMinutes,
    refuse: opts.refuse,
    otherContainers: opts.otherContainers,
    services: { ...state.services },
    pids: { ...state.pids },
    wake: { inProgress: state.wake.inProgress, lastMs: state.wake.lastMs },
    counts: { ...state.counts },
    lastActivity: new Date(state.lastActivity).toISOString(),
    idleRemainingMs: opts.ttlMinutes > 0
      ? Math.max(0, opts.ttlMinutes * 60000 - (Date.now() - state.lastActivity))
      : null,
    lastStats: state.lastStats,
    machineKept: state.machineKept,
    lastReject: state.lastReject,
  };
}

async function handleControl(req, res) {
  const url = new URL(req.url, 'http://127.0.0.1');
  try {
    if (req.method === 'GET' && url.pathname === '/v1/bridge/status') {
      json(res, 200, status());
      return;
    }
    if (req.method === 'POST' && url.pathname === '/v1/bridge/sleep') {
      await idleStop('request');
      json(res, 200, { ok: true, services: state.services });
      return;
    }
    if (req.method === 'POST' && url.pathname === '/v1/bridge/shutdown') {
      json(res, 200, { ok: true });
      setImmediate(shutdown);
      return;
    }
    if (req.method === 'POST' && url.pathname === '/v1/relay/event') {
      const event = JSON.parse((await readBody(req, 64 * 1024)).toString('utf8'));
      log('bridge', `event ${event.event}${event.request ? ` ${event.request.method} ${event.request.path}` : ''}`);
      const outcome = await onEvent(event);
      json(res, 200, outcome);
      return;
    }
    if (req.method === 'POST' && url.pathname === '/v1/relay/stats') {
      const stats = JSON.parse((await readBody(req, 64 * 1024)).toString('utf8'));
      const changed = JSON.stringify(stats) !== JSON.stringify(state.lastStats);
      state.lastStats = stats;
      if (changed) log('bridge', `stats container=${stats.container} opencode=${stats.opencode}`);
      json(res, 200, { ok: true });
      return;
    }
    json(res, 404, { error: 'not found' });
  } catch (err) {
    log('bridge', `control error: ${err.message}`);
    if (!res.headersSent) json(res, 400, { error: err.message });
    else res.destroy();
  }
}

async function shutdown() {
  if (shuttingDown) return;
  shuttingDown = true;
  log('bridge', 'shutdown');
  await stopChild(state.children.relay);
  state.children.relay = null;
  await stopOpencode();
  await stopContainer();
  state.services.machine = 'stopped';
  try { unlinkSync(BRIDGE_FILE); } catch { /* absent */ }
  process.exit(0);
}

watchParent();
ensureState();
ensureToken();

const control = http.createServer(handleControl);
await listen(control, 0, '127.0.0.1');
const controlPort = control.address().port;
writeFileSync(
  BRIDGE_FILE,
  JSON.stringify({
    v: 1,
    pid: process.pid,
    port: controlPort,
    frontPort: FRONT_PORT,
    upstreamPort: UPSTREAM_PORT,
    opencodePort: OPENCODE_PORT,
    startedAt: new Date(state.startedAt).toISOString(),
  }, null, 2),
);

const relay = spawnChild('mock-relay.mjs', {
  MOCK_BRIDGE_URL: `http://127.0.0.1:${controlPort}`,
  MOCK_FRONT_PORT: String(FRONT_PORT),
  MOCK_UPSTREAM_PORT: String(UPSTREAM_PORT),
  MOCK_OPENCODE_PORT: String(OPENCODE_PORT),
  MOCK_TOKEN_FILE: TOKEN_FILE,
  MOCK_OPENCODE_FILE: OPENCODE_FILE,
  MOCK_WAKE_CAP_MS: String(opts.wakeCapMs),
  MOCK_CONTROL_TOPIC: CONTROL_TOPIC,
});
state.children.relay = relay;
state.pids.relay = relay.pid;

try {
  await waitFor(async () => {
    const res = await httpJson({ port: FRONT_PORT, path: '/v1/health', timeoutMs: 500 }).catch(() => null);
    return Boolean(res);
  }, 5000);
} catch (err) {
  log('bridge', `front did not start: ${err.message}`);
  await shutdown();
}

if (opts.ttlMinutes > 0) {
  setInterval(() => {
    if (state.wake.inProgress || stopPromise) return;
    if (state.services.container !== 'up' && state.services.machine !== 'running') return;
    if (Date.now() - state.lastActivity >= opts.ttlMinutes * 60000) idleStop('ttl');
  }, 250).unref();
}

log('bridge', `up: front [::1]:${FRONT_PORT}, upstream [::1]:${UPSTREAM_PORT}, control 127.0.0.1:${controlPort}, ttl ${opts.ttlMinutes} min`);

process.on('SIGINT', shutdown);
process.on('SIGTERM', shutdown);
