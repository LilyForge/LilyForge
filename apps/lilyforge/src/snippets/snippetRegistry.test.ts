// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import {
  insertableSnippets,
  SNIPPET_DISPLAY_LIMIT,
  snippetDisplayWindow,
  useSnippetStore,
} from '../stores/snippetStore.js';

describe('insertableSnippets', () => {
  it('uses only effective enabled definitions from the backend answer', () => {
    useSnippetStore.setState({
      list: {
        recoveries: [],
        snippets: [
          { scope: 'builtin', effective: false, 'shadowed-by': 'project', snippet: definition('one', true) },
          { scope: 'project', effective: true, snippet: definition('one', false) },
          { scope: 'user', effective: true, snippet: definition('two', true) },
        ],
      },
    });
    expect(insertableSnippets().map(({ snippet }) => snippet.id)).toEqual(['two']);
  });
});

describe('snippetDisplayWindow', () => {
  it('renders every result up to the limit and counts the rest past it', () => {
    const few = Array.from({ length: SNIPPET_DISPLAY_LIMIT }, (_, index) => index);
    expect(snippetDisplayWindow(few)).toEqual({ shown: few, hidden: 0 });

    const many = Array.from({ length: 10_000 }, (_, index) => index);
    const window = snippetDisplayWindow(many);
    expect(window.shown).toEqual(many.slice(0, SNIPPET_DISPLAY_LIMIT));
    expect(window.hidden).toBe(10_000 - SNIPPET_DISPLAY_LIMIT);
  });
});

function definition(id: string, enabled: boolean) {
  return {
    id,
    title: id,
    description: id,
    tags: [],
    body: '$0',
    modes: ['music'] as ('music')[],
    'lilypond-version': null,
    enabled,
    'quick-insert': [],
    'follow-up': null,
  };
}
