// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Makes the one {@link BridgeClient} `app.tsx` creates reachable from `dockview`'s own panel
 * components (`EditorAreaPanel`, `SidebarPanel`), which `PanelHost.tsx` cannot pass props into
 * directly — `dockview` renders `PANEL_COMPONENTS[component]` itself, and its `params` mechanism
 * is not a good fit for a value that starts `undefined` and becomes defined once the bridge
 * connects (the shell's own `bridgeClient` prop threading stops at `Shell`, which is exactly where
 * this context starts, wrapping everything `Shell` renders — not only `PanelHost`'s dockview
 * panels, but every dialog mounted alongside it that also calls {@link useBridgeClient}
 * (`SettingsDialog`, `NewProjectWizardDialog`, `ProjectSwitchDialog`, `OpenRecentDialog`). Every
 * other component keeps receiving `bridgeClient` as an explicit prop; this is additive.
 */

import { createContext, useContext } from 'react';
import type { BridgeClient } from './client.js';

export const BridgeClientContext = createContext<BridgeClient | undefined>(undefined);

/** The current {@link BridgeClient}, or `undefined` before the bridge has connected — every
 * caller already has to handle that state, matching `useProjectStore`/`useToolchainStore`'s own
 * `client: BridgeClient | undefined` convention. */
export function useBridgeClient(): BridgeClient | undefined {
  return useContext(BridgeClientContext);
}
