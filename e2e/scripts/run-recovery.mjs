// SPDX-License-Identifier: MIT OR Apache-2.0

import { spawnSync } from 'node:child_process';
import { copyFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const reportSuite = process.env.LILYFORGE_E2E_SUITE === 'full' ? 'full' : 'recovery';
const directory = resolve(process.env.LILYFORGE_E2E_RESULTS ?? fileURLToPath(new URL('../results', import.meta.url)));

function run(phase, keepState) {
  const result = spawnSync(
    process.platform === 'win32' ? 'npx.cmd' : 'npx',
    ['wdio', 'run', './wdio.conf.ts', '--suite', 'recovery'],
    {
      cwd: new URL('..', import.meta.url),
      env: {
        ...process.env,
        LILYFORGE_E2E_SUITE: 'recovery',
        LILYFORGE_E2E_REPORT_SUITE: reportSuite,
        LILYFORGE_E2E_RECOVERY_PHASE: phase,
        LILYFORGE_E2E_KEEP_STATE: keepState ? '1' : '0',
      },
      stdio: 'inherit',
      // Node cannot spawn a `.cmd` file directly on Windows without going through a shell — it
      // fails immediately with no child process ever starting, before any wdio output exists.
      // macOS/Linux never needed this (a `false` here is a documented no-op there).
      shell: process.platform === 'win32',
    },
  );
  if (result.error) {
    // A spawn failure (as opposed to the child running and exiting non-zero) previously hit the
    // bare `result.status ?? 1` fallback below with the real cause discarded — undiagnosable from
    // CI output alone, which is exactly what happened on the first real hosted Windows dispatch.
    console.error(`run-recovery: failed to launch the ${phase} phase:`, result.error);
    process.exit(1);
  }
  // Both launches share the same recovery state, but each keeps its own result evidence.
  copyFileSync(resolve(directory, 'desktop-validation-report.json'),
    resolve(directory, `desktop-validation-${phase}-report.json`));
  if (result.status !== 0) {
    process.exit(result.status ?? 1);
  }
}

// The first app is deliberately terminated by the provider after the dirty-buffer spec. The
// second launch preserves that isolated state and proves the unclean marker and journal are read.
run('dirty', false);
run('restore', true);
