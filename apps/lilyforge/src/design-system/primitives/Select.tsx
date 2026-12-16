// SPDX-License-Identifier: GPL-3.0-or-later

import {
  Select as AriaSelect,
  type SelectProps as AriaSelectProps,
  SelectValue,
  Button,
  Popover,
  ListBox,
  ListBoxItem,
  Label,
} from 'react-aria-components';
import { ICONS } from '../icons.js';
import './Select.css';

const ChevronDownIcon = ICONS['chevron-down'];

export interface SelectOption {
  id: string;
  label: string;
}

export interface SelectProps<T extends SelectOption>
  extends Omit<AriaSelectProps<T>, 'children'> {
  label: string;
  items: readonly T[];
  placeholder?: string;
  /**
   * `field` (the default) keeps the visible label a form needs. `bare` takes the label off screen
   * (never out of the accessibility tree) and drops the border, for a select that lives in a panel
   * toolbar — where the stacked label forced the whole toolbar into two rows and named a value the
   * trigger was already showing.
   */
  variant?: 'field' | 'bare';
}

export function Select<T extends SelectOption>({
  label,
  items,
  placeholder,
  variant = 'field',
  className,
  ...props
}: SelectProps<T>): React.JSX.Element {
  return (
    <AriaSelect
      {...props}
      className={['lf-field', `lf-field--${variant}`, className].filter(Boolean).join(' ')}
    >
      <Label className="lf-field__label">{label}</Label>
      <Button className="lf-select__trigger">
        <SelectValue className="lf-select__value">
          {({ selectedText }) =>
            // `||`, not `??`: an empty-string `selectedText` (nothing selected) must fall
            // through to the placeholder exactly like `undefined` would.
            // eslint-disable-next-line @typescript-eslint/prefer-nullish-coalescing
            selectedText || placeholder || ''
          }
        </SelectValue>
        <ChevronDownIcon aria-hidden="true" className="lf-select__chevron" />
      </Button>
      <Popover className="lf-select__popover">
        <ListBox items={items} className="lf-select__listbox">
          {(item) => (
            <ListBoxItem id={item.id} textValue={item.label} className="lf-select__option">
              {item.label}
            </ListBoxItem>
          )}
        </ListBox>
      </Popover>
    </AriaSelect>
  );
}
