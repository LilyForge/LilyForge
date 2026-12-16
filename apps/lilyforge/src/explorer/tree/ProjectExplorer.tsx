// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The Project Explorer: the shell's own virtualised `Tree`
 * primitive over `FileTreeDto`, with lazy expansion (the primitive's own — a collapsed subtree's
 * rows are never mounted), entry-point highlighting, VCS decorations, filter and file
 * operations. Refetches the whole tree on every `project/file-changed` event rather than
 * reconciling a patch in place — `FileTreeDto` is cheap to refetch (one project's worth of
 * `ProjectFile` structs, no content) and a full refetch can never drift from the backend's own
 * index the way a hand-maintained incremental merge could.
 */

import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { projectFileChanged, projectFileTree } from '@lilyforge/lilybridge-client';
import { useDragAndDrop } from 'react-aria-components';
import { Tree, Input, Button, Tooltip } from '../../design-system/primitives/index.js';
import { ICONS } from '../../design-system/icons.js';
import { useBridgeClient } from '../../bridge/BridgeContext.js';
import { useLspClient } from '../../editor/lsp/LspClientContext.js';
import { useProjectStore } from '../../stores/projectStore.js';
import { useBuildStore } from '../../stores/buildStore.js';
import { withTrustConfirmation } from '../../trust/withTrustConfirmation.js';
import { useTabsStore } from '../../editor/tabs/tabsStore.js';
import { openFile } from '../../editor/sync/fileSync.js';
import { buildFileTree } from './buildFileTree.js';
import { FileDecoration } from './decorations.js';
import { RowActions } from '../operations/RowActions.js';
import { type RowActionHandlers } from '../operations/rowActionItems.js';
import { rowActions } from '../operations/rowActionItems.js';
import { moveProjectFile } from '../operations/moveProjectFile.js';
import { ContextMenu } from '../../design-system/primitives/index.js';
import { usePlatformStore } from '../../stores/platformStore.js';
import { useExplorerUiStore } from '../../stores/explorerUiStore.js';
import { PromptDialog } from '../operations/PromptDialog.js';
import { createFile, deleteFile } from '../operations/fileOps.js';
import { ConfirmDialog } from '../../editor/sync/ConfirmDialog.js';
import { log } from '../../log.js';
import { EmptyState } from '../../design-system/composites/index.js';
import './ProjectExplorer.css';

const NewFileIcon = ICONS['new-file'];
const NewFolderIcon = ICONS['new-folder'];

type ProjectFileDto = projectFileChanged.ProjectFileDto;

type DialogState =
  | { kind: 'none' }
  | { kind: 'create'; directory: boolean }
  | { kind: 'rename'; file: ProjectFileDto }
  | { kind: 'move'; file: ProjectFileDto }
  | { kind: 'delete'; file: ProjectFileDto };

/** A project file's path relative to the project root — the only form a `project-file` platform
 * target accepts, because an absolute path from the webview is exactly what it
 * refuses. */
function relativePath(root: string | undefined, absolute: string): string {
  if (!root || !absolute.startsWith(root)) {
    return absolute;
  }
  return absolute.slice(root.length).replace(/^\/+/, '');
}

