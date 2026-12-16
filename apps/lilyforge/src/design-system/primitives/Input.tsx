// SPDX-License-Identifier: GPL-3.0-or-later

import {
  TextField as AriaTextField,
  type TextFieldProps as AriaTextFieldProps,
  Input as AriaInput,
  Label,
  Text,
  FieldError,
} from 'react-aria-components';
import { ICONS, type IconName } from '../icons.js';
import './Input.css';

export interface InputProps extends AriaTextFieldProps {
  label: string;
  description?: string;
  errorMessage?: string;
  placeholder?: string;
  /**
   * `field` (the default) is the bordered control a form wants. `bare` is the filter/search field
   * a *panel header* wants: no border, no fill, label visually hidden, and the placeholder doing
   * the labelling work on screen.
   *
   * The distinction exists because using `field` for both is most of why this app's panels read as
   * forms. A filter box in a 240px sidebar header, drawn with a border and a visible "Filter files"
   * label above a "Filter files" placeholder, states its own name twice and spends two of the
   * header's four available rows doing it.
   */
  variant?: 'field' | 'bare';
  /** A leading glyph inside the control — the affordance a `bare` field uses in place of its
   * hidden label. Ignored by `field`, which has a visible label instead. */
  icon?: IconName;
}

/** A labelled text field. `label` is required, not optional: an unlabelled input is an
 * accessibility defect this design system does not offer a way to introduce by accident — `bare`
 * hides the label visually, and never from assistive technology. */
export function Input({
  label,
  description,
  errorMessage,
  placeholder,
  variant = 'field',
  icon,
  className,
  ...props
}: InputProps): React.JSX.Element {
  const Icon = icon ? ICONS[icon] : undefined;
  return (
    <AriaTextField
      {...props}
      className={['lf-field', `lf-field--${variant}`, className].filter(Boolean).join(' ')}
    >
      <Label className="lf-field__label">{label}</Label>
      <div className="lf-input__shell">
        {Icon && variant === 'bare' ? (
          <Icon aria-hidden="true" className="lf-input__icon" />
        ) : null}
        <AriaInput className="lf-input" placeholder={placeholder} />
      </div>
      {description ? <Text slot="description" className="lf-field__description">{description}</Text> : null}
      {errorMessage ? <FieldError className="lf-field__error">{errorMessage}</FieldError> : null}
    </AriaTextField>
  );
}
