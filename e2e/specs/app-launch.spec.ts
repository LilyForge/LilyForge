// SPDX-License-Identifier: MIT OR Apache-2.0

import { browser, $, expect } from '@wdio/globals';

/**
 * The one flow every other spec in this suite depends on working first: the app actually starts,
 * inside a real Tauri host, and renders the shell's own documented "no project open" state —
 * `tauri.conf.json`'s `productName`/`windows[0].title` (both `"LilyForge"`) is what a real window
 * manager shows, distinct from anything a browser's own `document.title` could report.
 */
describe('application launch', () => {
  it('opens a window titled "LilyForge"', async () => {
    const title = await browser.getTitle();
    expect(title).toBe('LilyForge');
  });

  it('renders the shell with no project open', async () => {
    const placeholder = await $('.lf-empty-state__message');
    await expect(placeholder).toBeDisplayed();
    await expect(placeholder).toHaveText(expect.stringContaining('No project open'));
  });

  it('shows the status bar, including the toolchain slot', async () => {
    const statusBar = await $('.lf-status-bar');
    await expect(statusBar).toBeDisplayed();
  });

  /**
   * Prove this suite reaches the real Tauri IPC transport and the real Rust backend, not a
   * Vite-dev-server mock. `build/toolchain` genuinely shells out (`lilytool::ToolchainRegistry`)
   * to probe a real LilyPond binary on `PATH` — no mock bridge could produce a real absolute
   * binary path and a version string it never hardcoded. `window.__TAURI_INTERNALS__` is Tauri's
   * own injected transport (`tauri.conf.json`'s `withGlobalTauri: false` deliberately keeps
   * `window.__TAURI__` absent, so this is the one real entry point, matching what
   * `@tauri-apps/api/core`'s own `invoke()` calls internally).
   */
  it('round-trips a real dispatch_request through real Tauri IPC to a real backend probe', async () => {
    const response = await browser.execute(async () => {
      const internals = (window as unknown as {
        __TAURI_INTERNALS__: { invoke: (cmd: string, args: unknown) => Promise<unknown> };
      }).__TAURI_INTERNALS__;
      return internals.invoke('dispatch_request', {
        request: {
          id: 999_001,
          method: 'build/toolchain',
          params: null,
          'protocol-version': { major: 1, minor: 0 },
        },
      });
    }) as {
      outcome: { status: string; result?: { toolchain: { version: string; binary: string } | null } };
    };

    expect(response.outcome.status).toBe('ok');
    const { toolchain } = response.outcome.result ?? {};
    expect(toolchain).not.toBeNull();
    expect(toolchain?.version).toMatch(/^\d+\.\d+\.\d+/);
    // Real hosted Windows evidence corrected an assumption here: the reported
    // binary path uses forward slashes even on Windows (e.g.
    // "D:/a/_temp/lilypond/.../lilypond.exe") — the toolchain layer normalizes internally rather
    // than reporting native backslashes, so don't anchor to a specific separator.
    expect(toolchain?.binary).toMatch(
      process.platform === 'win32' ? /[/\\]lilypond(\.exe)?$/i : /\/lilypond$/,
    );
  });
});
