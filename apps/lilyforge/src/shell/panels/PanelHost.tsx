// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import {
  DockviewReact,
  type DockviewReadyEvent,
  type DockviewApi,
  type IDockviewPanelProps,
} from 'dockview-react';
import 'dockview/dist/styles/dockview.css';
import './PanelHost.css';
import { SidebarPanel } from './SidebarPanel.js';
import { EditorAreaHeaderActions } from './EditorAreaHeaderActions.js';
import { EditorAreaPanel } from './EditorAreaPanel.js';
import { BottomPanel } from './BottomPanel.js';
import { ProblemsDockPanel } from './ProblemsDockPanel.js';
import { BuildManagerPanel } from '../../build/manager/BuildManagerPanel.js';
import { PreviewPanel } from '../../preview/PreviewPanel.js';
import { GrobInspectorPanel } from '../../grob-inspector/GrobInspectorPanel.js';
import { CollisionsPanel } from '../../debugger/collisions/CollisionsPanel.js';
import { SpacingPanel } from '../../debugger/spacing/SpacingPanel.js';
import { SchemeConsolePanel } from '../../debugger/scheme-console/SchemeConsolePanel.js';
import { ExplanationPanel } from '../../debugger/explanation/ExplanationPanel.js';
import { MetadataExplorerPanel } from '../../metadata-explorer/MetadataExplorerPanel.js';
import { SearchPanel } from '../../search/SearchPanel.js';
import { StructurePanel } from '../../navigation/StructurePanel.js';
import { ArtifactManagerPanel } from '../../artifacts/ArtifactManagerPanel.js';
import { CatalogPanel } from '../../catalog/CatalogPanel.js';
import { DocsPanel } from '../../docs/DocsPanel.js';
import { PlaybackPanel } from '../../playback/PlaybackPanel.js';
import { useLayoutStore } from '../../stores/layoutStore.js';
import { useProjectStore } from '../../stores/projectStore.js';
import type { BridgeClient } from '../../bridge/client.js';
import { LspClientProvider } from '../../editor/lsp/LspClientProvider.js';
import { useLspSession } from '../../editor/lsp/useLspSession.js';
import { log } from '../../log.js';
import { ErrorBoundary } from '../../design-system/primitives/ErrorBoundary.js';
import { NavRail } from '../../design-system/primitives/index.js';
import { getActiveDockviewApi, setActiveDockviewApi } from '../workbench/dockviewApiRegistry.js';
import { focusWorkbenchPanel } from '../workbench/actions.js';
import {
  applyDefaultPanelLayout,
  applyEditorAreaConstraints,
  applyPanelTitles,
} from '../workbench/layout.js';
import {
  WORKBENCH_GROUPS,
  WORKBENCH_PANELS,
  workbenchGroupTitle,
  workbenchPanelTitle,
} from '../workbench/registry.js';

// "An error boundary at ... each major panel region" — one per dockable region, so a
// failure inside a single panel's own content never takes the rest of the shell down with it.
function withBoundary(
  area: string,
  PanelComponent: (props: IDockviewPanelProps) => React.JSX.Element,
): (props: IDockviewPanelProps) => React.JSX.Element {
  return function Bounded(props: IDockviewPanelProps) {
    return (
      <ErrorBoundary area={area}>
        <PanelComponent {...props} />
      </ErrorBoundary>
    );
  };
}

