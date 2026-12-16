// SPDX-License-Identifier: MIT OR Apache-2.0

import { spawnSync } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { release } from 'node:os';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { SUITES, sourceIdentity, binaryIdentity, qualificationStatus } from './qualification.mjs';

const root = fileURLToPath(new URL('../..', import.meta.url));
const directory = resolve(process.env.LILYFORGE_E2E_RESULTS ?? resolve(root, 'e2e/results'));
let binary;
const startedAt = new Date().toISOString();
const candidate = sourceIdentity(root);
const stages = [];
let applicationSha256 = '';
let status = 'environment-error';

function run(command, args, options = {}) {
  const result = spawnSync(command, args, { cwd: root, stdio: 'inherit', ...options,
    shell: process.platform === 'win32' && command.endsWith('.cmd') });
  if (result.error) throw result.error;
  return result.status ?? 1;
}

try {
  const metadata = spawnSync('cargo', ['metadata', '--locked', '--no-deps', '--format-version', '1'],
    { cwd: root, encoding: 'utf8' });
  if (metadata.error) throw metadata.error;
  if (metadata.status !== 0) throw new Error('could not identify the Cargo build output');
  binary = resolve(JSON.parse(metadata.stdout).target_directory, 'debug',
    process.platform === 'win32' ? 'lilyforge-desktop.exe' : 'lilyforge-desktop');
  if (process.env.LILYFORGE_E2E_BINARY && resolve(root, process.env.LILYFORGE_E2E_BINARY) !== binary)
    throw new Error('full qualification must use the executable produced by its own Cargo build');
  const npm = process.platform === 'win32' ? 'npm.cmd' : 'npm';
  if (run(npm, ['--prefix', 'apps/lilyforge', 'run', 'build', '--', '--mode', 'e2e']) !== 0)
    throw new Error('the candidate frontend build failed');
  if (run('cargo', ['build', '--locked', '--package', 'lilyforge', '--features', 'e2e']) !== 0)
    throw new Error('the candidate desktop build failed');
  applicationSha256 = binaryIdentity(binary);
  if (sourceIdentity(root).sourceSha256 !== candidate.sourceSha256) {
    status = 'candidate-changed';
    throw new Error('candidate inputs changed during the build');
  }
  for (const name of SUITES) {
    const result = spawnSync(npm, ['run', `test:${name}`], {
      cwd: resolve(root, 'e2e'), stdio: 'inherit', shell: process.platform === 'win32',
      env: { ...process.env, LILYFORGE_E2E_SUITE: name, LILYFORGE_E2E_BINARY: binary,
        LILYFORGE_E2E_RESULTS: resolve(directory, name) },
    });
    stages.push({ name, status: result.error ? 'environment-error' : result.status === 0 ? 'pass' : 'fail',
      exitCode: result.status ?? 1 });
    if (result.error || result.status !== 0) break;
  }
  status = qualificationStatus(stages, candidate.sourceSha256, sourceIdentity(root).sourceSha256,
    applicationSha256, binaryIdentity(binary));
} catch (error) {
  console.error(`qualification: ${error.message}`);
}
mkdirSync(directory, { recursive: true });
writeFileSync(resolve(directory, 'candidate-qualification-report.json'), `${JSON.stringify({
  schemaVersion: 1, platform: process.platform, architecture: process.arch, osRelease: release(),
  nodeVersion: process.version, startedAt, finishedAt: new Date().toISOString(), candidate,
  applicationSha256, status, stages,
}, null, 2)}\n`);
process.exitCode = status === 'pass' ? 0 : 1;
