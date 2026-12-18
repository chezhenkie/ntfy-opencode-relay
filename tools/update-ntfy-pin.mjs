#!/usr/bin/env node
// Rewrites rust/crates/native/ntfy-pin.json for one upstream release, and
// syncs the other pin copies: ARG NTFY_VERSION / ARG NTFY_SHA256 in
// container/Dockerfile and the ntfy version comment in container/server.yml.
//
// The archive checksums come from the release's checksums.txt; the binary
// checksums are computed from the extracted member, because upstream does not
// publish them. Usage: node tools/update-ntfy-pin.mjs 2.38.2

import { spawnSync } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const PIN = path.join(HERE, '..', 'rust', 'crates', 'native', 'ntfy-pin.json');
const DOCKERFILE = path.join(HERE, '..', 'container', 'Dockerfile');
const SERVER_YML = path.join(HERE, '..', 'container', 'server.yml');
// The release targets this project bundles. Add a row when a target ships.
const PLATFORMS = [
  { os: 'windows', arch: 'amd64', kind: 'zip', binary: 'ntfy.exe' },
  { os: 'linux', arch: 'amd64', kind: 'tar.gz', binary: 'ntfy' },
];

function sha256(bytes) {
  return crypto.createHash('sha256').update(bytes).digest('hex');
}

function runToMember(command, args, out) {
  const fd = fs.openSync(out, 'w');
  try {
    const result = spawnSync(command, args, { stdio: ['ignore', fd, 'pipe'] });
    if (result.error) {
      result.error.stderr = '';
      throw result.error;
    }
    if (result.status !== 0) {
      const stderr = result.stderr ? result.stderr.toString() : '';
      const error = new Error(`${command} exited ${result.status}: ${stderr.trim()}`);
      error.stderr = stderr;
      error.status = result.status;
      throw error;
    }
  } finally {
    fs.closeSync(fd);
  }
}

function member(archive, kind, name, work) {
  const out = path.join(work, 'member');
  if (kind === 'zip') {
    try {
      runToMember('unzip', ['-p', archive, name], out);
    } catch (error) {
      const detail = error.stderr ? error.stderr.toString().trim() : error.message;
      console.error(`unzip failed for ${name}: ${detail}; falling back to tar`);
      runToMember('tar', ['-xOf', archive, name], out);
    }
  } else {
    runToMember('tar', ['-xzf', archive, '-O', name], out);
  }
  return out;
}

function replaceOnce(file, pattern, replacement, label) {
  const text = fs.readFileSync(file, 'utf8');
  const globalPattern = new RegExp(
    pattern.source,
    pattern.flags.includes('g') ? pattern.flags : `${pattern.flags}g`,
  );
  const matches = [...text.matchAll(globalPattern)];
  if (matches.length !== 1) {
    throw new Error(`${label}: expected exactly one match in ${file}, found ${matches.length}`);
  }
  fs.writeFileSync(file, text.replace(globalPattern, replacement));
  console.log(`synced ${label}: ${file}`);
}

function syncPinCopies(version, assets) {
  const linux = assets.find((asset) => asset.os === 'linux' && asset.arch === 'amd64');
  if (!linux) throw new Error('linux amd64 asset missing from pin data');
  replaceOnce(DOCKERFILE, /^ARG NTFY_VERSION=.*$/m, `ARG NTFY_VERSION=${version}`, 'Dockerfile NTFY_VERSION');
  replaceOnce(DOCKERFILE, /^ARG NTFY_SHA256=.*$/m, `ARG NTFY_SHA256=${linux.sha256}`, 'Dockerfile NTFY_SHA256');
  replaceOnce(
    SERVER_YML,
    /^# ntfy \d+\.\d+\.\d+ has no cache-size key;.*$/m,
    `# ntfy ${version} has no cache-size key; the message cache is bounded by time only.`,
    'server.yml ntfy version',
  );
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
    syncPinCopies(version, assets);
  } finally {
    fs.rmSync(work, { recursive: true, force: true });
  }
}

main().catch((error) => {
  console.error(`FAIL ${error.message}`);
  process.exit(1);
});
