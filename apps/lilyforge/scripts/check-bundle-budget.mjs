#!/usr/bin/env node
// SPDX-License-Identifier: GPL-3.0-or-later

// Stable, platform-independent performance gate: every production JavaScript chunk is measured
// after Vite has minified it. Runtime frame times are intentionally reported, not gated, because they
// require a real desktop webview and are too sensitive to host scheduling for CI.

import { gzipSync } from 'node:zlib';
import { readdir, readFile, stat } from 'node:fs/promises';

const ASSETS = new URL('../dist/assets/', import.meta.url);
const CHUNK_PATTERN = /\.js$/;
const MAX_CHUNK_BYTES = 4_200_000;
const MAX_CHUNK_GZIP_BYTES = 1_150_000;
// All emitted assets, JavaScript, CSS and fonts together. Set by the performance budget at 5,000,000 B over a
// measured 4,653,000 B and raised to 5,600,000 B when restoring Monaco's completion widget pushed the
// measured total to 5,297,960 B: the suggest controller, the snippet controller it depends on, and
// Monaco's codicon font, which no earlier import had bundled; and to 6,200,000 B when restoring the
// editor contributions behind go-to-definition, hover, find and the rest measured 5,880,637 B; and
// to 6,300,000 B when the new-project wizard's instrument search and radio cards measured 6,214,007 B.
// `docs/PERFORMANCE.md` records each measurement; the per-chunk limits above did not move.
const MAX_TOTAL_BYTES = 6_300_000;

/** The versions of DOMPurify in `source`, read from the `DOMPurify.version = "…"` each copy sets. */
function sanitizerVersions(source) {
  if (!source.includes('SAFE_FOR_TEMPLATES')) return [];
  return [...source.matchAll(/\.version=["'`](\d+\.\d+\.\d+)["'`]/g)].map(([, version]) => version);
}

/** Monaco ships an older copy of DOMPurify, which `vite.config.ts` replaces. Fail if it is back. */
async function checkSanitizer(chunks) {
  const manifest = new URL('../node_modules/dompurify/package.json', import.meta.url);
  const { version } = JSON.parse(await readFile(manifest, 'utf8'));
  const shipped = chunks.flatMap((chunk) => chunk.sanitizers);
  if (shipped.length !== 1 || shipped[0] !== version) {
    throw new Error(
      `the bundle must hold DOMPurify ${version} and no other copy; found ${shipped.join(', ') || 'none'}`,
    );
  }
  console.log(`bundle-budget: DOMPurify ${version}`);
}

async function main() {
  const names = await readdir(ASSETS);
  const chunkNames = names.filter((name) => CHUNK_PATTERN.test(name));
  if (chunkNames.length === 0) {
    throw new Error('could not find a Vite JavaScript chunk in dist/assets; run npm run build first');
  }

  // `new URL(name, ASSETS)`, matching the `readFile` below, rather than joining onto
  // `ASSETS.pathname`. On Windows that pathname is `/C:/Users/...` — with a leading slash — and
  // joining onto it produced `\C:\Users\...`, which `stat` then resolved against the current
  // drive as `C:\C:\Users\...` and could not find. POSIX pathnames are usable as paths, so this
  // only ever failed on Windows, where the gate had never completed a run.
  const sizes = await Promise.all(names.map(async (name) => (await stat(new URL(name, ASSETS))).size));
  const chunks = await Promise.all(chunkNames.map(async (name) => {
    const bytes = await readFile(new URL(name, ASSETS));
    return {
      name,
      raw: bytes.length,
      gzip: gzipSync(bytes, { level: 9 }).length,
      sanitizers: sanitizerVersions(bytes.toString('utf8')),
    };
  }));
  const largestRaw = chunks.reduce((largest, chunk) => chunk.raw > largest.raw ? chunk : largest);
  const largestGzip = chunks.reduce((largest, chunk) => chunk.gzip > largest.gzip ? chunk : largest);
  const totalBytes = sizes.reduce((total, size) => total + size, 0);
  const violations = [
    ['largest chunk raw', largestRaw.raw, MAX_CHUNK_BYTES],
    ['largest chunk gzip', largestGzip.gzip, MAX_CHUNK_GZIP_BYTES],
    ['all assets raw', totalBytes, MAX_TOTAL_BYTES],
  ].filter(([, actual, limit]) => actual > limit);

  console.log(
    `bundle-budget: largest-raw=${largestRaw.name}:${largestRaw.raw} ` +
    `largest-gzip=${largestGzip.name}:${largestGzip.gzip} total=${totalBytes}`,
  );
  if (violations.length > 0) {
    throw new Error(
      `bundle budget exceeded: ${violations.map(([name, actual, limit]) => `${name} ${actual} > ${limit}`).join('; ')}`,
    );
  }
  await checkSanitizer(chunks);
}

await main();
