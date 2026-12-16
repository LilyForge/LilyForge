// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The transformation engine writes its English messages with `backticks` around source text —
 * `\relative c'`, `M2` — the way its documentation does. Rendered as code here, rather than shown as
 * literal backticks, and never interpreted as anything else: the text between them stays text.
 */

import { Fragment } from 'react';

export function InlineCode({ text }: { text: string }): React.JSX.Element {
  const parts = text.split('`');
  // An odd number of backticks leaves the last segment unclosed; it is shown as written.
  const balanced = parts.length % 2 === 1;
  return (
    <>
      {parts.map((part, index) => {
        const isCode = balanced && index % 2 === 1;
        return isCode ? <code key={index}>{part}</code> : <Fragment key={index}>{balanced ? part : (index > 0 ? '`' : '') + part}</Fragment>;
      })}
    </>
  );
}
