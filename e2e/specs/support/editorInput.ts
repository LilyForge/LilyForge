// SPDX-License-Identifier: MIT OR Apache-2.0

/**
 * Shared helpers for driving Monaco's real input surface, which is not the same DOM element
 * across webview engines. WebKit/WebKitGTK (macOS, Linux) use the classic hidden
 * `textarea.inputarea`; Chromium-based WebView2 (Windows) instead renders a
 * `div.native-edit-context` (backed by the browser's `EditContext` API) — no `textarea` exists in
 * the DOM there at all. Confirmed on real hosted Windows dispatches: the
 * editor mounts correctly (a correctly-sized, correctly-addressed
 * `.monaco-editor` inside `.lf-editor`) and is genuinely focusable/clickable, but
 * `WebdriverIO.Element.addValue()`'s "Element Send Keys" never reaches the `native-edit-context`
 * div's document at all — click, focus and cursor movement all worked; typed text simply never
 * landed, and `.getValue()` reads a DOM `.value` property the div does not have.
 */

import { browser, $ } from '@wdio/globals';
import type { ChainablePromiseElement } from 'webdriverio';

export const EDITOR_INPUT_SELECTOR =
  '.monaco-editor textarea.inputarea, .monaco-editor .native-edit-context';

export function activeEditorInput(): ChainablePromiseElement {
  return $(EDITOR_INPUT_SELECTOR);
}

/**
 * Replaces the editor's current selection with `text`, the way a real paste does — not real
 * per-key typing, which two independent, real problems ruled out for this provider:
 *
 * 1. `browser.keys()` given an array of individual characters silently drops every space
 *    (`'hello world'` arrived as `'helloworld'`), confirmed against a plain `<input>` — nothing
 *    Monaco-specific about it. A single multi-character *string* passed to `browser.keys()`
 *    doesn't have this problem, but a string containing an embedded `\n` throws a `SyntaxError`
 *    from this provider's own "actions" endpoint, and — real LilyPond text always contains
 *    brackets/quotes — per-key or per-line delivery both raced Monaco's own bracket/quote
 *    auto-close handling into inserting extra closing characters into text that already balances
 *    its own brackets, corrupting it further with every subsequent character.
 *
 * A synthetic `paste` `ClipboardEvent` sidesteps all of that: it replaces a selection atomically,
 * the same way `addValue()`'s "Element Send Keys" does for a real `<textarea>` — confirmed
 * directly against a real, running Monaco instance (not just a plain `<input>`, which does *not*
 * react to a synthetic paste at all — Monaco has its own explicit paste handler; a plain `<input>`
 * relies on the browser's native, non-scriptable paste path instead).
 */
export async function pasteText(
  editor: WebdriverIO.Element | ChainablePromiseElement,
  text: string,
): Promise<void> {
  // Takes the caller's already-resolved element rather than re-running the selector itself: once
  // more than one Monaco instance can exist in the DOM (a second editor group, a preview pane),
  // "the first match" is not necessarily the one the caller just clicked and reads back from.
  //
  // Focus is set explicitly rather than assumed from a preceding `.click()`. Real Windows
  // evidence: with exactly one editor in the DOM and no ambiguity, a paste
  // dispatched after clicking the `native-edit-context` div still never reached the document when
  // focus had most recently been in the file tree — Monaco routes paste through the focused
  // input, and a click on that div does not reliably move focus there on Chromium the way it does
  // on WebKit. A real user pasting always has the editor focused; making that explicit keeps the
  // scenario honest instead of testing focus behaviour by accident.
  await browser.execute((el: HTMLElement, value: string) => {
    el.focus();
    const clipboardData = new DataTransfer();
    clipboardData.setData('text/plain', value);
    el.dispatchEvent(new ClipboardEvent('paste', { clipboardData, bubbles: true, cancelable: true }));
  }, editor, text);
}

/**
 * Make Monaco's *own* focus tracker consider the editor focused, not merely `document`.
 *
 * These are two different states, and only the second one gates Monaco's input handling. Real
 * Windows evidence caught them disagreeing outright: `document.activeElement` was
 * the `native-edit-context` div — so WebdriverIO's `isFocused()` reported true — while
 * `.monaco-editor` did not carry its `focused` class, and *every* delivery mechanism was ignored in
 * that state: a synthetic paste, `execCommand('insertText')` and a `beforeinput`/`input` pair all
 * left the document untouched. That is what four earlier hosted runs had been failing on, in a way
 * that looked like a broken filesystem watcher.
 *
 * `HTMLElement.focus()` cannot fix it on its own: it is specified as a no-op when the element is
 * already `document.activeElement`, so no `focus` event fires and Monaco's tracker never flips.
 * Blurring first guarantees the real event that the tracker actually listens for.
 */
