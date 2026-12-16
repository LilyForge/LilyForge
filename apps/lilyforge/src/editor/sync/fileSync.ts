// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Open, save and external-change handling. Every disk
 * read/write crosses through the bridge (`project/read-file`, `project/save-file`) — nothing here
 * calls a filesystem API directly, and nothing here re-decides encoding or line endings that
 * `lilycore::text::Text` (via the backend) already decided.
 */

import * as monaco from 'monaco-editor/editor/editor.api';
import type { BridgeClient } from '../../bridge/client.js';
import type { projectFileChanged, projectReadFileResult, recoveryReadResult } from '@lilyforge/lilybridge-client';
import { BridgeRequestError } from '@lilyforge/lilybridge-client';
import { LILYPOND_LANGUAGE_ID } from '../monaco/language/lilypond.monarch.js';
import { useTabsStore, type OpenDocument } from '../tabs/tabsStore.js';
import { useActiveEditorStore } from '../tabs/activeEditorStore.js';
import { fromLspPosition } from '../lsp/positions.js';
import type { LspClient } from '../lsp/LspClient.js';
import { useProjectStore } from '../../stores/projectStore.js';
import { log } from '../../log.js';
import { recordLocation } from '../../navigation/navigationStore.js';
import { beginPerformanceMeasurement, markPerformance } from '../../performance.js';
import {
  clearScheduledRecovery,
  discardRecoveryForPath,
  recoveryGeneration,
  scheduleRecovery,
} from '../../recovery/recoveryCoordinator.js';

/** Join a project-relative path onto an absolute root, without the double/missing-slash bugs a
 * bare string concatenation invites. */
function absolutePath(root: string, relative: string): string {
  return `${root.replace(/\/+$/, '')}/${relative.replace(/^\/+/, '')}`;
}

export function documentUri(root: string, relativePath: string): monaco.Uri {
  return monaco.Uri.file(absolutePath(root, relativePath));
}

let openVersion = 1;
let firstModelCreated = false;

/** Open `path` in `groupId`: activate its tab if already open anywhere, otherwise fetch its
 * content (`project/read-file`) and create the one Monaco model every group sharing this file
 * uses. Sends `textDocument/didOpen` only the first time — `lilyls` already knows about the
 * document once opened; a second group activating the same tab does not tell it again.
 *
 * Records the arrival in the navigation history. Recording here rather than at each
 * call site is what makes back/forward work for every route into a file that already existed — the
 * Problems panel, a build log link, a moved file being reopened — without any of them changing. */
export async function openFile(
  root: string,
  path: string,
  groupId: string,
  client: BridgeClient,
  lsp: LspClient,
): Promise<void> {
  if (!await openFileWithoutHistory(root, path, groupId, client, lsp)) return;
  recordLocation({ kind: 'file', path, label: path });
}

/** {@link openFile} without the history entry — the shared body, so that
 * {@link openFileAtPosition} records *its* position rather than first recording the file with no
 * position and then the same file with one, which would put two stops in the history for one jump.
 */
async function openFileWithoutHistory(
  root: string,
  path: string,
  groupId: string,
  client: BridgeClient,
  lsp: LspClient,
): Promise<boolean> {
  const finishOpen = beginPerformanceMeasurement('source-file-open');
  const store = useTabsStore.getState();
  const project = useProjectStore.getState().project;
  if (project && project.root !== root) { finishOpen(); return false; }
  const existing = store.documents[path];
  if (existing) {
    store.openInGroup(groupId, existing);
    finishOpen();
    return true;
  }

  const result = await client.request<{ path: string }, projectReadFileResult.ReadFileResultDto>(
    'project/read-file',
    { path },
  );

  const current = useTabsStore.getState();
  if (current.epoch !== store.epoch || useProjectStore.getState().project !== project ||
      !current.groups.some((group) => group.id === groupId)) {
    finishOpen();
    return false;
  }
  const opened = current.documents[path];
  if (opened) {
    current.openInGroup(groupId, opened);
    finishOpen();
    return true;
  }

  const uri = documentUri(root, path);
  const existingModel = monaco.editor.getModel(uri);
  const finishModel = existingModel ? undefined : beginPerformanceMeasurement('monaco-model-create');
  const model =
    existingModel ?? monaco.editor.createModel(result.content, LILYPOND_LANGUAGE_ID, uri);
  finishModel?.();
  if (!firstModelCreated) {
    firstModelCreated = true;
    markPerformance('first-monaco-model-created');
  }

  const document: OpenDocument = {
    path,
    model,
    savedVersionId: model.getAlternativeVersionId(),
    lineEnding: result['line-ending'],
    hasBom: result['has-bom'],
  };
  useTabsStore.getState().openInGroup(groupId, document);

  lsp.didOpen({
    textDocument: {
      uri: uri.toString(),
      languageId: LILYPOND_LANGUAGE_ID,
      version: openVersion++,
      text: result.content,
    },
  });

  model.onDidChangeContent(() => {
    lsp.didChange({
      textDocument: { uri: uri.toString(), version: openVersion++ },
      contentChanges: [{ text: model.getValue() }],
    });
    scheduleRecovery(document, client);
  });
  finishOpen();
  return true;
}

