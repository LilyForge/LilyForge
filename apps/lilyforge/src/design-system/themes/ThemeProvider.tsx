// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, type ReactNode } from 'react';
import { useLayoutStore } from '../../stores/layoutStore.js';
import { applyTheme } from './applyTheme.js';

/**
 * Applies the persisted theme to the document root: `data-theme`, which is what every rule in
 * `../themes/*.css` selects on, and an installed theme's colours over it (`./applyTheme.ts`). A
 * `useEffect` rather than an inline style: the theme is shared, document-level state (every
 * primitive reads the same custom properties), not a value scoped to this component's own subtree.
 */
export function ThemeProvider({ children }: { children: ReactNode }): React.JSX.Element {
  const theme = useLayoutStore((store) => store.state.theme);
  const installed = useLayoutStore((store) => store.state.installedTheme);

  useEffect(() => {
    applyTheme(theme, installed);
  }, [theme, installed]);

  return <>{children}</>;
}
