// SPDX-License-Identifier: MIT OR Apache-2.0

import { mkdirSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';

const directory = resolve(process.env.LILYFORGE_E2E_RESULTS ?? './results');
const executable = process.platform === 'win32' ? 'lilyforge-desktop.exe' : 'lilyforge-desktop';
const now = new Date().toISOString();
mkdirSync(directory, { recursive: true });
writeFileSync(
  resolve(directory, 'desktop-validation-report.json'),
  `${JSON.stringify(
    {
      schemaVersion: 1,
      platform: process.platform,
      architecture: process.arch,
      suite: process.env.LILYFORGE_E2E_SUITE ?? 'smoke',
      startedAt: now,
      finishedAt: now,
      status: 'environment-error',
      exitCode: 1,
      applicationBinary: executable,
      driverProvider: 'embedded',
    },
    null,
    2,
  )}\n`,
  'utf8',
);
