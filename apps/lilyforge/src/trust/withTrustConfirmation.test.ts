// SPDX-License-Identifier: GPL-3.0-or-later

import { beforeEach, describe, expect, it, vi } from 'vitest';
import { BridgeRequestError } from '@lilyforge/lilybridge-client';
import { withTrustConfirmation } from './withTrustConfirmation.js';
import { useTrustConfirmationStore } from './trustConfirmationStore.js';

const trustRefusal = new BridgeRequestError({
  code: 'invalid-request',
  message: 'this project is not trusted for building yet; retry with `trust: true` to confirm',
});

beforeEach(() => {
  useTrustConfirmationStore.setState({ pending: null });
});

describe('withTrustConfirmation', () => {
  it('returns the result directly when the first attempt succeeds', async () => {
    const attempt = vi.fn().mockResolvedValue('ok');
    const result = await withTrustConfirmation('Building', attempt);
    expect(result).toBe('ok');
    expect(attempt).toHaveBeenCalledTimes(1);
    expect(attempt).toHaveBeenCalledWith(false);
  });

  it('passes through an error unrelated to trust without prompting', async () => {
    const attempt = vi.fn().mockRejectedValue(new Error('boom'));
    await expect(withTrustConfirmation('Building', attempt)).rejects.toThrow('boom');
    expect(useTrustConfirmationStore.getState().pending).toBeNull();
  });

  it('prompts and retries with trust: true when confirmed', async () => {
    const attempt = vi.fn().mockRejectedValueOnce(trustRefusal).mockResolvedValueOnce('ok');
    const promise = withTrustConfirmation('Building this project', attempt);

    // The dialog is now showing — confirm it, the way `TrustConfirmationDialog` would on a press.
    await vi.waitFor(() => {
      expect(useTrustConfirmationStore.getState().pending?.reason).toBe('Building this project');
    });
    useTrustConfirmationStore.getState().respond(true);

    await expect(promise).resolves.toBe('ok');
    expect(attempt).toHaveBeenNthCalledWith(1, false);
    expect(attempt).toHaveBeenNthCalledWith(2, true);
  });

  it('rethrows the original refusal when the user cancels', async () => {
    const attempt = vi.fn().mockRejectedValue(trustRefusal);
    const promise = withTrustConfirmation('Building', attempt);

    await vi.waitFor(() => {
      expect(useTrustConfirmationStore.getState().pending).not.toBeNull();
    });
    useTrustConfirmationStore.getState().respond(false);

    await expect(promise).rejects.toBe(trustRefusal);
    expect(attempt).toHaveBeenCalledTimes(1);
  });
});
