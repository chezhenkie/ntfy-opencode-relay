// Rebuild the published pages under docs\github-page-html-files.
//
// Steps: convert every chapter and specsheet page into the docs folder, move
// the outputs into the published folder, point their .md links at the .html
// siblings, and check that every local link resolves. The hand-built site
// index at docs\index.html is preserved: the converter would overwrite it from
// docs\index.md.
//
// The converter is a local tool. Set FOTON_MD_HTML to its path; there is no
// default, so a machine-specific layout is never baked into this script.
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const repo = resolve(here, "..");
const docs = join(repo, "docs");
const published = join(docs, "github-page-html-files");
const converter = process.env.FOTON_MD_HTML || "";

if (!converter) {
  console.error("FAIL FOTON_MD_HTML is not set: set FOTON_MD_HTML to the converter path");
  process.exit(1);
}
if (!existsSync(converter)) {
  console.error(`FAIL converter not found: ${converter} (from FOTON_MD_HTML)`);
  process.exit(1);
}

const index = join(docs, "index.html");
const indexBackupName = "index.handbuilt.tmp.html";
const indexBackup = join(docs, indexBackupName);
const hadIndex = existsSync(index);
if (hadIndex) copyFileSync(index, indexBackup);

// A converter failure exits through this path, so the hand-built index is put
// back and the backup is removed even when the build stops halfway.
function restoreIndex() {
  if (hadIndex && existsSync(indexBackup)) copyFileSync(indexBackup, index);
  if (existsSync(indexBackup)) rmSync(indexBackup);
}

function convert(target) {
  const run = spawnSync(converter, ["--target", target], { encoding: "utf8" });
  if (run.error || run.status !== 0) {
    const detail = [
      run.error ? `error=${run.error.message}` : "",
      `status=${run.status}`,
      run.stdout || "",
      run.stderr || "",
    ]
      .filter(Boolean)
      .join("\n");
    throw new Error(`convert ${target} failed\n${detail}`);
  }
  return (run.stdout || "").trim().split("\n").pop();
}

function movePages(from, to) {
  mkdirSync(to, { recursive: true });
  let moved = 0;
  for (const entry of readdirSync(from, { withFileTypes: true })) {
    if (!entry.isFile() || !entry.name.endsWith(".html")) continue;
    if (from === docs && (entry.name === "index.html" || entry.name === indexBackupName)) continue;
    copyFileSync(join(from, entry.name), join(to, entry.name));
    rmSync(join(from, entry.name));
    moved += 1;
  }
  return moved;
}

let result = 0;
try {
  const chapterNote = convert(docs);
  const specsheetNote = convert(join(docs, "specsheet"));

  const chapters = movePages(docs, published);
  const specsheets = movePages(join(docs, "specsheet"), join(published, "specsheet"));

  let rewritten = 0;
  function relink(dir) {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const full = join(dir, entry.name);
      if (entry.isDirectory()) {
        relink(full);
        continue;
      }
      if (!entry.name.endsWith(".html")) continue;
      const before = readFileSync(full, "utf8");
      const after = before.replace(/href="([^"]+?)\.md(#[^"]*)?"/g, (match, base, anchor) => {
        if (/^(https?:|\/|\.\.\/)/.test(base)) return match;
        rewritten += 1;
        return `href="${base}.html${anchor || ""}"`;
      });
      if (after !== before) writeFileSync(full, after);
    }
  }

  relink(published);

  let links = 0;
  const missing = [];
  function check(dir) {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const full = join(dir, entry.name);
      if (entry.isDirectory()) {
        check(full);
        continue;
      }
      if (!entry.name.endsWith(".html")) continue;
      const text = readFileSync(full, "utf8");
      for (const match of text.matchAll(/href="([^"]+)"/g)) {
        const target = match[1];
        if (/^(https?:|mailto:|#|\/)/.test(target)) continue;
        const clean = target.split("#")[0].split("?")[0];
        if (!clean) continue;
        links += 1;
        if (!existsSync(resolve(dirname(full), clean))) {
          missing.push(`${relative(published, full)} -> ${target}`);
        }
      }
    }
  }

  check(published);

  console.log(`chapters=${chapters} specsheet=${specsheets} relinked=${rewritten}`);
  if (chapterNote) console.log(`  ${chapterNote}`);
  if (specsheetNote) console.log(`  ${specsheetNote}`);
  console.log(`links=${links} missing=${missing.length}`);
  for (const line of missing) console.log(`  MISSING ${line}`);
  if (missing.length > 0) result = 1;
} catch (error) {
  console.error(`FAIL ${error.message}`);
  result = 1;
} finally {
  restoreIndex();
}
process.exitCode = result;
