// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * "one persistent, compact mechanism for
 * discovering/focusing major workbench areas." A reusable, domain-agnostic icon rail — like
 * `Tabs`/`Menu`, it knows nothing about panels, commands or Dockview; `shell/workbench/registry.ts`
 * adapts `WORKBENCH_PANELS` into the generic `NavRailItem` shape below. Grouped, not flat, so
 * the minimum ("Project/Search, Authoring/Build, Inspection, and Debugging distinguishable")
 * reads as a rail with visible group breaks rather than one long undifferentiated list.
 */

import { Button } from './Button.js';
import { Tooltip } from './Tooltip.js';
import { ICONS, type IconName } from '../icons.js';
import './NavRail.css';

export interface NavRailGroup {
  id: string;
  /** Translated group label — a visually-hidden heading for the group's items, and the group
   * separator's accessible name. */
  label: string;
}

export interface NavRailItem {
  id: string;
  /** Translated — both the accessible name and the tooltip text (icon-only actions need a
   * visible tooltip and a translated accessible label, not one or the other). */
  label: string;
  icon?: IconName;
  group: string;
  isActive?: boolean;
  onSelect: () => void;
}

export interface NavRailProps {
  /** Translated by the caller — this primitive is domain-agnostic and does not know it is
   * labelling "the workbench" specifically (`design-system/primitives/Dialog.tsx`'s own
   * `t('common.close', ...)` is a primitive's *own* chrome text; this is the caller's). */
  ariaLabel: string;
  groups: readonly NavRailGroup[];
  items: readonly NavRailItem[];
  /** Rendered below the grouped items — `shell/workbench/presets.ts`'s preset switcher,
   * or nothing if this workbench has no presets. */
  footer?: React.ReactNode;
  className?: string;
}

export function NavRail({ ariaLabel, groups, items, footer, className }: NavRailProps): React.JSX.Element {
  return (
    <nav className={['lf-nav-rail', className].filter(Boolean).join(' ')} aria-label={ariaLabel}>
      <div className="lf-nav-rail__groups">
        {groups.map((group) => {
          const groupItems = items.filter((item) => item.group === group.id);
          if (groupItems.length === 0) {
            return null;
          }
          return (
            <div key={group.id} className="lf-nav-rail__group" role="group" aria-label={group.label}>
              {groupItems.map((item) => {
                const Icon = item.icon ? ICONS[item.icon] : undefined;
                return (
                  <Tooltip key={item.id} content={item.label} placement="right">
                    <Button
                      variant="ghost"
                      className="lf-nav-rail__item"
                      aria-label={item.label}
                      aria-pressed={item.isActive ?? false}
                      data-active={item.isActive ? 'true' : undefined}
                      onPress={item.onSelect}
                    >
                      {Icon ? <Icon aria-hidden="true" className="lf-nav-rail__icon" /> : null}
                    </Button>
                  </Tooltip>
                );
              })}
            </div>
          );
        })}
      </div>
      {footer ? <div className="lf-nav-rail__footer">{footer}</div> : null}
    </nav>
  );
}
