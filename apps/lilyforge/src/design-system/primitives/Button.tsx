// SPDX-License-Identifier: GPL-3.0-or-later

import { Button as AriaButton, type ButtonProps as AriaButtonProps } from 'react-aria-components';
import './Button.css';

export interface ButtonProps extends AriaButtonProps {
  /**
   * `primary` is the one action a surface is *for*, and there should rarely be two on screen.
   * `secondary` is the bordered form a dialog's other actions take. `ghost` is the default for
   * anything living in chrome — a toolbar, a panel header, a status bar — where a border around
   * every action is what makes a workbench look like a form.
   */
  variant?: 'primary' | 'secondary' | 'ghost';
  /** `md` is the form-control height; `sm` is the dense-chrome height, matching the tab strips and
   * the status bar rather than towering over them. */
  size?: 'sm' | 'md';
  /**
   * Square, with no horizontal padding for a label — for a control whose meaning is carried
   * entirely by its glyph. The caller still owes it an `aria-label`, and (for pointer users) a
   * `Tooltip`; an icon with neither is a control only its author can use.
   *
   * This is here rather than restated per call site because it was already being reinvented, badly
   * and inconsistently, wherever an icon-only control was needed — the editor's split controls, the
   * explorer's row menu — each with its own idea of the square's size.
   */
  isIconOnly?: boolean;
}

/** Keyboard navigation, focus management and ARIA semantics come from `react-aria-components`
 * ("built on a well-established headless/accessible-primitives library rather than
 * hand-rolled"); this wrapper only maps its props to token-driven class names. */
export function Button({
  variant = 'secondary',
  size = 'md',
  isIconOnly = false,
  className,
  ...props
}: ButtonProps): React.JSX.Element {
  return (
    <AriaButton
      {...props}
      className={(renderProps) =>
        [
          'lf-button',
          `lf-button--${variant}`,
          `lf-button--${size}`,
          isIconOnly ? 'lf-button--icon' : null,
          typeof className === 'function' ? className(renderProps) : className,
        ]
          .filter(Boolean)
          .join(' ')
      }
    />
  );
}
