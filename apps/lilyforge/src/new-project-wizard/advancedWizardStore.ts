// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The custom-instrumentation side of the new-project wizard.
 *
 * The store holds the specification a person is building and nothing it derives: after every
 * edit it asks `project/generate-preview` for the problems, the file tree and the exact source,
 * and shows only the answer to the newest request — an answer for an older revision is dropped.
 *
 * **Validate with LilyPond** builds the default score and the first part through
 * `project/generate-validate`, which stages the project privately and uses the IDE's own build
 * scheduler. Any edit cancels a validation in flight — its builds describe a project that no
 * longer exists — and clears a finished one.
 *
 * **Create** writes all files or none (`project/generate`), then opens the new project, whose
 * manifest already declares every target, its role, the default and the LilyPond requirement.
 */

import { create } from 'zustand';
import {
  BridgeCancelledError,
  type projectGenerate,
  type projectGeneratePreviewResult,
  type projectGenerateResult,
  type projectGenerateValidateResult,
  type projectInstrumentationCatalogResult,
} from '@lilyforge/lilybridge-client';

import type { BridgeClient } from '../bridge/client.js';
import { normalize, type Spec } from './ensembleEditing.js';

export type Catalog = projectInstrumentationCatalogResult.InstrumentationCatalogDto;
export type Preview = projectGeneratePreviewResult.GeneratePreviewDto;
export type Validation = projectGenerateValidateResult.GenerateValidationDto;
export type CreateResult = projectGenerateResult.GenerateResultDto;
export type WizardStep = 'ensemble' | 'targets' | 'review';

export interface AdvancedWizardState {
  catalog: Catalog | null;
  catalogError: string | null;
  spec: Spec;
  /** Increases with every edit; a preview or validation answers the revision it was asked for. */
  revision: number;
  step: WizardStep;
  selected: string | null;
  /** Rows ticked for grouping. */
  checked: string[];
  parentDirectory: string;
  folderName: string;
  saveSpec: boolean;
  preview: Preview | null;
  previewRevision: number;
  previewError: string | null;
  validation: Validation | null;
  validationStatus: 'idle' | 'running' | 'done' | 'error';
  validationError: string | null;
  creating: boolean;
  createResult: CreateResult | null;
  createError: string | null;

  loadCatalog: (client: BridgeClient) => Promise<void>;
  startFrom: (spec: Spec) => void;
  edit: (change: (spec: Spec) => Spec) => void;
  setStep: (step: WizardStep) => void;
  select: (id: string | null) => void;
  toggleChecked: (id: string) => void;
  clearChecked: () => void;
  setParentDirectory: (path: string) => void;
  setFolderName: (name: string) => void;
  setSaveSpec: (save: boolean) => void;
  refreshPreview: (client: BridgeClient) => Promise<void>;
  validate: (client: BridgeClient) => Promise<void>;
  cancelValidation: () => void;
  create: (client: BridgeClient) => Promise<string | null>;
  reset: () => void;
}

/** The folder a project is created as, or `null` until both halves are given. */
export function destinationOf(parentDirectory: string, folderName: string): string | null {
  const parent = parentDirectory.trim().replace(/[/\\]+$/, '');
  const name = folderName.trim();
  if (!parent || !name) {
    return null;
  }
  return `${parent}/${name}`;
}

