// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import { BridgeRequestError } from '@lilyforge/lilybridge-client';
import { isTrustRefusal } from './isTrustRefusal.js';

describe('isTrustRefusal', () => {
  it('recognises the exact refusal build/run reports', () => {
    const error = new BridgeRequestError({
      code: 'invalid-request',
      message:
        'this project is not trusted for building yet; retry with `trust: true` to confirm',
    });
    expect(isTrustRefusal(error)).toBe(true);
  });

  it('recognises the exact refusal trace/eval reports', () => {
    const error = new BridgeRequestError({
      code: 'invalid-request',
      message:
        'this project is not trusted for Scheme evaluation yet; retry with `trust: true` to confirm',
    });
    expect(isTrustRefusal(error)).toBe(true);
  });

  it('does not match an unrelated invalid-request error', () => {
    const error = new BridgeRequestError({ code: 'invalid-request', message: 'no such path' });
    expect(isTrustRefusal(error)).toBe(false);
  });

  it('does not match a differently-coded error even with the same wording', () => {
    const error = new BridgeRequestError({ code: 'internal', message: 'trust: true' });
    expect(isTrustRefusal(error)).toBe(false);
  });

  it('does not match a non-BridgeRequestError value', () => {
    expect(isTrustRefusal(new Error('trust: true'))).toBe(false);
    expect(isTrustRefusal('trust: true')).toBe(false);
    expect(isTrustRefusal(null)).toBe(false);
  });
});