/**
 * Open `path` in `groupId` (per {@link openFile}) and reveal `position` in whichever editor
 * instance is currently rendering that group (the Output panel's
 * clickable links and the Problems panel's click-to-navigate). `position` is 0-based, LSP
 * style — the same convention `DiagnosticDto.primary.range.start` and a build log's `file:line:
 * column` both resolve to before reaching here.
 *
 * Sets the model on the target editor directly, rather than waiting for `Editor.tsx`'s own
 * `model`-prop effect to run on the next render: that effect will run too, redundantly, once React
 * catches up, but revealing the position must not race it.
 */
export async function openFileAtPosition(
  root: string,
  path: string,
  position: { line: number; character: number },
  groupId: string,
  client: BridgeClient,
  lsp: LspClient,
): Promise<void> {
  if (!await openFileWithoutHistory(root, path, groupId, client, lsp)) return;
  recordLocation({ kind: 'file', path, position, label: path });
  const document = useTabsStore.getState().documents[path];
  const editor = useActiveEditorStore.getState().editors[groupId];
  if (!document || !editor) {
    return;
  }
  editor.setModel(document.model);
  const target = fromLspPosition(position);
  editor.revealLineInCenter(target.lineNumber);
  editor.setPosition(target);
  editor.focus();
}

/** Restore protected text into a dirty Monaco buffer. This never calls `project/save-file`: even
 * when disk is unchanged, the normal explicit save path remains the only route to source bytes. */
export async function openRecoveredBuffer(
  result: recoveryReadResult.RecoveryReadResultDto,
  groupId: string,
  client: BridgeClient,
  lsp: LspClient,
): Promise<void> {
  const root = result.entry['project-root'];
  const path = result.entry.path;
  if (!await openFileWithoutHistory(root, path, groupId, client, lsp)) return;
  const document = useTabsStore.getState().documents[path];
  if (!document) {
    return;
  }
  if (document.model.getValue() !== result.text) {
    document.model.pushEditOperations(
      [],
      [{ range: document.model.getFullModelRange(), text: result.text }],
      () => null,
    );
  }
  // The recovery dialog may have opened while React is reconciling the restored dock layout.
  // Bind the recovered document explicitly so a stale editor model cannot remain visible after
  // the recovery operation has already been marked durable/restored.
  useActiveEditorStore.getState().editors[groupId]?.setModel(document.model);
  scheduleRecovery(document, client);
}

const saves = new WeakMap<monaco.editor.ITextModel, Promise<void>>();

/** Save `path`'s current buffer (`project/save-file`) and mark that snapshot clean. The self-echo
 * suppression that keeps this save from bouncing back as a false external-change notification
 * (D2) lives entirely on the backend; nothing here needs to know about it. */
export async function saveFile(path: string, client: BridgeClient): Promise<void> {
  const document = useTabsStore.getState().documents[path];
  if (!document) return;
  const project = useProjectStore.getState().project;
  const version = document.model.getAlternativeVersionId();
  const params = {
    path,
    content: document.model.getValue(),
    'line-ending': document.lineEnding,
    'has-bom': document.hasBom,
    'model-generation': recoveryGeneration(document),
    ...(project ? { 'project-root': project.root } : {}),
  };
  const write = async () => {
    if (useProjectStore.getState().project !== project) throw new Error('Project changed before save');
    await client.request('project/save-file', params);
    const current = useTabsStore.getState().documents[path];
    if (current?.model !== document.model || useProjectStore.getState().project !== project) return;
    // A later edit is still dirty. Only the exact snapshot sent above reached disk.
    useTabsStore.getState().markSaved(path, current.lineEnding, current.hasBom, version);
    if (useTabsStore.getState().isDirty(path)) scheduleRecovery(current, client);
    else clearScheduledRecovery(path);
  };
  const previous = saves.get(document.model);
  const saving = previous ? previous.catch(() => { /* A failed earlier save must not block this snapshot. */ }).then(write) : write();
  saves.set(document.model, saving);
  try { await saving; }
  finally { if (saves.get(document.model) === saving) saves.delete(document.model); }
}

