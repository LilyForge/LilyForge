// SPDX-License-Identifier: GPL-3.0-or-later

import type { IDockviewPanelProps } from 'dockview-react';
import { ProblemsPanel } from '../../build/problems/ProblemsPanel.js';

/** The bottom dock's Problems slot — a sibling of the
 * build log, not a tab inside it. See `BottomPanel.tsx` for why they were separated. */
export function ProblemsDockPanel(_props: IDockviewPanelProps): React.JSX.Element {
  return <ProblemsPanel />;
}
