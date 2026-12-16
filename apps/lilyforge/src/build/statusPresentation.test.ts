// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import { statusTone, statusLabel } from './statusPresentation.js';

const identity = (key: string): string => key;

describe('statusTone', () => {
  it('a build that only warns is never presented as a failure (AC-2)', () => {
    expect(statusTone({ status: 'succeeded-with-warnings' })).toBe('warning');
    expect(statusTone({ status: 'succeeded-with-warnings' })).not.toBe('error');
  });

  it('failed and timed-out are both errors', () => {
    expect(statusTone({ status: 'failed' })).toBe('error');
    expect(statusTone({ status: 'timed-out' })).toBe('error');
  });

  it('succeeded is success; cancelled and not-run are neutral', () => {
    expect(statusTone({ status: 'succeeded' })).toBe('success');
    expect(statusTone({ status: 'cancelled' })).toBe('neutral');
    expect(statusTone({ status: 'not-run', reason: 'no toolchain' })).toBe('neutral');
  });
});

describe('statusLabel', () => {
  it('calls the translate function with a literal, statically-discoverable key per status', () => {
    expect(statusLabel(identity, { status: 'succeeded' })).toBe('build.status.succeeded');
    expect(statusLabel(identity, { status: 'succeeded-with-warnings' })).toBe(
      'build.status.succeeded-with-warnings',
    );
    expect(statusLabel(identity, { status: 'not-run', reason: 'x' })).toBe('build.status.not-run');
  });
});