export async function focusEditor(
  editor: WebdriverIO.Element | ChainablePromiseElement,
): Promise<void> {
  const outcome = await browser.execute((el: HTMLElement) => {
    const host = el.closest('.monaco-editor');
    const focused = (): boolean => host?.classList.contains('focused') ?? false;
    if (focused()) {
      return { how: 'already focused', hadSystemFocus: document.hasFocus() };
    }
    const hadSystemFocus = document.hasFocus();

    // `HTMLElement.focus()` is specified as a no-op when the element already *is*
    // `document.activeElement`, so on its own it fires no `focus` event and Monaco's tracker never
    // flips. Blurring first guarantees the state change.
    el.blur();
    el.focus();
    if (focused()) {
      return { how: 'blur+focus', hadSystemFocus };
    }

    // Still nothing, which is what real Windows does here. Chromium only
    // *delivers* the focus event once the window itself holds system focus; the element becomes
    // `activeElement` immediately, but the event that Monaco listens for is never dispatched while
    // the window is in the background — precisely the state a second app launch on a CI runner is
    // in. Dispatching it directly is the same synthetic-event route this suite already relies on
    // for paste, and it targets Monaco's own listener rather than simulating a user action the
    // product would otherwise handle differently.
    el.dispatchEvent(new FocusEvent('focus'));
    el.dispatchEvent(new FocusEvent('focusin', { bubbles: true }));
    return { how: focused() ? 'synthetic focus event' : 'FAILED', hadSystemFocus };
  }, editor);

  if (outcome.how === 'FAILED') {
    throw new Error(
      "Monaco's own focus tracker never flipped, so it will ignore every input mechanism "
      + `(document.hasFocus() was ${String(outcome.hadSystemFocus)})`,
    );
  }
}

/** How many Monaco instances and input surfaces currently exist — diagnostic only. */
export async function editorInstanceCounts(): Promise<{ editors: number; inputs: number }> {
  return browser.execute((selector: string) => ({
    editors: document.querySelectorAll('.monaco-editor').length,
    inputs: document.querySelectorAll(selector).length,
  }), EDITOR_INPUT_SELECTOR);
}

/**
 * `WebdriverIO.Element.getValue()` reads the DOM `.value` IDL property, which only a real
 * `<textarea>`/`<input>` has — the `native-edit-context` div has none.
 *
 * The obvious alternative, `HTMLElement.editContext.text` (a real accessor since Chromium 121,
 * which WebView2 ships), turned out not to be populated the way its own spec reads: real hosted
 * evidence logged the actual value as `""` while a same-run failure screenshot
 * showed the editor's visible content was byte-correct — so this reads the actual rendered lines
 * instead (`.view-lines .view-line`, one real DOM node per visible source line), which Monaco
 * keeps in sync with the model regardless of which input mechanism backs it. Sorted by each
 * line's own `top` offset rather than DOM order — Monaco is free to reuse/reorder these nodes for
 * virtualization on a large document, even though these fixtures are too small to trigger it.
 *
 * Callers must pass an already-`await`ed element, not the lazy `ChainablePromiseElement`
 * `activeEditorInput()` returns directly — passing an unresolved chainable element as a
 * `browser.execute()` argument does not serialize into a real DOM reference the way calling a
 * method directly on it does. Confirmed the hard way: a real failure screenshot showed
 * byte-correct editor content while this comparison still failed, until the caller's element was
 * awaited first. (The type stays a union — WebdriverIO's own `Awaited<ChainablePromiseElement>`
 * does not resolve the way a plain `Promise<T>` would, so TypeScript cannot enforce this by
 * itself; every call site in this codebase awaits its element first regardless.)
 */
export async function getEditorText(
  editor: WebdriverIO.Element | ChainablePromiseElement,
): Promise<string> {
  return browser.execute((el: HTMLElement) => {
    if ('value' in el) {
      return (el as HTMLTextAreaElement).value;
    }
    const viewLines = el.closest('.monaco-editor')?.querySelectorAll('.view-lines .view-line');
    if (!viewLines || viewLines.length === 0) {
      return '';
    }
    // Inlay hints (a moment such as `@0/1`, plus the spacer after it) are drawn inside the line
    // but are not part of the document. Monaco puts them in spans of their own, styled with a
    // generated `dyn-rule-*` class. They are removed from a copy: the live DOM stays untouched.
    const documentText = (line: Element): string => {
      const copy = line.cloneNode(true) as Element;
      copy.querySelectorAll('[class*="dyn-rule-"]').forEach((node) => node.remove());
      return copy.textContent ?? '';
    };
    return Array.from(viewLines)
      .map((line) => ({
        top: Number.parseFloat((line as HTMLElement).style.top || '0'),
        // Monaco renders spaces as non-breaking spaces (U+00A0) so HTML does not collapse them.
        // They are indistinguishable from ordinary spaces once serialized — which is exactly how
        // this cost several real hosted runs: a 300-attempt trace logged the
        // observed value as byte-identical to the expected string while `===` kept returning
        // false. Mapped back to real spaces so this returns the model's text, not its rendering.
        text: documentText(line).replaceAll('\u00A0', ' '),
      }))
      .sort((a, b) => a.top - b.top)
      .map((line) => line.text)
      .join('\n');
  }, editor);
}
