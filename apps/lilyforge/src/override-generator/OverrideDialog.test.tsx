// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { OverrideDialog } from './OverrideDialog.js';
import { BridgeClientProvider } from '../bridge/BridgeClientProvider.js';
import type { BridgeClient } from '../bridge/client.js';

// The proposal and its verification come from the bridge; this test is about what the dialog
// shows while a verification runs and when it returns nothing, so both requests are stubbed.
const proposeOverride = vi.fn();
const verifyOverride = vi.fn();
vi.mock('../trace/traceActions.js', () => ({
  proposeOverride: (...args: unknown[]) => proposeOverride(...args) as unknown,
  verifyOverride: (...args: unknown[]) => verifyOverride(...args) as unknown,
}));
vi.mock('../editor/sync/activeSourceUri.js', () => ({
  useActiveSourceUri: () => 'file:///score.ly',
}));
// jsdom lays nothing out, so it has no `scrollIntoView` for the dialog to call.
Element.prototype.scrollIntoView = vi.fn();

const grob = {
  'grob-type': 'NoteHead',
  'context-path': ['Voice'],
  moment: { main: { numer: 0, denom: 1 }, grace: { numer: 0, denom: 1 } },
  ordinal: 0,
};

const proposal = {
  form: 'tweak',
  rationale: 'a \\tweak reaches only the one clicked music event',
  diff: '--- a/source\n+++ b/source\n',
  edits: [],
  'source-revision': 1,
  verification: { kind: 'not-run' },
};

async function proposeThenVerify(): Promise<ReturnType<typeof userEvent.setup>> {
  proposeOverride.mockResolvedValue(proposal);
  const user = userEvent.setup();
  render(
    <BridgeClientProvider client={{} as BridgeClient}>
      <OverrideDialog onClose={vi.fn()} buildId="build-1" grob={grob} propertyPath={['color']} />
    </BridgeClientProvider>,
  );
  await user.click(screen.getByRole('button', { name: 'Propose' }));
  await screen.findByText('Not verified yet.');
  return user;
}

describe('OverrideDialog verification', () => {
  /// The report: Verify "did nothing". A verification rebuilds the score, so it takes seconds,
  /// and the dialog said nothing while it ran.
  it('says a verification is running, then shows its answer', async () => {
    let resolve = (_value: unknown): void => undefined;
    verifyOverride.mockReturnValue(
      new Promise((r) => {
        resolve = r;
      }),
    );
    const user = await proposeThenVerify();

    await user.click(screen.getByRole('button', { name: 'Verify' }));
    expect(screen.getByText(/^Verifying/)).toBeInTheDocument();

    resolve({ ...proposal, verification: { kind: 'passed' } });
    expect(await screen.findByText(/^Verified:/)).toBeInTheDocument();
    expect(screen.queryByText(/^Verifying/)).not.toBeInTheDocument();
  });

  it('says so when the verification returns nothing', async () => {
    verifyOverride.mockResolvedValue(null);
    const user = await proposeThenVerify();

    await user.click(screen.getByRole('button', { name: 'Verify' }));

    expect(await screen.findByText(/^Could not verify/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Verify' })).not.toBeDisabled();
  });

  it('recovers when the verification request fails', async () => {
    verifyOverride.mockRejectedValue(new Error('bridge gone'));
    const user = await proposeThenVerify();

    await user.click(screen.getByRole('button', { name: 'Verify' }));

    expect(await screen.findByText(/^Could not verify/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Verify' })).not.toBeDisabled();
  });
});
