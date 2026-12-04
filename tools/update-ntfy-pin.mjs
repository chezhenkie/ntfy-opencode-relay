#!/usr/bin/env node
// Rewrites rust/crates/native/ntfy-pin.json for one upstream release.
//
// The archive checksums come from the release's checksums.txt; the binary
// checksums are computed from the extracted member, because upstream does not
// publish them. Usage: node tools/update-ntfy-pin.mjs 2.38.2

import { execFileSync } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const PIN = path.join(HERE, '..', 'rust', 'crates', 'native', 'ntfy-pin.json');
// The release targets this project bundles. Add a row when a target ships.
const PLATFORMS = [
  { os: 'windows', arch: 'amd64', kind: 'zip', binary: 'ntfy.exe' },
  { os: 'linux', arch: 'amd64', kind: 'tar.gz', binary: 'ntfy' },
];

function sha256(bytes) {
  return crypto.createHash('sha256').update(bytes).digest('hex');
}

function member(archive, kind, name, work) {
  const out = path.join(work, 'member');
  if (kind === 'zip') {
    try {
      execFileSync('unzip', ['-p', archive, name], { stdio: ['ignore', fs.openSync(out, 'w'), 'ignore'] });
    } catch {
      execFileSync('tar', ['-xOf', archive, name], { stdio: ['ignore', fs.openSync(out, 'w'), 'ignore'] });
    }
  } else {
    execFileSync('tar', ['-xzf', archive, '-O', name], {
      stdio: ['ignore', fs.openSync(out, 'w'), 'ignore'],
    });
  }
  return out;
}

async function main() {
  const version = process.argv[2];
  if (!version || !/^\d+\.\d+\.\d+$/.test(version)) {
    console.error('usage: node tools/update-ntfy-pin.mjs <version>');
    process.exit(2);
  }
  const base = `https://github.com/binwiederhier/ntfy/releases/download/v${version}`;
  const checksums = await (await fetch(`${base}/checksums.txt`)).text();
  const work = fs.mkdtempSync(path.join(os.tmpdir(), 'ntfy-pin-'));
  const assets = [];
  try {
    for (const platform of PLATFORMS) {
      const file = `ntfy_${version}_${platform.os}_${platform.arch}.${platform.kind}`;
      const expected = (checksums.split('\n').find((line) => line.endsWith(`  ${file}`)) || '').split(' ')[0];
      if (!/^[0-9a-f]{64}$/.test(expected)) {
        throw new Error(`${file} is not listed in checksums.txt`);
      }
      const archive = path.join(work, file);
      const response = await fetch(`${base}/${file}`);
      if (!response.ok) throw new Error(`${file}: HTTP ${response.status}`);
      const bytes = Buffer.from(await response.arrayBuffer());
      const actual = sha256(bytes);
      if (actual !== expected) {
        throw new Error(`${file}: checksum ${actual}, release says ${expected}`);
      }
      fs.writeFileSync(archive, bytes);
      const memberPath = member(
        archive,
        platform.kind,
        `ntfy_${version}_${platform.os}_${platform.arch}/${platform.binary}`,
        work,
      );
      const binarySha = sha256(fs.readFileSync(memberPath));
      assets.push({
        os: platform.os,
        arch: platform.arch,
        file,
        sha256: expected,
        binary: platform.binary,
        binarySha256: binarySha,
        kind: platform.kind,
      });
      console.log(`${file} ${expected} ${binarySha}`);
    }
    const text = `${JSON.stringify({ version, assets }, null, 2)}\n`;
    fs.writeFileSync(PIN, text);
    console.log(`wrote ${PIN}`);
  } finally {
    fs.rmSync(work, { recursive: true, force: true });
  }
}

main().catch((error) => {
  console.error(`FAIL ${error.message}`);
  process.exit(1);
});
