// SPDX-License-Identifier: MIT OR Apache-2.0

import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { resolve } from 'node:path';

export const SUITES = ['smoke', 'recovery', 'project', 'safe-mode', 'authoring'];

// Runtime and qualification inputs, including the embedded manual and the worked example.
// Generated evidence is not an executable input.
const INPUTS = ['Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml', 'layers.toml', '.gitattributes', 'crates', 'apps',
  'packages', 'fixtures', 'e2e', 'docs/book', 'examples/inspection-tour',
  '.github/workflows/desktop-qualification.yml'];

export function sourceIdentity(root) {
  const paths = execFileSync('git', ['ls-files', '-z', '--cached', '--others', '--exclude-standard',
    '--', ...INPUTS], { cwd: root, encoding: 'utf8' }).split('\0').filter(Boolean);
  const files = [...new Set(paths)].filter((path) => !path.startsWith('apps/lilyforge/src-tauri/gen/')).sort();
  const present = files.filter((path) => existsSync(resolve(root, path)));
  // Git applies the checkout's clean filters, so CRLF checkouts identify the same source as LF
  // checkouts. No shell expansion and no object writes: hash-object is read-only without -w.
  const blobs = execFileSync('git', ['hash-object', '--stdin-paths'], {
    cwd: root, input: `${present.map((path) => JSON.stringify(path)).join('\n')}\n`,
    encoding: 'utf8', maxBuffer: 8 * 1024 * 1024,
  }).trim().split('\n');
  const byPath = new Map(present.map((path, index) => [path, blobs[index]]));
  const hash = createHash('sha256').update('LilyForge candidate source v1\0');
  for (const path of files) hash.update(`${path}\0${byPath.get(path) ?? 'deleted'}\0`);
  return {
    revision: execFileSync('git', ['rev-parse', 'HEAD'], { cwd: root, encoding: 'utf8' }).trim(),
    dirty: execFileSync('git', ['status', '--porcelain', '--', ...INPUTS], {
      cwd: root, encoding: 'utf8',
    }).trim() !== '',
    sourceSha256: hash.digest('hex'),
    sourceFiles: files.length,
  };
}

export function binaryIdentity(path) {
  return createHash('sha256').update(readFileSync(path)).digest('hex');
}

export function qualificationStatus(stages, sourceBefore, sourceAfter, binaryBefore, binaryAfter) {
  if (sourceBefore !== sourceAfter || binaryBefore !== binaryAfter) return 'candidate-changed';
  if (stages.some((stage) => stage.status === 'environment-error')) return 'environment-error';
  if (stages.length !== SUITES.length || new Set(stages.map((stage) => stage.name)).size !== SUITES.length
    || stages.some((stage) => stage.status !== 'pass' || stage.exitCode !== 0)
    || SUITES.some((name) => !stages.some((stage) => stage.name === name))) return 'fail';
  return 'pass';
}

export function comparePlatforms(reports) {
  const platforms = ['darwin', 'win32', 'linux'];
  const problems = [];
  for (const platform of platforms) {
    const matches = reports.filter((report) => report.platform === platform);
    if (matches.length !== 1) problems.push(`${platform}: expected exactly one qualification report`);
  }
  const source = reports[0]?.candidate?.sourceSha256;
  for (const report of reports) {
    if (!platforms.includes(report.platform)) problems.push(`${report.platform}: unsupported platform`);
    if (report.schemaVersion !== 1 || report.status !== 'pass') problems.push(`${report.platform}: qualification did not pass`);
    if (!/^[0-9a-f]{64}$/.test(report.candidate?.sourceSha256 ?? '')
      || report.candidate.sourceSha256 !== source) problems.push(`${report.platform}: different candidate source`);
    if (!/^[0-9a-f]{64}$/.test(report.applicationSha256 ?? '')) problems.push(`${report.platform}: missing binary identity`);
    if (qualificationStatus(report.stages ?? [], source, source, '', '') !== 'pass')
      problems.push(`${report.platform}: incomplete or failing stages`);
  }
  return { status: problems.length ? 'fail' : 'pass', sourceSha256: source ?? null, problems };
}
