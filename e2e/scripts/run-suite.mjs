// SPDX-License-Identifier: MIT OR Apache-2.0

import { spawnSync } from 'node:child_process';

/**
 * Runs one `wdio` suite with `LILYFORGE_E2E_SUITE` pinned to that suite for the child process,
 * regardless of what an outer invocation already set it to.
 *
 * `wdio.conf.ts` reads `LILYFORGE_E2E_SUITE` (env) *before* the `--suite` CLI flag when deciding
 * which fixtures to seed and where state lives — deliberately, so `run-recovery.mjs` can force its
 * two phases through the same `--suite recovery` selection while still telling `onPrepare` which
 * phase it is. That same precedence became a bug for a plain `wdio run --suite <name>` command
 * once test:full's own hosted CI job sets `LILYFORGE_E2E_SUITE=full` at the *job* level
 * (`desktop-qualification.yml`'s `env:` block): every child process inherits that, so `--suite
 * project`/`--suite safe-mode` picked the right *spec files* but `onPrepare`'s `suite === 'project'`
 * check never matched, silently seeding no fixture at all — confirmed on real hosted Linux CI:
 * every `project`-suite spec failed because the seeded project simply didn't
 * exist. This wrapper is the fix, applied the same way `run-recovery.mjs` already had to.
 */

const suite = process.argv[2];
if (!suite) {
  console.error('usage: node run-suite.mjs <suite-name>');
  process.exit(1);
}

// The report schema's `suite` enum (e2e/schema/desktop-validation-report.schema.json) is
// `smoke | recovery | project | safe-mode | full` — when this runs as one stage of `test:full`
// (LILYFORGE_E2E_SUITE already `full` from an outer invocation), the report should say `full`,
// the same convention `run-recovery.mjs`'s own `reportSuite` already establishes.
const reportSuite = process.env.LILYFORGE_E2E_SUITE === 'full' ? 'full' : suite;

const result = spawnSync(
  process.platform === 'win32' ? 'npx.cmd' : 'npx',
  ['wdio', 'run', './wdio.conf.ts', '--suite', suite],
  {
    cwd: new URL('..', import.meta.url),
    env: {
      ...process.env,
      LILYFORGE_E2E_SUITE: suite,
      LILYFORGE_E2E_REPORT_SUITE: reportSuite,
    },
    stdio: 'inherit',
    // Node cannot spawn a `.cmd` file directly on Windows without going through a shell — see
    // the identical fix in run-recovery.mjs.
    shell: process.platform === 'win32',
  },
);
if (result.error) {
  console.error(`run-suite: failed to launch suite "${suite}":`, result.error);
  process.exit(1);
}
if (result.status !== 0) {
  process.exit(result.status ?? 1);
}
