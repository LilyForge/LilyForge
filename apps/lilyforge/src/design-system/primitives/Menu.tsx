// SPDX-License-Identifier: GPL-3.0-or-later

import {
  MenuTrigger,
  Menu as AriaMenu,
  type MenuProps as AriaMenuProps,
  MenuItem,
  Popover,
  Button,
  Separator,
} from 'react-aria-components';
import { ICONS, type IconName } from '../icons.js';
import './Menu.css';

export interface MenuAction {
  id: string;
  label: string;
  onAction?: () => void;
  isDisabled?: boolean;
  isSeparatorBefore?: boolean;
}

export interface MenuProps<T extends MenuAction> extends Omit<AriaMenuProps<T>, 'children' | 'items'> {
  label: string;
  items: readonly T[];
  /** Renders the trigger as an icon-only button, with {@link MenuProps.label} kept as its
   * accessible name and its tooltip. For triggers that sit inside dense chrome — a row in a file
   * tree, a panel toolbar — where a text trigger costs more width than the row can spare and adds
   * a second word competing with the row's own name. */
  icon?: IconName;
  className?: string;
}

export function Menu<T extends MenuAction>({ label, items, icon, className, ...props }: MenuProps<T>): React.JSX.Element {
  const Icon = icon ? ICONS[icon] : undefined;
  return (
    <MenuTrigger>
      <Button
        className={['lf-menu__trigger', icon ? 'lf-menu__trigger--icon' : null, className]
          .filter(Boolean)
          .join(' ')}
        aria-label={label}
      >
        {Icon ? <Icon aria-hidden="true" className="lf-menu__trigger-icon" /> : label}
      </Button>
      <Popover className="lf-menu__popover">
        <AriaMenu {...props} items={items} className="lf-menu">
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
    </MenuTrigger>
  );
}
