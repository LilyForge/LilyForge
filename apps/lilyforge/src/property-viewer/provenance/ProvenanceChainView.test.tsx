// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import type { traceProvenanceResult } from '@lilyforge/lilybridge-client';
import { ProvenanceChainView } from './ProvenanceChainView.js';
import { BridgeClientProvider } from '../../bridge/BridgeClientProvider.js';
import type { BridgeClient } from '../../bridge/client.js';

// The chain comes from the bridge; this test is about how a chain is *rendered*, so the fetch and
// the "which file is open" lookup behind it are both stubbed.
const fetchProvenance = vi.fn();
vi.mock('../../trace/traceActions.js', () => ({
  fetchProvenance: (...args: unknown[]) => fetchProvenance(...args) as unknown,
}));
vi.mock('../../editor/sync/activeSourceUri.js', () => ({
  useActiveSourceUri: () => 'file:///score.ly',
}));

const grob = {
  'grob-type': 'NoteHead',
  'context-path': ['Voice'],
  moment: { main: { numer: 0, denom: 1 }, grace: { numer: 0, denom: 1 } },
  ordinal: 0,
};

function contribution(
  origin: string,
  disposition: string,
  reason: string,
): traceProvenanceResult.ProvenanceContributionDto {
  return {
    origin,
    disposition,
    reason,
    evidence: [],
  } as unknown as traceProvenanceResult.ProvenanceContributionDto;
}

function renderChain(chain: unknown): void {
  fetchProvenance.mockResolvedValue(chain);
  render(
    <BridgeClientProvider client={{} as BridgeClient}>
      <ProvenanceChainView buildId="build-1" grob={grob} propertyPath={['color']} />
    </BridgeClientProvider>,
  );
}

describe('ProvenanceChainView', () => {
  /// `applied` is a disposition, not a verdict: an ambiguous chain has several applied
  /// contributions and no winner, so the chip must not claim one of them won.
  it('marks only the contribution the chain names as the winner', async () => {
    renderChain({
      grob,
      'property-path': ['color'],
      contributions: [
        contribution('builtin-default', 'superseded', 'superseded by a later override'),
        contribution('once', 'applied', 'attached to the music event that created this grob'),
      ],
      winner: 1,
      completeness: { kind: 'complete' },
    });

    expect(await screen.findByText(/attached to the music event/)).toBeInTheDocument();
    expect(screen.getAllByText('Applied')).toHaveLength(1);
    expect(screen.getByText('Winner')).toBeInTheDocument();
    expect(screen.queryByText(/uniquely supported/)).not.toBeInTheDocument();
  });

  it('shows no winner badge, and says so, when two candidates are equally supported', async () => {
    renderChain({
      grob,
      'property-path': ['color'],
      contributions: [
        contribution('tweak', 'applied', 'attached to the music event that created this grob'),
        contribution('override', 'applied', "the top of the override stack at this grob's context"),
      ],
      completeness: { kind: 'complete' },
    });

    expect(await screen.findByText(/uniquely supported/)).toBeInTheDocument();
    expect(screen.getAllByText('Applied')).toHaveLength(2);
    expect(screen.queryByText('Winner')).not.toBeInTheDocument();
  });
});
