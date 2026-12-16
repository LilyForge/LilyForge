// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * A chrome action that stays on: it looks like a ghost {@link Button} and reports its state as
 * `aria-pressed`, so what a sighted user reads from the filled background a screen reader announces
 * too. A filled accent button cannot do that job — it says "press me", not "this is on".
 */

import {
  ToggleButton as AriaToggleButton,
  type ToggleButtonProps as AriaToggleButtonProps,
} from 'react-aria-components';
import './Button.css';

export interface ToggleButtonProps extends Omit<AriaToggleButtonProps, 'className'> {
  size?: 'sm' | 'md';
  /** Square, for a glyph-only control — the caller still owes it an accessible name. */
  isIconOnly?: boolean;
  className?: string;
}

export function ToggleButton({
  size = 'sm',
  isIconOnly = false,
  className,
  ...props
}: ToggleButtonProps): React.JSX.Element {
  return (
    <AriaToggleButton
      {...props}
      className={[
        'lf-button',
        'lf-button--ghost',
        'lf-button--toggle',
        `lf-button--${size}`,
        isIconOnly ? 'lf-button--icon' : null,
        className,
      ]
        .filter(Boolean)
        .join(' ')}
    />
  );
}
