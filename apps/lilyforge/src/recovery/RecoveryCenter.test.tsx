// SPDX-License-Identifier: GPL-3.0-or-later

import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { BridgeClient } from '../bridge/client.js';
import { RecoveryCenter } from './RecoveryCenter.js';

const { relaunchInSafeMode, requestNativeClose } = vi.hoisted(() => ({
  relaunchInSafeMode: vi.fn().mockResolvedValue(undefined),
  requestNativeClose: vi.fn().mockResolvedValue(undefined),
}));
vi.mock('../bridge/windowLifecycle.js', () => ({ relaunchInSafeMode, requestNativeClose }));

const entry = {
  id: '0'.repeat(64),
  'project-root': '/scores/work',
  path: 'score.ly',
  generation: 4,
  'captured-unix-ms': 1_700_000_000_000,
  'has-bom': false,
  'line-ending': 'lf',
  disposition: 'pending',
  'disk-relationship': 'changed',
} as const;

function clientWithEntries(
  entries: readonly typeof entry[],
  statusOverrides: Record<string, unknown> = {},
) {
  const request = vi.fn((method: string): Promise<unknown> => {
    if (method === 'recovery/status') {
      return Promise.resolve({
        entries,
        'previous-exit': 'unclean',
        'safe-mode': false,
        'consecutive-unclean-starts': 0,
        'suggest-safe-mode': false,
        'protection-error': null,
        ...statusOverrides,
      });
    }
    if (method === 'recovery/discard') {
      return Promise.resolve({});
    }
    if (method === 'recovery/read') {
      return Promise.resolve({ entry, text: 'recovered { d\'4 }' });
    }
    if (method === 'project/read-file') {
      return Promise.resolve({ content: 'disk { c4 }', 'line-ending': 'lf', 'has-bom': false });
    }
    if (method === 'recovery/reset-local-state-preview') {
      return Promise.resolve({
        items: [
          { resource: 'settings', path: '/app/config/config.toml' },
          { resource: 'cache', path: '/app/cache' },
        ],
        'preserves-recovery': true,
        'preserves-projects': true,
      });
    }
    if (method === 'recovery/reset-local-state') {
      return Promise.resolve({
        removed: [],
        failures: [],
        'restart-required': true,
      });
    }
    return Promise.reject(new Error(`unexpected method ${method}`));
  });
  return { client: { request } as unknown as BridgeClient, request };
}

describe('RecoveryCenter', () => {
  it('explains the non-destructive recovery contract after an unclean exit', async () => {
    const { client } = clientWithEntries([]);
    render(<RecoveryCenter client={client} />);

    expect(await screen.findByRole('dialog', { name: 'Recovery Centre' })).toBeInTheDocument();
    expect(screen.getByText(/never written over a project file automatically/i)).toBeVisible();
    expect(screen.getByText(/--safe-mode/)).toBeVisible();
  });

  it('shows disk divergence and requires a second discard action', async () => {
    const user = userEvent.setup();
    const { client, request } = clientWithEntries([entry]);
    render(<RecoveryCenter client={client} />);

    expect(await screen.findByText('score.ly')).toBeVisible();
    expect(screen.getByText(/Disk changed/i)).toBeVisible();
    await user.click(screen.getByRole('button', { name: 'Discard' }));
    expect(request).not.toHaveBeenCalledWith('recovery/discard', expect.anything());
    await user.click(screen.getByRole('button', { name: 'Confirm discard' }));
    expect(request).toHaveBeenCalledWith('recovery/discard', { id: entry.id });
  });

  it('previews exact reset paths and requires explicit confirmation', async () => {
    const user = userEvent.setup();
    const { client, request } = clientWithEntries([]);
    render(<RecoveryCenter client={client} />);

    await screen.findByRole('dialog', { name: 'Recovery Centre' });
    await user.click(screen.getByRole('button', { name: /Reset local application state/i }));
    expect(await screen.findByText('/app/config/config.toml')).toBeVisible();
    expect(screen.getByText('/app/cache')).toBeVisible();
    expect(screen.getByText(/every user project are preserved/i)).toBeVisible();
    expect(request).not.toHaveBeenCalledWith('recovery/reset-local-state', undefined);

    await user.click(screen.getByRole('button', { name: 'Reset the listed state' }));
    expect(request).toHaveBeenCalledWith('recovery/reset-local-state', undefined);
  });

  it('compares the recovered text with disk without writing anything', async () => {
    const user = userEvent.setup();
    const { client, request } = clientWithEntries([entry]);
    render(<RecoveryCenter client={client} />);

    await screen.findByText('score.ly');
    await user.click(screen.getByRole('button', { name: 'Compare with disk' }));

    expect(await screen.findByText("recovered { d'4 }")).toBeVisible();
    expect(screen.getByText(/original project/i)).toBeVisible();
    expect(request).toHaveBeenCalledWith('recovery/read', { id: entry.id });
    expect(request).not.toHaveBeenCalledWith('project/save-file', expect.anything());
    expect(request).not.toHaveBeenCalledWith('recovery/mark-restored', expect.anything());

    await user.click(screen.getByRole('button', { name: 'Hide comparison' }));
    expect(screen.queryByText("recovered { d'4 }")).not.toBeInTheDocument();
  });

  it('offers Start in Safe Mode after repeated unclean starts and relaunches before closing', async () => {
    const user = userEvent.setup();
    const { client } = clientWithEntries([], {
      'consecutive-unclean-starts': 3,
      'suggest-safe-mode': true,
    });
    render(<RecoveryCenter client={client} />);

    const banner = await screen.findByText(/closed unexpectedly 3 times in a row/i);
    expect(banner).toBeVisible();
    expect(relaunchInSafeMode).not.toHaveBeenCalled();

    await user.click(screen.getByRole('button', { name: 'Start in Safe Mode' }));
    expect(relaunchInSafeMode).toHaveBeenCalled();
    expect(requestNativeClose).toHaveBeenCalled();
  });
});
