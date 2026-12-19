// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The new-project wizard's own client-side state:
 * whether the dialog is open, the fetched template catalogue, and the form fields — exactly
 * `TemplateVarsDto`'s own fields, no more, no fewer, plus the target directory the wizard's own
 * folder picker + name field compose. Mounted once in `Shell.tsx`, opened from the Command
 * Palette (`registerProjectCommands.ts`), the same "one always-mounted host reacting to a store"
 * pattern `TrustConfirmationDialog`/`ProjectSwitchDialog` already establish.
 */

import { create } from 'zustand';
import type { projectTemplatesResult } from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../bridge/client.js';
import { listTemplates, createFromTemplate } from './newProjectWizardActions.js';

export type WizardStatus = 'idle' | 'loading-templates' | 'ready' | 'creating' | 'error';
/** A simple template, or a custom instrumentation (`AdvancedWizard.tsx`). */
export type WizardMode = 'template' | 'custom';

export interface NewProjectWizardState {
  isOpen: boolean;
  mode: WizardMode;
  /** Whether the wizard is past its first step, the choice of a starting point. */
  started: boolean;
  status: WizardStatus;
  error: string | null;
  templates: projectTemplatesResult.TemplateDto[];
  selectedTemplateId: string | null;
  parentDirectory: string;
  projectName: string;
  title: string;
  composer: string;
  instrument: string;

  open: (client: BridgeClient) => Promise<void>;
  close: () => void;
  setMode: (mode: WizardMode) => void;
  setStarted: (started: boolean) => void;
  selectTemplate: (id: string) => void;
  setParentDirectory: (path: string) => void;
  setProjectName: (name: string) => void;
  setTitle: (title: string) => void;
  setComposer: (composer: string) => void;
  setInstrument: (instrument: string) => void;
  /** Instantiate the selected template into `parentDirectory/projectName`, resolving with the
   * absolute path the caller should open as a project on success. */
  create: (client: BridgeClient) => Promise<string>;
}

function targetPath(parentDirectory: string, projectName: string): string {
  const trimmedParent = parentDirectory.replace(/[/\\]+$/, '');
  return `${trimmedParent}/${projectName.trim()}`;
}

export const useNewProjectWizardStore = create<NewProjectWizardState>((set, get) => ({
  isOpen: false,
  mode: 'template',
  started: false,
  status: 'idle',
  error: null,
  templates: [],
  selectedTemplateId: null,
  parentDirectory: '',
  projectName: '',
  title: '',
  composer: '',
  instrument: '',

  open: async (client) => {
    set({
      isOpen: true,
      mode: 'template',
      started: false,
      status: 'loading-templates',
      error: null,
      selectedTemplateId: null,
      parentDirectory: '',
      projectName: '',
      title: '',
      composer: '',
      instrument: '',
    });
    try {
      const templates = await listTemplates(client);
      set({
        templates,
        status: 'ready',
        selectedTemplateId: templates[0]?.id ?? null,
      });
    } catch (error) {
      set({ status: 'error', error: error instanceof Error ? error.message : String(error) });
    }
  },

  close: () => { set({ isOpen: false }); },
  setMode: (mode) => { set({ mode }); },
  setStarted: (started) => { set({ started }); },
  selectTemplate: (id) => { set({ selectedTemplateId: id }); },
  setParentDirectory: (parentDirectory) => { set({ parentDirectory }); },
  setProjectName: (projectName) => { set({ projectName }); },
  setTitle: (title) => { set({ title }); },
  setComposer: (composer) => { set({ composer }); },
  setInstrument: (instrument) => { set({ instrument }); },

  create: async (client) => {
    const { selectedTemplateId, parentDirectory, projectName, title, composer, instrument } = get();
    if (!selectedTemplateId || !parentDirectory.trim() || !projectName.trim()) {
      throw new Error('a template, a parent directory and a project name are all required');
    }
    const into = targetPath(parentDirectory, projectName);
    set({ status: 'creating', error: null });
    try {
      await createFromTemplate(client, selectedTemplateId, into, {
        title: title.trim() || undefined,
        composer: composer.trim() || undefined,
        instrument: instrument.trim() || undefined,
      });
      set({ status: 'ready', isOpen: false });
      return into;
    } catch (error) {
      set({ status: 'error', error: error instanceof Error ? error.message : String(error) });
      throw error;
    }
  },
}));