const PANEL_COMPONENTS = {
  sidebar: withBoundary('sidebar', SidebarPanel),
  editorArea: withBoundary('editor-area', EditorAreaPanel),
  bottomPanel: withBoundary('bottom-panel', BottomPanel),
  problems: withBoundary('problems', ProblemsDockPanel),
  buildManager: withBoundary('build-manager', BuildManagerPanel),
  // The score preview the shell left this dock slot empty for.
  // Named `previewArea`, not `preview` — `BuildManagerPanel.tsx`'s own `PROFILE_OPTIONS` already
  // uses the bare id `'preview'` for the `preview` *build profile* option, an unrelated concept
  // this panel id must not collide with even though dockview and that array live in different
  // namespaces (dockview panel ids vs. a `<Select>`'s option ids) — kept visibly distinct anyway.
  previewArea: withBoundary('preview-area', PreviewPanel),
  // The Grob Inspector — tabbed alongside the Build Manager
  // (both live in `bottomPanel`'s dock group) rather than a new top-level region, since it is, like
  // the Build Manager, a build-outcome-driven diagnostic view.
  grobInspector: withBoundary('grob-inspector', GrobInspectorPanel),
  // The typographic debugger's own findings panels — tabbed
  // alongside the Grob Inspector/Build Manager for the same "build-outcome-driven diagnostic
  // view" reasoning that group already exists for.
  collisions: withBoundary('collisions', CollisionsPanel),
  spacing: withBoundary('spacing', SpacingPanel),
  schemeConsole: withBoundary('scheme-console', SchemeConsolePanel),
  explanation: withBoundary('explanation', ExplanationPanel),
  metadataExplorer: withBoundary('metadata-explorer', MetadataExplorerPanel),
  search: withBoundary('search', SearchPanel),
  // The outline and the include tree.
  structure: withBoundary('structure', StructurePanel),
  // The Artifact Manager.
  artifacts: withBoundary('artifacts', ArtifactManagerPanel),
  // The builtin catalogue browser.
  catalog: withBoundary('catalog', CatalogPanel),
  // The manuals.
  documentation: withBoundary('documentation', DocsPanel),
  // The proofreading transport.
  playback: withBoundary('playback', PlaybackPanel),
};

// The one place `PANEL_COMPONENTS`' key set is asserted to match
// `shell/workbench/registry.ts::WORKBENCH_PANELS` exactly — thrown at module load (a
// development-time contract, not a runtime user-facing error) rather than only in a test, so a
// panel added to one and not the other fails immediately, not only when someone happens to run
// the test suite.
if (
  import.meta.env.DEV &&
  (Object.keys(PANEL_COMPONENTS).length !== WORKBENCH_PANELS.length ||
    !WORKBENCH_PANELS.every((panel) => panel.id in PANEL_COMPONENTS))
) {
  throw new Error(
    'shell/panels/PanelHost.tsx PANEL_COMPONENTS and shell/workbench/registry.ts WORKBENCH_PANELS have drifted apart',
  );
}

/** How long to wait, after the user stops dragging or resizing, before persisting the layout —
 * `lilyproject::session::SAVE_DEBOUNCE`'s own budget (500ms), matched here so the two halves of
 * the same "how often may this be written" decision agree, even though `lilyproject` never sees
 * this file's shape (the shell's *Data models*). */
const SAVE_DEBOUNCE_MS = 500;

export interface PanelHostProps {
  bridgeClient: BridgeClient | undefined;
}

/** The dockable shell: sidebar, bottom panel and editor area, each a region
 * panels mount into by name. The shell docks, resizes and persists; it never restructures itself for
 * one panel. */