/** Why a folder name cannot name a new folder, as a translation key, or `null`. */
export function folderNameProblem(name: string): string | null {
  const trimmed = name.trim();
  if (!trimmed) {
    return null;
  }
  if (/[/\\:*?"<>|]/.test(trimmed) || trimmed === '.' || trimmed === '..') {
    return 'advancedWizard.folderNameInvalid';
  }
  return null;
}

/** Whether the project as it stands can be written: the preview answers the latest edit, has no
 * error, and the destination is usable. */
export function canCreateProject(state: AdvancedWizardState): boolean {
  const { preview } = state;
  return Boolean(
    preview?.project
    && state.previewRevision === state.revision
    && !preview.problems.some((problem) => problem.severity === 'error')
    && destinationOf(state.parentDirectory, state.folderName)
    && !folderNameProblem(state.folderName)
    && !preview.destination
    && !state.creating,
  );
}

function empty(): Spec {
  return normalize({ 'spec-version': 1 });
}

let cancelRunningValidation: (() => void) | null = null;

function message(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

const initial = {
  catalog: null,
  catalogError: null,
  spec: empty(),
  revision: 0,
  step: 'ensemble' as WizardStep,
  selected: null,
  checked: [],
  parentDirectory: '',
  folderName: '',
  saveSpec: false,
  preview: null,
  previewRevision: -1,
  previewError: null,
  validation: null,
  validationStatus: 'idle' as const,
  validationError: null,
  creating: false,
  createResult: null,
  createError: null,
};

export const useAdvancedWizardStore = create<AdvancedWizardState>((set, get) => {
  /** Every change to what would be generated goes through here. */
  const changed = (patch: Partial<AdvancedWizardState>): void => {
    get().cancelValidation();
    set((state) => ({
      ...patch,
      revision: state.revision + 1,
      validation: null,
      validationStatus: 'idle',
      validationError: null,
      createResult: null,
      createError: null,
    }));
  };

  const params = (): projectGenerate.GenerateParamsDto => {
    const { spec, parentDirectory, folderName, saveSpec } = get();
    return { spec, into: destinationOf(parentDirectory, folderName), 'save-spec': saveSpec };
  };

  return {
    ...initial,

    loadCatalog: async (client) => {
      if (get().catalog) {
        return;
      }
      try {
        const catalog = await client.request<undefined, Catalog>('project/instrumentation-catalog', undefined);
        set({ catalog, catalogError: null });
      } catch (error) {
        set({ catalogError: message(error) });
      }
    },

    startFrom: (spec) => {
      changed({ spec: normalize(spec), selected: null, checked: [], step: 'ensemble' });
    },

    edit: (change) => {
      changed({ spec: normalize(change(get().spec)) });
    },

    setStep: (step) => { set({ step }); },
    select: (selected) => { set({ selected }); },
    toggleChecked: (id) => {
      set((state) => ({
        checked: state.checked.includes(id) ? state.checked.filter((item) => item !== id) : [...state.checked, id],
      }));
    },
    clearChecked: () => { set({ checked: [] }); },
    setParentDirectory: (parentDirectory) => { changed({ parentDirectory }); },
    setFolderName: (folderName) => { changed({ folderName }); },
    setSaveSpec: (saveSpec) => { changed({ saveSpec }); },

    refreshPreview: async (client) => {
      const revision = get().revision;
      try {
        const preview = await client.request<projectGenerate.GenerateParamsDto, Preview>(
          'project/generate-preview',
          params(),
        );
        if (get().revision === revision) {
          set({ preview, previewRevision: revision, previewError: null });
        }
      } catch (error) {
        if (get().revision === revision) {
          set({ previewError: message(error) });
        }
      }
    },

    validate: async (client) => {
      get().cancelValidation();
      const revision = get().revision;
      const request = client.requestCancellable<projectGenerate.GenerateParamsDto, Validation>(
        'project/generate-validate',
        params(),
      );
      cancelRunningValidation = request.cancel;
      set({ validationStatus: 'running', validation: null, validationError: null });
      try {
        const validation = await request.result;
        if (get().revision === revision) {
          set({ validation, validationStatus: 'done' });
        }
      } catch (error) {
        if (get().revision === revision && !(error instanceof BridgeCancelledError)) {
          set({ validationStatus: 'error', validationError: message(error) });
        }
      } finally {
        if (cancelRunningValidation === request.cancel) {
          cancelRunningValidation = null;
        }
      }
    },

    cancelValidation: () => {
      if (cancelRunningValidation) {
        cancelRunningValidation();
        cancelRunningValidation = null;
        set({ validationStatus: 'idle' });
      }
    },

    create: async (client) => {
      const request = params();
      if (!request.into) {
        return null;
      }
      set({ creating: true, createError: null, createResult: null });
      try {
        const result = await client.request<projectGenerate.GenerateParamsDto, CreateResult>(
          'project/generate',
          request,
        );
        set({ creating: false, createResult: result });
        return result.created ? result.root : null;
      } catch (error) {
        set({ creating: false, createError: message(error) });
        return null;
      }
    },

    reset: () => {
      get().cancelValidation();
      set({ ...initial, catalog: get().catalog, spec: empty() });
    },
  };
});
