// SPDX-License-Identifier: GPL-3.0-or-later

import type { IDockviewPanelProps } from 'dockview-react';
import { OutputPanel } from '../../build/output/OutputPanel.js';

/**
 * The bottom dock's build-log slot.
 *
 * This used to host Output *and* Problems in the design system's `Tabs`, inside a dock panel itself
 * titled "Output" — so the panel's own tab and its first inner tab carried the same name, and a
 * reader met three stacked bands of chrome (dock tab strip, inner tab strip, filter toolbar) before
 * the first line of a build log. Problems is now a sibling dock panel (`ProblemsDockPanel.tsx`),
 * which is what it always was conceptually: a peer of the log, not a mode of it.
 */
export function BottomPanel(_props: IDockviewPanelProps): React.JSX.Element {
  return <OutputPanel />;
}
