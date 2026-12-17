// SPDX-License-Identifier: MIT OR Apache-2.0

import { execFileSync } from 'node:child_process';
import { browser, $, expect } from '@wdio/globals';
import { runCommand } from '../support/commands.js';
import { activeEditorInput } from '../support/editorInput.js';

/**
 * Desktop testing's real product-boundary claims in one project, one launch: a real
 * project at a Unicode + spaced path (seeded by `wdio.conf.ts`'s `project` suite branch), a real
 * build cancellation that leaves no LilyPond process behind — checked against the actual OS
 * process list, the same kind of evidence `crates/lilybridge/src/handlers.rs`'s own
 * `shutdown_cancels_active_builds_and_leaves_no_orphan_process` regression test uses, from the
 * E2E side instead of a Rust unit test — then a real (uncancelled) LilyPond build whose preview
 * loads through the actual `lilyforge-artifact://` custom protocol under this platform's real
 * webview, with real score→source point-and-click.
 *
 * Cancellation runs first deliberately: `build/run`'s UI trigger has no per-call `entry`
 * override, so it always builds the project's one root `.ly` file — the fixture is sized large
 * enough (`wdio.conf.ts`) that its first, necessarily-uncached build gives a genuine multi-second
 * window to cancel; every later build in this file is already-cached/faster, which is fine for
 * the preview/point-and-click assertions that don't need the timing window.
 *
 * The cancel target below is "a queue row exists", not "a queue row shows Running status": a
 * real, reproducible, non-platform-specific frontend bug (found by tracing the DOM at 10ms
 * resolution during a real build — flagged separately, out of desktop testing's platform-boundary
 * scope) means the queue row never actually shows the `info`/Running tone even while a real
 * multi-second build is genuinely in flight; it stays `neutral`/Queued-toned throughout. The row
 * existing at all — with a real Cancel button — is what this test needs; the OS-process check
 * afterward is the real evidence that cancellation actually worked, independent of that bug.
 */

function anyLilyPondProcessRunning(): boolean {
  try {
    if (process.platform === 'win32') {
      const output = execFileSync(
        'tasklist',
        ['/FI', 'IMAGENAME eq lilypond.exe', '/FO', 'CSV', '/NH'],
        { encoding: 'utf8' },
      );
      return output.toLowerCase().includes('lilypond.exe');
    }
    // By process name: a whole command line can name LilyPond without being one, such as an editor
    // open on a folder called `lilypond-something`.
    const output = execFileSync('pgrep', ['-x', 'lilypond'], { encoding: 'utf8' });
    return output.trim().length > 0;
  } catch {
    // `pgrep`/`tasklist` exit non-zero when nothing matches — that means "not running", not an
    // error worth failing the test over.
    return false;
  }
}

async function clickStartBuild(): Promise<void> {
  await runCommand('Focus: Build');
  const start = await $('button=Start Build');
  await start.click();

  // First build of an untrusted project — a real trust-confirmation dialog, rendered after an
  // async store update, not synchronously with the click. Checking existence immediately (no
  // wait) raced the render and missed it, silently leaving the build stuck unconfirmed with no
  // queue row ever appearing — give it a real window instead.
  const trustDialog = await $('[role="dialog"]');
  const trustDialogAppeared = await trustDialog.waitForExist({ timeout: 3_000 }).catch(() => false);
  if (trustDialogAppeared) {
    const confirm = await $('button=Trust and proceed');
    await confirm.click();
  }
}

