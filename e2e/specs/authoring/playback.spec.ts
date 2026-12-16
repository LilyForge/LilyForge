// SPDX-License-Identifier: MIT OR Apache-2.0

import { browser, $, $$, expect } from '@wdio/globals';

import {
  buildHistory,
  confirmTrustIfAsked,
  runCommand,
  waitForNewBuild,
} from '../support/commands.js';

/**
 * The authoring tools in the real application, on each platform: the proofreading loop as a
 * person runs it from the Playback panel — build, **Rebuild with following**, **Open** — and what
 * only the real desktop process can show.
 *
 * - **The output opens inside the Tauri process.** `lilyplay`'s own device tests open the default
 *   output from a test binary; here it is opened by the application, beside WebKit or WebView2,
 *   through the setting-driven choice the panel makes.
 * - **The trace survives the platform.** A real LilyPond writes it through the real build
 *   scheduler into a project at a Unicode, spaced path, and the application reads it back: on
 *   Windows that is where the CRLF trace and the `.mid` extension were
 *   found. Following that reads `unavailable` with no reason is that failure.
 * - **Following reaches the real editor.** The session's sounding origins become Monaco
 *   decorations in the open `score.ly`, through paths the editor and the bridge spell differently
 *   on Windows.
 *
 * Nothing is played aloud: the session is opened, inspected while paused, and closed.
 *
 * A machine with no usable audio output — a headless Linux runner whose default ALSA device lists
 * but cannot start — gets the panel's own refusal instead of a session. That is reported and the
 * session checks are skipped, never passed: the build and trace checks before it still ran.
 */

async function startBuildFromBuildPanel(): Promise<void> {
  await runCommand('Focus: Build');
  await (await $('button=Start Build')).click();
  await confirmTrustIfAsked();
}

describe('proofreading playback in the real application', () => {
  let sessionOpened = false;

  it('plays nothing before a build, and says what to do', async () => {
    await runCommand('Focus: Playback');
    await expect(await $('.lf-playback')).toHaveText(expect.stringContaining('No MIDI file for this target yet'));
  });

  it('builds a MIDI file, then rebuilds it with the performance trace following needs', async () => {
    const before = (await buildHistory()).map((entry) => entry.id);
    await startBuildFromBuildPanel();
    const first = await waitForNewBuild(before, 'the first build never reached history');
    expect(first.outcome.artifacts.some((artifact) => artifact.kind.kind === 'midi')).toBe(true);
    expect(first.outcome.artifacts.some((artifact) => artifact.kind.kind === 'performance')).toBe(false);

    await runCommand('Focus: Playback');
    const rebuild = await $('.lf-playback').$('button=Rebuild with following');
    await rebuild.waitForEnabled({ timeoutMsg: 'the panel never offered Rebuild with following after a MIDI build' });
    const known = (await buildHistory()).map((entry) => entry.id);
    await rebuild.click();
    await confirmTrustIfAsked();

    const traced = await waitForNewBuild(known, 'the build with following never reached history');
    const kinds = traced.outcome.artifacts.map((artifact) => artifact.kind.kind);
    expect(kinds).toContain('midi');
    expect(kinds).toContain('performance');
  });

  it('opens the traced build and follows it in the editor, or says why it cannot play', async function () {
    await runCommand('Focus: Playback');
    const panel = await $('.lf-playback');
    const open = await panel.$('button*=Open');
    await open.waitForEnabled();
    await open.click();

    // An icon button: its name is its `aria-label`, not its text.
    const transport = await panel.$('button[aria-label="Play"]');
    const refusal = await panel.$('[role="alert"]');
    await browser.waitUntil(
      async () => (await transport.isExisting()) || (await refusal.isExisting()),
      { timeout: 30_000, timeoutMsg: 'opening the build produced neither a session nor a refusal' },
    );

    if (!(await transport.isExisting())) {
      const message = await refusal.getText();
      // Only the two refusals that mean "this machine has no output to use" may skip: no device at
      // all (`playback.no-output`), or one that lists but cannot start (`playback.output-failed`,
      // whose message `lilyplay` words). Any other refusal is a defect and fails here.
      const noOutput = message.includes('No audio device or MIDI port available')
        || message.includes('the audio output could not be started');
      expect(noOutput).toBe(true);
      process.stderr.write(`SKIPPED: no usable audio output in the real application: ${message}\n`);
      this.skip();
    }
    sessionOpened = true;

    // Following established from the trace: the chip names a state other than `unavailable`, and
    // every note-on maps. (Which state it names depends on what sounds at the playhead: the first
    // chord maps exactly, the grace note after it partially — `docs/MIDI-PLAYBACK.md` §6.2.)
    const chip = await panel.$('.lf-status-chip__toggle');
    await expect(chip).toHaveText(expect.stringMatching(/Following: (exact|partial|ambiguous)/));
    // The coverage is the chip's expandable detail.
    await chip.click();
    await expect(await panel.$('.lf-status-chip__detail'))
      .toHaveText(expect.stringMatching(/^(\d+) of \1 notes mapped to their source$/));

    // Paused at the start, the first chord's origins are sounding: each is a decoration on the
    // open `score.ly`, drawn by the editor from paths the bridge canonicalised.
    await browser.waitUntil(
      async () => (await $$('.monaco-editor .lf-playback-follow').length) > 0,
      { timeout: 10_000, timeoutMsg: 'the session is following, but no source decoration reached the editor' },
    );
  });

  it('closes the session and releases the output', async function () {
    if (!sessionOpened) {
      this.skip();
    }
    await runCommand('Playback: Close Session');
    const panel = await $('.lf-playback');
    await (await panel.$('button*=Open')).waitForDisplayed({ timeoutMsg: 'the panel still shows a session after closing it' });
    await browser.waitUntil(
      async () => (await $$('.monaco-editor .lf-playback-follow').length) === 0,
      { timeoutMsg: 'the following decorations outlived the session' },
    );
  });
});
