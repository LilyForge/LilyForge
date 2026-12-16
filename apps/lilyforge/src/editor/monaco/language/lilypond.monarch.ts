// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The fallback tokenizer: a small, syntax-only Monarch
 * grammar active before the `ls` connection's `initialize` resolves, so a file opened in that
 * window is not entirely unstyled. Presentation only, permitted under ADR-0004's line — it
 * colours tokens, it does not decide what any of them mean. `lilyls`'s own semantic tokens
 * (`ls/textDocument/semanticTokens/full`) take over, precisely, once the connection is live; this
 * grammar is never consulted again after that, and is deliberately not kept in sync with
 * `crates/lilyparse`'s real lexer — approximate is the whole point of a fallback.
 */

import type { languages } from 'monaco-editor';

export const LILYPOND_LANGUAGE_ID = 'lilypond';

export const lilypondLanguageConfiguration: languages.LanguageConfiguration = {
  comments: {
    lineComment: '%',
    blockComment: ['%{', '%}'],
  },
  brackets: [
    ['{', '}'],
    ['<', '>'],
    ['<<', '>>'],
    ['(', ')'],
  ],
  autoClosingPairs: [
    { open: '{', close: '}' },
    { open: '(', close: ')' },
    { open: '"', close: '"' },
  ],
  surroundingPairs: [
    { open: '{', close: '}' },
    { open: '(', close: ')' },
    { open: '"', close: '"' },
  ],
};

export const lilypondMonarchLanguage: languages.IMonarchLanguage = {
  defaultToken: '',
  tokenPostfix: '.lilypond',

  keywords: [
    'version',
    'include',
    'language',
    'header',
    'score',
    'layout',
    'midi',
    'paper',
    'markup',
    'markuplist',
    'relative',
    'absolute',
    'fixed',
    'new',
    'context',
    'with',
    'override',
    'revert',
    'set',
    'unset',
    'once',
    'tweak',
    'clef',
    'key',
    'time',
    'tempo',
    'repeat',
    'alternative',
    'voiceOne',
    'voiceTwo',
  ],

  // A LilyPond pitch: a lowercase note name in one of the built-in pitch languages, optionally
  // followed by accidentals and an octave mark. Approximate on purpose (see this file's own doc).
  pitch: /[a-g](?:is|es|s|f)*[',]*\b/,

  tokenizer: {
    root: [
      [/%\{/, 'comment.lilypond', '@blockComment'],
      [/%.*$/, 'comment.lilypond'],

      [/\\[a-zA-Z][a-zA-Z]*/, {
        cases: {
          '@keywords': 'keyword.lilypond',
          '@default': 'keyword.lilypond',
        },
      }],

      [/"/, 'string.lilypond', '@string'],

      [/\d+\.*/, 'number.lilypond'],
      [/@pitch/, 'variable.lilypond'],

      [/[{}()<>|=]/, 'delimiter.lilypond'],
      [/<<|>>/, 'delimiter.lilypond'],

      [/[a-zA-Z][a-zA-Z0-9]*/, 'identifier'],
      [/[ \t\r\n]+/, ''],
    ],

    blockComment: [
      [/%\}/, 'comment.lilypond', '@pop'],
      [/./, 'comment.lilypond'],
    ],

    string: [
      [/\\./, 'string.lilypond'],
      [/"/, 'string.lilypond', '@pop'],
      [/./, 'string.lilypond'],
    ],
  },
};
