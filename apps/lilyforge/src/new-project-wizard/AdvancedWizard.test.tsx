// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { BridgeClientProvider } from '../bridge/BridgeClientProvider.js';
import type { BridgeClient } from '../bridge/client.js';
import { useAdvancedWizardStore, type Catalog, type Preview } from './advancedWizardStore.js';
import { NewProjectWizardDialog } from './NewProjectWizardDialog.js';
import { useNewProjectWizardStore } from './newProjectWizardStore.js';

const requestOpenProject = vi.fn();
vi.mock('../project/projectLifecycle.js', () => ({
  requestOpenProject: (...args: unknown[]) => { requestOpenProject(...args); },
}));
vi.mock('../bridge/dialog.js', () => ({ pickProjectFolder: () => Promise.resolve('/scores') }));

const quartet = {
  'spec-version': 1,
  instruments: [
    { id: 'violin-1', name: 'Violin I' },
    { id: 'violin-2', name: 'Violin II' },
    { id: 'viola', name: 'Viola', staff: { type: 'single' as const, clef: 'alto' } },
    { id: 'cello', name: 'Cello', staff: { type: 'single' as const, clef: 'bass' } },
  ],
};

const catalog: Catalog = {
  instruments: [{ id: 'flute', family: 'woodwinds', spec: { id: 'flute', name: 'Flute' } }],
  presets: [{ id: 'string-quartet', name: 'String quartet', description: 'Two violins, viola and cello', spec: quartet }],
  clefs: ['treble', 'alto', 'bass'],
  tunings: ['guitar'],
  'paper-sizes': ['a4'],
  'midi-instruments': ['violin'],
  languages: [{ release: '2.26.0', languages: ['nederlands', 'italiano'] }],
  'oldest-lilypond': '2.24.0',
  'spec-version': 1,
};

const preview: Preview = {
  problems: [
    { severity: 'warning', code: 'spec.house-style.absolute', path: 'house-style.path', message: 'an absolute include path only works on this machine' },
  ],
  project: {
    files: [
      { path: 'lilyforge.toml', kind: 'manifest', contents: 'manifest_version = 2\n' },
      { path: 'score.ly', kind: 'full-score', contents: '\\version "2.24.0"\n\\score { }\n' },
      { path: 'parts/viola.ly', kind: 'part', contents: '\\include "../music/viola.ily"\n' },
    ],
    targets: [
      { entry: 'score.ly', name: 'Full score', role: 'score', default: true },
      { entry: 'parts/viola.ly', name: 'Viola', role: 'part', default: false },
    ],
    warnings: [],
  },
};

function client(previewAnswer: Preview = preview) {
  const request = vi.fn((method: string) => {
    switch (method) {
      case 'project/instrumentation-catalog': return Promise.resolve(catalog);
      case 'project/generate-preview': return Promise.resolve(previewAnswer);
      case 'project/generate': return Promise.resolve({ created: true, root: '/scores/quartet', files: [], problems: [] });
      default: return Promise.reject(new Error(method));
    }
  });
  return { value: { request, requestCancellable: vi.fn() } as unknown as BridgeClient, request };
}

async function renderWizard(bridge: BridgeClient): Promise<void> {
  render(
    <BridgeClientProvider client={bridge}>
      <NewProjectWizardDialog />
    </BridgeClientProvider>,
  );
  await screen.findByRole('region', { name: 'Score order' });
}

beforeEach(() => {
  requestOpenProject.mockReset();
  useAdvancedWizardStore.setState({ catalog: null });
  useAdvancedWizardStore.getState().reset();
  useNewProjectWizardStore.setState({ isOpen: true, mode: 'custom', started: true, status: 'ready', error: null });
});

