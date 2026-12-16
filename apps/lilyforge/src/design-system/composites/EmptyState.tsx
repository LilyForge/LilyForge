// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The one way this application says "there is nothing here yet".
 *
 * Before this composite there were seventeen: `lf-placeholder`, `lf-collisions--empty`,
 * `lf-spacing--empty`, `lf-preview-panel--empty`, `lf-grob-inspector--empty`,
 * `lf-metadata-explorer--empty`, `lf-editor-group__empty` and a dozen bare `<p>` tags, each with
 * its own centring, its own text colour, its own idea of whether an action belonged beside the
 * message, and — in half of them — no way to distinguish "you have not done the thing yet" from
 * "the thing produced no results". A user meets several of these in the first minute of using the
 * app, in panels that sit side by side, and inconsistency between them is read as carelessness.
 *
 * The shape is fixed on purpose and is the honest minimum an empty panel owes the reader:
 *
 * - an **icon**, so a glance at a docked panel identifies which one is empty without reading;
 * - a **message** saying what is absent, in the panel's own vocabulary;
 * - an optional **hint**, saying what would fill it — the half that bare placeholder text almost
 *   always left out;
 * - an optional **action**, when there is one button that would do exactly that.
 *
 * `tone` exists because "empty" and "failed" are not the same news and were being rendered
 * identically: a panel with no build yet is neutral, a panel whose analysis errored is not.
 */

import { ICONS, type IconName } from '../icons.js';
import './EmptyState.css';

export interface EmptyStateProps {
  /** Which panel is empty, at a glance. Resolved from the shared `lucide` set (`../icons.ts`) —
   * panels should pass the same icon their `NavRail` entry uses, so the empty panel and the rail
   * item that focuses it agree. */
  icon?: IconName;
  /** What is absent. One sentence, already translated by the caller. */
  message: React.ReactNode;
  /** What would fill it. Omit only when the message genuinely leaves nothing to add. */
  hint?: React.ReactNode;
  /** The single action that would resolve the emptiness, if there is exactly one. */
  action?: React.ReactNode;
  /** `neutral` (nothing has happened yet) or `error` (something was attempted and failed). */
  tone?: 'neutral' | 'error';
  /** `panel` fills and centres in the whole region; `inline` is the compact form for an empty
   * section *inside* a populated panel — a build queue with no entries, a filtered list with no
   * matches — which must not claim the vertical space a whole-panel state does. */
  variant?: 'panel' | 'inline';
  className?: string;
}

export function EmptyState({
  icon,
  message,
  hint,
  action,
  tone = 'neutral',
  variant = 'panel',
  className,
}: EmptyStateProps): React.JSX.Element {
  const Icon = icon ? ICONS[icon] : undefined;
  return (
    <div
      className={['lf-empty-state', `lf-empty-state--${variant}`, className].filter(Boolean).join(' ')}
      data-tone={tone}
    >
      {/* The icon repeats what the message says; announcing it would be noise, and a panel that
          is empty is not a panel with a picture in it. */}
      {Icon ? <Icon aria-hidden="true" className="lf-empty-state__icon" /> : null}
      <p className="lf-empty-state__message">{message}</p>
      {hint ? <p className="lf-empty-state__hint">{hint}</p> : null}
      {action ? <div className="lf-empty-state__action">{action}</div> : null}
    </div>
  );
}
