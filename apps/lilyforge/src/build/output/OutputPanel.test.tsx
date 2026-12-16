// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Every row of the log table has its own key. Two rows with one key send the table's collection
 * round a cycle that only ends when the web view runs out of memory, so the table is replaced here
 * by a stand-in that reports the keys it was handed: a regression fails instead of hanging.
 */

import { afterEach, describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import type { buildQueue, buildLog } from '@lilyforge/lilybridge-client';

import type { TableProps } from '../../design-system/primitives/index.js';
import { useBuildStore } from '../../stores/buildStore.js';
import { OutputPanel } from './OutputPanel.js';

vi.mock('../../design-system/primitives/index.js', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  Table: ({ rows }: TableProps) => <output data-testid="row-ids">{rows.map((row) => row.id).join(' ')}</output>,
}));

afterEach(() => {
  useBuildStore.setState({ queue: [], history: [], logs: {} });
});

describe('OutputPanel', () => {
  it('keys the rows of a live log apart when line numbers repeat', () => {
    const lines = [0, 1, 0, 1, 0].map((seq) => ({ seq, stream: 'stderr', text: `line ${String(seq)}` }));
    useBuildStore.setState({
      queue: [{ id: '7' } as unknown as buildQueue.BuildQueueEntryDto],
      logs: { '7': { lines, elided: 0 } as unknown as buildLog.BuildLogDto },
    });
    render(<OutputPanel />);
    expect(screen.getByTestId('row-ids')).toHaveTextContent('0 1 0-1 1-1 0-2');
  });
});