describe('real project, build and preview', () => {
  before(async () => {
    // Record every URL the *application* fetches, before any build runs. Without this the
    // protocol assertion at the end of this file could only prove that the mapped origin is
    // reachable — which was already true on Windows while the app was addressing the wrong one
    // and silently falling back to the bridge dispatcher (see
    // the desktop validation pass). Only the app's own calls can distinguish those two states.
    await browser.execute(() => {
      const log: string[] = [];
      (window as { __lfFetchLog?: string[] }).__lfFetchLog = log;
      const original = window.fetch.bind(window);
      window.fetch = (input: RequestInfo | URL, init?: RequestInit) => {
        log.push(typeof input === 'string' ? input : String((input as Request).url ?? input));
        return original(input, init);
      };
    });
  });

  it('auto-opens the seeded Unicode/spaced project, restoring its session and opening from the tree', async () => {
    // Two distinct claims, because the suite's seed now restores a session (see `wdio.conf.ts`):
    // that the restore itself worked across a real Unicode + em dash + spaced path, and that
    // clicking a file in the tree still opens it. Asserting only the first would have quietly
    // turned this into a tautology the moment the seed started opening `score.ly` itself.
    await expect(await $("//div[@role='tab'][.//*[normalize-space()='score.ly']]"))
      .toHaveAttribute('aria-selected', 'true');

    const includeFile = await $('.lf-tree__label=notes.ily');
    await expect(includeFile).toBeDisplayed();
    await includeFile.click();
    await expect(await $("//div[@role='tab'][.//*[normalize-space()='notes.ily']]"))
      .toHaveAttribute('aria-selected', 'true');

    // Back to `score.ly`: the build/preview/point-and-click tests below all concern the entry
    // point, and leaving an include file active would only test tab restoration by accident.
    await (await $("//div[@role='tab'][.//*[normalize-space()='score.ly']]")).click();
  });

  it('cancels an in-flight build and leaves no LilyPond process behind', async () => {
    await clickStartBuild();

    const queueRow = await $('.lf-build-manager__queue-row');
    await queueRow.waitForExist({
      timeout: 10_000,
      interval: 50,
      timeoutMsg: 'the first (necessarily uncached) build never entered the queue at all',
    });
    const cancel = await queueRow.$('button=Cancel');
    await cancel.click();

    await browser.waitUntil(
      async () => !(await $('.lf-build-manager__queue-row').isExisting()),
      { timeoutMsg: 'the queue still shows the build after cancel' },
    );

    await browser.waitUntil(
      () => !anyLilyPondProcessRunning(),
      {
        timeout: 15_000,
        timeoutMsg: 'a real lilypond process survived cancellation — the process tree was not actually killed',
      },
    );
  });

  it('runs a real LilyPond build and renders the preview through the custom protocol', async () => {
    await clickStartBuild();

    const preview = await $('.lf-preview-page svg');
    await preview.waitForExist({ timeout: 60_000, timeoutMsg: 'no real LilyPond build ever rendered a preview' });
    // Real engraved output, not an empty/placeholder SVG shell.
    const markCount = await browser.execute(
      () => document.querySelectorAll('.lf-preview-page svg path, .lf-preview-page svg g').length,
    );
    expect(markCount).toBeGreaterThan(0);
  });

  it('serves artifacts over this platform\'s real mapped custom-protocol origin', async () => {
    // The design explicitly forbids resting on visual similarity, and the test above is exactly that
    // kind of evidence on its own: `fetchArtifact.ts` falls back to the bridge dispatcher on *any*
    // protocol failure, so a rendered preview proves the artifact arrived — not which transport
    // brought it. That gap hid a real Windows defect through every previous green run of this
    // suite: a custom scheme is served as `scheme://localhost/…` on macOS/Linux but
    // as `http://scheme.localhost/…` on Windows, and the frontend hardcoded the former, so on
    // Windows the protocol was never reachable and every page silently came base64-in-JSON.
    //
    // The probe deliberately asks for a handle that cannot exist. A *registered* protocol answers
    // it — `main.rs`'s handler returns a real 404 for an unknown handle — whereas an unregistered
    // scheme cannot resolve at all and rejects the `fetch()` outright. So "reached the handler"
    // and "the origin is wrong for this platform" are distinguished by the result, not inferred,
    // and no real build artifact or handle plumbing is needed to tell them apart.
    const probe = await browser.execute(async () => {
      const internals = (window as {
        __TAURI_INTERNALS__?: { convertFileSrc?: (path: string, protocol?: string) => string };
      }).__TAURI_INTERNALS__;
      if (typeof internals?.convertFileSrc !== 'function') {
        return { url: null, status: null, error: 'no Tauri internals — not the real desktop app' };
      }
      // The same mapping the application itself uses, templated by Tauri with this build's real
      // `osName`; asserting against a URL this test built by its own rule would only prove the
      // test agrees with itself.
      const url = internals.convertFileSrc('e2e-nonexistent-handle', 'lilyforge-artifact');
      try {
        const response = await fetch(url);
        return { url, status: response.status, error: null };
      } catch (error) {
        return { url, status: null, error: String(error) };
      }
    });

    expect(probe.error).toBeNull();
    expect(probe.status).toBe(404);

    // The assertion that actually catches the defect. The probe above only proves the origin is
    // reachable — it was reachable on Windows all along; what was broken was which origin the
    // *application* asked for. `fetchArtifact.ts` swallows a protocol failure and retries over the
    // bridge dispatcher, so nothing else in this suite can tell the two transports apart.
    const probedUrl = probe.url ?? '';
    const appFetchedArtifact = await browser.execute((origin: string) => {
      const log = (window as { __lfFetchLog?: string[] }).__lfFetchLog ?? [];
      return log.some((url) => url.startsWith(origin));
    }, probedUrl.replace('/e2e-nonexistent-handle', ''));
    expect(appFetchedArtifact).toBe(true);
    // Windows must be on the `http://…​.localhost` form and everything else on the scheme form —
    // a regression that "fixed" Windows by breaking macOS/Linux would otherwise pass the check
    // above on each platform separately while shipping the wrong origin on one of them.
    expect(probe.url).toBe(process.platform === 'win32'
      ? 'http://lilyforge-artifact.localhost/e2e-nonexistent-handle'
      : 'lilyforge-artifact://localhost/e2e-nonexistent-handle');
  });

  it('navigates from the rendered score to source via a real point-and-click anchor', async () => {
    // Real LilyPond SVG output puts the URI on `xlink:href`, not plain `href` (confirmed by
    // compiling the fixture score directly and inspecting the output) — a plain CSS attribute
    // selector does not match it. `local-name()` matches either, the same way the app's own
    // `svgAnchors.ts` checks `getAttribute('href') ?? getAttributeNS(XLINK_NS, 'href')`.
    const anchor = await $(
      "//*[local-name()='a'][starts-with(@*[local-name()='href'], 'textedit:')]",
    );
    await expect(anchor).toBeExisting();
    // Not `anchor.click()` — this provider's click command calls the element's own `.click()`
    // method in-page, which `SVGAElement` does not reliably implement on every real webview this
    // suite runs against. A real user click is a pointer event sequence, not a method call, so
    // dispatch one directly the way the app's own React `onClick` listener actually observes it.
    await browser.execute((el: Element) => {
      const rect = el.getBoundingClientRect();
      const point = {
        clientX: rect.left + rect.width / 2,
        clientY: rect.top + rect.height / 2,
        bubbles: true,
        cancelable: true,
        view: window,
      };
      for (const type of ['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click']) {
        el.dispatchEvent(new MouseEvent(type, point));
      }
    }, anchor);

    try {
      await expect(await $("//div[@role='tab'][.//*[normalize-space()='score.ly']]"))
        .toHaveAttribute('aria-selected', 'true');
    } catch (error) {
      // eslint-disable-next-line no-console
      console.log('DEBUG point-and-click state:', JSON.stringify(await browser.execute(() => ({
        tabs: Array.from(document.querySelectorAll('[role="tab"]')).map((tab) => ({
          text: (tab.textContent ?? '').trim().slice(0, 40),
          selected: tab.getAttribute('aria-selected'),
        })),
        activeElement: document.activeElement?.className.slice(0, 80) ?? null,
        anchorCount: document.querySelectorAll('.lf-preview-page a').length,
      })), null, 2));
      throw error;
    }
    await browser.waitUntil(
      () => activeEditorInput().isFocused(),
      { timeoutMsg: 'point-and-click never moved focus back into the source editor' },
    );
  });
});