export function PanelHost({ bridgeClient }: PanelHostProps): React.JSX.Element {
  const { t, i18n } = useTranslation();
  const layoutState = useLayoutStore((store) => store.state);
  const setPanels = useLayoutStore((store) => store.setPanels);
  const markPanelsCorrupt = useLayoutStore((store) => store.markPanelsCorrupt);
  const saveTimeout = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const projectRoot = useProjectStore((store) => store.project?.root);
  // One `ls` session for the application's one open workspace, owned here so both
  // `EditorAreaPanel` and `SidebarPanel` can reach it (`LspClientProvider` below) without either
  // one owning the other's lifecycle.
  const lspClient = useLspSession(bridgeClient, projectRoot);
  // `NavRail`'s own active-item highlight — presentation only, never read by anything that
  // decides layout or focus behaviour.
  const [activePanelId, setActivePanelId] = useState<string | undefined>(undefined);

  // The one live `DockviewApi` reference `shell/workbench/actions.ts`/`presets.ts`
  // need to focus or rearrange panels from outside React (a `Command.run()`, `NavRail`'s own
  // handlers already go through `focusWorkbenchPanel`, not this directly). Cleared on unmount so
  // a stale reference is never used after this panel host itself is gone.
  useEffect(() => {
    return () => {
      setActiveDockviewApi(undefined);
    };
  }, []);

  // A live locale switch re-renders this component but never touches Dockview's own tab titles —
  // they are strings `addPanel` was handed once. Re-apply them whenever the language changes.
  useEffect(() => {
    const api = getActiveDockviewApi();
    if (api) {
      applyPanelTitles(api, t);
    }
  }, [t, i18n.language]);

  const onReady = useCallback(
    (event: DockviewReadyEvent) => {
      setActiveDockviewApi(event.api);
      const persisted = layoutState.panels;
      let restored = false;
      if (persisted && typeof persisted === 'object') {
        try {
          event.api.fromJSON(persisted as Parameters<DockviewApi['fromJSON']>[0]);
          restored = true;
        } catch (error) {
          // A corrupt or unreadable layout degrades to the documented default, logged
          // rather than failing the shell to launch.
          log.warn('layout', 'could not restore the panel layout; using the default', error);
          markPanelsCorrupt();
        }
      }
      if (!restored) {
        applyDefaultPanelLayout(event.api, t);
      } else {
        // A persisted layout carries each tab's title as it was saved — in whatever locale was
        // active then, or (from an older build) the project-less editor-area placeholder. Every
        // panel's title is generic and static, so re-read them all from the current locale.
        applyPanelTitles(event.api, t);
        // A layout persisted from a narrower window (or before this minimum existed) can
        // restore the editor at a sliver of a width — dockview does not persist constraints,
        // only sizes, so this has to be reapplied on every restore, not just at first-ever
        // creation (`defaultLayout` above).
        applyEditorAreaConstraints(event.api);
      }

      event.api.onDidLayoutChange(() => {
        if (saveTimeout.current) {
          clearTimeout(saveTimeout.current);
        }
        saveTimeout.current = setTimeout(() => {
          setPanels(event.api.toJSON(), bridgeClient);
        }, SAVE_DEBOUNCE_MS);
      });

      event.api.onDidActivePanelChange((change) => {
        setActivePanelId(change.panel?.id);
      });
    },
    [layoutState.panels, setPanels, bridgeClient, markPanelsCorrupt, t],
  );

  return (
    <div className="lf-panel-host">
      {/* The one persistent, compact discovery/focus mechanism, reading the same
          `WORKBENCH_PANELS` table `defaultLayout` above and `registerWorkbenchCommands.ts` both
          read — never a second hand-written panel list. */}
      <NavRail
        ariaLabel={t('shell.navRail.label')}
        groups={WORKBENCH_GROUPS.map((group) => ({ id: group.id, label: workbenchGroupTitle(t, group.id) }))}
        items={WORKBENCH_PANELS.map((panel) => ({
          id: panel.id,
          label: workbenchPanelTitle(t, panel.id),
          icon: panel.icon,
          group: panel.group,
          isActive: panel.id === activePanelId,
          onSelect: () => { focusWorkbenchPanel(panel.id); },
        }))}
      />
      {/* The bridge client itself is provided once, above this whole shell (`Shell.tsx`) — every
          dialog mounted as this component's sibling needs it too, not just the dockview panels
          below. */}
      <LspClientProvider client={lspClient}>
        <DockviewReact
          className="lf-dockview-theme"
          components={PANEL_COMPONENTS}
          onReady={onReady}
          // dockview renders this for every group; it draws nothing unless the group is showing
          // the editor area (`EditorAreaHeaderActions.tsx`). Using the dock's own trailing-actions
          // slot is what let the editor's split controls stop occupying a toolbar band of their
          // own above every open document.
          rightHeaderActionsComponent={EditorAreaHeaderActions}
        />
      </LspClientProvider>
    </div>
  );
}
