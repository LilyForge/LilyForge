// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen } from '@testing-library/react';
import type { buildQueue } from '@lilyforge/lilybridge-client';

import { BridgeClientProvider } from '../../bridge/BridgeClientProvider.js';
import type { BridgeClient } from '../../bridge/client.js';
import { RebuildWithInspectionAction } from '../../debugger/shared/RebuildWithInspectionAction.js';
import { BuildActivityStatus } from '../../shell/status-bar/BuildActivityStatus.js';
import { useBuildStore } from '../../stores/buildStore.js';
import { createMockBridgeClient } from '../../test/mockBridgeClient.js';
import { InspectionActivity } from './BuildActivity.js';
import { formatClock } from './useActiveBuild.js';

const NOW = 1_800_000_000_000;
const ORIGINAL_CANCEL = useBuildStore.getState().cancel;

function queued(overrides: Partial<buildQueue.BuildQueueEntryDto> = {}): buildQueue.BuildQueueEntryDto {
  return {
    id: 'build-2',
    'entry-name': 'score',
    target: 'score.ly (default)',
    'target-id': 'score.ly::default',
    profile: 'default',
    priority: 'user-initiated',
    'requested-at': NOW - 42_000,
    state: 'running',
    ...overrides,
  };
}

function past(id: string, duration: number, artifacts: string[]): buildQueue.BuildHistoryEntryDto {
  return {
    id,
    'target-id': 'score.ly::default',
    profile: 'default',
    'duration-ms': duration,
    outcome: {
      status: { status: 'succeeded' },
      artifacts: artifacts.map((kind) => ({ id: `${id}-${kind}`, kind: { kind } })),
    },
  } as unknown as buildQueue.BuildHistoryEntryDto;
}

beforeEach(() => {
  vi.useFakeTimers({ now: NOW });
});

afterEach(() => {
  vi.useRealTimers();
  useBuildStore.setState({
    queue: [],
    history: [],
    progress: {},
    inspectionIds: {},
    cancel: ORIGINAL_CANCEL,
  });
});

describe('formatClock', () => {
  it('reads as minutes and seconds', () => {
    expect(formatClock(0)).toBe('0:00');
    expect(formatClock(92_400)).toBe('1:32');
    expect(formatClock(-5)).toBe('0:00');
  });
});

describe('InspectionActivity', () => {
  const client = {} as BridgeClient;
  const renderActivity = (): void => {
    render(
      <BridgeClientProvider client={client}>
        <InspectionActivity />
        <RebuildWithInspectionAction />
      </BridgeClientProvider>,
    );
  };

  it('shows nothing for a build that was not asked for with inspection', () => {
    useBuildStore.setState({ queue: [queued()] });
    renderActivity();
    expect(screen.queryByRole('progressbar')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Rebuild with Inspection' })).not.toBeDisabled();
  });

  it('shows the step, a running clock and how long the last inspected build took', () => {
    useBuildStore.setState({
      queue: [queued()],
      inspectionIds: { 'build-2': true },
      progress: { 'build-2': { phase: { phase: 'drawing' }, 'elapsed-ms': 20_000 } },
      // The ordinary build is newer and much quicker: it must not be the comparison.
      history: [past('plain', 20_000, ['score']), past('inspected', 92_000, ['manifest'])],
    });
    renderActivity();

    expect(screen.getByRole('progressbar', { name: 'Build in progress' })).toBeInTheDocument();
    expect(screen.getByText('Drawing the systems')).toBeInTheDocument();
    expect(screen.getByText('0:42')).toBeInTheDocument();
    expect(screen.getByText('Last time: 1:32')).toBeInTheDocument();
    act(() => {
      vi.advanceTimersByTime(3000);
    });
    expect(screen.getByText('0:45')).toBeInTheDocument();
  });

  it('keeps the rebuild button disabled while the build is under way', () => {
    useBuildStore.setState({ queue: [queued({ state: 'queued' })], inspectionIds: { 'build-2': true } });
    renderActivity();

    expect(screen.getByText('Queued')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Rebuilding…' })).toBeDisabled();
    act(() => {
      useBuildStore.setState({ queue: [] });
    });
    expect(screen.queryByRole('progressbar')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Rebuild with Inspection' })).not.toBeDisabled();
  });

  it('cancels the build it shows', () => {
    const cancel = vi.fn(() => Promise.resolve());
    useBuildStore.setState({ queue: [queued()], inspectionIds: { 'build-2': true }, cancel });
    renderActivity();

    fireEvent.click(screen.getByRole('button', { name: 'Cancel build' }));
    expect(cancel).toHaveBeenCalledWith(client, 'build-2');
  });
});

describe('BuildActivityStatus', () => {
  it('reports any build under way, and nothing otherwise', () => {
    useBuildStore.setState({ queue: [queued()] });
    render(<BuildActivityStatus />);
    expect(screen.getByRole('button', { name: 'Starting LilyPond' })).toBeInTheDocument();
    expect(screen.getByText('0:42')).toBeInTheDocument();
    act(() => {
      useBuildStore.setState({ queue: [] });
    });
    expect(screen.queryByRole('button')).not.toBeInTheDocument();
  });
});

describe('asking for an inspected build', () => {
  it('has it in the queue, marked, by the time the request returns', async () => {
    const client = createMockBridgeClient({
      'build/run': { id: 'build-2' },
      'build/queue': { queue: [queued()], history: [] },
    });
    await useBuildStore.getState().run(client, { instrumented: true });

    expect(useBuildStore.getState().inspectionIds).toEqual({ 'build-2': true });
    expect(useBuildStore.getState().queue.map((entry) => entry.id)).toEqual(['build-2']);
  });
});
