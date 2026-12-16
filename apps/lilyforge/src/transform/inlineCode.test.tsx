// SPDX-License-Identifier: GPL-3.0-or-later

import { render } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import { InlineCode } from './inlineCode.js';

describe('InlineCode', () => {
  it('renders backticked source as code and keeps everything else as text', () => {
    const { container } = render(<p><InlineCode text="Removed `\relative c'` and `<b>`" /></p>);
    expect([...container.querySelectorAll('code')].map((code) => code.textContent)).toEqual(["\\relative c'", '<b>']);
    expect(container.textContent).toBe("Removed \\relative c' and <b>");
  });

  it('shows an unbalanced backtick as written', () => {
    const { container } = render(<p><InlineCode text="a ` b" /></p>);
    expect(container.querySelector('code')).toBeNull();
    expect(container.textContent).toBe('a ` b');
  });
});
