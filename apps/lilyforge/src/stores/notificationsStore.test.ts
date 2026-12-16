// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, beforeEach } from 'vitest';
import { useNotificationsStore } from './notificationsStore.js';

describe('useNotificationsStore', () => {
  beforeEach(() => {
    useNotificationsStore.setState({ toasts: [], history: [] });
  });

  it('push adds the item to both toasts and history', () => {
    const id = useNotificationsStore.getState().push({ level: 'info', title: 'Build finished' });
    const state = useNotificationsStore.getState();
    expect(state.toasts).toHaveLength(1);
    expect(state.history).toHaveLength(1);
    expect(state.toasts[0]?.id).toBe(id);
  });

  it('dismissToast removes it from toasts but leaves history intact', () => {
    const id = useNotificationsStore.getState().push({ level: 'error', title: 'Build failed' });
    useNotificationsStore.getState().dismissToast(id);
    expect(useNotificationsStore.getState().toasts).toHaveLength(0);
    expect(useNotificationsStore.getState().history).toHaveLength(1);
  });

  it('a genuine failure carries its full error chain in detail; a warning-only notice does not', () => {
    useNotificationsStore.getState().push({
      level: 'error',
      title: 'Build failed',
      detail: 'BuildError::Toolchain: no LilyPond found\n  caused by: ...',
    });
    useNotificationsStore.getState().push({ level: 'warning', title: 'Build succeeded with warnings' });

    const [warning, failure] = useNotificationsStore.getState().history;
    expect(failure?.detail).toContain('caused by');
    expect(warning?.detail).toBeUndefined();
  });

  it('clearHistory empties the history centre without touching visible toasts', () => {
    useNotificationsStore.getState().push({ level: 'info', title: 'x' });
    useNotificationsStore.getState().clearHistory();
    expect(useNotificationsStore.getState().history).toHaveLength(0);
    expect(useNotificationsStore.getState().toasts).toHaveLength(1);
  });
});
