// Shared plumbing for smoke.mjs and front.mjs: token-file resolution and
// reading, the small formatting helpers, and the HTTP request wrapper.
// Each suite keeps its own argument parsing and checks, because their
// defaults and URL rules differ (per-request timeout, http-only front URL).
import fs from 'node:fs';
import path from 'node:path';
import { randomBytes } from 'node:crypto';

export const DEFAULT_BASE_URL =
  process.platform === 'win32' ? 'http://[::1]:8810' : 'http://127.0.0.1:8810';

export function tokenFileDefault(repoRoot) {
  if (process.env.NTFY_TOKEN_FILE) return path.resolve(process.env.NTFY_TOKEN_FILE);
  if (process.env.NTFY_RELAY_HOME) return path.join(process.env.NTFY_RELAY_HOME, 'ntfy-token.txt');
  if (process.env.LOCALAPPDATA) return path.join(process.env.LOCALAPPDATA, 'ntfy-relay', 'ntfy-token.txt');
  return path.join(repoRoot, 'bin', 'ntfy-relay', 'ntfy-token.txt');
}

export function readToken(file, repoRoot) {
  const resolved = file || tokenFileDefault(repoRoot);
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

export function short(value) {
  return String(value && value.message ? value.message : value).replace(/\s+/g, ' ').slice(0, 300);
}

export function assert(condition, message) {
  if (!condition) throw new Error(message);
}

export function marker(prefix, label) {
  return `${prefix}-${label}-${Date.now().toString(36)}-${randomBytes(3).toString('hex')}`;
}

export function encodeTopic(topic) {
  return encodeURIComponent(topic);
}

export function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

export function createRequest(defaultTimeoutMs) {
  return async function request(method, url, options = {}) {
    const headers = { ...(options.headers || {}) };
    if (options.token) headers.authorization = `Bearer ${options.token}`;
    let response;
    try {
      response = await fetch(url, {
        method,
        headers,
        body: options.body,
        redirect: 'manual',
        signal: AbortSignal.timeout(options.timeoutMs || defaultTimeoutMs),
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
  };
}