/** Discard `path`'s local buffer and replace it with what is on disk now — the "Reload" half of
 * The external-change conflict prompt (the "keep mine" half is just {@link saveFile}). A
 * no-op if `path` is not open; nothing to discard. */
export async function reloadFile(path: string, client: BridgeClient): Promise<void> {
  const document = useTabsStore.getState().documents[path];
  if (!document) {
    return;
  }
  const version = document.model.getVersionId();
  const project = useProjectStore.getState().project;
  const result = await client.request<{ path: string }, projectReadFileResult.ReadFileResultDto>(
    'project/read-file',
    { path },
  );
  if (useTabsStore.getState().documents[path]?.model !== document.model ||
      useProjectStore.getState().project !== project || document.model.getVersionId() !== version) {
    throw new Error('Document changed while reloading; local edits were preserved');
  }
  // `pushEditOperations`, not `setValue`, for the same reason `EditorAreaPanel`'s silent-reload
  // path avoids it: `setValue` destroys the model's decoration tree, which Monaco's
  // `InlayHintsController` leaks rather than rebuilds (its own `_decorationsMetadata` only evicts
  // ids that still resolve to a range), leaving one stacked copy of every inlay hint per reload.
  // Unlike that path this one *is* discarding real local edits, so the undo entry this leaves
  // behind is a genuine improvement on `setValue`'s cleared stack: a reload the user regrets is
  // now recoverable with Cmd+Z rather than gone for good.
  document.model.pushEditOperations(
    [],
    [{ range: document.model.getFullModelRange(), text: result.content }],
    () => null,
  );
  useTabsStore.getState().markSaved(path, result['line-ending'], result['has-bom']);
  await discardRecoveryForPath(path, client);
  const current = useTabsStore.getState().documents[path];
  if (current?.model === document.model && useTabsStore.getState().isDirty(path)) scheduleRecovery(current, client);
}

export interface ExternalChangeHandlers {
  /** A clean (no unsaved changes) open document changed on disk — reload it silently, the same
   * way any editor treats a change to a file it has no stake in preserving. */
  onSilentReload: (path: string, content: string, metadata?: projectReadFileResult.ReadFileResultDto) => void;
  /** A dirty open document changed on disk — the design never resolves this without asking. */
  onConflict: (path: string) => void;
}

/** Subscribe to `project/file-changed` and route each changed, currently-open path to
 * {@link ExternalChangeHandlers}. Returns the unsubscribe function. */
export function watchExternalChanges(
  client: BridgeClient,
  handlers: ExternalChangeHandlers,
): () => void {
  let active = true;
  // The newest disk read issued for each open buffer: only its answer is acted on.
  const latestReads = new WeakMap<monaco.editor.ITextModel, number>();

  const readClean = (path: string, document: OpenDocument, project: unknown): void => {
    const read = (latestReads.get(document.model) ?? 0) + 1;
    latestReads.set(document.model, read);
    const version = document.model.getVersionId();
    client
      .request<{ path: string }, projectReadFileResult.ReadFileResultDto>('project/read-file', { path })
      .then((result) => {
        if (!active || useProjectStore.getState().project !== project ||
            useTabsStore.getState().documents[path]?.model !== document.model ||
            latestReads.get(document.model) !== read) return;
        if (useTabsStore.getState().isDirty(path)) {
          handlers.onConflict(path);
          return;
        }
        // The buffer changed during the read yet has nothing unsaved (typed and saved, or
        // undone): there is nothing to ask about, but this answer may predate it.
        if (document.model.getVersionId() !== version) {
          readClean(path, document, project);
          return;
        }
        handlers.onSilentReload(path, result.content, result);
      })
      .catch((error: unknown) => {
        // The file may have just been deleted — nothing to reload; the explorer's own
        // `project/file-changed` handling is what reflects the removal, not this path.
        if (!(error instanceof BridgeRequestError)) {
          log.warn('file-sync', `could not reload ${path} after an external change`, error);
        }
      });
  };

  const unsubscribe = client.onEvent((event) => {
    if (event.topic !== 'project/file-changed') {
      return;
    }
    const payload = event.payload as projectFileChanged.FileChangeEventDto;
    const project = useProjectStore.getState().project;
    if (project && payload.root !== project.root) return;
    const { documents, isDirty } = useTabsStore.getState();

    const changedPaths = [...payload.changed.map((file) => file.path), ...payload.removed];
    for (const path of changedPaths) {
      if (!(path in documents)) {
        continue;
      }
      if (isDirty(path)) {
        handlers.onConflict(path);
        continue;
      }
      const document = documents[path];
      if (document) readClean(path, document, project);
    }
  });
  return () => { active = false; unsubscribe(); };
}
