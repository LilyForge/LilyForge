// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Registers the effective Rust-owned snippet registry as a Monaco `CompletionItemProvider` for
 * LilyPond. Accepting one uses `InsertAsSnippet`, so Monaco owns tabstops and undo.
 */

import * as monaco from 'monaco-editor/editor/editor.api';
import { LILYPOND_LANGUAGE_ID } from '../editor/monaco/language/lilypond.monarch.js';
import { insertableSnippets } from '../stores/snippetStore.js';

let registered = false;

/** Register the snippet completion provider exactly once, no matter how many editors mount —
 * matches `ensureLilyPondLanguageRegistered`'s own one-time-registration convention. */
export function ensureSnippetsRegistered(): void {
  if (registered) {
    return;
  }
  registered = true;

  monaco.languages.registerCompletionItemProvider(LILYPOND_LANGUAGE_ID, {
    provideCompletionItems: (model, position) => {
      const word = model.getWordUntilPosition(position);
      const range: monaco.IRange = {
        startLineNumber: position.lineNumber,
        endLineNumber: position.lineNumber,
        startColumn: word.startColumn,
        endColumn: word.endColumn,
      };
      const suggestions: monaco.languages.CompletionItem[] = insertableSnippets().map(({ snippet, scope }) => ({
        label: snippet.title,
        kind: monaco.languages.CompletionItemKind.Snippet,
        detail: `${snippet.description} · ${scope}`,
        insertText: snippet.body,
        insertTextRules: monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet,
        range,
      }));
      return { suggestions };
    },
  });
}
