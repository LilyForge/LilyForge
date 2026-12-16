// SPDX-License-Identifier: GPL-3.0-or-later

import {
  TextField as AriaTextField,
  type TextFieldProps as AriaTextFieldProps,
  TextArea as AriaTextArea,
  Label,
  Text,
  FieldError,
} from 'react-aria-components';
import './TextArea.css';

export interface TextAreaProps extends AriaTextFieldProps {
  label: string;
  description?: string;
  errorMessage?: string;
  placeholder?: string;
  rows?: number;
}

/** A labelled multi-line text field — `Input.tsx`'s own pattern, `AriaInput` swapped for
 * `AriaTextArea`. `label` is required for the same reason `Input`'s is: an unlabelled field is an
 * accessibility defect this design system does not offer a way to introduce by accident. First
 * needed by the Scheme console's expression editor. */
export function TextArea({
  label,
  description,
  errorMessage,
  placeholder,
  rows = 4,
  className,
  ...props
}: TextAreaProps): React.JSX.Element {
  return (
    <AriaTextField {...props} className={['lf-field', className].filter(Boolean).join(' ')}>
      <Label className="lf-field__label">{label}</Label>
      <AriaTextArea className="lf-textarea" placeholder={placeholder} rows={rows} />
      {description ? <Text slot="description" className="lf-field__description">{description}</Text> : null}
      {errorMessage ? <FieldError className="lf-field__error">{errorMessage}</FieldError> : null}
    </AriaTextField>
  );
}
