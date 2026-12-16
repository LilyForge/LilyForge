// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { IDockviewPanelProps } from 'dockview-react';
import { SplitPane } from '../../editor/tabs/SplitPane.js';
import { useTabsStore } from '../../editor/tabs/tabsStore.js';
import { useSyncMonacoTheme } from '../../editor/monaco/setup.js';
import { useBridgeClient } from '../../bridge/BridgeContext.js';
import { pickProjectFile, pickProjectFolder } from '../../bridge/dialog.js';
import { useProjectStore } from '../../stores/projectStore.js';
import { openFile, reloadFile, saveFile, watchExternalChanges } from '../../editor/sync/fileSync.js';
import { ConfirmDialog } from '../../editor/sync/ConfirmDialog.js';
import { Button } from '../../design-system/primitives/index.js';
import { requestOpenProject } from '../../project/projectLifecycle.js';
import { useLspClient } from '../../editor/lsp/LspClientContext.js';
import { log } from '../../log.js';
import { EmptyState } from '../../design-system/composites/index.js';
import { Breadcrumbs } from '../../navigation/Breadcrumbs.js';

/** The empty state: a fresh install, or after
 * `Project: Close`, has no normal GUI path to open a project without this — the Command Palette
 * still works, but a first-run user has no reason yet to know it exists. */
function EmptyProjectState({ bridgeClient }: { bridgeClient: ReturnType<typeof useBridgeClient> }): React.JSX.Element {
  const { t } = useTranslation();
  return (
    <EmptyState
      icon="file-code"
      message={t('project.empty.message')}
      hint={t('project.empty.hint')}
      action={
        <>
          <Button
            variant="primary"
            onPress={() => {
              pickProjectFolder()
                .then((path) => {
                  if (path && bridgeClient) {
                    requestOpenProject(bridgeClient, path);
                  }
                })
                .catch((error: unknown) => {
                  log.error('project-lifecycle', 'could not open the folder picker', error);
                });
            }}
          >
            {t('project.empty.openFolder')}
          </Button>
          <Button
            variant="secondary"
            onPress={() => {
              pickProjectFile()
                .then((path) => {
                  if (path && bridgeClient) {
                    requestOpenProject(bridgeClient, path);
                  }
                })
                .catch((error: unknown) => {
                  log.error('project-lifecycle', 'could not open the file picker', error);
                });
            }}
          >
            {t('project.empty.openFile')}
          </Button>
        </>
      }
    />
  );
}

// The default trigger-character on-type formatting, matching `lilyls` — see
// `EditorGroup.tsx`'s identical note for why this is a constant, not a settings-panel toggle.
const FORMAT_ON_TYPE = true;

/** The editor area: Monaco, wired to the `ls`
 * session `PanelHost` owns, with tabs, splits, save and external-change handling. Opens the
 * project's default entry point once, the first time a project and an `ls` session are both
 * ready — after that, opening files is the Project Explorer's job (`SidebarPanel.tsx`). */
