// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The one checkbox this application draws.
 *
 * Every boolean control in the app was previously a bare `<input type="checkbox">`, which is the
 * one widget a webview cannot restyle: it renders in the host platform's own metrics and accent
 * colour, ignores the design system's radii, borders, focus ring and disabled treatment outright,
 * and — because macOS, Windows and GTK draw it differently — gave the same panel three different
 * appearances on the three platforms this app ships on. The result read as a form on a web page
 * sitting inside a workbench.
 *
 * Built on `react-aria-components` for the same reason every other primitive here is: a
 * hand-rolled `<div role="checkbox">` would have to re-implement the label association, the
 * space-key handling, the indeterminate state and the `aria-checked` bookkeeping the native
 * element gave away for free, and the point of replacing the native element is to give up its
 * *appearance*, not its behaviour. `CheckboxField` + `CheckboxButton`, not the single `Checkbox`
 * component: that one is deprecated in the version this app pins, and the split is what lets the
 * clickable area own the hover/press/focus state while the field owns validation and description
 * slots.
 */

import {
  CheckboxField,
  CheckboxButton,
  type CheckboxFieldProps,
} from 'react-aria-components';
import { ICONS } from '../icons.js';
import './Checkbox.css';

const CheckIcon = ICONS.check;
const IndeterminateIcon = ICONS.indeterminate;

export interface CheckboxProps extends Omit<CheckboxFieldProps, 'children' | 'className'> {
  /** The visible label. Omit it only where the checkbox's meaning already comes from its
   * surroundings and the caller supplies an `aria-label` instead — a row-select box in a table
   * column of them, where a repeated visible label per row would be noise but an accessible name
   * is still required. Nothing renders in the label slot when it is absent, so the control
   * collapses to just its box rather than reserving empty space. */
  label?: React.ReactNode;
  className?: string;
}

export function Checkbox({ label, className, ...props }: CheckboxProps): React.JSX.Element {
  return (
    <CheckboxField {...props} className={['lf-checkbox', className].filter(Boolean).join(' ')}>
      <CheckboxButton className="lf-checkbox__button">
        {({ isSelected, isIndeterminate }) => (
          <>
            {/* `aria-hidden`: the box is decoration. The state it depicts is already on the field
                above as `aria-checked`, and announcing a "check" graphic beside it would say the
                same thing twice. */}
            <span className="lf-checkbox__box" aria-hidden="true">
              {isIndeterminate ? (
                <IndeterminateIcon className="lf-checkbox__mark" />
              ) : isSelected ? (
                <CheckIcon className="lf-checkbox__mark" />
              ) : null}
            </span>
            {label === undefined ? null : <span className="lf-checkbox__label">{label}</span>}
          </>
        )}
      </CheckboxButton>
    </CheckboxField>
  );
}
