// SPDX-License-Identifier: GPL-3.0-or-later

import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { BridgeClient } from '../bridge/client.js';
import { useNewProjectWizardStore } from './newProjectWizardStore.js';

function mockClient(): { client: BridgeClient; request: ReturnType<typeof vi.fn> } {
  const request = vi.fn();
  return { client: { request } as unknown as BridgeClient, request };
}

beforeEach(() => {
  useNewProjectWizardStore.setState({
    isOpen: false,
    status: 'idle',
    error: null,
    templates: [],
    selectedTemplateId: null,
    parentDirectory: '',
    projectName: '',
    title: '',
    composer: '',
    instrument: '',
  });
});

describe('open', () => {
  it('fetches templates and pre-selects the first one', async () => {
    const { client, request } = mockClient();
    const templates = [
      { id: 'solo', name: 'Solo instrument', description: 'x' },
      { id: 'piano', name: 'Piano', description: 'y' },
    ];
    request.mockResolvedValue({ templates });

    await useNewProjectWizardStore.getState().open(client);

    expect(useNewProjectWizardStore.getState().isOpen).toBe(true);
    expect(useNewProjectWizardStore.getState().status).toBe('ready');
    expect(useNewProjectWizardStore.getState().templates).toEqual(templates);
    expect(useNewProjectWizardStore.getState().selectedTemplateId).toBe('solo');
  });

  it('degrades to an error status rather than throwing when templates cannot be fetched', async () => {
    const { client, request } = mockClient();
    request.mockRejectedValue(new Error('no bridge'));

    await useNewProjectWizardStore.getState().open(client);

    expect(useNewProjectWizardStore.getState().status).toBe('error');
    expect(useNewProjectWizardStore.getState().error).toBe('no bridge');
  });
});

describe('create', () => {
  it('refuses locally without a template, parent directory or name', async () => {
    const { client } = mockClient();
    await expect(useNewProjectWizardStore.getState().create(client)).rejects.toThrow(
      'a template, a parent directory and a project name are all required',
    );
  });

  it('composes the target path and calls project/create-from-template with trimmed vars', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({ files: ['/parent/my-piece/score.ly'] });
    useNewProjectWizardStore.setState({
      selectedTemplateId: 'solo',
      parentDirectory: '/parent/',
      projectName: 'my-piece',
      title: 'My Piece',
      composer: '  ',
      instrument: '',
    });

    const into = await useNewProjectWizardStore.getState().create(client);

    expect(request).toHaveBeenCalledWith('project/create-from-template', {
      id: 'solo',
      into: '/parent/my-piece',
      vars: { title: 'My Piece', composer: undefined, instrument: undefined },
    });
    expect(into).toBe('/parent/my-piece');
    expect(useNewProjectWizardStore.getState().isOpen).toBe(false);
  });

  it('surfaces a backend refusal (e.g. a non-empty target) rather than closing the dialog', async () => {
    const { client, request } = mockClient();
    request.mockRejectedValue(new Error('/parent/my-piece is not empty'));
    useNewProjectWizardStore.setState({
      isOpen: true,
      selectedTemplateId: 'solo',
      parentDirectory: '/parent',
      projectName: 'my-piece',
    });

    await expect(useNewProjectWizardStore.getState().create(client)).rejects.toThrow(
      '/parent/my-piece is not empty',
    );
    expect(useNewProjectWizardStore.getState().isOpen).toBe(true);
    expect(useNewProjectWizardStore.getState().error).toBe('/parent/my-piece is not empty');
  });
});