export function ProjectExplorer(): React.JSX.Element {
  const { t } = useTranslation();
  const bridgeClient = useBridgeClient();
  const lspClient = useLspClient();
  const project = useProjectStore((store) => store.project);
  const firstGroupId = useTabsStore((store) => store.groups[0]?.id);
  const runBuild = useBuildStore((store) => store.run);

  const [files, setFiles] = useState<readonly ProjectFileDto[]>([]);
  const [filter, setFilter] = useState('');
  const [dialog, setDialog] = useState<DialogState>({ kind: 'none' });
  /** Where the pointer opened the row context menu, and on which row. `null` is "closed".
   * */
  const [contextMenu, setContextMenu] = useState<
    { file: ProjectFileDto; clientX: number; clientY: number } | null
  >(null);
  const canReveal = usePlatformStore((store) => store.capabilities.reveal);
  const reveal = usePlatformStore((store) => store.reveal);
  const moveRequest = useExplorerUiStore((store) => store.moveRequest);
  const clearMoveRequest = useExplorerUiStore((store) => store.clearMoveRequest);
  const revealRequest = useExplorerUiStore((store) => store.revealRequest);
  const clearRevealRequest = useExplorerUiStore((store) => store.clearRevealRequest);
  const [selected, setSelected] = useState<string | null>(null);

  const refresh = useCallback(() => {
    if (!bridgeClient) {
      return;
    }
    bridgeClient
      .request<undefined, projectFileTree.FileTreeDto>('project/list-files', undefined)
      .then((tree) => { setFiles(tree.files); })
      .catch((error: unknown) => {
        log.error('explorer', 'could not list project files', error);
      });
  }, [bridgeClient]);

  useEffect(() => {
    refresh();
  }, [refresh, project]);

  useEffect(() => {
    if (!bridgeClient) {
      return;
    }
    return bridgeClient.onEvent((event) => {
      if (event.topic === 'project/file-changed') {
        refresh();
      }
    });
  }, [bridgeClient, refresh]);

  const filteredFiles = useMemo(() => {
    if (!filter.trim()) {
      return files;
    }
    const needle = filter.toLowerCase();
    return files.filter((file) => file.path.toLowerCase().includes(needle));
  }, [files, filter]);

  /** The entry-point marker's action (`./decorations.tsx` explains why it is a button
   * at all): build that entry point, through the same trust-confirmation dance and the same
   * `build/run` method the Build Manager's own Start button uses — `docs/adr/0004` again, nothing
   * offered here that `lilyforge build --entry` cannot do headlessly. Failures are not swallowed:
   * `run` records them in `useBuildStore.error` and the finished build raises its own toast, so
   * this row needs no result surface of its own. */
  const buildEntry = useCallback(
    (path: string) => {
      if (!bridgeClient) {
        return;
      }
      withTrustConfirmation(t('explorer.buildEntry', { file: path }), (trust) =>
        runBuild(bridgeClient, { entry: path, trust }),
      ).catch((error: unknown) => {
        log.error('explorer', `could not build ${path}`, error);
      });
    },
    [bridgeClient, runBuild, t],
  );

  /** The one set of actions a row offers, used by the visible button and the context menu alike.
   * */
  const handlersFor = useCallback(
    (file: ProjectFileDto): RowActionHandlers => ({
      onRename: () => { setDialog({ kind: 'rename', file }); },
      onMove: () => { setDialog({ kind: 'move', file }); },
      onDelete: () => { setDialog({ kind: 'delete', file }); },
      onCopyPath: () => {
        void navigator.clipboard.writeText(file.path).catch((error: unknown) => {
          log.error('explorer', 'could not copy the path', error);
        });
      },
      // Only when this build actually granted the capability: an action that cannot work is not
      // offered rather than offered and silently doing nothing.
      onReveal: canReveal
        ? () => {
            void reveal({ kind: 'project-file', path: relativePath(project?.root, file.path) });
          }
        : undefined,
    }),
    [canReveal, reveal, project?.root],
  );

  const { nodes, filesById } = useMemo(
    () =>
      buildFileTree(filteredFiles, (file) => (
        <>
          <FileDecoration
            file={file}
            onBuild={bridgeClient ? () => { buildEntry(file.path); } : undefined}
          />
          <RowActions {...handlersFor(file)} />
        </>
      )),
    [filteredFiles, bridgeClient, buildEntry, handlersFor],
  );

  /**
   * Drag one row onto a folder to move the file there.
   *
   * The dragged item carries the file's **absolute path** as a private
   * `application/vnd.lilyforge.path` type rather than `text/plain`: a path dropped into an
   * unrelated application would be meaningless there, and offering it as plain text invites
   * exactly that. `acceptedDragTypes` restricts drops to the same private type, so a file dragged
   * in from the desktop is not silently interpreted as a move.
   *
   * Only folders accept a drop (`getDropOperation`), because "move into" is the only operation
   * this tree offers — reordering means nothing in a filesystem view whose order is the
   * filesystem's.
   */
  const { dragAndDropHooks } = useDragAndDrop({
    getItems: (keys) =>
      [...keys].flatMap((key) => {
        const file = filesById.get(String(key));
        return file ? [{ 'application/vnd.lilyforge.path': file.path }] : [];
      }),
    acceptedDragTypes: ['application/vnd.lilyforge.path'],
    getDropOperation: (target) => {
      if (target.type !== 'item' || target.dropPosition !== 'on') {
        return 'cancel';
      }
      const node = filesById.get(String(target.key));
      // A drop target that is not a file in the index is a *folder* row: `buildFileTree` synthesises
      // those from path segments, so they have no `ProjectFileDto` of their own. That is exactly
      // what a move accepts.
      return node ? 'cancel' : 'move';
    },
    onItemDrop: (event) => {
      if (!bridgeClient || !lspClient || event.target.dropPosition !== 'on') {
        return;
      }
      const destinationDirectory = String(event.target.key);
      const root = project?.root ?? '';
      // Fire-and-forget by design: `useDragAndDrop`'s handler is synchronous, and every failure
      // inside `moveProjectFile` already reports itself as a notification rather than a rejected
      // promise nobody would be waiting on.
      void (async () => {
        for (const item of event.items) {
          if (item.kind !== 'text') {
            continue;
          }
          // Sequential: two files dropped onto the same folder are two independent moves, and
          // reporting "this one failed" needs each attributable to its own file.
          const from = await item.getText('application/vnd.lilyforge.path');
          const name = from.slice(from.lastIndexOf('/') + 1);
          await moveProjectFile({ client: bridgeClient, lsp: lspClient, root }, from, `${destinationDirectory}/${name}`);
        }
      })();
    },
  });

  // A move asked for from outside this panel — the `explorer.moveFile` command — opens the same
  // dialog the row's own menu opens. One dialog, two ways in.
  //
  // Derived during render rather than set from an effect: the request *is* the state, and copying
  // it into a second piece of state in an effect is the cascading-render pattern React 19 now
  // warns about. The store's own request is cleared once the dialog has been shown.
  const requestedMove = moveRequest === null ? undefined : filesById.get(moveRequest);
  const activeDialog: DialogState = requestedMove
    ? { kind: 'move', file: requestedMove }
    : dialog;
  useEffect(() => {
    if (requestedMove) {
      clearMoveRequest();
    }
  }, [requestedMove, clearMoveRequest]);

  // *Reveal current file in Project Explorer*: select the row, which the tree scrolls to on
  // its own once it is the selected key. Same reasoning — the request is read during render, and
  // the effect only retires it.
  const revealed = revealRequest !== null && filesById.has(revealRequest) ? revealRequest : null;
  const selectedKey = revealed ?? selected;
  useEffect(() => {
    if (revealRequest !== null) {
      clearRevealRequest();
    }
  }, [revealRequest, clearRevealRequest]);

  const openFileNode = useCallback(
    (path: string) => {
      const file = filesById.get(path);
      if (!file || !bridgeClient || !lspClient || !project || !firstGroupId) {
        return;
      }
      openFile(project.root, file.path, firstGroupId, bridgeClient, lspClient).catch((error: unknown) => {
        log.error('explorer', `could not open ${file.path}`, error);
      });
    },
    [filesById, bridgeClient, lspClient, project, firstGroupId],
  );

  if (!project) {
    return (
      <EmptyState
        icon="panel-left"
        message={t('shell.sidebar.placeholder')}
        hint={t('explorer.emptyHint')}
      />
    );
  }

  return (
    <div className="lf-project-explorer">
      {/* The project's own name, which the panel never showed: the tab above says "Explorer",
          which is what the panel *is*, not what is in it. */}
      <div className="lf-project-explorer__header">
        {/* The project's name only. The branch used to sit beside it and truncated both of them in
            a 260px sidebar; it now lives in the status bar, which is where a workbench states
            "which of the thing you have open" and has the width to say it in full. */}
        <span className="lf-project-explorer__project" title={project.root}>
          {project.name}
        </span>
        {/* Two icon-only actions rather than two full-width labelled buttons: in a 240px sidebar
            header those labels were wider than the filter field they sat beside. Each keeps its
            translated name as both `aria-label` and tooltip. */}
        <Tooltip content={t('explorer.newFile')}>
          <Button
            variant="ghost"
            size="sm"
            isIconOnly
            aria-label={t('explorer.newFile')}
            onPress={() => { setDialog({ kind: 'create', directory: false }); }}
          >
            <NewFileIcon aria-hidden="true" />
          </Button>
        </Tooltip>
        <Tooltip content={t('explorer.newFolder')}>
          <Button
            variant="ghost"
            size="sm"
            isIconOnly
            aria-label={t('explorer.newFolder')}
            onPress={() => { setDialog({ kind: 'create', directory: true }); }}
          >
            <NewFolderIcon aria-hidden="true" />
          </Button>
        </Tooltip>
      </div>
      <div className="lf-panel-toolbar lf-project-explorer__toolbar">
        <Input
          variant="bare"
          icon="search"
          label={t('explorer.filter')}
          placeholder={t('explorer.filter')}
          value={filter}
          onChange={setFilter}
        />
      </div>
      {/* The context menu's anchor is the whole tree rather than each row: `Tree` renders its own
          virtualised rows, so there is no per-row element here to attach a handler to. The row is
          identified from the event's target instead, which is also what makes a right-click on
          empty space below the last row correctly open nothing. */}
      <div
        className="lf-project-explorer__tree"
        onContextMenu={(event) => {
          const row = (event.target as HTMLElement).closest('[data-key]');
          const key = row?.getAttribute('data-key');
          const file = key === null || key === undefined ? undefined : filesById.get(key);
          if (!file) {
            return;
          }
          event.preventDefault();
          setContextMenu({ file, clientX: event.clientX, clientY: event.clientY });
        }}
      >
        <Tree
          aria-label={t('shell.sidebar.title')}
          items={nodes}
          selectionMode="single"
          selectedKeys={selectedKey === null ? [] : [selectedKey]}
          onSelectionChange={(keys) => {
            const [first] = [...(keys as Set<React.Key>)];
            setSelected(first === undefined ? null : String(first));
          }}
          dragAndDropHooks={dragAndDropHooks}
          onAction={(key) => { openFileNode(String(key)); }}
        />
      </div>

      <ContextMenu
        label={t('explorer.rowActions')}
        items={contextMenu ? rowActions(t, handlersFor(contextMenu.file)) : []}
        position={contextMenu ? { clientX: contextMenu.clientX, clientY: contextMenu.clientY } : null}
        onClose={() => { setContextMenu(null); }}
      />

      <PromptDialog
        isOpen={activeDialog.kind === 'create'}
        title={activeDialog.kind === 'create' && activeDialog.directory ? t('explorer.newFolder') : t('explorer.newFile')}
        label={t('explorer.pathLabel')}
        confirmLabel={t('explorer.create')}
        cancelLabel={t('explorer.cancel')}
        onCancel={() => { setDialog({ kind: 'none' }); }}
        onConfirm={(path) => {
          if (bridgeClient && activeDialog.kind === 'create') {
            createFile(bridgeClient, path, activeDialog.directory).catch((error: unknown) => {
              log.error('explorer', `could not create ${path}`, error);
            });
          }
          setDialog({ kind: 'none' });
        }}
      />

      {activeDialog.kind === 'move' ? (
        <PromptDialog
          isOpen
          title={t('explorer.move')}
          label={t('explorer.pathLabel')}
          initialValue={activeDialog.file.path}
          confirmLabel={t('explorer.move')}
          cancelLabel={t('explorer.cancel')}
          onCancel={() => { setDialog({ kind: 'none' }); }}
          onConfirm={(destination) => {
            // `moveProjectFile`, not `moveFile`: the move has to bring the open tab, the
            // diagnostics and the session's own paths with it, and doing that as one operation is
            // what makes the move complete.
            // `project` is non-null past this component's own early return above.
            if (bridgeClient && lspClient) {
              void moveProjectFile(
                { client: bridgeClient, lsp: lspClient, root: project.root },
                activeDialog.file.path,
                destination,
              );
            }
            setDialog({ kind: 'none' });
          }}
        />
      ) : null}

      {activeDialog.kind === 'rename' ? (
        <PromptDialog
          isOpen
          title={t('explorer.rename')}
          label={t('explorer.pathLabel')}
          initialValue={activeDialog.file.path}
          confirmLabel={t('explorer.rename')}
          cancelLabel={t('explorer.cancel')}
          onCancel={() => { setDialog({ kind: 'none' }); }}
          onConfirm={(newPath) => {
            if (bridgeClient && lspClient) {
              void moveProjectFile({ client: bridgeClient, lsp: lspClient, root: project.root }, activeDialog.file.path, newPath);
            }
            setDialog({ kind: 'none' });
          }}
        />
      ) : null}

      <ConfirmDialog
        isOpen={activeDialog.kind === 'delete'}
        title={t('explorer.deleteTitle')}
        message={activeDialog.kind === 'delete' ? t('explorer.deleteMessage', { file: activeDialog.file.path }) : ''}
        confirmLabel={t('explorer.delete')}
        cancelLabel={t('explorer.cancel')}
        onCancel={() => { setDialog({ kind: 'none' }); }}
        onConfirm={() => {
          if (bridgeClient && activeDialog.kind === 'delete') {
            deleteFile(bridgeClient, activeDialog.file.path).catch((error: unknown) => {
              log.error('explorer', `could not delete ${activeDialog.file.path}`, error);
            });
          }
          setDialog({ kind: 'none' });
        }}
      />
    </div>
  );
}
