// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/react';
import { PropertyNameField } from './PropertyNameField.js';

afterEach(() => {
  vi.useRealTimers();
});

describe('PropertyNameField', () => {
  it('leaves no timer behind when it is removed just after losing focus', () => {
    vi.useFakeTimers();
    const { unmount } = render(<PropertyNameField label="Property" value="" onChange={() => undefined} />);
    const before = vi.getTimerCount();

    const field = screen.getByLabelText('Property');
    fireEvent.focus(field);
    fireEvent.blur(field);
    expect(vi.getTimerCount()).toBe(before + 1);

    unmount();
    expect(vi.getTimerCount()).toBe(before);
  });
});
