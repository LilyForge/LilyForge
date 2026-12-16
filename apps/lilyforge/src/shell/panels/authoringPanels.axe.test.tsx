// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, describe, expect, it, vi } from 'vitest';
import { render } from '@testing-library/react';
import axe from 'axe-core';
import type { IDockviewPanelProps } from 'dockview-react';
import type { settings } from '@lilyforge/lilybridge-client';

import { BridgeClientProvider } from '../../bridge/BridgeClientProvider.js';
import { DocsPanel } from '../../docs/DocsPanel.js';
import { AdvancedWizard } from '../../new-project-wizard/AdvancedWizard.js';
import { PlaybackPanel } from '../../playback/PlaybackPanel.js';
import { usePlaybackStore, type PlaybackSession, type PlaybackState } from '../../playback/playbackStore.js';
import { SettingsDialog } from '../../settings/SettingsDialog.js';
import { QuickInsertDialog } from '../../snippets/QuickInsertDialog.js';
import { SnippetManagerDialog } from '../../snippets/SnippetManagerDialog.js';
import { useSettingsStore } from '../../stores/settingsStore.js';
import { useSettingsUiStore } from '../../stores/settingsUiStore.js';
import { useSnippetStore } from '../../stores/snippetStore.js';
import { TransformDialog } from '../../transform/TransformDialog.js';
import { useTransformStore } from '../../transform/transformStore.js';

/**
 * The authoring tools requires every authoring and proofreading surface to support keyboard operation
 * and localisation; this is the automated half for the surfaces it added, as
 * `debuggerPanels.axe.test.tsx` is for the debugger's. Panels are rendered directly, since dockview mounts
 * only a group's active tab; dialogs are checked on `document.body`, where React Aria portals them.
 * The Playback panel is checked with a session open as well as empty, because its transport, track
 * list and following summary exist only then.
 *
 * `color-contrast` is disabled for the reason the other axe tests give: jsdom has no layout, and
 * `design-system/tokens/contrast.test.ts` checks the real colours. Each case has thirty seconds, as
 * `Shell.axe.test.tsx` gives its own: an axe run over a dialog does not finish in Vitest's default
 * five on the slowest Linux machine it runs on.
 */

const AXE_TIMEOUT = 30_000;

const stubProps = {} as IDockviewPanelProps;

/** A dialog is checked only once it is really open: an axe run over an empty body proves nothing. */
async function expectOpenDialogWithoutViolations(): Promise<void> {
  expect(document.body.querySelector('[role="dialog"]')).not.toBeNull();
  await expectNoViolations(document.body);
}

async function expectNoViolations(context: HTMLElement): Promise<void> {
  const results = await axe.run(context, { rules: { 'color-contrast': { enabled: false } } });
  const summary = results.violations.map(
    (violation) =>
      `${violation.id}: ${violation.description}\n` +
      violation.nodes.map((node) => `  - ${node.html}\n    ${node.failureSummary ?? ''}`).join('\n'),
  );
  expect(summary, summary.join('\n')).toEqual([]);
}

function playbackState(): PlaybackState {
  return {
    'session-id': '1',
    transport: 'paused',
    micros: 1_500_000,
    'duration-micros': 8_000_000,
    bar: 2,
    beat: 1,
    signature: [4, 4],
    'tempo-bpm': 90,
    'speed-percent': 100,
    'volume-db': 0,
    muted: [1],
    soloed: [],
    'late-blocks': 0,
    following: { state: 'exact', origins: [], unmapped: 0 },
  };
}

function playbackSession(): PlaybackSession {
  return {
    'session-id': '1',
    'build-id': '7',
    'target-id': 'score.ly@preview',
    'artifact-id': 'midi-7',
    score: 0,
    scores: 1,
    tracks: [
      { index: 0, name: null, instrument: null, channels: [], notes: 0 },
      { index: 1, name: 'fl:', instrument: 'flute', channels: [1], notes: 11 },
    ],
    following: { state: 'partial', mapped: 15, total: 15 },
    interpretation: {
      mode: 'as-written',
      notice: 'Playing the MIDI LilyPond writes as the score is written.',
    },
    output: { backend: 'synthesizer', 'device-id': 'd', 'device-name': 'Speakers', voice: { kind: 'proofreading' } },
    state: playbackState(),
  };
}

describe('authoring panels — accessibility', () => {
  afterEach(() => {
    usePlaybackStore.setState({ session: null, state: null, refusal: null, remap: null, busy: false, error: null });
  });

  it.each([
    ['DocsPanel', DocsPanel],
    ['PlaybackPanel', PlaybackPanel],
  ] as const)('%s has no axe-core violations in its empty state', async (_name, Panel) => {
    const { container } = render(<Panel {...stubProps} />);
    await expectNoViolations(container);
  }, AXE_TIMEOUT);

  it('PlaybackPanel has no axe-core violations with a session open', async () => {
    usePlaybackStore.setState({ session: playbackSession(), state: playbackState() });
    const { container } = render(<PlaybackPanel {...stubProps} />);
    await expectNoViolations(container);
  }, AXE_TIMEOUT);

  it('AdvancedWizard has no axe-core violations before the catalogue arrives', async () => {
    const { container } = render(<AdvancedWizard />);
    await expectNoViolations(container);
  }, AXE_TIMEOUT);
});

describe('authoring dialogs — accessibility', () => {
  afterEach(() => {
    useSnippetStore.setState({ managerOpen: false, quickInsertOpen: false });
    useTransformStore.getState().close();
    useSettingsUiStore.setState({ isOpen: false });
  });

  it('SnippetManagerDialog has no axe-core violations while open', async () => {
    useSnippetStore.setState({ managerOpen: true });
    render(<SnippetManagerDialog />);
    await expectOpenDialogWithoutViolations();
  }, AXE_TIMEOUT);

  it('QuickInsertDialog has no axe-core violations while open', async () => {
    useSnippetStore.setState({ quickInsertOpen: true });
    render(<QuickInsertDialog />);
    await expectOpenDialogWithoutViolations();
  }, AXE_TIMEOUT);

  it('TransformDialog has no axe-core violations while open', async () => {
    useTransformStore.setState({ open: true });
    render(<TransformDialog />);
    await expectOpenDialogWithoutViolations();
  }, AXE_TIMEOUT);

  it('SettingsDialog has no axe-core violations while open', async () => {
    useSettingsStore.setState({
      status: 'loaded',
      settings: {
        value: { appearance: { theme: 'light' }, playback: { backend: 'synthesizer', speed: 100 } },
        origins: [],
      } as unknown as settings.SettingsDto,
      schema: { type: 'object', properties: {} },
      applies: [],
      scopes: ['user', 'workspace'],
      scope: 'user',
      error: null,
      fonts: null,
      fontsStatus: 'idle',
    });
    useSettingsUiStore.setState({ isOpen: true });
    const client = { request: vi.fn(() => Promise.reject(new Error('unmocked'))), onEvent: () => () => undefined } as never;
    render(
      <BridgeClientProvider client={client}>
        <SettingsDialog />
      </BridgeClientProvider>,
    );
    await expectOpenDialogWithoutViolations();
  }, AXE_TIMEOUT);
});
