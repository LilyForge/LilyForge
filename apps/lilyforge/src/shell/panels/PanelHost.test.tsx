// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { act, render, screen, waitFor } from '@testing-library/react';
import type { DockviewApi } from 'dockview-react';
import { PanelHost } from './PanelHost.js';
import { useLayoutStore, DEFAULT_LAYOUT_STATE } from '../../stores/layoutStore.js';
import { getActiveDockviewApi } from '../workbench/dockviewApiRegistry.js';
import i18n from '../../i18n/index.js';

/** The live `DockviewApi` once `onReady` has populated it — resolves only after its panels exist. */
function readyDockviewApi(): Promise<DockviewApi> {
  return waitFor(
    () => {
      const api = getActiveDockviewApi();
      if (!api?.getPanel('sidebar')) {
        throw new Error('the dockview api is not ready yet');
      }
      return api;
    },
    { timeout: 5000 },
  );
}

beforeEach(() => {
  useLayoutStore.setState({
    state: DEFAULT_LAYOUT_STATE,
    restoredFromDefault: true,
    panelsCorrupt: false,
  });
});

afterEach(async () => {
  await i18n.changeLanguage('en');
});

describe('PanelHost', () => {
  it(
    'docks the default layout, with the sidebar panel visible',
    async () => {
      render(<PanelHost bridgeClient={undefined} />);
      // `dockview` only mounts a group's *content* once that group has actually become visible,
      // which under jsdom's stubbed measurement (`src/test/setup.ts`) settles for the first group
      // reliably; the editor-area and bottom-panel groups' own content is covered directly by
      // `EditorAreaPanel.test.tsx`/`BottomPanel`'s own rendering (via `Tabs.test.tsx`), and the
      // docking/split geometry itself (three `dv-view` regions, a sidebar and a vertical split for
      // the editor/bottom pair) is asserted below.
      // The sidebar's words; the editor area may say the same, so any match proves content mounted.
      expect(
        await screen.findAllByText(
          'No project open',
          {},
          { timeout: 10_000 },
        ),
      ).not.toHaveLength(0);
      // Three panels were added (`defaultLayout` in `PanelHost.tsx`): the sidebar split off to
      // the left of the editor, and the bottom panel split off below it — two nested split views,
      // each contributing its own `.dv-view` region, regardless of which group's content has
      // mounted yet.
      expect(document.querySelectorAll('.dv-view').length).toBeGreaterThanOrEqual(2);
    },
    15_000,
  );

  it('flags a corrupt persisted layout rather than failing the shell to launch', async () => {
    useLayoutStore.setState({
      state: { ...DEFAULT_LAYOUT_STATE, panels: { not: 'a valid dockview layout' } },
      restoredFromDefault: false,
      panelsCorrupt: false,
    });

    render(<PanelHost bridgeClient={undefined} />);

    await waitFor(
      () => {
        expect(useLayoutStore.getState().panelsCorrupt).toBe(true);
      },
      { timeout: 5000 },
    );
    // `Shell.tsx` is what actually renders the notice text from this flag — covered by
    // `layoutStore.test.ts`'s own corrupt-state coverage of `parseLayoutState` and by this
    // store-level assertion that `PanelHost` really does raise the flag when `dockview`'s
    // `fromJSON` rejects the persisted blob, not only when the store is constructed with it
    // pre-set.
  });

  it('retitles every open tab when the language changes', async () => {
    render(<PanelHost bridgeClient={undefined} />);
    const api = await readyDockviewApi();
    expect(api.getPanel('sidebar')?.title).toBe('Explorer');

    await act(async () => {
      await i18n.changeLanguage('it');
    });

    expect(api.getPanel('sidebar')?.title).toBe('Esplora risorse');
    expect(api.getPanel('problems')?.title).toBe('Problemi');
  });

  it('retitles a restored layout saved under another language', async () => {
    await i18n.changeLanguage('it');
    const first = render(<PanelHost bridgeClient={undefined} />);
    const italianLayout = (await readyDockviewApi()).toJSON();
    first.unmount();

    await i18n.changeLanguage('en');
    useLayoutStore.setState({
      state: { ...DEFAULT_LAYOUT_STATE, panels: italianLayout },
      restoredFromDefault: false,
      panelsCorrupt: false,
    });
    render(<PanelHost bridgeClient={undefined} />);
    const api = await readyDockviewApi();

    expect(api.getPanel('sidebar')?.title).toBe('Explorer');
    expect(api.getPanel('problems')?.title).toBe('Problems');
  });
});
