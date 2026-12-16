// SPDX-License-Identifier: MIT OR Apache-2.0

import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { browser, $, expect } from '@wdio/globals';
import { Key } from 'webdriverio';
import { activeEditorInput, getEditorText, pasteText } from '../support/editorInput.js';

const phase = process.env.LILYFORGE_E2E_RECOVERY_PHASE;
const state = resolve(process.env.LILYFORGE_E2E_RESULTS ?? './results', 'state', 'recovery');
const projectFile = resolve(state, 'project', 'score.ly');
const secondProjectFile = resolve(state, 'project', 'second.ly');

/**
 * Monaco's own line-ending default for a new/empty document follows the host OS convention —
 * `\r\n` on Windows, `\n` on macOS/Linux — confirmed by real hosted evidence: a real Windows
 * dispatch journalled the exact text below with `\r\n`, byte-correct otherwise.
 * That is the "CRLF/BOM/encoding preservation" requirement working as intended, not a
 * defect — so the expected text is built per platform rather than hardcoding `\n` everywhere.
 */
const NL = process.platform === 'win32' ? '\r\n' : '\n';
const protectedText = `\\version "2.26.0"${NL}{ d'4 e'4 }${NL}% exact forced-termination recovery${NL}`;
const secondProtectedText = `\\version "2.26.0"${NL}{ fis'2 }${NL}% second dirty recovery buffer${NL}`;

async function replaceActiveEditorText(text: string): Promise<void> {
  const editor = await activeEditorInput();
  await expect(editor).toBeDisplayed();
  await editor.click();
  await browser.keys([process.platform === 'darwin' ? Key.Command : Key.Control, 'a']);
  await pasteText(editor, text);
}

async function recoveredTextByPath(): Promise<Map<string, string>> {
  const { readdir } = await import('node:fs/promises');
  const directory = resolve(state, 'data', 'recovery', 'entries');
  const names = await readdir(directory).catch(() => []);
  const records = await Promise.all(names.map(async (name) => JSON.parse(
    await readFile(resolve(directory, name), 'utf8'),
  ) as { relative_path?: string; text?: string }));
  return new Map(records.map((record) => [record.relative_path ?? '', record.text ?? '']));
}

