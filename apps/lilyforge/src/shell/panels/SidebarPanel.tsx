// SPDX-License-Identifier: GPL-3.0-or-later

import type { IDockviewPanelProps } from 'dockview-react';
import { ProjectExplorer } from '../../explorer/tree/ProjectExplorer.js';

/** The sidebar's Project Explorer slot. */
export function SidebarPanel(_props: IDockviewPanelProps): React.JSX.Element {
  return <ProjectExplorer />;
}
