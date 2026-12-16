// SPDX-License-Identifier: GPL-3.0-or-later

import { EditorGroup } from './EditorGroup.js';
import { useTabsStore } from './tabsStore.js';
import './SplitPane.css';

export interface SplitPaneProps {
  formatOnType: boolean;
}

/** The "at minimum a horizontal/vertical two-pane split": every open `EditorGroupState` laid
 * out side by side (or stacked), each its own independent `EditorGroup`. `splitActiveGroup`
 * starts a second pane sharing the active tab's document; `closeGroup` collapses back down. */
export function SplitPane({ formatOnType }: SplitPaneProps): React.JSX.Element {
  const groups = useTabsStore((store) => store.groups);
  // The controls that change this live in the dock tab strip above
  // (`shell/panels/EditorAreaHeaderActions.tsx`), not in a toolbar of this component's own — see
  // that file for why. This component now renders nothing but the groups themselves.
  const direction = useTabsStore((store) => store.splitDirection);

  return (
    <div className="lf-split-pane">
      <div className={`lf-split-pane__groups lf-split-pane__groups--${direction}`}>
        {groups.map((group) => (
          <EditorGroup key={group.id} group={group} formatOnType={formatOnType} />
        ))}
      </div>
    </div>
  );
}
