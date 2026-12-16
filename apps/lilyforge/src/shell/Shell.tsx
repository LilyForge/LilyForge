// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect } from 'react';
import { useTranslation } from 'react-i18next';
import { useSyncBuildDiagnosticsToMonaco } from '../build/problems/buildMarkers.js';
import { PanelHost } from './panels/PanelHost.js';
import { StatusBar } from './status-bar/StatusBar.js';
import { useLayoutStore } from '../stores/layoutStore.js';
import { useBuildStore } from '../stores/buildStore.js';
import { useRegisterDefaultCommands } from '../commands/registerDefaultCommands.js';
import { useRegisterProjectCommands } from '../commands/registerProjectCommands.js';
import { useRegisterEditorCommands } from '../commands/registerEditorCommands.js';
import { useRegisterFileCommands } from '../commands/registerFileCommands.js';
import { useRegisterToolchainCommands } from '../commands/registerToolchainCommands.js';
import { useRegisterNavigationCommands } from '../commands/registerNavigationCommands.js';
import { useRegisterSnippetCommands } from '../commands/registerSnippetCommands.js';
import { useRegisterThemeCommands } from '../commands/registerThemeCommands.js';
import { useRegisterTransformCommands } from '../commands/registerTransformCommands.js';
import { useRegisterPlaybackCommands } from '../commands/registerPlaybackCommands.js';
import { useRegisterUpdateCommands } from '../commands/registerUpdateCommands.js';
import { useRegisterDiagnosticsCommands } from '../commands/registerDiagnosticsCommands.js';
import { DiagnosticsDialog } from '../diagnostics/DiagnosticsDialog.js';
import { UpdateDialog } from '../updates/UpdateDialog.js';
import { PlaybackFollowingHost } from '../playback/usePlaybackFollowing.js';
import { usePlaybackStore } from '../playback/playbackStore.js';
import { useRegisterWorkbenchCommands } from './workbench/registerWorkbenchCommands.js';
import { useNativeMenuBridge } from '../commands/nativeMenuBridge.js';
import { useGlobalKeybindings } from '../commands/keybindings/useGlobalKeybindings.js';
import { CommandPalette } from '../commands/palette/CommandPalette.js';
import { QuickOpenDialog } from '../navigation/QuickOpenDialog.js';
import { SettingsDialog } from '../settings/SettingsDialog.js';
import { ToolchainManagerDialog } from '../toolchain/ToolchainManagerDialog.js';
import { ManifestEditorDialog } from '../manifest/ManifestEditorDialog.js';
import { OnboardingDialog } from '../onboarding/OnboardingDialog.js';
import { NotificationsHost } from '../notifications/NotificationsHost.js';
import { ProjectSwitchDialog } from '../project/ProjectSwitchDialog.js';
import { OpenRecentDialog } from '../project/OpenRecentDialog.js';
import { TrustConfirmationDialog } from '../trust/TrustConfirmationDialog.js';
import { NewProjectWizardDialog } from '../new-project-wizard/NewProjectWizardDialog.js';
import { BridgeClientProvider } from '../bridge/BridgeClientProvider.js';
import type { BridgeClient } from '../bridge/client.js';
import './Shell.css';
import { RecoveryCenter } from '../recovery/RecoveryCenter.js';
import { SnippetManagerDialog } from '../snippets/SnippetManagerDialog.js';
import { QuickInsertDialog } from '../snippets/QuickInsertDialog.js';
import { TransformDialog } from '../transform/TransformDialog.js';
import { useSnippetStore } from '../stores/snippetStore.js';
import { useProjectStore } from '../stores/projectStore.js';

export interface ShellProps {
  bridgeClient: BridgeClient | undefined;
  recoveryReady?: boolean;
}

/** The application shell: the dockable panel host and the status bar, plus the
 * one-time notice the design requires when a persisted layout could not be restored. Also where
 * the build panels' cross-cutting pieces mount exactly once, regardless of
 * which dockview panel is currently visible: the command registry, the global keybinding
 * listener, the Command Palette overlay, the Settings dialog, the toast stack, and
 * the shared `TrustConfirmationDialog` every trust-gated bridge method reuses. */
