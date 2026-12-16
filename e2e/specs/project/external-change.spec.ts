// SPDX-License-Identifier: MIT OR Apache-2.0

import { writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { browser, $, expect } from '@wdio/globals';
import { activeEditorInput, editorInstanceCounts, focusEditor, getEditorText, pasteText } from '../support/editorInput.js';

const state = resolve(process.env.LILYFORGE_E2E_RESULTS ?? './results', 'state', 'project');
const project = resolve(state, 'Prova Progetto — 测试');
const scoreFile = resolve(project, 'score.ly');

/**
 * The native watcher backend (FSEvents on macOS, ReadDirectoryChanges on
 * Windows, inotify on Linux) round-trips through `lilycore::vfs::watch` and the bridge to the
 * real running app — proven by writing the file with Node's own `fs`, entirely outside the app,
 * and observing the app react. `apps/lilyforge/src/editor/sync/fileSync.ts`'s
 * `watchExternalChanges` only opens this dialog when the open buffer is dirty; a clean buffer
 * reloads silently, so the dirty edit below is load-bearing, not incidental.
 */
describe('external file change while a buffer is dirty', () => {
  it('shows the real conflict dialog when the watcher backend reports an external write', async () => {
    // `score.ly` is restored open and active by the suite's own session seed (`wdio.conf.ts`'s
    // `onPrepare`) rather than clicked out of the file tree: which surface holds focus after a
    // synthetic click is not what this test exists to prove — the watcher is — and starting from
    // the same restored-session state the `recovery` suite uses keeps the two call sites
    // comparable when one of them misbehaves, which is how the focus problem below was finally
    // isolated.
    await expect(await $("//div[@role='tab'][.//*[normalize-space()='score.ly']]"))
      .toHaveAttribute('aria-selected', 'true');

    const editor = await activeEditorInput();
    // Monaco's *own* focus tracker, not `document.activeElement` — the two genuinely disagreed
    // here on real Windows, and only the former gates Monaco's input handling. This is the whole
    // reason four earlier hosted runs failed as "the watcher never fired": see `focusEditor`.
    await focusEditor(editor);

    const before = await getEditorText(editor);
    await pasteText(editor, "% dirtied by the E2E suite before the external write\n");

    // The edit must have actually landed *before* the external write: `fileSync.ts`'s
    // `watchExternalChanges` only raises the conflict dialog for a dirty buffer, and silently
    // reloads a clean one. Real Windows evidence caught exactly that race —
    // the watcher fired first, the buffer was still clean, the app correctly reloaded from disk,
    // and the test then blamed the watcher for a dialog that was never supposed to appear.
    try {
      await browser.waitUntil(
        async () => (await getEditorText(editor)) !== before,
        { timeoutMsg: 'the pasted edit never reached the editor, so the buffer never became dirty' },
      );
    } catch (error) {
      // Self-diagnosing rather than bisecting one hypothesis per hosted run: report Monaco's own
      // focus state (its `.focused` class is set by its internal focus tracker, which is not the
      // same thing as `document.activeElement`, and is what gates its input handling), then try
      // the remaining plausible delivery mechanisms in place and say which — if any — moved the
      // document. Diagnostic only; the assertion above is still what decides the test.
      // eslint-disable-next-line no-console
      console.log('DEBUG edit target:', JSON.stringify({
        counts: await editorInstanceCounts(),
        editorText: (await getEditorText(editor)).slice(0, 200),
        ...await browser.execute((el: HTMLElement) => {
          const host = el.closest('.monaco-editor');
          const lines = () => Array.from(
            host?.querySelectorAll('.view-lines .view-line') ?? [],
          ).map((line) => line.textContent).join('\n');
          const attempts: Record<string, string> = {};
          const tryOne = (name: string, run: () => void): void => {
            const start = lines();
            try {
              run();
              attempts[name] = lines() === start ? 'no change' : 'CHANGED THE DOCUMENT';
            } catch (attemptError) {
              attempts[name] = `threw: ${String(attemptError).slice(0, 80)}`;
            }
          };
          tryOne('execCommand insertText', () => {
            document.execCommand('insertText', false, '% execCommand\n');
          });
          tryOne('beforeinput+input', () => {
            el.dispatchEvent(new InputEvent('beforeinput', {
              inputType: 'insertText', data: '% beforeinput\n', bubbles: true, cancelable: true,
            }));
            el.dispatchEvent(new InputEvent('input', {
              inputType: 'insertText', data: '% beforeinput\n', bubbles: true,
            }));
          });
          return {
            activeElement: document.activeElement?.className.slice(0, 60) ?? null,
            monacoConsidersItselfFocused: host?.classList.contains('focused') ?? null,
            editorHasEditContext: 'editContext' in el,
            attempts,
          };
        }, editor),
      }, null, 2));
      throw error;
    }

    await writeFile(
      scoreFile,
      '\\version "2.26.0"\n{ c\'4 d\'4 e\'4 f\'4 g\'4 a\'4 b\'4 c\'\'4 }\n% changed on disk externally\n',
      'utf8',
    );

    const dialog = await $('[role="dialog"]');
    try {
      await dialog.waitForDisplayed({
        timeout: 15_000,
        timeoutMsg:
          'the external-change conflict dialog never appeared — the real filesystem watcher did not report the write',
      });
    } catch (error) {
      // The dialog only opens for a *dirty* buffer (`fileSync.ts`'s `watchExternalChanges`), so
      // distinguish "the paste never made it dirty" from "the watcher never fired".
      // eslint-disable-next-line no-console
      console.log('DEBUG external-change state:', JSON.stringify(await browser.execute(() => ({
        tabs: Array.from(document.querySelectorAll('[role="tab"]')).map((tab) => ({
          text: (tab.textContent ?? '').trim().slice(0, 40),
          selected: tab.getAttribute('aria-selected'),
        })),
        editorText: Array.from(document.querySelectorAll('.view-lines .view-line'))
          .map((line) => (line.textContent ?? '').replaceAll('\u00A0', ' '))
          .join('\n')
          .slice(0, 300),
        dialogCount: document.querySelectorAll('[role="dialog"]').length,
      })), null, 2));
      throw error;
    }
    await expect(dialog).toHaveText(expect.stringContaining('File changed on disk'));

    const keepMine = await $('button=Keep mine');
    await expect(keepMine).toBeDisplayed();
    const reload = await $('button=Reload');
    await expect(reload).toBeDisplayed();

    await keepMine.click();
    await expect(dialog).not.toBeDisplayed();
  });
});
