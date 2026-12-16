// SPDX-License-Identifier: GPL-3.0-or-later

import { useTranslation } from 'react-i18next';
import { useTabsStore } from './tabsStore.js';
import { ICONS } from '../../design-system/icons.js';
import './TabBar.css';

const CloseIcon = ICONS.close;

export interface TabBarProps {
  groupId: string;
  tabs: string[];
  activeTab: string | null;
  onActivate: (path: string) => void;
  onRequestClose: (path: string) => void;
}

function fileName(path: string): string {
  return path.split('/').pop() ?? path;
}

/** One group's row of tabs: reorderable is left to a later pass — `dockview`'s own tab
 * strip already proved reordering at the panel level in the shell; this is the finer-grained,
 * per-document layer inside one editor group. Each tab shows its dirty state (a dot, not a
 * generic "modified" label — density matters at this size), shares that dot's slot with the close
 * control, and closes through `onRequestClose`, which `EditorGroup` intercepts to ask before
 * discarding unsaved work. */
export function TabBar({ groupId: _groupId, tabs, activeTab, onActivate, onRequestClose }: TabBarProps): React.JSX.Element {
  const { t } = useTranslation();
  const isDirty = useTabsStore((store) => store.isDirty);

  return (
    <div className="lf-tab-bar" role="tablist">
      {tabs.map((path) => {
        const dirty = isDirty(path);
        return (
          <div
            key={path}
            role="tab"
            aria-selected={path === activeTab}
            className={`lf-tab-bar__tab${path === activeTab ? ' lf-tab-bar__tab--active' : ''}`}
            // Read by `TabBar.css` to decide which of the two marks in the trailing slot is
            // showing. It has to be on the *tab*, not on the dot: the rule needs to say "this tab
            // is active and clean, so show its close button", and the dot is not in the DOM at all
            // when the document is clean.
            data-dirty={dirty ? 'true' : undefined}
            onClick={() => { onActivate(path); }}
            onKeyDown={(event) => {
              if (event.key === 'Enter' || event.key === ' ') {
                onActivate(path);
              } else if (event.key === 'Delete' || event.key === 'Backspace') {
                // Both: the key a Mac keyboard labels "delete" reports itself as Backspace.
                event.preventDefault();
                onRequestClose(path);
              }
            }}
            aria-keyshortcuts="Delete Backspace"
            tabIndex={0}
            title={path}
          >
            <span className="lf-tab-bar__label">{fileName(path)}</span>
            {/* One slot on the trailing edge, holding both marks stacked on top of each other, the
                way every editor this app will be compared against does it: the dot is what a tab
                with unsaved work shows at rest, and pointing at (or focusing into) the tab swaps it
                for the close control. `TabBar.css` does the swapping by opacity alone, so the tab's own
                width never changes as the pointer crosses it. */}
            <span className="lf-tab-bar__trailing">
              {dirty ? <span className="lf-tab-bar__dirty" aria-hidden="true" /> : null}
              {/* The pointer's close control. Not a button: a control nested inside a tab is one
                  assistive technology cannot reach reliably, so the keyboard closes a tab with
                  Delete on the tab itself, the pattern the ARIA practices give for closable
                  tabs. */}
              <span
                className="lf-tab-bar__close"
                aria-hidden="true"
                title={t('editor.tabs.close', { file: fileName(path) })}
                onClick={(event) => {
                  event.stopPropagation();
                  onRequestClose(path);
                }}
              >
                <CloseIcon aria-hidden="true" className="lf-tab-bar__close-icon" />
              </span>
            </span>
          </div>
        );
      })}
    </div>
  );
}
