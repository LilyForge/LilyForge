// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import { hoverMarkdown } from './hoverMarkdown.js';

describe('hover documentation links', () => {
  it('renders local help through the single allowed command', () => {
    const [markdown] = hoverMarkdown({ kind: 'markdown', value: '[Manual](lilyforge-help://docs/symbol/relative)' });
    expect(markdown?.isTrusted).toEqual({ enabledCommands: ['lilyforge.openHelp'] });
    const encoded = markdown?.value.split('?')[1]?.slice(0, -1) ?? '';
    expect(JSON.parse(decodeURIComponent(encoded))).toEqual([{ kind: 'docs-symbol', symbol: 'relative' }]);
  });

  it('leaves unrelated commands untrusted', () => {
    const [markdown] = hoverMarkdown('[Run](command:some.other.command)');
    expect(markdown?.isTrusted).toBeUndefined();
  });

  it('preserves a manual search target through the trusted hover command', () => {
    const [markdown] = hoverMarkdown('[Search](lilyforge-help://docs/search/instrumentName)');
    const encoded = markdown?.value.split('?')[1]?.slice(0, -1) ?? '';
    expect(JSON.parse(decodeURIComponent(encoded))).toEqual([{ kind: 'docs-search', query: 'instrumentName' }]);
    expect(markdown?.isTrusted).toEqual({ enabledCommands: ['lilyforge.openHelp'] });
  });

  it('does not grant trust to malformed help destinations', () => {
    const [markdown] = hoverMarkdown('[Manual](lilyforge-help://other/relative)');
    expect(markdown?.isTrusted).toBeUndefined();
  });

  it('keeps normal Markdown and multiple hover sections', () => {
    expect(hoverMarkdown(['**Title**', { language: 'lilypond', value: 'c4' }])).toEqual([
      { value: '**Title**' }, { value: 'c4' },
    ]);
  });
});