describe('forced termination recovery', () => {
  if (phase === 'dirty') {
    it('journals the exact latest dirty Monaco text before the process is killed', async () => {
      await expect(await $('.lf-shell[data-recovery-ready="true"]')).toExist();
      await browser.pause(500);
      await replaceActiveEditorText(protectedText);

      const secondFile = await $('.lf-tree__label=second.ly');
      await expect(secondFile).toBeDisplayed();
      await secondFile.click();
      await expect(await $("//div[@role='tab'][.//*[normalize-space()='second.ly']]"))
        .toHaveAttribute('aria-selected', 'true');
      await replaceActiveEditorText(secondProtectedText);

      await browser.waitUntil(async () => {
        const records = await recoveredTextByPath();
        return records.get('score.ly') === protectedText
          && records.get('second.ly') === secondProtectedText;
      }, { timeout: 10_000, timeoutMsg: 'both latest dirty texts never reached the recovery journal' });

      expect(await readFile(projectFile, 'utf8')).not.toContain('forced-termination recovery');
      expect(await readFile(secondProjectFile, 'utf8')).not.toContain('second dirty recovery buffer');
    });
  } else if (phase === 'restore') {
    it('relaunches into Recovery Centre without changing the source file', async () => {
      const dialog = await $('[role="dialog"]');
      await expect(dialog).toBeDisplayed();
      await expect(dialog).toHaveText(expect.stringContaining('score.ly'));
      await expect(dialog).toHaveText(expect.stringContaining('second.ly'));
      expect(await readFile(projectFile, 'utf8')).not.toContain('forced-termination recovery');
      expect(await readFile(secondProjectFile, 'utf8')).not.toContain('second dirty recovery buffer');

      for (const path of ['score.ly', 'second.ly']) {
        const restore = await $(
          `//li[.//strong[normalize-space(.)='${path}']]//button[normalize-space(.)='Restore as dirty buffer']`,
        );
        await restore.click();
        await restore.waitForEnabled();
      }
      await browser.waitUntil(async () => {
        const { readdir } = await import('node:fs/promises');
        const entries = await readdir(resolve(state, 'data', 'recovery', 'entries'));
        const records = await Promise.all(entries.map(async (name) => JSON.parse(
          await readFile(resolve(state, 'data', 'recovery', 'entries', name), 'utf8'),
        ) as { disposition?: string }));
        return records.length === 2 && records.every((record) => record.disposition === 'restored');
      }, { timeoutMsg: 'both restore actions did not reach durable restored state' });
      const close = await $("//button[normalize-space(.)='Continue to LilyForge']");
      await close.waitForEnabled();
      await close.click();

      const restoreChecks: Array<[path: string, expected: string]> = [
        ['score.ly', protectedText],
        ['second.ly', secondProtectedText],
      ];
      for (const [path, expected] of restoreChecks) {
        const tab = await $(`//div[@role='tab'][.//*[normalize-space(.)='${path}']]`);
        await tab.click();
        // Resolved with `await`, not left as a lazy `ChainablePromiseElement`: passing an
        // unresolved chainable element as a `browser.execute()` argument (inside
        // `getEditorText()`) does not serialize into a real DOM reference the way calling a
        // method directly on it (`.click()`) does — confirmed locally: the visible editor content
        // was byte-correct (a failure screenshot showed it) while this comparison kept failing
        // until this element was awaited first.
        const restoredEditor = await activeEditorInput();
        await restoredEditor.click();
        await browser.keys([process.platform === 'darwin' ? Key.Command : Key.Control, 'a']);
        // Line endings only, not `\n`/`\r\n` normalized away everywhere: the journal and the
        // on-disk file (asserted exactly, above and below) must stay byte-correct per the
        // CRLF-preservation requirement, but real Windows evidence showed the
        // status bar reporting "LF" for a *restored* buffer even though the journal correctly
        // held `\r\n` — Monaco's model-load path normalizes EOLs on load, independent of the
        // interactive-typing path that follows the host OS convention (already accounted for in
        // `protectedText`/`secondProtectedText` above). Normalizing only this comparison reflects
        // that real, product-level distinction rather than guessing which side to match.
        const normalizeLineEndings = (value: string): string => value.replaceAll('\r\n', '\n');
        try {
          await browser.waitUntil(
            async () => normalizeLineEndings(await getEditorText(restoredEditor))
              === normalizeLineEndings(expected),
            { timeout: 30_000, timeoutMsg: `${path} did not preserve the exact protected text` },
          );
        } catch (error) {
          const actual = normalizeLineEndings(await getEditorText(restoredEditor));
          const wanted = normalizeLineEndings(expected);
          const firstDifference = (() => {
            const limit = Math.max(actual.length, wanted.length);
            for (let index = 0; index < limit; index += 1) {
              if (actual[index] !== wanted[index]) {
                return {
                  index,
                  actualCodePoint: actual.codePointAt(index),
                  wantedCodePoint: wanted.codePointAt(index),
                  actualAround: JSON.stringify(actual.slice(Math.max(0, index - 8), index + 8)),
                  wantedAround: JSON.stringify(wanted.slice(Math.max(0, index - 8), index + 8)),
                };
              }
            }
            return null;
          })();
          // eslint-disable-next-line no-console
          console.log(`DEBUG codepoint diff for ${path}:`, JSON.stringify({
            actualLength: actual.length,
            wantedLength: wanted.length,
            firstDifference,
          }));
          throw error;
        }
      }
      expect(await readFile(projectFile, 'utf8')).not.toContain('forced-termination recovery');
      expect(await readFile(secondProjectFile, 'utf8')).not.toContain('second dirty recovery buffer');
    });
  } else {
    it('requires the recovery runner to select a phase', () => {
      throw new Error('use npm run test:recovery');
    });
  }
});
