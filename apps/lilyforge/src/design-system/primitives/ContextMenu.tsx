// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * A pointer-anchored menu — the same `MenuAction` vocabulary, popover chrome and item styling
 * `Menu.tsx` already established (`Menu.css`, shared verbatim), opened at a point on screen
 * instead of under a trigger button.
 *
 * # Why this is a second component rather than a mode of `Menu`
 *
 * `Menu` *owns* its trigger: `MenuTrigger` renders the button, holds the open state, and hands
 * `Popover` the element to position against. A context menu has no trigger element at all — the
 * anchor is a transient point the pointer named — so the two differ in exactly the part
 * `MenuTrigger` exists to provide, and share everything else. The shared part is shared for real
 * (`Menu.css`'s `lf-menu*` classes, `MenuAction`), not re-styled here.
 *
 * The anchor is a zero-size, `aria-hidden` `<span>` placed at the pointer's client coordinates,
 * handed to `Popover` as its `triggerRef`: `react-aria-components` 1.20 has no context-menu
 * component of its own, and positioning against a real (if invisible) element is what lets its
 * own collision-aware placement — flipping the menu up near the bottom edge, in from the right —
 * work unmodified. Nothing else about the popover's behaviour is re-implemented: dismissal on
 * Escape/outside-press comes from `Popover`'s own `onOpenChange`.
 */

import { useRef } from 'react';
import { Menu as AriaMenu, MenuItem, Popover, Separator } from 'react-aria-components';
import type { MenuAction } from './Menu.js';
import './Menu.css';
import './ContextMenu.css';

export interface ContextMenuProps<T extends MenuAction> {
  /** The menu's accessible name — a context menu has no visible trigger to be named by. */
  label: string;
  items: readonly T[];
  /** Where the pointer opened the menu, in client coordinates, or `null` for "closed". */
  position: { clientX: number; clientY: number } | null;
  /** Escape, an outside press, or an item's own action having run — every path that closes the
   * menu reports through this one callback, so the owner keeps a single "is it open" fact. */
  onClose: () => void;
}

export function ContextMenu<T extends MenuAction>({
  label,
  items,
  position,
  onClose,
}: ContextMenuProps<T>): React.JSX.Element | null {
  const anchorRef = useRef<HTMLSpanElement | null>(null);

  if (!position) {
    return null;
  }

  return (
    <>
      <span
        ref={anchorRef}
        className="lf-context-menu__anchor"
        style={{ left: `${String(position.clientX)}px`, top: `${String(position.clientY)}px` }}
        aria-hidden="true"
      />
      <Popover
        triggerRef={anchorRef}
        isOpen
        onOpenChange={(isOpen) => {
          if (!isOpen) {
            onClose();
          }
        }}
        placement="bottom start"
        offset={0}
        className="lf-menu__popover"
      >
        {/* `autoFocus="first"`: `MenuTrigger` normally decides this from how the menu was opened
            (pointer vs. keyboard); with no trigger, a context menu that focuses nothing would be
            unreachable by keyboard once open. */}
        <AriaMenu
          aria-label={label}
          items={items}
          className="lf-menu"
          autoFocus="first"
          onAction={onClose}
        >
          {(item) => (
            <>
              {item.isSeparatorBefore ? <Separator className="lf-menu__separator" /> : null}
              <MenuItem
                id={item.id}
                textValue={item.label}
                isDisabled={item.isDisabled}
                onAction={item.onAction}
                className="lf-menu__item"
              >
                {item.label}
              </MenuItem>
            </>
          )}
        </AriaMenu>
      </Popover>
    </>
  );
}
