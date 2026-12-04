// Shared helpers for the mock sleeper stack. Node built-ins only.
import { createHash, randomBytes, timingSafeEqual } from 'node:crypto';
import { chmodSync, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import http from 'node:http';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

export const HERE = dirname(fileURLToPath(import.meta.url));
export const STATE_DIR = resolve(process.env.MOCK_STATE_DIR || join(HERE, 'state'));
export const FRONT_PORT = Number(process.env.MOCK_FRONT_PORT || 8810);
export const UPSTREAM_PORT = Number(process.env.MOCK_UPSTREAM_PORT || 8811);
export const OPENCODE_PORT = Number(process.env.MOCK_OPENCODE_PORT || 8812);
export const TOKEN_FILE = resolve(process.env.MOCK_TOKEN_FILE || join(STATE_DIR, 'token.txt'));
export const OPENCODE_FILE = resolve(process.env.MOCK_OPENCODE_FILE || join(STATE_DIR, 'opencode.json'));
export const BRIDGE_FILE = resolve(process.env.MOCK_BRIDGE_FILE || join(STATE_DIR, 'bridge.json'));
export const CONTROL_TOPIC = process.env.MOCK_CONTROL_TOPIC || 'relay-control';

export function ensureState() {
  mkdirSync(STATE_DIR, { recursive: true });
}

export function ensureToken() {
  ensureState();
  if (!existsSync(TOKEN_FILE)) {
    writeFileSync(TOKEN_FILE, `${randomBytes(24).toString('hex')}\n`, { mode: 0o600 });
    try { chmodSync(TOKEN_FILE, 0o600); } catch { /* Windows has no mode */ }
  }
  return TOKEN_FILE;
}

export function readToken() {
  return readFileSync(TOKEN_FILE, 'utf8').trim();
}

export function tokenMatches(header) {
  const given = String(header || '').replace(/^Bearer\s+/i, '');
  const want = readToken();
  const a = Buffer.from(given);
  const b = Buffer.from(want);
  return a.length === b.length && timingSafeEqual(a, b);
}

export function sha256(buffer) {
  return createHash('sha256').update(buffer).digest('hex');
}

export function log(scope, message) {
  console.log(`${new Date().toISOString()} [${scope}] ${message}`);
}

export function sleep(ms) {
  return new Promise((resolvePromise) => setTimeout(resolvePromise, ms));
}

export function listen(server, port, host) {
  return new Promise((resolvePromise, reject) => {
    const onError = (err) => reject(err);
    server.once('error', onError);
    server.listen({ port, host }, () => {
      server.off('error', onError);
      resolvePromise();
    });
  });
}

export function readBody(req, limit = 2 * 1024 * 1024) {
  return new Promise((resolvePromise, reject) => {
    const chunks = [];
    let size = 0;
    req.on('data', (chunk) => {
      size += chunk.length;
      if (size > limit) {
        reject(new Error('body too large'));
        req.destroy();
        return;
      }
      chunks.push(chunk);
    });
    req.on('end', () => resolvePromise(Buffer.concat(chunks)));
    req.on('error', reject);
  });
}

export function json(res, status, value, headers = {}) {
  const body = Buffer.from(JSON.stringify(value));
  res.writeHead(status, {
    'content-type': 'application/json',
    'content-length': body.length,
    ...headers,
  });
  res.end(body);
}

export function httpJson({ host = '::1', port, method = 'GET', path = '/', headers = {}, body, timeoutMs = 5000 }) {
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
    req.setTimeout(timeoutMs, () => req.destroy(new Error('timeout')));
    req.on('error', reject);
    if (body !== undefined) req.write(body);
    req.end();
  });
}

export const HOP_BY_HOP = new Set([
  'connection',
  'keep-alive',
  'proxy-authenticate',
  'proxy-authorization',
  'te',
  'trailer',
  'transfer-encoding',
  'upgrade',
]);

export function endToEndHeaders(headers) {
  const out = {};
  for (const [key, value] of Object.entries(headers)) {
    if (!HOP_BY_HOP.has(key.toLowerCase())) out[key] = value;
  }
  return out;
}

export function pidAlive(pid) {
  try { process.kill(pid, 0); return true; } catch { return false; }
}

export function watchParent() {
  const parent = process.ppid;
  const timer = setInterval(() => {
    try { process.kill(parent, 0); } catch { process.exit(0); }
  }, 1000);
  timer.unref();
}
