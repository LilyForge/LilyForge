// SPDX-License-Identifier: GPL-3.0-or-later

import { beforeEach, describe, expect, it, vi } from 'vitest';

import type { UpdateOffer } from '../bridge/updater.js';

const bridge = vi.hoisted(() => ({
  checkForUpdate: vi.fn(),
  installUpdate: vi.fn(),
  cancelUpdate: vi.fn(),
  listenForUpdateProgress: vi.fn(),
}));
vi.mock('../bridge/updater.js', () => bridge);

const { useUpdateStore } = await import('./updateStore.js');

const OFFER: UpdateOffer = {
  currentVersion: '0.9.0-beta.1',
  version: '0.9.0-beta.2',
  channel: 'beta',
  notes: 'Fixes.',
  date: null,
};

describe('update store', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    bridge.listenForUpdateProgress.mockResolvedValue(() => undefined);
    useUpdateStore.setState({ open: false, phase: { kind: 'idle' } });
  });

  it('reports a current version when the check finds nothing', async () => {
    bridge.checkForUpdate.mockResolvedValue(null);
    await useUpdateStore.getState().showAndCheck('stable');
    expect(bridge.checkForUpdate).toHaveBeenCalledWith('stable');
    expect(useUpdateStore.getState()).toMatchObject({ open: true, phase: { kind: 'current' } });
  });

  it('shows a failed check as an error rather than as "up to date"', async () => {
    bridge.checkForUpdate.mockRejectedValue(new Error('offline'));
    await useUpdateStore.getState().showAndCheck('stable');
    expect(useUpdateStore.getState().phase).toEqual({
      kind: 'failed',
      message: 'offline',
      offer: null,
    });
  });

  it('installs exactly the version it offered', async () => {
    bridge.checkForUpdate.mockResolvedValue(OFFER);
    bridge.installUpdate.mockResolvedValue(undefined);
    await useUpdateStore.getState().check('beta');
    await useUpdateStore.getState().install();
    expect(bridge.installUpdate).toHaveBeenCalledWith('0.9.0-beta.2');
    expect(useUpdateStore.getState().phase).toEqual({ kind: 'installed', offer: OFFER });
  });

  it('keeps the offer after a failed install, so it can be retried', async () => {
    bridge.checkForUpdate.mockResolvedValue(OFFER);
    bridge.installUpdate.mockRejectedValue('signature mismatch');
    await useUpdateStore.getState().check('beta');
    await useUpdateStore.getState().install();
    expect(useUpdateStore.getState().phase).toEqual({
      kind: 'failed',
      message: 'signature mismatch',
      offer: OFFER,
    });
  });

  it('does nothing when asked to install without an offer', async () => {
    await useUpdateStore.getState().install();
    expect(bridge.installUpdate).not.toHaveBeenCalled();
  });

  it('cancels only a running download', async () => {
    await useUpdateStore.getState().cancel();
    expect(bridge.cancelUpdate).not.toHaveBeenCalled();
    useUpdateStore.setState({ phase: { kind: 'downloading', offer: OFFER, progress: null } });
    await useUpdateStore.getState().cancel();
    expect(bridge.cancelUpdate).toHaveBeenCalledOnce();
  });

  it('keeps a running download when the dialog is closed', () => {
    useUpdateStore.setState({
      open: true,
      phase: { kind: 'downloading', offer: OFFER, progress: null },
    });
    useUpdateStore.getState().close();
    expect(useUpdateStore.getState()).toMatchObject({
      open: false,
      phase: { kind: 'downloading' },
    });
  });
});
