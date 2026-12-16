// SPDX-License-Identifier: GPL-3.0-or-later

import { BridgeCancelledError } from '@lilyforge/lilybridge-client';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import type { BridgeClient } from '../bridge/client.js';
import { addInstrument } from './ensembleEditing.js';
import { destinationOf, folderNameProblem, useAdvancedWizardStore } from './advancedWizardStore.js';

interface Deferred<T> {
  promise: Promise<T>;
  resolve: (value: T) => void;
  reject: (error: unknown) => void;
}

function deferred<T>(): Deferred<T> {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((ok, fail) => { resolve = ok; reject = fail; });
  return { promise, resolve, reject };
}

function mockClient() {
  const request = vi.fn();
  const requestCancellable = vi.fn();
  return { client: { request, requestCancellable } as unknown as BridgeClient, request, requestCancellable };
}

const flute = { id: 'flute', name: 'Flute' };

beforeEach(() => {
  useAdvancedWizardStore.getState().reset();
  useAdvancedWizardStore.setState({ revision: 0, previewRevision: -1, preview: null });
});

describe('advancedWizardStore', () => {
  it('sends the specification and destination, and shows only the newest preview', async () => {
    const { client, request } = mockClient();
    const store = useAdvancedWizardStore.getState();
    store.edit((spec) => addInstrument(spec, flute));
    store.setParentDirectory('/scores/');
    store.setFolderName(' sonata ');

    const older = deferred<unknown>();
    request.mockReturnValueOnce(older.promise);
    const olderPreview = useAdvancedWizardStore.getState().refreshPreview(client);
    expect(request).toHaveBeenCalledWith('project/generate-preview', {
      spec: expect.objectContaining({ instruments: [flute], order: ['flute'] }) as unknown,
      into: '/scores/sonata',
      'save-spec': false,
    });

    useAdvancedWizardStore.getState().edit((spec) => addInstrument(spec, { id: 'oboe', name: 'Oboe' }));
    request.mockResolvedValueOnce({ problems: [], project: { files: [], targets: [], warnings: [] } });
    await useAdvancedWizardStore.getState().refreshPreview(client);
    older.resolve({ problems: [{ severity: 'error', code: 'stale', path: 'x', message: 'old' }] });
    await olderPreview;

    const state = useAdvancedWizardStore.getState();
    expect(state.previewRevision).toBe(state.revision);
    expect(state.preview?.problems).toEqual([]);
  });

  it('cancels a running validation on any edit and ignores its late cancellation', async () => {
    const { client, requestCancellable } = mockClient();
    const running = deferred<unknown>();
    const cancel = vi.fn(() => { running.reject(new BridgeCancelledError()); });
    requestCancellable.mockReturnValueOnce({ id: 1, result: running.promise, cancel });

    useAdvancedWizardStore.getState().edit((spec) => addInstrument(spec, flute));
    const validation = useAdvancedWizardStore.getState().validate(client);
    expect(requestCancellable).toHaveBeenCalledWith('project/generate-validate', expect.objectContaining({ into: null }));
    expect(useAdvancedWizardStore.getState().validationStatus).toBe('running');

    useAdvancedWizardStore.getState().setFolderName('trio');
    await validation;

    expect(cancel).toHaveBeenCalledTimes(1);
    const state = useAdvancedWizardStore.getState();
    expect(state.validationStatus).toBe('idle');
    expect(state.validationError).toBeNull();
    expect(state.validation).toBeNull();
  });

  it('keeps a finished validation until the next edit clears it', async () => {
    const { client, requestCancellable } = mockClient();
    const builds = { problems: [], toolchain: '2.26.0', builds: [{ entry: 'score.ly', status: 'succeeded' }] };
    requestCancellable.mockReturnValueOnce({ id: 1, result: Promise.resolve(builds), cancel: vi.fn() });
    await useAdvancedWizardStore.getState().validate(client);
    expect(useAdvancedWizardStore.getState().validation).toEqual(builds);

    useAdvancedWizardStore.getState().edit((spec) => addInstrument(spec, flute));
    expect(useAdvancedWizardStore.getState().validation).toBeNull();
  });

  it('creates only with a destination, and reports a refusal without a root to open', async () => {
    const { client, request } = mockClient();
    expect(await useAdvancedWizardStore.getState().create(client)).toBeNull();
    expect(request).not.toHaveBeenCalled();

    useAdvancedWizardStore.getState().setParentDirectory('/scores');
    useAdvancedWizardStore.getState().setFolderName('duo');
    request.mockResolvedValueOnce({
      created: false,
      root: '/scores/duo',
      files: [],
      problems: [],
      refusal: { code: 'project.create.not-empty', message: '/scores/duo already exists and is not empty' },
    });
    expect(await useAdvancedWizardStore.getState().create(client)).toBeNull();
    expect(useAdvancedWizardStore.getState().createResult?.refusal?.code).toBe('project.create.not-empty');

    request.mockResolvedValueOnce({ created: true, root: '/scores/duo', files: ['/scores/duo/score.ly'], problems: [] });
    expect(await useAdvancedWizardStore.getState().create(client)).toBe('/scores/duo');
    expect(request).toHaveBeenLastCalledWith('project/generate', expect.objectContaining({ into: '/scores/duo' }));
  });

  it('composes a destination and refuses a folder name that is a path', () => {
    expect(destinationOf('/scores/', 'trio')).toBe('/scores/trio');
    expect(destinationOf('', 'trio')).toBeNull();
    expect(folderNameProblem('a/b')).toBe('advancedWizard.folderNameInvalid');
    expect(folderNameProblem('..')).toBe('advancedWizard.folderNameInvalid');
    expect(folderNameProblem('Symphony No. 1')).toBeNull();
  });
});
