// SPDX-License-Identifier: MIT OR Apache-2.0

import { mkdtempSync, mkdirSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { browser, expect } from '@wdio/globals';

/**
 * The authoring tools, answered on real webview engines rather
 * than assumed: **will an application frame a custom URI scheme?**
 *
 * # Why this exists, and why it ran before the panel did
 *
 * The manuals are rendered as their own HTML, served by `lilyforge-docs://` — a second custom
 * scheme beside `lilyforge-artifact://` (`docs/DOCUMENTATION-SERVICE.md` §4). Everything about
 * *what* it serves is unit-tested in Rust: the refusals, the per-response Content-Security-Policy,
 * the media types. None of that says whether WebView2 and WebKitGTK will let the shell frame such
 * a scheme at all — an engine question, with a possibly different answer per platform, and desktop testing
 *  had already found one defect in exactly this area (the platform-mapped custom-protocol
 * origin on Windows). Finding a second after building a panel on top would mean rebuilding it.
 *
 * **The answer, from qualification, is yes on both.** WebKitGTK 605.1.15 and
 * WebView2 (msedge 152) each framed a page from the scheme and fired `load`, and each let
 * WebDriver's `switchToFrame` enter it.
 *
 * # What this spec deliberately does not check, and where those claims live instead
 *
 * The first version of this file went further: inside the frame it checked the page's text, that
 * its `<img>` had loaded under the served policy's `img-src 'self'`, and that a request climbing
 * out of the tree reached nothing. Those checks cannot work here, and the reason is the design
 * succeeding rather than failing.
 *
 * A page is served under `default-src 'none'`. That document runs **no script** — and WebDriver's
 * script execution is script. WebKitGTK refused it outright
 * (`EvalError: Refused to evaluate a string as JavaScript`); WebView2 hung until the 60-second
 * script timeout, twice. Element location and text retrieval would fare no better: both drivers
 * implement them with injected script. The lock that makes framing a directory the *user* chose
 * safe is the same lock that stops a test from looking inside.
 *
 * So those claims are proved where they can be, on every platform the `test` job covers:
 *
 * - climbing out of the tree, four spellings of it — `lilytool::docs::serve`'s own tests, plus
 *   `apps/lilyforge/src-tauri/src/commands.rs`'s "every refusal is the same empty 404";
 * - the image and its media type — `serve::tests::a_page_and_the_image_it_links_to_are_both_servable`;
 * - the policy header on every response —
 *   `commands::tests::a_manual_page_is_served_with_a_policy_that_forbids_script`.
 *
 * What remains genuinely unproved by any automated test is the last step: that a real engine, given
 * this page and this policy, *renders* it with its engraved example. That is something a person
 * sees when the panel exists, and the public beta owns the pass where a person looks.
 */

interface Envelope<T> {
  outcome: { status: string; result?: T; error?: { message?: string } };
}

async function dispatch<T>(method: string, params: unknown): Promise<Envelope<T>> {
  return (await browser.execute(
    async (m: string, p: unknown) => {
      const internals = (window as unknown as {
        __TAURI_INTERNALS__: { invoke: (cmd: string, args: unknown) => Promise<unknown> };
      }).__TAURI_INTERNALS__;
      return internals.invoke('dispatch_request', {
        request: { id: Date.now() % 1_000_000, method: m, params: p, 'protocol-version': { major: 1, minor: 0 } },
      });
    },
    method,
    params,
  )) as Envelope<T>;
}

/** The per-platform origin Tauri v2 gives a custom scheme. */
const DOCS_ORIGIN =
  process.platform === 'win32' ? 'http://lilyforge-docs.localhost' : 'lilyforge-docs://localhost';

/** The id the frame is created with, so it can be removed again. */
const FRAME_ID = 'lf-e2e-documentation-frame';

/** A 1×1 PNG — the smallest thing a page can pull that is a real image. */
const ONE_PIXEL_PNG = Buffer.from(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==',
  'base64',
);

/**
 * A documentation tree in the shape the official archive unpacks into, small enough to write here.
 *
 * The page pulls a stylesheet and an image on purpose, even though neither is asserted: what is
 * framed should be a page of the same shape as a real manual, not a bare `<h1>` that would load
 * where a real one might not.
 */
function writeDocumentationTree(): string {
  const prefix = mkdtempSync(join(tmpdir(), 'lilyforge-docs-'));
  const manuals = join(prefix, 'share', 'doc', 'lilypond', 'html', 'Documentation');
  mkdirSync(join(manuals, 'notation'), { recursive: true });
  mkdirSync(join(manuals, 'css'), { recursive: true });

  writeFileSync(join(prefix, 'share', 'doc', 'lilypond', 'html', 'VERSION'), '2.26.0\n');
  writeFileSync(join(manuals, 'css', 'lilypond-manuals.css'), 'body { color: #222; }\n');
  writeFileSync(join(manuals, 'notation', 'lily-e8ec9c7f.png'), ONE_PIXEL_PNG);
  writeFileSync(
    join(manuals, 'notation', 'writing-pitches.html'),
    [
      '<html><head><title>1.1 Writing pitches (LilyPond Notation Reference)</title>',
      '<link rel="stylesheet" type="text/css" href="../css/lilypond-manuals.css">',
      '</head>',
      '<body lang="en" class="notation">',
      '<div class="section" id="writing-pitches">',
      '<h3 class="section">1.1 Writing pitches</h3>',
      '<span id="index-_005cfixed"></span>',
      '<p>This section discusses how to input pitches.</p>',
      '<img id="engraved" src="lily-e8ec9c7f.png" alt="an engraved example">',
      '</div></body></html>',
    ].join('\n'),
  );
  return prefix;
}

/** Frame `url` and report which event settled it. */
async function frameAndWait(url: string): Promise<{ event: string; href: string }> {
  return (await browser.executeAsync(
    (target: string, id: string, done: (outcome: unknown) => void) => {
      document.getElementById(id)?.remove();
      const frame = document.createElement('iframe');
      frame.id = id;
      // Off-screen but laid out: a frame with no box is a frame some engines never load.
      frame.setAttribute('style', 'position:fixed;left:-10000px;width:800px;height:600px;');
      let settled = false;
      const finish = (event: string) => {
        if (!settled) {
          settled = true;
          done({ event, href: target });
        }
      };
      frame.addEventListener('load', () => finish('load'));
      frame.addEventListener('error', () => finish('error'));
      window.setTimeout(() => finish('timeout'), 10_000);
      frame.src = target;
      document.body.appendChild(frame);
    },
    url,
    FRAME_ID,
  )) as { event: string; href: string };
}

describe('the documentation scheme, on a real webview engine', () => {
  before(async () => {
    const prefix = writeDocumentationTree();
    const written = await dispatch<unknown>('settings/set', {
      key: 'documentation.root',
      value: prefix,
      scope: 'user',
    });
    expect(written.outcome.status).toBe('ok');
  });

  it('opens the tree the setting names', async () => {
    const status = await dispatch<{
      indexed: boolean;
      entries: number;
      roots: { path: string; format: string; version: string | null }[];
      advice: string | null;
    }>('docs/status', null);

    expect(status.outcome.status).toBe('ok');
    const result = status.outcome.result;
    expect(result?.indexed).toBe(true);
    expect(result?.entries).toBe(1);
    expect(result?.advice ?? null).toBeNull();
    const html = result?.roots.find((root) => root.format === 'html');
    expect(html?.version).toBe('2.26.0');
  });

  it('frames a page served by the scheme', async () => {
    const outcome = await frameAndWait(
      `${DOCS_ORIGIN}/Documentation/notation/writing-pitches.html`,
    );

    // A failure here is the platform answer this spec exists to get, so it names the URL it used
    // before asserting: the two per-platform spellings are not interchangeable, and using the
    // wrong one looks exactly like an engine refusing the scheme.
    if (outcome.event !== 'load') {
      throw new Error(
        `framing ${outcome.href} settled as "${outcome.event}" on ${process.platform} — the ` +
          `engine did not load a page from the custom scheme`,
      );
    }
    expect(outcome.event).toBe('load');
  });

  after(async () => {
    await browser.execute((id: string) => {
      document.getElementById(id)?.remove();
    }, FRAME_ID);
    await dispatch<unknown>('settings/set', {
      key: 'documentation.root',
      value: null,
      scope: 'user',
    });
  });
});
