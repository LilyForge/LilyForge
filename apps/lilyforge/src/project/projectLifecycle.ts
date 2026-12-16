// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The project-opening lifecycle: everything a "Project: Open Folder/File", an empty-state action, or an
 * `Open Recent` pick needs beyond the one bridge call `stores/projectStore.ts::openProject`
 * itself makes — confirming unsaved changes first, then clearing every piece of per-project UI
 * state a switch must not leave stale (the shell's own list: tabs, the Build
 * Manager, diagnostics, the preview session).
 *
 * Every function here only sequences calls other modules already own — `useTabsStore.closeAll`,
 * `useDiagnosticsStore.clear`, `usePreviewStore.clear`, `useBuildStore.refresh`,
 * `useLayoutStore.hydrate` — and decides nothing about *what* a project is; that is entirely
 * `crates/lilybridge/src/handlers.rs::handle_project_open`'s. This module is presentation
 * sequencing, the same category `docs/CONVENTIONS.md` §2 already permits a store selector to do
 * (format, order, dispatch), just spanning several stores instead of one.
 */

import { create } from 'zustand';
import type { BridgeClient } from '../bridge/client.js';
import { BridgeRequestError } from '@lilyforge/lilybridge-client';
import { useProjectStore } from '../stores/projectStore.js';
import { useLayoutStore } from '../stores/layoutStore.js';
import { useTabsStore } from '../editor/tabs/tabsStore.js';
import { useDiagnosticsStore } from '../stores/diagnosticsStore.js';
import { usePreviewStore } from '../preview/previewStore.js';
import { useBuildStore } from '../stores/buildStore.js';
import { useArtifactStore } from '../stores/artifactStore.js';
import { useManifestStore } from '../stores/manifestStore.js';
import { useNavigationStore } from '../navigation/navigationStore.js';
import { useSearchStore } from '../search/searchStore.js';
import { useTargetStore } from '../stores/targetStore.js';
import { useToolchainManagerStore } from '../stores/toolchainManagerStore.js';
import { useNotificationsStore } from '../stores/notificationsStore.js';
import { log } from '../log.js';
import { flushRecovery } from '../recovery/recoveryCoordinator.js';
import i18next from '../i18n/index.js';

/** Whether any open buffer has unsaved changes — the one fact the editor
 * The "unsaved-buffer confirmation" needs before a project switch is allowed to discard tabs. */
export function hasUnsavedChanges(): boolean {
  const { documents, isDirty } = useTabsStore.getState();
  return Object.keys(documents).some((path) => isDirty(path));
}

/** Reset every piece of per-project UI state a switch or close must not leave stale
 * (the shell's own list). Called *after* the backend call that actually
 * performed the switch has already succeeded — so `useTabsStore.closeAll` disposing every Monaco
 * model is discarding buffers the caller has already confirmed are safe to discard, not deciding
 * that on its own. */
function clearPerProjectUiState(client: BridgeClient): void {
  useTabsStore.getState().closeAll();
  useDiagnosticsStore.getState().clear();
  usePreviewStore.getState().clear();
  useSearchStore.getState().clear();
  // Every place in the navigation history named a file, a preview page or a grob belonging to the
  // project that just closed; Back after a switch must not walk into it.
  useNavigationStore.getState().clear();
  // Every artifact handle named an output of the project that just closed.
  useArtifactStore.getState().reset();
  // The manifest editor was showing the project that just closed, down to its conflict base.
  useManifestStore.getState().reset();
  // The backend's own `state.builds.reset(...)` already emptied the queue/history
  // (`crates/lilybridge/src/handlers.rs::handle_project_open`/`handle_project_close`) — refetching
  // is how this store learns that, matching how it already learns of any other server-side change
  // (the build panels' own `build/queue-changed` convention), rather than a
  // second, ad hoc "clear" this store would have to keep in agreement with the server's own.
  useBuildStore.getState().refresh(client).catch((error: unknown) => {
    log.warn('project-lifecycle', 'could not refresh the build queue after a project switch', error);
  });
  // The build targets belong to the project that just closed, so the selection and the pin are
  // reset and the new project's own list is fetched. Not merely cleared: a target selector that
  // stayed empty until somebody opened the Build Manager would leave the status bar, the preview
  // and the Artifact Manager all describing nothing.
  useTargetStore.getState().reset();
  useTargetStore.getState().load(client).catch((error: unknown) => {
    log.warn('project-lifecycle', 'could not load build targets after a project switch', error);
  });
  // Whichever installation the previous project was bound to is not this project's answer, and
  // the manager must not show a stale inventory if it is reopened.
  useToolchainManagerStore.getState().reset();
}

