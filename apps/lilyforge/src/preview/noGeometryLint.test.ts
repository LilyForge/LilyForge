// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The rule under test: "a CI lint proves no frontend code parses a `transform`, `xlink:href` or
 * `textedit:` string" — not merely configured, *proven to fire*. This test loads the real
 * `eslint.config.js` (the same file `npm run lint` uses), extracts the exact `no-restricted-
 * syntax` rule block scoped to `src/preview/**`, and runs it — via `eslint`'s own `Linter`, not a
 * hand-rolled re-implementation of the selectors — against deliberately violating fixture source,
 * proving each of the three hazards it names is actually caught, and that the one sanctioned
 * idiom (`href.startsWith('textedit:')`, a prefix check for element identification) is not a
 * false positive.
 */

import { describe, expect, it } from 'vitest';
import { Linter, type Linter as LinterTypes } from 'eslint';
import tsParser from '@typescript-eslint/parser';
// eslint.config.js is the real, project-root config `npm run lint` uses — imported directly
// rather than duplicated, so this test proves the actual configured rule fires, not a copy of it
// that could silently drift from what CI enforces.
// @ts-expect-error -- a plain `.js` config file, outside this project's own `tsconfig` `include`
// (root-level tooling, `tsconfig.node.json`'s domain, matching that file's own comment about why
// type-aware linting is scoped away from it) — imported here purely for its runtime default
// export, which needs no type declaration to use correctly.
import eslintConfig from '../../eslint.config.js';

const FIXTURE_FILENAME = 'src/preview/pointclick/__lint_fixture__.ts';

function geometryLintRules(): LinterTypes.RulesRecord {
  const block = (eslintConfig as { files?: string[]; rules?: LinterTypes.RulesRecord }[]).find(
    (entry) =>
      entry.files?.includes('src/preview/**/*.{ts,tsx}') &&
      entry.rules?.['no-restricted-syntax'] !== undefined,
  );
  if (!block?.rules) {
    throw new Error(
      'eslint.config.js no longer has the src/preview geometry no-restricted-syntax block this ' +
        'test verifies — did the rule move or get renamed?',
    );
  }
  return block.rules;
}

function lint(code: string): LinterTypes.LintMessage[] {
  const linter = new Linter();
  const results = linter.verify(
    code,
    {
      // `Linter#verify`'s flat-config mode matches a passed-in config's own `files` glob against
      // the filename argument before applying its `rules` at all — omitting it produces a
      // "No matching configuration found" warning with every rule silently skipped, which would
      // make this test pass on its `.toBe(true)` assertions for the wrong reason (a config that
      // never actually ran) rather than the right one. `'**/*.ts'` is broad on purpose: what makes
      // this config *this module's* geometry rule is `rules` below, taken verbatim from
      // `eslint.config.js`'s own `src/preview/**/*.{ts,tsx}` block, not a second file-glob copy of
      // that scoping decision — the real config's own glob is proven separately, by this file's
      // own location under `src/preview/`.
      files: ['**/*.ts'],
      languageOptions: {
        parser: tsParser,
        ecmaVersion: 2023,
        sourceType: 'module',
      },
      rules: geometryLintRules(),
    },
    FIXTURE_FILENAME,
  );
  return results;
}

describe('the no-frontend-geometry lint', () => {
  it('flags reading an SVG element’s own transform attribute', () => {
    const messages = lint(`
      function readTransform(el: Element): string | null {
        return el.getAttribute('transform');
      }
    `);
    expect(messages.some((message) => message.ruleId === 'no-restricted-syntax')).toBe(true);
  });

  it('flags decoding a URI’s percent-encoding', () => {
    const messages = lint(`
      function decode(href: string): string {
        return decodeURIComponent(href);
      }
    `);
    expect(messages.some((message) => message.ruleId === 'no-restricted-syntax')).toBe(true);
  });

  it('flags a regex matching a textedit: URI’s contents', () => {
    const messages = lint(`
      function parseHref(href: string): RegExpMatchArray | null {
        return href.match(/textedit:\\/\\/(.*):(\\d+):(\\d+):(\\d+)/);
      }
    `);
    expect(messages.some((message) => message.ruleId === 'no-restricted-syntax')).toBe(true);
  });

  it('does NOT flag the sanctioned prefix-check idiom for element identification', () => {
    const messages = lint(`
      function isTextEditAnchor(href: string): boolean {
        return href.startsWith('textedit:');
      }
      function readOrdinaryAttribute(el: Element): string | null {
        return el.getAttribute('href');
      }
    `);
    expect(messages.filter((message) => message.ruleId === 'no-restricted-syntax')).toEqual([]);
  });

  it('does NOT flag ordinary, unrelated code with no geometry hazard at all', () => {
    const messages = lint(`
      export function add(a: number, b: number): number {
        return a + b;
      }
    `);
    expect(messages.filter((message) => message.ruleId === 'no-restricted-syntax')).toEqual([]);
  });
});
