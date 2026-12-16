// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * An on/off switch, for a setting that takes effect the moment it is flipped.
 *
 * A switch and a checkbox are not interchangeable: a checkbox records a choice a later action
 * applies (the filters of a search, the options of a dialog someone will confirm), a switch *is*
 * the action. The Settings dialog applies every change as it is made, so its booleans are switches.
 *
 * `SwitchField` + `SwitchButton`, for the reason `Checkbox.tsx` gives: the single `Switch` component
 * is deprecated in the version this app pins.
 */

import { SwitchButton, SwitchField, type SwitchFieldProps } from 'react-aria-components';
import './Switch.css';

export interface SwitchProps extends Omit<SwitchFieldProps, 'children' | 'className'> {
  /** The visible label. Omit it where the switch sits beside its own label (a settings row) and
   * pass `aria-label` instead. */
  label?: React.ReactNode;
  className?: string;
}

export function Switch({ label, className, ...props }: SwitchProps): React.JSX.Element {
  return (
    <SwitchField {...props} className={['lf-switch', className].filter(Boolean).join(' ')}>
      <SwitchButton className="lf-switch__button">
        <span className="lf-switch__track" aria-hidden="true">
          <span className="lf-switch__thumb" />
        </span>
        {label === undefined ? null : <span className="lf-switch__label">{label}</span>}
      </SwitchButton>
    </SwitchField>
  );
}
