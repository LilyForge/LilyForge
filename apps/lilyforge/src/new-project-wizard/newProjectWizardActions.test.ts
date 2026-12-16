// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';
import type { BridgeClient } from '../bridge/client.js';
import { listTemplates, createFromTemplate } from './newProjectWizardActions.js';

function mockClient(): { client: BridgeClient; request: ReturnType<typeof vi.fn> } {
  const request = vi.fn();
  return { client: { request } as unknown as BridgeClient, request };
}

describe('listTemplates', () => {
  it('dispatches project/templates with no params and returns the list', async () => {
    const { client, request } = mockClient();
    const templates = [{ id: 'solo', name: 'Solo instrument', description: 'x' }];
    request.mockResolvedValue({ templates });

    const result = await listTemplates(client);

    expect(request).toHaveBeenCalledWith('project/templates', undefined);
    expect(result).toEqual(templates);
  });
});

describe('createFromTemplate', () => {
  it('dispatches project/create-from-template with id, into and vars', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({ files: ['/tmp/new/score.ly'] });

    const result = await createFromTemplate(client, 'solo', '/tmp/new', {
      title: 'My Piece',
    });

    expect(request).toHaveBeenCalledWith('project/create-from-template', {
      id: 'solo',
      into: '/tmp/new',
      vars: { title: 'My Piece' },
    });
    expect(result).toEqual(['/tmp/new/score.ly']);
  });

  it('propagates a refusal rather than swallowing it', async () => {
    const { client, request } = mockClient();
    const refusal = new Error('/tmp/new is not empty');
    request.mockRejectedValue(refusal);
    await expect(createFromTemplate(client, 'solo', '/tmp/new', {})).rejects.toBe(refusal);
  });
});
