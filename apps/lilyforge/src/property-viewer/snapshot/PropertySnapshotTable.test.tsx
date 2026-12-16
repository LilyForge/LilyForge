// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { PropertySnapshotTable } from './PropertySnapshotTable.js';

// `ProvenanceChainView` has its own heavy context dependencies (bridge client, LSP, project/tabs
// stores) unrelated to what this test verifies (this table's own classification rendering and
// expand/collapse behaviour) — mocked to a simple marker so this test stays focused.
vi.mock('../provenance/ProvenanceChainView.js', () => ({
  ProvenanceChainView: ({ propertyPath }: { propertyPath: readonly string[] }) => (
    <div data-testid="provenance-chain">chain for {propertyPath.join('.')}</div>
  ),
}));

// `OverrideDialog` carries the same set of heavy dependencies, for the same reason.
vi.mock('../../override-generator/OverrideDialog.js', () => ({
  OverrideDialog: ({ propertyPath }: { propertyPath: readonly string[] }) => (
    <div data-testid="override-dialog">override for {propertyPath.join('.')}</div>
  ),
}));

const grob = {
  'grob-type': 'NoteHead',
  'context-path': ['Voice'],
  moment: { main: { numer: 0, denom: 1 }, grace: { numer: 0, denom: 1 } },
  ordinal: 0,
};

const snapshot = {
  grob,
  values: [
    { name: 'thickness', classified: { kind: 'default' as const } },
    {
      name: 'color',
      classified: { kind: 'modified' as const, value: { kind: 'symbol' as const, value: 'red' } },
    },
    {
      name: 'stencil',
      classified: { kind: 'computed' as const, callback_name: 'ly:note-head::print' },
    },
  ],
};

describe('PropertySnapshotTable', () => {
  it('renders every classification case distinctly', () => {
    render(<PropertySnapshotTable buildId="build-1" grob={grob} snapshot={snapshot} />);

    expect(screen.getByText('thickness')).toBeInTheDocument();
    expect(screen.getByText(/Default/)).toBeInTheDocument();
    expect(screen.getByText(/Modified: red/)).toBeInTheDocument();
    expect(screen.getByText(/Computed: ly:note-head::print/)).toBeInTheDocument();
  });

  it('expands a row to show its provenance chain on click, and collapses on a second click', async () => {
    const user = userEvent.setup();
    render(<PropertySnapshotTable buildId="build-1" grob={grob} snapshot={snapshot} />);

    expect(screen.queryByTestId('provenance-chain')).not.toBeInTheDocument();

    await user.click(screen.getByText('color'));
    expect(screen.getByTestId('provenance-chain')).toHaveTextContent('chain for color');

    await user.click(screen.getByText('color'));
    expect(screen.queryByTestId('provenance-chain')).not.toBeInTheDocument();
  });

  it('shows a placeholder when there is no snapshot', () => {
    render(<PropertySnapshotTable buildId="build-1" grob={grob} snapshot={undefined} />);
    expect(screen.getByText(/No property snapshot/)).toBeInTheDocument();
  });

  // The regression this whole lookup field exists for: the snapshot is empty for *every* grob in
  // the current probe generation (`docs/GROBLENS-PROBE.md` §4.3), and this view is the only place
  // the app mounts `ProvenanceChainView`/`OverrideDialog` — an empty-snapshot early return made
  // both unreachable from the UI entirely.
  it('still reaches provenance for a named property when the snapshot is empty', async () => {
    const user = userEvent.setup();
    render(<PropertySnapshotTable buildId="build-1" grob={grob} snapshot={undefined} />);

    expect(screen.queryByTestId('provenance-chain')).not.toBeInTheDocument();

    await user.type(screen.getByLabelText(/Trace a property by name/), 'color');
    await user.click(screen.getByRole('button', { name: /Trace provenance/ }));

    expect(screen.getByTestId('provenance-chain')).toHaveTextContent('chain for color');
  });

  it('splits a dotted property path the way `grob why --property` takes it', async () => {
    const user = userEvent.setup();
    render(<PropertySnapshotTable buildId="build-1" grob={grob} snapshot={undefined} />);

    await user.type(screen.getByLabelText(/Trace a property by name/), 'bound-details.left.text');
    await user.click(screen.getByRole('button', { name: /Trace provenance/ }));

    expect(screen.getByTestId('provenance-chain')).toHaveTextContent(
      'chain for bound-details.left.text',
    );
  });

  it('opens the override generator for a looked-up property, not only for a snapshot row', async () => {
    const user = userEvent.setup();
    render(<PropertySnapshotTable buildId="build-1" grob={grob} snapshot={undefined} />);

    await user.type(screen.getByLabelText(/Trace a property by name/), 'color');
    await user.click(screen.getByRole('button', { name: /Trace provenance/ }));

    expect(screen.queryByTestId('override-dialog')).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /Override/ }));
    expect(screen.getByTestId('override-dialog')).toHaveTextContent('override for color');
  });

  it('does not submit an empty or whitespace-only property name', async () => {
    const user = userEvent.setup();
    render(<PropertySnapshotTable buildId="build-1" grob={grob} snapshot={undefined} />);

    const submit = screen.getByRole('button', { name: /Trace provenance/ });
    expect(submit).toBeDisabled();

    await user.type(screen.getByLabelText(/Trace a property by name/), '   ');
    expect(submit).toBeDisabled();
    expect(screen.queryByTestId('provenance-chain')).not.toBeInTheDocument();
  });
});
