// Fake ntfy upstream on [::1]:8811. Health, echo publish, and SSE.
import http from 'node:http';
import {
  UPSTREAM_PORT,
  httpJson,
  json,
  listen,
  log,
  readBody,
  sha256,
  sleep,
  watchParent,
} from './common.mjs';

const startedAt = new Date().toISOString();

const server = http.createServer(async (req, res) => {
  const url = new URL(req.url, 'http://upstream');
  try {
    if (url.pathname === '/v1/health') {
      json(res, 200, { healthy: true, mock: 'ntfy' });
      return;
    }
    if (url.pathname === '/v1/upstream/status') {
      json(res, 200, { up: true, pid: process.pid, port: UPSTREAM_PORT, startedAt });
      return;
    }
    if (req.method === 'GET' && url.pathname === '/v1/test/sse') {
      res.writeHead(200, {
        'content-type': 'text/event-stream',
        'cache-control': 'no-cache',
        connection: 'keep-alive',
      });
      for (let n = 1; n <= 3; n += 1) {
        res.write(`data: {"n":${n}}\n\n`);
        await sleep(100);
      }
      res.end();
      return;
    }
    if (req.method === 'POST' || req.method === 'PUT' || req.method === 'PATCH') {
      const body = await readBody(req);
      const topic = url.pathname === '/' ? null : decodeURIComponent(url.pathname.slice(1));
      log('ntfy', `${req.method} ${url.pathname} ${body.length} bytes`);
      json(res, 200, {
        mock: 'ntfy',
        topic,
        method: req.method,
        path: url.pathname,
        bytes: body.length,
        sha256: sha256(body),
        at: new Date().toISOString(),
      });
      return;
    }
    if (req.method === 'GET' && url.pathname.startsWith('/v1/')) {
      json(res, 200, { mock: 'ntfy', path: url.pathname });
      return;
    }
    json(res, 200, { mock: 'ntfy', method: req.method, path: url.pathname });
  } catch (err) {
    if (!res.headersSent) json(res, 500, { error: err.message });
    else res.destroy();
  }
});

watchParent();
await listen(server, UPSTREAM_PORT, '::1');
log('ntfy', `upstream up on [::1]:${UPSTREAM_PORT} pid=${process.pid}`);

process.on('SIGTERM', () => process.exit(0));
process.on('SIGINT', () => process.exit(0));
