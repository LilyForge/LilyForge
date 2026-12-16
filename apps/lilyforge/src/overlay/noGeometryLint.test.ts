// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The grob inspector NFR: the no-frontend-geometry lint
 * (`preview/noGeometryLint.test.ts`'s own doc explains the original requirement) now also covers
 * every file under this directory — proven here the same way that test proves it for the preview
 * module: load the real `eslint.config.js`, extract the same shared rule block (now scoped to
 * several globs, this directory's own glob among them), and run it against a fixture path actually
 * under this directory, so this test fails if that glob ever stops matching it, not only if the
 * rules themselves are removed.
 */

import { describe, expect, it } from 'vitest';
import { Linter, type Linter as LinterTypes } from 'eslint';
import tsParser from '@typescript-eslint/parser';
// @ts-expect-error -- see `preview/noGeometryLint.test.ts`'s identical import for why this needs
// no type declaration: a plain `.js` config file outside this project's own `tsconfig` `include`.
import eslintConfig from '../../eslint.config.js';

const FIXTURE_FILENAME = 'src/overlay/__lint_fixture__.ts';

function geometryLintRules(): LinterTypes.RulesRecord {
  const block = (eslintConfig as { files?: string[]; rules?: LinterTypes.RulesRecord }[]).find(
    (entry) =>
      entry.files?.includes('src/overlay/**/*.{ts,tsx}') &&
      entry.rules?.['no-restricted-syntax'] !== undefined,
  );
  if (!block?.rules) {
    throw new Error(
      'eslint.config.js no longer scopes the geometry no-restricted-syntax block to ' +
        'src/overlay/**/*.{ts,tsx} — did the rule move or lose that glob?',
    );
  }
  return block.rules;
}

function lint(code: string): LinterTypes.LintMessage[] {
  const linter = new Linter();
  return linter.verify(
    code,
    {
      files: ['**/*.ts'],
      languageOptions: { parser: tsParser, ecmaVersion: 2023, sourceType: 'module' },
      rules: geometryLintRules(),
    },
    FIXTURE_FILENAME,
  );
}

describe('the no-frontend-geometry lint, extended to src/overlay/**', () => {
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

  it('does NOT flag ordinary code with no geometry hazard', () => {
    const messages = lint(`
      export function add(a: number, b: number): number {
        return a + b;
      }
    `);
    expect(messages.filter((message) => message.ruleId === 'no-restricted-syntax')).toEqual([]);
  });
});