/**
 * Open `path` (a project directory or a standalone `.ly` file) as the current project. The caller
 * is responsible for having already confirmed discarding any unsaved changes
 * (`useProjectSwitchStore` below is the mounted UI for that); this function does the rest of the
 * switch unconditionally.
 */
export async function performOpenProject(client: BridgeClient, path: string): Promise<void> {
  await flushRecovery(client);
  const result = await useProjectStore.getState().openProject(client, path);
  if (useProjectStore.getState().project?.root !== result.project.root) {
    return;
  }
  clearPerProjectUiState(client);
  useLayoutStore.getState().hydrate(result.layout ?? null);
}

/** Close the current project, if any, per the same unconditional/already-confirmed contract as
 * {@link performOpenProject}. */
export async function performCloseProject(client: BridgeClient): Promise<void> {
  await flushRecovery(client);
  await useProjectStore.getState().closeProject(client);
  clearPerProjectUiState(client);
  useLayoutStore.getState().hydrate(null);
}

/** What {@link requestOpenProject}/{@link requestCloseProject} are waiting on the user to confirm
 * — mounted once, in `Shell.tsx`, as `ProjectSwitchDialog`. A command's `run()` has no hook
 * context of its own to open a dialog from (`registerDefaultCommands.ts`'s own doc explains why
 * commands read `getCurrentBridgeClient()` instead of a hook) — this store is the same kind of
 * escape hatch, applied to "show a confirm dialog" instead. */
interface PendingSwitch {
  kind: 'open' | 'close';
  path: string | null;
}

interface ProjectSwitchUiStore {
  pending: PendingSwitch | null;
  request: (pending: PendingSwitch) => void;
  clear: () => void;
}

export const useProjectSwitchStore = create<ProjectSwitchUiStore>((set) => ({
  pending: null,
  request: (pending) => { set({ pending }); },
  clear: () => { set({ pending: null }); },
}));

function reportFailure(title: string, error: unknown): void {
  log.error('project-lifecycle', title, error);
  useNotificationsStore.getState().push({
    level: 'error',
    title,
    message: error instanceof BridgeRequestError ? error.message : String(error),
    detail: error instanceof BridgeRequestError ? `${error.code}: ${error.message}` : undefined,
  });
}

/** Open `path`, asking for confirmation first if any buffer is dirty — the normal entry point for
 * every UI trigger (a command, the empty-state action, an `Open Recent` pick). Confirmation is
 * asynchronous (`ProjectSwitchDialog`); this function returns as soon as either the dialog has
 * been raised or the open is already in flight. */
export function requestOpenProject(client: BridgeClient, path: string): void {
  if (hasUnsavedChanges()) {
    useProjectSwitchStore.getState().request({ kind: 'open', path });
    return;
  }
  performOpenProject(client, path).catch((error: unknown) => {
    reportFailure(`Could not open ${path}`, error);
  });
}

/** Close the current project, asking for confirmation first if any buffer is dirty. */
export function requestCloseProject(client: BridgeClient): void {
  if (hasUnsavedChanges()) {
    useProjectSwitchStore.getState().request({ kind: 'close', path: null });
    return;
  }
  performCloseProject(client).catch((error: unknown) => {
    reportFailure(i18next.t('notices.closeProjectFailed'), error);
  });
}

/** `ProjectSwitchDialog`'s own confirm handler: the user chose to discard unsaved changes and
 * proceed with whichever switch {@link useProjectSwitchStore} is holding. */
export function confirmPendingSwitch(client: BridgeClient): void {
  const pending = useProjectSwitchStore.getState().pending;
  useProjectSwitchStore.getState().clear();
  if (!pending) {
    return;
  }
  const action =
    pending.kind === 'open' && pending.path
      ? performOpenProject(client, pending.path)
      : performCloseProject(client);
  action.catch((error: unknown) => {
    reportFailure(
      pending.kind === 'open'
        ? i18next.t('notices.openProjectFailed', { path: pending.path ?? '' })
        : i18next.t('notices.closeProjectFailed'),
      error,
    );
  });
}
