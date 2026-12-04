// Fake OpenCode registration. The relay reads the file and checks the pid.
import http from 'node:http';
import { mkdirSync, unlinkSync, writeFileSync } from 'node:fs';
import { dirname } from 'node:path';
import { OPENCODE_FILE, OPENCODE_PORT, json, listen, log, watchParent } from './common.mjs';

mkdirSync(dirname(OPENCODE_FILE), { recursive: true });

const server = http.createServer((req, res) => {
  json(res, 200, { healthy: true, mock: 'opencode' });
});

watchParent();
await listen(server, OPENCODE_PORT, '127.0.0.1');
writeFileSync(
  OPENCODE_FILE,
  JSON.stringify({
    pid: process.pid,
    port: OPENCODE_PORT,
    url: `http://127.0.0.1:${OPENCODE_PORT}`,
    startedAt: new Date().toISOString(),
  }, null, 2),
  { mode: 0o600 },
);
log('opencode', `ready on 127.0.0.1:${OPENCODE_PORT} pid=${process.pid}`);

process.on('exit', () => {
  try { unlinkSync(OPENCODE_FILE); } catch { /* already gone */ }
});
process.on('SIGTERM', () => process.exit(0));
process.on('SIGINT', () => process.exit(0));
