// SPDX-License-Identifier: MIT OR Apache-2.0

import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, writeFileSync, rmSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { SUITES, comparePlatforms, qualificationStatus, sourceIdentity } from './qualification.mjs';

const hash = 'a'.repeat(64);
const stages = SUITES.map((name) => ({ name, status: 'pass', exitCode: 0 }));
const report = (platform) => ({ schemaVersion: 1, platform, status: 'pass',
  candidate: { sourceSha256: hash }, applicationSha256: 'b'.repeat(64), stages });

test('all stages on one unchanged candidate are necessary for a platform pass', () => {
  assert.equal(qualificationStatus(stages, hash, hash, hash, hash), 'pass');
  assert.equal(qualificationStatus(stages.slice(1), hash, hash, hash, hash), 'fail');
  assert.equal(qualificationStatus([...stages, stages[0]], hash, hash, hash, hash), 'fail');
  assert.equal(qualificationStatus([{ ...stages[0], status: 'fail', exitCode: 1 }, ...stages.slice(1)],
    hash, hash, hash, hash), 'fail');
});

test('a source or binary change invalidates otherwise passing scenarios', () => {
  assert.equal(qualificationStatus(stages, hash, 'different', hash, hash), 'candidate-changed');
  assert.equal(qualificationStatus(stages, hash, hash, hash, 'different'), 'candidate-changed');
});

test('three actual complete platform reports must identify the same source', () => {
  const reports = ['darwin', 'win32', 'linux'].map(report);
  assert.equal(comparePlatforms(reports).status, 'pass');
  assert.equal(comparePlatforms(reports.slice(1)).status, 'fail');
  assert.equal(comparePlatforms([...reports, report('linux')]).status, 'fail');
  reports[1] = { ...reports[1], candidate: { sourceSha256: 'c'.repeat(64) } };
  assert.equal(comparePlatforms(reports).status, 'fail');
});

test('a declared pass cannot conceal a failed or absent stage', () => {
  const reports = ['darwin', 'win32', 'linux'].map(report);
  reports[2] = { ...reports[2], stages: stages.slice(0, -1) };
  assert.equal(comparePlatforms(reports).status, 'fail');
  reports[2] = { ...reports[2], status: 'environment-error', stages };
  assert.equal(comparePlatforms(reports).status, 'fail');
});

test('source identity includes unstaged and new runtime inputs but excludes generated evidence', () => {
  const root = mkdtempSync(join(tmpdir(), 'lilyforge-candidate-'));
  try {
    execFileSync('git', ['init', '--quiet', root]);
    writeFileSync(join(root, 'Cargo.toml'), '[workspace]\n');
    execFileSync('git', ['add', '.'], { cwd: root });
    execFileSync('git', ['-c', 'user.name=Test', '-c', 'user.email=test@example.invalid',
      '-c', 'commit.gpgsign=false', 'commit', '--quiet', '-m', 'fixture'], { cwd: root });
    const before = sourceIdentity(root);
    writeFileSync(join(root, 'Cargo.toml'), '[workspace]\nmembers=[]\n');
    assert.notEqual(sourceIdentity(root).sourceSha256, before.sourceSha256);
    mkdirSync(join(root, 'apps'));
    writeFileSync(join(root, 'apps', 'new.rs'), 'fn main() {}\n');
    const withNewFile = sourceIdentity(root);
    assert.equal(withNewFile.sourceFiles, 2);
    assert.equal(withNewFile.dirty, true);
    mkdirSync(join(root, 'target'));
    writeFileSync(join(root, 'target', 'report.json'), '{}');
    assert.equal(sourceIdentity(root).sourceSha256, withNewFile.sourceSha256);
    mkdirSync(join(root, 'apps', 'lilyforge', 'src-tauri', 'gen'), { recursive: true });
    writeFileSync(join(root, 'apps', 'lilyforge', 'src-tauri', 'gen', 'schema.json'), '{}');
    assert.equal(sourceIdentity(root).sourceSha256, withNewFile.sourceSha256);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('Git checkout line endings do not split an otherwise identical candidate', () => {
  const root = mkdtempSync(join(tmpdir(), 'lilyforge-candidate-eol-'));
  try {
    execFileSync('git', ['init', '--quiet', root]);
    writeFileSync(join(root, '.gitattributes'), '* text=auto\n');
    writeFileSync(join(root, 'Cargo.toml'), '[workspace]\nmembers=[]\n');
    execFileSync('git', ['add', '.'], { cwd: root });
    execFileSync('git', ['-c', 'user.name=Test', '-c', 'user.email=test@example.invalid',
      '-c', 'commit.gpgsign=false', 'commit', '--quiet', '-m', 'fixture'], { cwd: root });
    const lf = sourceIdentity(root).sourceSha256;
    writeFileSync(join(root, 'Cargo.toml'), '[workspace]\r\nmembers=[]\r\n');
    assert.equal(sourceIdentity(root).sourceSha256, lf);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
