// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi, beforeEach } from 'vitest';
import type { BridgeClient } from '../bridge/client.js';
import { useTabsStore } from '../editor/tabs/tabsStore.js';
import { useProjectStore } from '../stores/projectStore.js';
import {
  confirmPendingSwitch,
  hasUnsavedChanges,
  requestCloseProject,
  requestOpenProject,
  useProjectSwitchStore,
} from './projectLifecycle.js';

function mockClient(implementation: (...args: unknown[]) => unknown) {
  const request = vi.fn(implementation);
  const cancel = vi.fn();
  const requestCancellable = vi.fn((...args: unknown[]) => ({
    id: 1,
    result: Promise.resolve(implementation(...args)),
    cancel,
  }));
  return {
    client: { request, requestCancellable } as unknown as BridgeClient,
    request,
    requestCancellable,
    cancel,
  };
}

function fakeDocument(dirty: boolean) {
  return {
    path: 'score.ly',
    model: {
      getAlternativeVersionId: () => (dirty ? 2 : 1),
      getValue: () => "{ c'4 }\n",
      dispose: vi.fn(),
    },
    savedVersionId: 1,
    lineEnding: 'lf' as const,
    hasBom: false,
  };
}

describe('project switch/close: unsaved-buffer confirmation', () => {
  beforeEach(() => {
    useProjectSwitchStore.setState({ pending: null });
    useTabsStore.setState({
      documents: {},
      groups: [{ id: 'primary', tabs: [], activeTab: null }],
      activeGroupId: 'primary',
    });
    useProjectStore.setState({ status: 'idle', project: null, layout: null, error: null, pendingActiveFile: null });
  });

  it('hasUnsavedChanges is false with no open documents', () => {
    expect(hasUnsavedChanges()).toBe(false);
  });

  it('hasUnsavedChanges is true when any open document is dirty', () => {
    useTabsStore.setState({
      documents: { 'score.ly': fakeDocument(true) as never },
      groups: [{ id: 'primary', tabs: ['score.ly'], activeTab: 'score.ly' }],
      activeGroupId: 'primary',
    });
    expect(hasUnsavedChanges()).toBe(true);
  });

  it('requestOpenProject opens immediately when nothing is dirty', async () => {
    const { client, requestCancellable } = mockClient(() =>
      Promise.resolve({ project: { name: 'X', root: '/tmp/x' }, layout: null }),
    );
    requestOpenProject(client, '/tmp/x');
    // Nothing dirty: no confirmation is raised.
    expect(useProjectSwitchStore.getState().pending).toBeNull();
    await vi.waitFor(() => {
      expect(requestCancellable).toHaveBeenCalledWith('project/open', { path: '/tmp/x' });
    });
  });

  it('requestOpenProject raises a pending confirmation instead of opening when a buffer is dirty', () => {
    useTabsStore.setState({
      documents: { 'score.ly': fakeDocument(true) as never },
      groups: [{ id: 'primary', tabs: ['score.ly'], activeTab: 'score.ly' }],
      activeGroupId: 'primary',
    });
    const { client, requestCancellable } = mockClient(() =>
      Promise.resolve({ project: { name: 'X', root: '/tmp/x' }, layout: null }),
    );

    requestOpenProject(client, '/tmp/x');

    expect(useProjectSwitchStore.getState().pending).toEqual({ kind: 'open', path: '/tmp/x' });
    expect(requestCancellable).not.toHaveBeenCalled();
  });

  it('confirmPendingSwitch proceeds with the previously requested open and clears the pending state', async () => {
    useTabsStore.setState({
      documents: { 'score.ly': fakeDocument(true) as never },
      groups: [{ id: 'primary', tabs: ['score.ly'], activeTab: 'score.ly' }],
      activeGroupId: 'primary',
    });
    const { client, requestCancellable } = mockClient(() =>
      Promise.resolve({ project: { name: 'X', root: '/tmp/x' }, layout: null }),
    );
    requestOpenProject(client, '/tmp/x');

    confirmPendingSwitch(client);

    expect(useProjectSwitchStore.getState().pending).toBeNull();
    await vi.waitFor(() => {
      expect(requestCancellable).toHaveBeenCalledWith('project/open', { path: '/tmp/x' });
    });
  });

  it('requestCloseProject raises a confirmation when dirty, and closes immediately when clean', async () => {
    const { client, requestCancellable } = mockClient(() => Promise.resolve({}));

    requestCloseProject(client);
    await vi.waitFor(() => {
      expect(requestCancellable).toHaveBeenCalledWith('project/close', undefined);
    });

    requestCancellable.mockClear();
    useTabsStore.setState({
      documents: { 'score.ly': fakeDocument(true) as never },
      groups: [{ id: 'primary', tabs: ['score.ly'], activeTab: 'score.ly' }],
      activeGroupId: 'primary',
    });
    requestCloseProject(client);
    expect(useProjectSwitchStore.getState().pending).toEqual({ kind: 'close', path: null });
    expect(requestCancellable).not.toHaveBeenCalled();
  });

  it('cancels an older project open and rejects its late result as visible state', async () => {
    let resolveFirst: ((value: unknown) => void) | undefined;
    let resolveSecond: ((value: unknown) => void) | undefined;
    const cancelFirst = vi.fn();
    const requestCancellable = vi
      .fn()
      .mockReturnValueOnce({
        id: 1,
        result: new Promise((resolve) => { resolveFirst = resolve; }),
        cancel: cancelFirst,
      })
      .mockReturnValueOnce({
        id: 2,
        result: new Promise((resolve) => { resolveSecond = resolve; }),
        cancel: vi.fn(),
      });
    const client = { requestCancellable } as unknown as BridgeClient;

    const first = useProjectStore.getState().openProject(client, '/tmp/old');
    const second = useProjectStore.getState().openProject(client, '/tmp/new');
    expect(cancelFirst).toHaveBeenCalledOnce();

    resolveSecond?.({ project: { name: 'new', root: '/tmp/new' }, layout: null });
    await second;
    resolveFirst?.({ project: { name: 'old', root: '/tmp/old' }, layout: null });
    await first;

    expect(useProjectStore.getState().project?.root).toBe('/tmp/new');
  });
});