export function Shell({ bridgeClient, recoveryReady = true }: ShellProps): React.JSX.Element {
  const { t } = useTranslation();
  const panelsCorrupt = useLayoutStore((store) => store.panelsCorrupt);
  const initBuildStore = useBuildStore((store) => store.init);
  const projectRoot = useProjectStore((store) => store.project?.root);

  useRegisterDefaultCommands();
  useRegisterProjectCommands();
  useRegisterEditorCommands();
  useRegisterFileCommands();
  useRegisterToolchainCommands();
  useRegisterNavigationCommands();
  useRegisterSnippetCommands();
  useRegisterThemeCommands();
  useRegisterTransformCommands();
  useRegisterPlaybackCommands(bridgeClient);
  useRegisterUpdateCommands();
  useRegisterDiagnosticsCommands();
  useRegisterWorkbenchCommands();
  useNativeMenuBridge();
  // Mounted here, not in the Problems panel: a dock panel only renders while its tab is the active
  // one, and the editor's markers must track the latest build whether or not anybody is looking at
  // the Problems list. It lived in `BottomPanel` for this reason while Problems was a tab inside
  // it; now that Problems is a dock panel of its own, this is the nearest always-mounted home.
  useSyncBuildDiagnosticsToMonaco();
  useGlobalKeybindings();

  useEffect(() => {
    if (bridgeClient) {
      initBuildStore(bridgeClient);
      usePlaybackStore.getState().init(bridgeClient);
    }
  }, [bridgeClient, initBuildStore]);

  useEffect(() => {
    if (bridgeClient) {
      void useSnippetStore.getState().load(bridgeClient).catch(() => undefined);
    }
  }, [bridgeClient, projectRoot]);

  return (
    // Every child here — not just `PanelHost`'s dockview panels — reads the bridge client
    // through `useBridgeClient()` (`SettingsDialog`, `NewProjectWizardDialog`,
    // `ProjectSwitchDialog`, `OpenRecentDialog`). They previously sat as `PanelHost`'s siblings
    // while only `PanelHost` provided the context, so each of those dialogs saw `undefined`
    // forever regardless of actual connection state (a stuck "Loading settings…", a permanently
    // disabled New Project "Create" button). One provider here, above all of them, fixes that.
    <BridgeClientProvider client={bridgeClient}>
      <div className="lf-shell" data-recovery-ready={recoveryReady}>
        {panelsCorrupt ? (
          <div className="lf-shell__notice" role="status">
            {t('shell.layout.restoredDefault')}
          </div>
        ) : null}
        <PanelHost bridgeClient={bridgeClient} />
        <StatusBar bridgeClient={bridgeClient} />
        <CommandPalette />
        {/* Quick Open, Go to Symbol in Workspace and Recent Locations. Mounted here
            for the same reason the palette is — it must be reachable whatever panel is showing,
            and its own three commands open it from outside any component. */}
        <QuickOpenDialog />
        <SettingsDialog />
        {/* Mounted once, opened imperatively from five different routes:
            Settings, the status bar, the Build Manager, an empty state, and onboarding. One
            mount is what makes them the same dialog rather than five similar ones. */}
        <ToolchainManagerDialog />
        {/* The structured `lilyforge.toml` editor. A dialog rather than a dock panel —
            editing the manifest is occasional project administration, like Settings and the
            Toolchain Manager, not a view kept open beside the score. */}
        <ManifestEditorDialog />
        {/* The first-run route. Mounted always, opened unasked only for someone with
            neither a LilyPond nor a project, and only once. */}
        <OnboardingDialog />
        <NotificationsHost />
        <ProjectSwitchDialog />
        <OpenRecentDialog />
        <TrustConfirmationDialog />
        <NewProjectWizardDialog />
        <SnippetManagerDialog />
        <QuickInsertDialog />
        <TransformDialog />
        <UpdateDialog />
        <DiagnosticsDialog />
        {/* Score following draws in the editor and the preview whether or not the
            Playback panel is the visible tab. */}
        <PlaybackFollowingHost />
        <RecoveryCenter client={bridgeClient} ready={recoveryReady} />
      </div>
    </BridgeClientProvider>
  );
}
