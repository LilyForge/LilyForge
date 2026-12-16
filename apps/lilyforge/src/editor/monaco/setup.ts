// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * One-time Monaco setup: the worker environment, the
 * LilyPond language and its fallback tokenizer, and the theme sync hook every mounted editor
 * shares.
 *
 * The worker: Vite's own native `new URL(..., import.meta.url)` + `new Worker(...)` support
 * bundles `editor.worker.js` as a local asset in both `vite dev` and `vite build` — no
 * third-party plugin, no CDN URL (`vite.config.ts`'s own note has the fuller story of why not a
 * plugin). Only the base worker: LilyPond is our own Monarch grammar
 * (`./language/lilypond.monarch.ts`), not one of Monaco's built-in languages with a dedicated
 * worker, and this app edits no CSS/HTML/JSON/TypeScript of its own that would need theirs.
 */

import { useEffect } from 'react';
import * as monaco from 'monaco-editor/editor/editor.api';
// Vite's `?worker` suffix — a static import that bundles the worker and all of its relative module
// imports into a real same-origin worker asset. `?url` is insufficient here: Vite may inline the
// tiny entry module as a `data:` URL, after which WebKit cannot resolve that entry's relative
// `../internal/...` imports and Monaco falls back to doing worker work on the UI thread. The
// subpath deliberately omits `esm/vs/`: `monaco-editor`'s own
// `package.json` `exports` map is `"./*": "./esm/vs/*.js"`, so that prefix is what the map
// *adds*, not part of the public subpath — importing `monaco-editor/esm/vs/editor/editor.worker`
// (matching the real on-disk path) asks the map to resolve `esm/vs/esm/vs/editor/editor.worker`
// and fails. This is the same root cause `vite.config.ts`'s own note traces the third-party
// plugin's identical failure to; only the correct subpath was missing, not a bundler workaround.
import EditorWorker from 'monaco-editor/editor/editor.worker.js?worker';
import { useLayoutStore } from '../../stores/layoutStore.js';
import { applyTheme } from '../../design-system/themes/applyTheme.js';
import { syncMonacoTheme } from './theme.js';
import {
  LILYPOND_LANGUAGE_ID,
  lilypondLanguageConfiguration,
  lilypondMonarchLanguage,
} from './language/lilypond.monarch.js';
import { ensureSnippetsRegistered } from '../../snippets/registerSnippets.js';

self.MonacoEnvironment = {
  getWorker: () => new EditorWorker(),
};

let registered = false;

/** Register the LilyPond language exactly once, no matter how many editors mount. */
export function ensureLilyPondLanguageRegistered(): void {
  if (registered) {
    return;
  }
  registered = true;
  monaco.languages.register({ id: LILYPOND_LANGUAGE_ID, extensions: ['.ly', '.ily'] });
  monaco.languages.setLanguageConfiguration(LILYPOND_LANGUAGE_ID, lilypondLanguageConfiguration);
  monaco.languages.setMonarchTokensProvider(LILYPOND_LANGUAGE_ID, lilypondMonarchLanguage);
  // The curated snippet library, offered the same way
  // every other LilyPond completion is — no separate registration call for callers to remember.
  ensureSnippetsRegistered();
}

/** Keep Monaco's active theme in step with the design system's (`./theme.js`). Applies the theme
 * to the document itself — `data-theme` and an installed theme's colours — redundantly with
 * `ThemeProvider`'s own effect, so this is correct regardless of effect ordering between the two:
 * `getComputedStyle` below must see the target theme's values, not whatever was applied before. */
export function useSyncMonacoTheme(): void {
  const theme = useLayoutStore((store) => store.state.theme);
  const installed = useLayoutStore((store) => store.state.installedTheme);
  useEffect(() => {
    applyTheme(theme, installed);
    syncMonacoTheme(theme);
  }, [theme, installed]);
}
