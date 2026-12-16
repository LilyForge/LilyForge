// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { createBridgeClient, type Bridge } from './bridge/client.js';
import {
  finishShutdown,
  onNativeCloseRequested,
} from './bridge/windowLifecycle.js';
import { ThemeProvider } from './design-system/themes/ThemeProvider.js';
import { ErrorBoundary } from './design-system/primitives/ErrorBoundary.js';
import { Shell } from './shell/Shell.js';
import { useProjectStore } from './stores/projectStore.js';
import { useToolchainStore } from './stores/toolchainStore.js';
import { useTargetStore, watchTargetsForFileChanges } from './stores/targetStore.js';
import { useSettingsStore } from './stores/settingsStore.js';
import { useLayoutStore } from './stores/layoutStore.js';
import { markPerformance } from './performance.js';
import { flushRecovery } from './recovery/recoveryCoordinator.js';
import { useNotificationsStore } from './stores/notificationsStore.js';
import { applyAppearanceSettings } from './settings/appearance.js';
import { usePlatformStore } from './stores/platformStore.js';

/**
 * How long the native close handler waits for recovery flush, session save and the clean marker
 * together before closing anyway (`docs/PERFORMANCE.md`'s crash recovery budget: "orderly shutdown
 * persistence < 2 s, with explicit fallback if exceeded"). Recovery entries are already durably
 * journalled continuously, well before shutdown (a 500 ms debounce per buffer,
 * `recoveryCoordinator.ts`), so a timeout here can only cost the last, still-debouncing edit and
 * the final clean marker — never the protected history a user would actually lose sleep over.
 * Hanging indefinitely instead, as this used to, is strictly worse: it turns one slow bridge call
 * into an unclosable window.
 */
const SHUTDOWN_FLUSH_BOUND_MS = 2000;

/**
 * The application root: the error boundary and theme provider the design require, and the one
 * place a {@link Bridge} is created for the process's lifetime ("domain-crate
 * initialisation happens once" — the frontend's own analogue is "the bridge connection is opened
 * once").
 */
export function App(): React.JSX.Element {
  const { t } = useTranslation();
  const [bridge, setBridge] = useState<Bridge | undefined>(undefined);
  const [recoveryReady, setRecoveryReady] = useState(false);
  const created = useRef(false);

  useEffect(() => {
    document.title = t('app.title');
  }, [t]);
  const restoreSession = useProjectStore((store) => store.restoreSession);
  const loadToolchain = useToolchainStore((store) => store.load);
  const loadTargets = useTargetStore((store) => store.load);
  const loadSettings = useSettingsStore((store) => store.load);
  const hydrateLayout = useLayoutStore((store) => store.hydrate);

  useEffect(() => {
    if (created.current) {
      return;
    }
    created.current = true;
    const created_ = createBridgeClient();
    setBridge(created_);
    markPerformance('bridge-created');
    return () => {
      created_.teardown();
    };
  }, []);

  useEffect(() => {
    if (!bridge) {
      return;
    }
    // Recovery state is scanned before automatic session restoration can open stale models. The
    // Recovery Centre performs its own typed fetch for rendering; this first request is the
    // ordering barrier required by the durable startup lifecycle.
    const recovery = bridge.client.request('recovery/status', undefined);
    const session = recovery
      .then(() => restoreSession(bridge.client))
      .then(() => {
        hydrateLayout(useProjectStore.getState().layout);
        // The build targets of whatever project the session restored. Loaded here rather than
        // from the Build Manager's own mount because three surfaces need them before that panel
        // is ever opened: the status bar names the active target, the preview scopes itself to
        // it, and the Artifact Manager filters by it.
        return loadTargets(bridge.client);
      });
    void session.then(
      () => { setRecoveryReady(true); },
      () => { setRecoveryReady(true); },
    );
    const toolchain = loadToolchain(bridge.client);
    // Which native actions this build can perform. Asked once, before any control that depends on
    // one has a chance to render: an action that is not granted must never appear and then vanish
    //.
    void usePlatformStore.getState().load(bridge.client);
    // The resolved settings are authoritative for theme and locale; the session layout and
    // `localStorage` are the caches that make the first paint correct before this answers. See
    // `settings/appearance.ts`.
    const settings = loadSettings(bridge.client).then(() => {
      applyAppearanceSettings(bridge.client);
    });
    void Promise.allSettled([session, toolchain, settings]).then(() => {
      markPerformance('workbench-interactive');
    });
  }, [bridge, restoreSession, loadToolchain, loadTargets, loadSettings, hydrateLayout]);

  // A score that appears after the project was opened must become a build target too.
  useEffect(() => {
    if (!bridge) {
      return;
    }
    return watchTargetsForFileChanges(bridge.client);
  }, [bridge]);

  useEffect(() => {
    if (!bridge) {
      return;
    }
    let unlisten: (() => void) | undefined;
    let disposed = false;
    let allowClose = false;
    let closing = false;
    void onNativeCloseRequested(async (event) => {
      if (allowClose) {
        return;
      }
      event.preventDefault();
      if (closing) {
        return;
      }
      closing = true;
      const flush = (async () => {
        await flushRecovery(bridge.client);
        await bridge.client.request('project/save-session', {
          layout: useLayoutStore.getState().state,
        });
        await bridge.client.request('recovery/mark-clean-shutdown', undefined);
      })();
      const timedOut = Symbol('shutdown-flush-timed-out');
      const bound = new Promise<typeof timedOut>((resolve) => {
        setTimeout(() => { resolve(timedOut); }, SHUTDOWN_FLUSH_BOUND_MS);
      });
      try {
        const outcome = await Promise.race([flush.then(() => undefined), bound]);
        if (outcome === timedOut) {
          // The running marker stays unclean, exactly as an actual crash would leave it: Recovery
          // Centre opens on the next launch and nothing here claims a flush that did not finish.
          useNotificationsStore.getState().push({
            level: 'warning',
            title: t('recovery.shutdownTimedOutTitle'),
            message: t('recovery.shutdownTimedOutMessage'),
          });
        }
        allowClose = true;
        try {
          await finishShutdown();
        } catch {
          // Everything that actually matters — the flush above, and marking this shutdown clean
          // — already succeeded by this point. Rust forces a real process exit the instant the
          // native window is destroyed (`main.rs`'s `on_window_event`), which can beat this
          // command's own IPC response back to the webview; that race rejects the promise without
          // meaning the destroy failed. Reporting it as a shutdown failure here would be wrong,
          // not just noisy: the window closes either way.
        }
      } catch (error: unknown) {
        closing = false;
        useNotificationsStore.getState().push({
          level: 'error',
          title: t('recovery.shutdownFailedTitle'),
          message: t('recovery.shutdownFailedMessage'),
          detail: String(error),
        });
      }
    }).then((dispose) => {
      if (disposed) {
        dispose();
      } else {
        unlisten = dispose;
      }
    }).catch(() => {
      // If the native listener cannot be installed, the running marker remains unclean. That is
      // safer than claiming a clean exit without a final recovery flush.
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [bridge, t]);

  return (
    <ErrorBoundary area="app-root">
      <ThemeProvider>
        <Shell bridgeClient={bridge?.client} recoveryReady={recoveryReady} />
      </ThemeProvider>
    </ErrorBoundary>
  );
}
