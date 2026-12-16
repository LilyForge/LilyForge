// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, describe, expect, it } from 'vitest';
import { render } from '@testing-library/react';
import axe from 'axe-core';
import type { IDockviewPanelProps } from 'dockview-react';
import { CollisionsPanel } from '../../debugger/collisions/CollisionsPanel.js';
import { SpacingPanel } from '../../debugger/spacing/SpacingPanel.js';
import { SchemeConsolePanel } from '../../debugger/scheme-console/SchemeConsolePanel.js';
import { ExplanationPanel } from '../../debugger/explanation/ExplanationPanel.js';
import { MetadataExplorerPanel } from '../../metadata-explorer/MetadataExplorerPanel.js';
import { SearchPanel } from '../../search/SearchPanel.js';
import { TrustConfirmationDialog } from '../../trust/TrustConfirmationDialog.js';
import { useTrustConfirmationStore } from '../../trust/trustConfirmationStore.js';
import { NewProjectWizardDialog } from '../../new-project-wizard/NewProjectWizardDialog.js';
import { useNewProjectWizardStore } from '../../new-project-wizard/newProjectWizardStore.js';

/**
 * "verified by an automated tab-order test" and "ARIA
 * correctness ... verified with a real screen reader ... not only automated tooling" — this file
 * is the automated half for the six panels and two dialogs below, closing the gap
 * `Shell.axe.test.tsx` alone leaves: dockview only mounts a tabbed group's *active* tab, so the
 * shell-level check never actually renders these six panels or two dialogs. Rendered directly,
 * with no `BridgeClientProvider`/`LspClientProvider` (both context hooks default to `undefined`
 * with no provider, exactly `Shell.axe.test.tsx`'s own `bridgeClient={undefined}` case), each
 * panel's own honest "no client yet" empty state is what gets checked.
 *
 * `color-contrast` is disabled for the identical reason `Shell.axe.test.tsx` disables it: jsdom
 * has no layout engine, and `design-system/tokens/contrast.test.ts` already checks real colour
 * maths against every token these panels use.
 */

const stubProps = {} as IDockviewPanelProps;

async function expectNoViolations(container: HTMLElement): Promise<void> {
  const results = await axe.run(container, {
    rules: {
      'color-contrast': { enabled: false },
    },
  });
  const summary = results.violations.map(
    (violation) =>
      `${violation.id}: ${violation.description}\n` +
      violation.nodes.map((node) => `  - ${node.html}\n    ${node.failureSummary ?? ''}`).join('\n'),
  );
  expect(summary, summary.join('\n')).toEqual([]);
}

describe('debugger panels — accessibility', () => {
  it.each([
    ['CollisionsPanel', CollisionsPanel],
    ['SpacingPanel', SpacingPanel],
    ['SchemeConsolePanel', SchemeConsolePanel],
    ['ExplanationPanel', ExplanationPanel],
    ['MetadataExplorerPanel', MetadataExplorerPanel],
    ['SearchPanel', SearchPanel],
  ] as const)('%s has no axe-core violations in its empty state', async (_name, Panel) => {
    const { container } = render(<Panel {...stubProps} />);
    await expectNoViolations(container);
  });
});

describe('debugger dialogs — accessibility', () => {
  afterEach(() => {
    useTrustConfirmationStore.setState({ pending: null });
    useNewProjectWizardStore.getState().close();
  });

  it('TrustConfirmationDialog has no axe-core violations while open', async () => {
    useTrustConfirmationStore.setState({
      pending: { reason: 'Testing', resolve: () => undefined },
    });
    const { container } = render(<TrustConfirmationDialog />);
    await expectNoViolations(container);
  });

  it('NewProjectWizardDialog has no axe-core violations while open', async () => {
    useNewProjectWizardStore.setState({ isOpen: true });
    const { container } = render(<NewProjectWizardDialog />);
    await expectNoViolations(container);
  });
});
