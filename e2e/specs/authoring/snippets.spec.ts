// SPDX-License-Identifier: MIT OR Apache-2.0

import { browser, $, expect } from '@wdio/globals';

import { activeEditorInput, getEditorText } from '../support/editorInput.js';
import { runCommand } from '../support/commands.js';

/**
 * The authoring tools in the real application: Quick Insert puts a snippet into the open editor through
 * Monaco's own `editor.action.insertSnippet`, placeholders and all.
 *
 * Why this is a desktop test and not only a Vitest one: the insertion path is Monaco's, and Monaco's
 * input surface is not the same element on every engine — a `textarea` under WebKit and WebKitGTK, an
 * `EditContext` div under WebView2, where typed text never reached the document at all
 * (`e2e/README.md`). Vitest runs Monaco under jsdom, which is neither.
 *
 * Runs after `playback.spec.ts`, whose build needs the seed untouched; this one edits it.
 */
describe('Quick Insert in the real editor', () => {
  it('inserts a builtin snippet with its placeholder defaults into the open score', async () => {
    const editor = await activeEditorInput();
    await editor.waitForExist({ timeoutMsg: 'the restored session did not open score.ly in an editor' });
    const before = await getEditorText(editor);
    expect(before).not.toContain('c4\\pp');

    await runCommand('Snippets: Quick Insert');
    const dialog = await $('[role="dialog"]');
    await expect(dialog).toBeDisplayed();

    // The default group is articulations and dynamics; the card is found by its title, which comes
    // from the builtin definition, not from the dialog.
    const card = await dialog.$("//article[.//h3[normalize-space()='Dynamic']]");
    await card.waitForDisplayed({ timeoutMsg: 'Quick Insert offered no Dynamic snippet in its default group' });
    await (await card.$('button=Insert')).click();
    await dialog.waitForDisplayed({ reverse: true, timeoutMsg: 'Quick Insert stayed open after inserting' });

    // `${1:c4}\\${2|pp,p,mp,mf,f,ff|}$0` renders its defaults: the first choice of the second tab stop.
    await browser.waitUntil(
      async () => (await getEditorText(editor)).includes('c4\\pp'),
      { timeout: 10_000, timeoutMsg: 'the snippet never reached the editor document' },
    );
    // One insertion, not an append per keystroke or a duplicate from a second handler.
    expect((await getEditorText(editor)).split('c4\\pp').length - 1).toBe(1);

    // The choice list Monaco opens for the second placeholder is its own; leave the editor as a
    // person would.
    await browser.keys('Escape');
  });
});