export function EditorAreaPanel(_props: IDockviewPanelProps): React.JSX.Element {
  const { t } = useTranslation();
  const bridgeClient = useBridgeClient();
  const lspClient = useLspClient();
  const project = useProjectStore((store) => store.project);
  const groups = useTabsStore((store) => store.groups);
  const [conflict, setConflict] = useState<string | null>(null);
  // Keyed by the project root that was last auto-opened, not a plain boolean: a project switch
  // must auto-open the *new* project's own
  // default entry point (or its `active-file`, if the user opened one directly), not stay latched
  // on having already done this once for whichever project was open first.
  const openedDefaultForRoot = useRef<string | undefined>(undefined);

  useSyncMonacoTheme();

  useEffect(() => {
    if (!bridgeClient || !lspClient || !project || openedDefaultForRoot.current === project.root) {
      return;
    }
    const pendingActiveFile = useProjectStore.getState().consumePendingActiveFile();
    const target =
      pendingActiveFile ??
      (project['entry-points'].find((entry) => entry.default) ?? project['entry-points'][0])?.path;
    const firstGroup = groups[0];
    if (!target || !firstGroup) {
      return;
    }
    openedDefaultForRoot.current = project.root;
    openFile(project.root, target, firstGroup.id, bridgeClient, lspClient).catch((error: unknown) => {
      log.error('file-sync', `could not open ${target}`, error);
    });
  }, [bridgeClient, lspClient, project, groups]);

  useEffect(() => {
    if (!bridgeClient) {
      return;
    }
    return watchExternalChanges(bridgeClient, {
      onSilentReload: (path, content, metadata) => {
        const document = useTabsStore.getState().documents[path];
        if (!document || useTabsStore.getState().isDirty(path)) {
          return;
        }
        // Our own `saveFile` write is what `project/file-changed` reports most of the time, so
        // the content is usually byte-identical to what this buffer already holds. Returning
        // early is not just an optimisation: applying *any* full-content replace here costs the
        // editor every decoration attached to the buffer, and doing that on a self-inflicted
        // no-op reload after every single save is what made inlay hints visibly pile up (see the
        // `pushEditOperations` note below for the mechanism).
        if (document.model.getValue() === content) {
          useTabsStore.getState().markSaved(path, metadata?.['line-ending'] ?? document.lineEnding, metadata?.['has-bom'] ?? document.hasBom);
          return;
        }
        // `pushEditOperations`, never `setValue`: `setValue` destroys the model's whole
        // decoration tree outright (`monaco-editor`'s own `TextModel._setValueFromTextBuffer` —
        // "Destroy all my decorations"), which `InlayHintsController` does not survive. That
        // controller holds its own `_decorationsMetadata` map keyed by decoration id and only
        // ever evicts an entry whose `getDecorationRange(id)` still resolves; every id `setValue`
        // killed therefore leaks in that map forever, and its hover gesture re-renders *every*
        // leaked generation, one stacked copy of each hint per reload. A full-range edit reaches
        // the same text while leaving the decoration tree intact, so nothing leaks. The undo
        // entry it adds (where `setValue` cleared the stack) is harmless here: this path only
        // runs for a *clean* document, so there is no local edit for it to interleave with.
        document.model.pushEditOperations(
          [],
          [{ range: document.model.getFullModelRange(), text: content }],
          () => null,
        );
        useTabsStore.getState().markSaved(path, metadata?.['line-ending'] ?? document.lineEnding, metadata?.['has-bom'] ?? document.hasBom);
      },
      onConflict: (path) => { setConflict(path); },
    });
  }, [bridgeClient]);

  return (
    <>
      {/* The bar and the editor stack vertically inside one flex column: `SplitPane` claims
          `height: 100%`, so a sibling above it needs a container that gives it what is left
          rather than the whole panel. */}
      <div className="lf-editor-area">
        {/* File and semantic containment for whichever group is active. One bar above
            the whole editor area rather than one per split: it describes where the *caret* is,
            and there is one caret. */}
        <Breadcrumbs />
        <SplitPane formatOnType={FORMAT_ON_TYPE} />
      </div>
      <ConfirmDialog
        isOpen={conflict !== null}
        title={t('editor.externalChange.title')}
        message={t('editor.externalChange.message', { file: conflict ?? '' })}
        confirmLabel={t('editor.externalChange.reload')}
        cancelLabel={t('editor.externalChange.keepMine')}
        onCancel={() => {
          // "Keep mine": overwrite the external change with the still-open buffer, exactly as an
          // explicit save would — the design never resolves this by silently picking one, but a
          // deliberate user choice is not "silent".
          if (conflict && bridgeClient) {
            saveFile(conflict, bridgeClient).catch((error: unknown) => {
              log.error('file-sync', `could not resave ${conflict} over the external change`, error);
            });
          }
          setConflict(null);
        }}
        onConfirm={() => {
          // "Reload": discard the local buffer and load what is on disk now.
          if (conflict && bridgeClient) {
            reloadFile(conflict, bridgeClient).catch((error: unknown) => {
              log.error('file-sync', `could not reload ${conflict}`, error);
            });
          }
          setConflict(null);
        }}
      />
      {!project ? <EmptyProjectState bridgeClient={bridgeClient} /> : null}
    </>
  );
}
