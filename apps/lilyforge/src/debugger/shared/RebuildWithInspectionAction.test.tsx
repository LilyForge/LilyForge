// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, describe, expect, it, vi } from 'vitest';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { RebuildWithInspectionAction } from './RebuildWithInspectionAction.js';
import { BridgeClientProvider } from '../../bridge/BridgeClientProvider.js';
import { useBuildStore } from '../../stores/buildStore.js';
import type { BridgeClient } from '../../bridge/client.js';

const ORIGINAL_RUN = useBuildStore.getState().run;

afterEach(() => {
  useBuildStore.setState({ run: ORIGINAL_RUN });
});

describe('RebuildWithInspectionAction', () => {
  it('is disabled with no bridge client, exactly like the three panels it replaces', () => {
    render(<RebuildWithInspectionAction />);
    expect(screen.getByRole('button', { name: 'Rebuild with Inspection' })).toBeDisabled();
  });

  it('requests an instrumented build and shows the rebuilding label while in flight', async () => {
    const user = userEvent.setup();
    let resolveRun!: () => void;
    const run = vi.fn(
      () =>
        new Promise<string | undefined>((resolve) => {
          resolveRun = () => { resolve(undefined); };
        }),
    );
    useBuildStore.setState({ run });
    const client = {} as BridgeClient;

    render(
      <BridgeClientProvider client={client}>
        <RebuildWithInspectionAction />
      </BridgeClientProvider>,
    );

    await user.click(screen.getByRole('button', { name: 'Rebuild with Inspection' }));

    expect(run).toHaveBeenCalledWith(client, expect.objectContaining({ instrumented: true }));
    expect(screen.getByRole('button', { name: 'Rebuilding…' })).toBeDisabled();

    resolveRun();
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Rebuild with Inspection' })).not.toBeDisabled();
    });
  });
});
