// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The populated Collisions table — the state `debuggerPanels.axe.test.tsx` cannot reach (it renders
 * every debugger panel's empty state, with no bridge client and no instrumented build) and the
 * one the panel's own density problems all live in: eight columns of grob context paths and four
 * per-row actions inside a virtualised, fixed-height row.
 */

import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { IDockviewPanelProps } from 'dockview-react';
import type { buildQueue, traceCollisionsResult } from '@lilyforge/lilybridge-client';
import { CollisionsPanel } from './CollisionsPanel.js';
import { useCollisionsStore } from './collisionsStore.js';
import { BridgeClientContext } from '../../bridge/BridgeContext.js';
import type { BridgeClient } from '../../bridge/client.js';
import { revealGrobInInspector } from '../../grob-inspector/revealGrobInInspector.js';
import { useBuildStore } from '../../stores/buildStore.js';
import { grobIdLabel } from '../../grob/grobId.js';

/** See `design-system/primitives/Table.test.tsx`'s identical helper: `Virtualizer` renders
 * nothing at all until its scroll container reports a size, which jsdom never does. */
function stubViewportSize(width: number, height: number): void {
  // eslint-disable-next-line @typescript-eslint/unbound-method
  const real = Element.prototype.getBoundingClientRect;
  Element.prototype.getBoundingClientRect = function stubbedGetBoundingClientRect(
    this: Element,
  ): DOMRect {
    if (this.getAttribute('role') === 'grid') {
      const rect = { x: 0, y: 0, width, height, top: 0, left: 0, right: width, bottom: height };
      return { ...rect, toJSON: () => rect };
    }
    return real.call(this);
  };
}

function grob(type: string, ordinal: number): traceCollisionsResult.GrobIdDto1 {
  return {
    'grob-type': type,
    'context-path': ['Score', 'PianoStaff', 'Staff=lower', 'Voice'],
    moment: { main: { numer: 1, denom: 4 }, grace: { numer: 0, denom: 1 } },
    ordinal,
    piece: null,
  };
}

const FINDING: traceCollisionsResult.CollisionDto = {
  severity: 'info',
  contact: 'contact',
  kind: { kind: 'note-stem' },
  penetration: 0,
  participants: [grob('NoteHead', 0), grob('Stem', 0)],
  responsible: null,
  interval: { start: 0, end: 0 },
  evidence: [],
  completeness: { kind: 'partial', gaps: [{ capability: 'grob-skyline', reason: 'not exposed by this toolchain' }] },
};

/** `mostRecentInstrumentedBuild` reads exactly two things off a history entry — its id, and
 * whether any artifact is a manifest; the rest of `BuildHistoryEntryDto` is irrelevant here and
 * is not invented. */
const INSTRUMENTED_BUILD = {
  id: 'build-1',
  outcome: { artifacts: [{ kind: { kind: 'manifest' } }] },
} as unknown as buildQueue.BuildHistoryEntryDto;

vi.mock('../../grob-inspector/revealGrobInInspector.js', () => ({
  revealGrobInInspector: vi.fn(() => Promise.resolve()),
}));

const stubProps = {} as IDockviewPanelProps;
const client = { request: vi.fn(() => Promise.resolve({ collisions: [] })) } as unknown as BridgeClient;

function renderPopulated(): void {
  stubViewportSize(1200, 400);
  useBuildStore.setState({ history: [INSTRUMENTED_BUILD] });
  render(<CollisionsPanel {...stubProps} />);
  // The panel's own mount effect adopts the instrumented build, which resets the store's
  // findings — seeding them has to happen after that, exactly as a resolved query would.
  act(() => {
    useCollisionsStore.setState({ findings: [FINDING], status: 'loaded' });
  });
}

afterEach(() => {
  useBuildStore.setState({ history: [] });
  useCollisionsStore.setState({ buildId: null, filters: {}, status: 'idle', findings: [] });
});

describe('CollisionsPanel, populated', () => {
  it('offers each participant by name from one menu per finding', async () => {
    const user = userEvent.setup();
    renderPopulated();
    await user.click(screen.getByRole('button', { name: 'Actions for NoteHead, Stem' }));
    expect(screen.getAllByRole('menuitem').map((item) => item.textContent)).toEqual([
      'Inspect NoteHead',
      'Show NoteHead in the source',
      'Inspect Stem',
      'Show Stem in the source',
    ]);
  });

  it('shows the inspected participant in the Grob Inspector, not only selects it', async () => {
    const user = userEvent.setup();
    stubViewportSize(1200, 400);
    useBuildStore.setState({ history: [INSTRUMENTED_BUILD] });
    render(
      <BridgeClientContext.Provider value={client}>
        <CollisionsPanel {...stubProps} />
      </BridgeClientContext.Provider>,
    );
    await act(() => Promise.resolve());
    act(() => {
      useCollisionsStore.setState({ findings: [FINDING], status: 'loaded' });
    });

    await user.click(screen.getByRole('button', { name: 'Actions for NoteHead, Stem' }));
    await user.click(screen.getByRole('menuitem', { name: 'Inspect Stem' }));

    expect(revealGrobInInspector).toHaveBeenCalledWith(client, 'build-1', grob('Stem', 0));
  });

  it('keeps both participants readable in full behind a clipped cell', () => {
    renderPopulated();
    const label = FINDING.participants.map(grobIdLabel).join('  ↔  ');
    expect(label).toContain('NoteHead · Score/PianoStaff/Staff=lower/Voice [0]');
    // No normalizer: the two-space `↔` separator is part of the value being asserted, and
    // testing-library collapses runs of whitespace by default.
    expect(screen.getByTitle(label, { normalizer: (value) => value })).toBeInTheDocument();
  });

  it('carries a non-complete completeness detail as the cell tooltip, not an inline expansion', () => {
    renderPopulated();
    // A virtualised row is exactly one `rowHeight` tall, so `StatusChip`'s own expandable detail
    // would have nowhere to render but on top of the next row; the backend's own gap list rides
    // along as the cell's title instead of being dropped.
    expect(screen.getByTitle('Partial: grob-skyline')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Partial/ })).not.toBeInTheDocument();
  });
});