describe('AdvancedWizard', () => {
  it('lists the score order and reorders and groups it from the keyboard-reachable controls', async () => {
    const user = userEvent.setup();
    const bridge = client();
    await renderWizard(bridge.value);
    act(() => { useAdvancedWizardStore.getState().startFrom(quartet); });

    const order = screen.getByRole('region', { name: 'Score order' });
    expect(within(order).getAllByRole('checkbox').map((box) => box.getAttribute('aria-label'))).toEqual([
      'Violin I', 'Violin II', 'Viola', 'Cello',
    ]);
    expect(screen.getByRole('button', { name: 'Move Violin I up' })).toBeDisabled();

    await user.click(screen.getByRole('button', { name: 'Move Viola up' }));
    expect(useAdvancedWizardStore.getState().spec.order).toEqual(['violin-1', 'viola', 'violin-2', 'cello']);

    await user.click(within(order).getByRole('checkbox', { name: 'Violin I' }));
    await user.click(within(order).getByRole('checkbox', { name: 'Viola' }));
    await user.click(screen.getByRole('button', { name: 'Group selected' }));
    const spec = useAdvancedWizardStore.getState().spec;
    expect(spec.groups).toEqual([{ id: 'group', kind: 'bracket', name: '', members: ['violin-1', 'viola'] }]);
    expect(within(order).getByRole('checkbox', { name: 'Bracket: group' })).toBeInTheDocument();

    // Every edit asks Rust again; nothing about the project is computed here.
    await waitFor(() => { expect(bridge.request).toHaveBeenCalledWith('project/generate-preview', expect.anything()); });
    // Thirty seconds, not Vitest's default five: driven through the keyboard-reachable controls
    // step by step, it took 612 ms on a fast machine and over five seconds on the
    // slowest Linux machine it runs on. Raised on this test alone, as
    // `Shell.axe.test.tsx` does, so every other test still fails fast if it hangs.
  }, 30_000);

  it('reviews the exact files, refuses an occupied destination and opens what it creates', async () => {
    const user = userEvent.setup();
    const occupied = client({ ...preview, destination: { code: 'project.create.not-empty', message: '/scores/quartet already exists and is not empty' } });
    await renderWizard(occupied.value);
    act(() => {
      const store = useAdvancedWizardStore.getState();
      store.startFrom(quartet);
      store.setParentDirectory('/scores');
      store.setFolderName('quartet');
      store.setStep('review');
    });

    expect(await screen.findByText('/scores/quartet already exists and is not empty')).toBeInTheDocument();
    expect(screen.getByText('an absolute include path only works on this machine')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Create project' })).toBeDisabled();

    const source = screen.getByRole('region', { name: 'Source' });
    expect(within(source).getByLabelText('Source of score.ly')).toHaveTextContent('\\score { }');
    await user.click(screen.getByRole('button', { name: /^parts\/viola\.ly/ }));
    expect(within(source).getByLabelText('Source of parts/viola.ly')).toHaveTextContent('\\include "../music/viola.ily"');
    expect(within(source).getByText('Viola')).toBeInTheDocument();
  });

  it('creates the project and opens it', async () => {
    const user = userEvent.setup();
    const bridge = client();
    await renderWizard(bridge.value);
    act(() => {
      const store = useAdvancedWizardStore.getState();
      store.startFrom(quartet);
      store.setParentDirectory('/scores');
      store.setFolderName('quartet');
      store.setStep('review');
    });
    const create = await screen.findByRole('button', { name: 'Create project' });
    await waitFor(() => { expect(create).toBeEnabled(); });
    await user.click(create);

    await waitFor(() => { expect(requestOpenProject).toHaveBeenCalledWith(bridge.value, '/scores/quartet'); });
    expect(bridge.request).toHaveBeenCalledWith('project/generate', expect.objectContaining({ into: '/scores/quartet' }));
    expect(useNewProjectWizardStore.getState().isOpen).toBe(false);
  });

  it('asks before a preset replaces an ensemble, and not before it fills an empty one', async () => {
    const user = userEvent.setup();
    await renderWizard(client().value);
    const choosePreset = async (): Promise<void> => {
      await user.click(screen.getByRole('button', { name: /Start from preset/ }));
      await user.click(await screen.findByRole('option', { name: 'String quartet' }));
    };

    await choosePreset();
    expect(useAdvancedWizardStore.getState().spec.instruments).toHaveLength(4);

    act(() => { useAdvancedWizardStore.getState().edit((spec) => ({ ...spec, instruments: spec.instruments?.slice(0, 1), order: ['violin-1'] })); });
    await choosePreset();
    expect(useAdvancedWizardStore.getState().spec.instruments).toHaveLength(1);
    await user.click(screen.getByRole('button', { name: 'Replace' }));
    expect(useAdvancedWizardStore.getState().spec.instruments).toHaveLength(4);
  }, 30_000);

  it('adds the instrument found by typing its name', async () => {
    const user = userEvent.setup();
    await renderWizard(client().value);
    await user.type(screen.getByRole('combobox', { name: 'Add instrument' }), 'flu');
    await user.click(await screen.findByRole('option', { name: /Flute/ }));
    expect(useAdvancedWizardStore.getState().spec.instruments).toEqual([{ id: 'flute', name: 'Flute' }]);
    expect(screen.getByRole('combobox', { name: 'Add instrument' })).toHaveValue('');
  }, 30_000);
});

describe('NewProjectWizardDialog', () => {
  it('goes from a template to its project details, and from custom instrumentation to the ensemble', async () => {
    const user = userEvent.setup();
    useNewProjectWizardStore.setState({
      mode: 'template',
      started: false,
      templates: [
        { id: 'solo', name: 'Solo instrument', description: 'One staff' },
        { id: 'piano', name: 'Piano', description: 'Two staves' },
      ],
      selectedTemplateId: 'solo',
      parentDirectory: '/scores',
      projectName: '',
    });
    render(
      <BridgeClientProvider client={client().value}>
        <NewProjectWizardDialog />
      </BridgeClientProvider>,
    );

    await user.click(screen.getByRole('radio', { name: /Piano/ }));
    await user.click(screen.getByRole('button', { name: 'Next' }));
    expect(screen.queryByRole('textbox', { name: 'Instrument' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Create project' })).toBeDisabled();
    await user.type(screen.getByRole('textbox', { name: 'Folder name' }), 'sonata');
    expect(screen.getByText('/scores/sonata')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Create project' })).toBeEnabled();

    await user.click(screen.getByRole('button', { name: 'Back' }));
    await user.click(screen.getByRole('radio', { name: /Custom instrumentation/ }));
    await user.click(screen.getByRole('button', { name: 'Next' }));
    expect(await screen.findByRole('region', { name: 'Score order' })).toBeInTheDocument();
  }, 30_000);
});
