// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type * as monaco from 'monaco-editor';
import { TabBar } from './TabBar.js';
import { Editor } from '../monaco/Editor.js';
import { useEditorSettings } from '../monaco/editorSettings.js';
import { useTabsStore, type EditorGroupState } from './tabsStore.js';
import { useActiveEditorStore } from './activeEditorStore.js';
import { useBridgeClient } from '../../bridge/BridgeContext.js';
import { useLspClient } from '../lsp/LspClientContext.js';
import { fromLspRange } from '../lsp/positions.js';
import { saveFile } from '../sync/fileSync.js';
import { ConfirmDialog } from '../sync/ConfirmDialog.js';
import { useNotificationsStore } from '../../stores/notificationsStore.js';
import { log } from '../../log.js';
import { EmptyState } from '../../design-system/composites/index.js';
import './EditorGroup.css';
import { discardRecoveryForPath } from '../../recovery/recoveryCoordinator.js';

export interface EditorGroupProps {
  group: EditorGroupState;
  formatOnType: boolean;
}

/** One pane of the split: its own tab bar and one Monaco instance for the active tab.
 * Closing a dirty tab asks first (the "unsaved-buffer confirmation") — discarding happens
 * only after the user confirms, never on the first click. */
export function EditorGroup({ group, formatOnType }: EditorGroupProps): React.JSX.Element {
  const { t } = useTranslation();
  const editorSettings = useEditorSettings();
  const documents = useTabsStore((store) => store.documents);
  const isDirty = useTabsStore((store) => store.isDirty);
  const closeTab = useTabsStore((store) => store.closeTab);
  const setActiveTab = useTabsStore((store) => store.setActiveTab);
  const bridgeClient = useBridgeClient();
  const lspClient = useLspClient();
  const [pendingClose, setPendingClose] = useState<string | null>(null);
  const registerEditor = useActiveEditorStore((store) => store.register);
  const unregisterEditor = useActiveEditorStore((store) => store.unregister);
  const handleInstance = useCallback(
    (editor: monaco.editor.IStandaloneCodeEditor | null) => {
      if (editor) {
        registerEditor(group.id, editor);
      } else {
        unregisterEditor(group.id);
      }
    },
    [group.id, registerEditor, unregisterEditor],
  );

  const activeDocument = group.activeTab ? documents[group.activeTab] : undefined;
  const activePath = group.activeTab;

  const handleSave = useCallback(() => {
    if (!bridgeClient || !activePath || !activeDocument) {
      // Same reasoning as the `catch` below: a precondition failure with no visible effect reads,
      // to the user, as "Cmd+S did nothing" — logged for whoever is actually debugging this, but
      // never silently swallowed.
      log.warn('file-sync', 'save shortcut pressed with nothing to save', {
        hasBridgeClient: Boolean(bridgeClient),
        activePath,
        hasActiveDocument: Boolean(activeDocument),
      });
      return;
    }
    void (async () => {
      // The default: "format-on-save enabled". No settings UI exists yet to make this
      // configurable (`../../stores/settingsStore.js`'s own doc: read-only, no panel to write
      // one back), so it always runs rather than gating on a flag nothing can ever set to false.
      if (lspClient) {
        // `vscode-jsonrpc`'s `sendRequest` (what `formatting()` calls into) has no timeout of its
        // own — a response the server never sends (a dropped message, a request that raced
        // `didOpen` and landed before the document was tracked server-side, or any other server-
        // side edge case) leaves this `await` pending forever, silently blocking the save below
        // it right along with it. `.catch(() => null)` alone only covers a *rejected* promise,
        // never one that simply never settles — the race below is what actually bounds it, so a
        // save can never be blocked indefinitely by formatting specifically.
        //
        // A bare `setTimeout` in the losing branch is not enough on its own: `Promise.race`
        // settles with whichever side resolves first, but does nothing to the *other* side's own
        // pending work, so a `formatting()` that answers well within 3s still left this timer
        // running — it fired anyway, every single save, logging "timed out" for a request that
        // had already succeeded. `TIMED_OUT` below is how the two branches are told apart after
        // the fact, and `clearTimeout` is what stops the timer from firing at all once the real
        // response has already won.
        const TIMED_OUT = Symbol('format-on-save-timed-out');
        let timeoutId: ReturnType<typeof setTimeout> | undefined;
        const edits = await Promise.race([
          lspClient
            .formatting({
              textDocument: { uri: activeDocument.model.uri.toString() },
              options: { tabSize: 2, insertSpaces: true },
            })
            .catch(() => null),
          new Promise<typeof TIMED_OUT>((resolve) => {
            timeoutId = setTimeout(() => { resolve(TIMED_OUT); }, 3000);
          }),
        ]);
        clearTimeout(timeoutId);
        if (edits === TIMED_OUT) {
          log.warn('file-sync', 'format-on-save timed out; saving unformatted');
        } else if (edits && edits.length > 0) {
          activeDocument.model.pushEditOperations(
            [],
            edits.map((edit) => ({ range: fromLspRange(edit.range), text: edit.newText })),
            () => null,
          );
        }
      }
      await saveFile(activePath, bridgeClient);
    })().catch((error: unknown) => {
      log.error('file-sync', `could not save ${activePath}`, error);
      // A save failure logged only to the console is indistinguishable, from the user's own
      // seat, from Cmd+S doing nothing at all — a silent no-op.
      useNotificationsStore.getState().push({
        level: 'error',
        title: t('editor.save.failed', { file: activePath }),
        message: error instanceof Error ? error.message : String(error),
      });
    });
  }, [bridgeClient, lspClient, activePath, activeDocument, t]);

  return (
    <div className="lf-editor-group">
      <TabBar
        groupId={group.id}
        tabs={group.tabs}
        activeTab={group.activeTab}
        onActivate={(path) => { setActiveTab(group.id, path); }}
        onRequestClose={(path) => {
          if (isDirty(path)) {
            setPendingClose(path);
          } else {
            closeTab(group.id, path);
          }
        }}
      />
      {activeDocument ? (
        <Editor
          model={activeDocument.model}
          formatOnType={formatOnType}
          onSave={handleSave}
          onInstance={handleInstance}
          settings={editorSettings}
        />
      ) : (
        <EmptyState
          icon="file-code"
          message={t('editor.group.empty')}
          hint={t('editor.group.emptyHint')}
        />
      )}
      <ConfirmDialog
        isOpen={pendingClose !== null}
        title={t('editor.closeDirty.title')}
        message={t('editor.closeDirty.message', { file: pendingClose ?? '' })}
        confirmLabel={t('editor.closeDirty.discard')}
        cancelLabel={t('editor.closeDirty.cancel')}
        onCancel={() => { setPendingClose(null); }}
        onConfirm={() => {
          if (pendingClose && bridgeClient) {
            const path = pendingClose;
            void discardRecoveryForPath(path, bridgeClient)
              .catch((error: unknown) => {
                log.error('recovery', `could not discard recovery for ${path}`, error);
              })
              .finally(() => { closeTab(group.id, path); });
          } else if (pendingClose) {
            closeTab(group.id, pendingClose);
          }
          setPendingClose(null);
        }}
      />
    </div>
  );
}
