// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The one badge/chip primitive every
 * evidence- or status-bearing surface renders through, replacing five independent
 * `{block}__badge--{tone}`/`{block}__disposition--{variant}` implementations
 * (`property-viewer/provenance/ProvenanceChainView.tsx`, `build/manager/BuildManagerPanel.tsx`,
 * `override-generator/verify/VerificationStatus.tsx`, `debugger/spacing/SpacingPanel.tsx`,
 * `debugger/explanation/explanationReport.ts`) that each re-derived the same tinted-surface/
 * coloured-text pattern against the same design tokens.
 *
 * The binding rule — "never rely on colour alone" — is why `label` is a required, always-
 * visible string rather than an icon-only or colour-only indicator, and why every tone has its
 * own icon shape (`design-system/composites/icons.ts`), not only a different hue.
 */

import { useState } from 'react';
import { Button } from '../primitives/Button.js';
import { ICONS, type IconName } from '../icons.js';
import type { EvidencePresentation } from './evidencePresentation.js';
import type { StatusTone } from '../../build/statusPresentation.js';
import './StatusChip.css';

/** `StatusTone` (`build/statusPresentation.ts`) covers build/operational severity;
 * `EvidencePresentation` covers the design's evidence vocabulary. `'info'` is the one tone neither
 * covers: an active/in-progress state (e.g. a running build) that is not yet a `StatusTone`
 * outcome and carries no evidence claim at all. */
export type StatusChipTone = EvidencePresentation | StatusTone | 'info';

const DEFAULT_ICON: Partial<Record<StatusChipTone, IconName>> = {
  observed: 'observed',
  inferred: 'inferred',
  unresolved: 'unresolved',
  proposed: 'proposed',
  verified: 'verified',
  warning: 'warning',
  error: 'error',
  success: 'verified',
};

export interface StatusChipProps {
  tone: StatusChipTone;
  /** Always visible, already translated — the one thing the design requires never be colour-only. */
  label: string;
  /** Overrides the tone's default icon; pass `null` to render no icon at all. */
  icon?: IconName | null;
  /** A dot-only variant for narrow contexts (e.g. `explorer/tree/decorations.tsx`'s VCS status)
   * that has no room for a label — the accessible name still carries `label`, only the visible
   * text is suppressed. Not an `EvidencePresentation` treatment: see this component's own
   * consumers in `docs/UX-UI.md` for why a VCS dot is a different vocabulary from evidence state. */
  variant?: 'default' | 'dot';
  /** Optional expandable "why" — the evidence detail the design asks for ("the first view answers what
   * am I looking at; expandable detail answers why"). Renders a disclosure toggle when present. */
  detail?: string;
  className?: string;
}

export function StatusChip({
  tone,
  label,
  icon,
  variant = 'default',
  detail,
  className,
}: StatusChipProps): React.JSX.Element {
  const [expanded, setExpanded] = useState(false);
  const resolvedIconName = icon === null ? undefined : (icon ?? DEFAULT_ICON[tone]);
  const Icon = resolvedIconName ? ICONS[resolvedIconName] : undefined;

  const classes = ['lf-status-chip', `lf-status-chip--${tone}`, `lf-status-chip--${variant}`, className]
    .filter(Boolean)
    .join(' ');

  const body = (
    <>
      {Icon ? <Icon className="lf-status-chip__icon" aria-hidden="true" /> : null}
      {variant === 'dot' ? (
        <span className="lf-status-chip__sr-only">{label}</span>
      ) : (
        <span className="lf-status-chip__label">{label}</span>
      )}
    </>
  );

  if (!detail) {
    return (
      <span className={classes} title={variant === 'dot' ? label : undefined}>
        {body}
      </span>
    );
  }

  return (
    <span className={classes}>
      <Button
        variant="ghost"
        className="lf-status-chip__toggle"
        onPress={() => { setExpanded((current) => !current); }}
        aria-expanded={expanded}
      >
        {body}
      </Button>
      {expanded ? <span className="lf-status-chip__detail">{detail}</span> : null}
    </span>
  );
}
