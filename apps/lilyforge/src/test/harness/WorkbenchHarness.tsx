// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The dev-only entry point Playwright
 * screenshots — reuses `Shell.tsx`/`ThemeProvider` completely unmodified (per the "these
 * fixtures are test-only presentation inputs" rule: this file supplies *inputs*, never a second
 * rendering path). Never imported by `app.tsx`/`main.tsx`; only `harness.html` (excluded from
 * `vite build`'s default `index.html`-only entry) loads it.
 */

import { useEffect, useMemo, useState } from 'react';
import { ThemeProvider } from '../../design-system/themes/ThemeProvider.js';
import { Shell } from '../../shell/Shell.js';
import { createMockBridgeClient } from '../mockBridgeClient.js';
import { useLayoutStore, DEFAULT_LAYOUT_STATE, type Theme } from '../../stores/layoutStore.js';
import i18next from '../../i18n/index.js';
import { SCENARIOS, type ScenarioId } from './scenarios.js';
import { getActiveDockviewApi } from '../../shell/workbench/dockviewApiRegistry.js';

/** `shell/workbench/presets.ts` actions need a live `DockviewApi`
 * (`shell/panels/PanelHost.tsx`'s own `onReady`, which fires asynchronously after `Shell` mounts,
 * not necessarily in the same tick this component's own effects run) — polls briefly rather than
 * assuming any particular mount ordering between the two. */
async function waitForDockviewApi(timeoutMs = 5000): Promise<void> {
  const start = Date.now();
  while (!getActiveDockviewApi()) {
    if (Date.now() - start > timeoutMs) {
      throw new Error('harness: DockviewApi did not become ready in time');
    }
    await new Promise((resolve) => { setTimeout(resolve, 20); });
  }
}

function isScenarioId(value: string | null): value is ScenarioId {
  return value !== null && value in SCENARIOS;
}

function isTheme(value: string | null): value is Theme {
  return value === 'light' || value === 'dark' || value === 'high-contrast';
}

export function WorkbenchHarness(): React.JSX.Element {
  const params = useMemo(() => new URLSearchParams(window.location.search), []);
  const scenarioId = isScenarioId(params.get('scenario')) ? params.get('scenario') : 'authoring';
  const theme = isTheme(params.get('theme')) ? params.get('theme') : 'light';
  const locale = params.get('locale') === 'it' ? 'it' : 'en';
  const scenario = SCENARIOS[scenarioId as ScenarioId];

  const [ready, setReady] = useState(false);

  useEffect(() => {
    useLayoutStore.setState({
      state: { ...DEFAULT_LAYOUT_STATE, theme: theme as Theme, locale },
      restoredFromDefault: true,
      panelsCorrupt: false,
    });
    void i18next.changeLanguage(locale).then(() => {
      setReady(true);
    });
    // Deliberately re-run only if the scenario identity changes — `theme`/`locale` are read
    // fresh from `params` above every render, not worth re-triggering this setup effect for.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [scenario.id]);

  const client = useMemo(() => createMockBridgeClient(scenario.handlers), [scenario]);

  // `true` once this scenario's own `afterMount` (if any) has actually run — a scenario with
  // none needs no async wait at all, so only the async path below ever calls `setState` from
  // inside an effect.
  const [afterMountDone, setAfterMountDone] = useState(false);

  useEffect(() => {
    if (!ready || !scenario.afterMount) {
      return;
    }
    let cancelled = false;
    void waitForDockviewApi()
      .then(() => scenario.afterMount?.(client))
      .then(() => {
        if (!cancelled) {
          setAfterMountDone(true);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [ready, scenario, client]);

  if (!ready) {
    return <></>;
  }

  const scenarioReady = !scenario.afterMount || afterMountDone;

  return (
    <ThemeProvider>
      <Shell bridgeClient={client} />
      {/* A stable, Playwright-visible marker: only present once the harness has finished its own
          setup (theme applied, locale switched, scenario's bridge responses wired, and — for a
          scenario with one — its `afterMount` action has actually run) —
          `tests/visual/*.spec.ts` waits on this rather than a fixed timeout before screenshotting. */}
      {scenarioReady && <div data-testid="harness-ready" style={{ display: 'none' }} />}
    </ThemeProvider>
  );
}
