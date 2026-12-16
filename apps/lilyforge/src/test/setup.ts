// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach } from 'vitest';
import { cleanup } from '@testing-library/react';
import '@testing-library/jest-dom/vitest';
// Real translations, not raw keys, in every component test that renders translated text —
// exactly the resources the app itself loads (`src/i18n/index.ts`), not a test-only stand-in.
import '../i18n/index.js';

// `vitest.config`'s `test.globals: false` (docs/CONVENTIONS.md §2: no implicit globals) means
// `@testing-library/react`'s own auto-cleanup — which registers itself against a *global*
// `afterEach` — never fires on its own. Registered explicitly here instead, once, for every test
// file in the suite.
afterEach(() => {
  cleanup();
});

/**
 * jsdom implements neither: `react-aria-components`'s `Virtualizer` and `dockview` both use
 * `ResizeObserver` to react to their container's size, and some of `react-aria`'s overlay
 * positioning code calls `IntersectionObserver`.
 *
 * A real `ResizeObserver` fires its callback once, asynchronously, right after `observe()` is
 * called, with the element's size at that moment — that first callback is what
 * `Virtualizer` waits for before it narrows down from its initial "nothing measured yet, render
 * a starting estimate" state to an actual virtualized window. A no-op stub that never calls back
 * leaves it in that initial state forever, which is exactly what made
 * `Tree.test.tsx`/`Table.test.tsx`'s large-dataset tests render every row instead of a bounded
 * window. This stub reproduces that one real behaviour — nothing else about `ResizeObserver`
 * (dynamic re-firing on later size changes) matters to this suite.
 */
class ResizeObserverStub {
  readonly #callback: ResizeObserverCallback;

  constructor(callback: ResizeObserverCallback) {
    this.#callback = callback;
  }

  observe(target: Element): void {
    queueMicrotask(() => {
      const rect = target.getBoundingClientRect();
      const entry = {
        target,
        contentRect: rect,
        borderBoxSize: [{ inlineSize: rect.width, blockSize: rect.height }],
        contentBoxSize: [{ inlineSize: rect.width, blockSize: rect.height }],
        devicePixelContentBoxSize: [{ inlineSize: rect.width, blockSize: rect.height }],
      } as unknown as ResizeObserverEntry;
      this.#callback([entry], this);
    });
  }
  unobserve(): void {
    /* no-op */
  }
  disconnect(): void {
    /* no-op */
  }
}

class IntersectionObserverStub {
  observe(): void {
    /* no-op */
  }
  unobserve(): void {
    /* no-op */
  }
  disconnect(): void {
    /* no-op */
  }
  takeRecords(): IntersectionObserverEntry[] {
    return [];
  }
}

// `Reflect.set` rather than `(globalThis as any).X = ...`: jsdom's `globalThis` type has no
// `ResizeObserver`/`IntersectionObserver` members to assign into, and `Reflect.set` sidesteps
// that without an `any` escape hatch.
if (!('ResizeObserver' in globalThis)) {
  Reflect.set(globalThis, 'ResizeObserver', ResizeObserverStub);
}
if (!('IntersectionObserver' in globalThis)) {
  Reflect.set(globalThis, 'IntersectionObserver', IntersectionObserverStub);
}

/**
 * `monaco-editor`'s clipboard contribution feature-detects the
 * legacy `document.queryCommandSupported('paste')` at *module import time*, not lazily — jsdom
 * implements neither `queryCommandSupported` nor `execCommand`, so simply importing
 * `monaco-editor` (transitively, from any component under test) throws before a single test in
 * the file runs. Real behaviour does not matter here: nothing in this suite exercises the
 * legacy-clipboard fallback path these two feature-detect for, only whether importing the module
 * succeeds.
 */
if (!('queryCommandSupported' in document)) {
  Reflect.set(document, 'queryCommandSupported', () => false);
}
if (!('execCommand' in document)) {
  Reflect.set(document, 'execCommand', () => false);
}

/**
 * `monaco-editor`'s standalone theme service asks `window.matchMedia('(forced-colors: active)')`
 * to auto-detect the OS's own high-contrast setting, lazily, the first time an editor instance is
 * created — jsdom implements no `matchMedia` at all. A `MediaQueryList` stub that never matches
 * and never fires is correct here regardless: this suite has no OS-level "forced colors" setting
 * to detect.
 */
if (typeof window.matchMedia !== 'function') {
  Reflect.set(window, 'matchMedia', (query: string) => ({
    matches: false,
    media: query,
    onchange: null,
    addListener: () => undefined,
    removeListener: () => undefined,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
    dispatchEvent: () => false,
  }));
}
