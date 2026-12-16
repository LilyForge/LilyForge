// SPDX-License-Identifier: GPL-3.0-or-later

import { defineConfig, devices } from '@playwright/test';

/**
 * A deterministic browser-rendering
 * harness for presentation regression only — screenshots of `harness.html`
 * (`src/test/harness/`), never a proxy for the real Tauri IPC bridge or for domain correctness
 * (that stays covered by the existing Rust/bridge/integration tests).
 *
 * Determinism, per the explicit checklist:
 * - fixed Chromium version — from this package's own pinned `@playwright/test`/`playwright`
 *   devDependency, not whatever happens to be on a contributor's machine;
 * - fixed viewport/device-scale-factor — set per-project below, not the OS window size;
 * - reduced motion — `contextOptions.reducedMotion`;
 * - deterministic locale/theme — the harness's own `?locale=`/`?theme=` query params
 *   (`WorkbenchHarness.tsx`), not a browser-locale/OS-theme guess;
 * - no network — `mockBridgeClient.ts` answers every bridge call locally; nothing here reaches
 *   the real Tauri IPC transport, which does not even exist outside a packaged app.
 */
export default defineConfig({
  testDir: './tests/visual',
  fullyParallel: true,
  forbidOnly: !!process.env.CI,
  retries: process.env.CI ? 1 : 0,
  reporter: [['list']],
  timeout: 30_000,

  use: {
    // Reuses the exact dev server `vite.config.ts` already fixes at :1420 for Tauri — one dev
    // server configuration, not a second one invented for this harness.
    baseURL: 'http://localhost:1420',
    trace: 'retain-on-failure',
    colorScheme: 'light',
    contextOptions: {
      reducedMotion: 'reduce',
    },
  },

  expect: {
    toHaveScreenshot: {
      // System-font rasterisation makes cross-platform pixel comparison unstable (the
      // documented rule) — this suite is pinned to one documented
      // environment, not tuned to pass everywhere via a large threshold.
      maxDiffPixelRatio: 0.02,
    },
  },

  projects: [
    {
      name: 'chromium-1280x800',
      use: {
        ...devices['Desktop Chrome'],
        viewport: { width: 1280, height: 800 },
        deviceScaleFactor: 1,
      },
    },
  ],

  webServer: {
    command: 'npm run dev',
    url: 'http://localhost:1420/harness.html',
    reuseExistingServer: !process.env.CI,
    timeout: 30_000,
  },
});
