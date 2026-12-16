// SPDX-License-Identifier: MIT OR Apache-2.0

import { browser, $, expect } from '@wdio/globals';

/**
 * Desktop testing safe-mode qualification. `wdio.conf.ts`'s `safe-mode` suite branch seeds
 * `<data dir>/recovery/session.json` (`crates/lilyproject/src/recovery.rs`) with
 * `state: "running"` and `consecutive-unclean-starts: 2` before this launch — real evidence that
 * this platform's recovery-journal read/parse path and the suggestion threshold
 * (`SAFE_MODE_SUGGESTION_THRESHOLD = 3`) work against the real persisted file, not a mock.
 *
 * This deliberately stops short of clicking "Start in Safe Mode": that action spawns a second
 * process and closes this one from inside the same live WebDriver session, which is exactly what
 * crash recovery's own macOS pass verified by hand rather than force into automation
 * — the restart round trip is proven by the Rust-level
 * `crates/lilyproject/src/recovery.rs`/`crates/lilybridge/src/handlers.rs` coverage already
 * documented there, not repeated here.
 */
describe('safe mode suggestion on a real unclean-exit marker', () => {
  it('opens the Recovery Centre from a real, seeded unclean marker', async () => {
    const dialog = await $('[role="dialog"]');
    await dialog.waitForDisplayed({
      timeout: 15_000,
      timeoutMsg: 'the Recovery Centre never opened for the seeded unclean-exit marker',
    });
    await expect(dialog).toHaveText(expect.stringContaining('Recovery Centre'));
  });

  it('offers Start in Safe Mode once the unclean-start streak reaches the real threshold', async () => {
    const banner = await $('.lf-recovery__safe-mode-suggestion');
    await expect(banner).toBeDisplayed();
    const startInSafeMode = await $('button=Start in Safe Mode');
    await expect(startInSafeMode).toBeDisplayed();
    await expect(startInSafeMode).toBeEnabled();
  });
});
