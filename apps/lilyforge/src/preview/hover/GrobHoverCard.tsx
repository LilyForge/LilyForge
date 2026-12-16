// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The hover card itself (`useGrobHover.ts`): the first hit's type, context and moment straight
 * from its id, then its cause and system once `grob/inspect` answers, and how many more grobs
 * share the point. Deliberately short — the Grob Inspector is the full view, one right-click away.
 *
 * Rendered into `document.body`, fixed at the pointer: a preview page slot is positioned with a
 * CSS `transform`, which would make `position: fixed` relative to the slot instead of the window.
 * It never takes the pointer (`pointer-events: none`), so it can never cover the next grob the
 * pointer moves to, and it is a `role="tooltip"`, never focused.
 */

import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { useTranslation } from 'react-i18next';
import type { grobInspectResult } from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../../bridge/client.js';
import { inspectGrob } from '../../grob/grobActions.js';
import { grobIdKey, grobMomentLabel } from '../../grob/grobId.js';
import { log } from '../../log.js';
import type { GrobHover } from './useGrobHover.js';
import './GrobHoverCard.css';

/** How far from the pointer the card sits, in CSS pixels — clear of the cursor's own arrow. */
const POINTER_OFFSET_PX = 14;

export interface GrobHoverCardProps {
  hover: GrobHover | null;
  buildId: string;
  client: BridgeClient | undefined;
}

export function GrobHoverCard({ hover, buildId, client }: GrobHoverCardProps): React.JSX.Element | null {
  const { t } = useTranslation();
  const first = hover?.hits[0]?.grob;
  const key = first ? grobIdKey(first) : undefined;

  // The detail answered for which grob — "loading" is derived from it naming a different one,
  // the same pattern `contextmenu/PreviewContextMenu.tsx` uses for its own hit-test.
  const [answered, setAnswered] = useState<{
    key: string;
    detail: grobInspectResult.GrobDetailDto | null;
  } | null>(null);
  const detail = answered && answered.key === key ? answered.detail : null;

  useEffect(() => {
    if (!client || !first || key === undefined) {
      return;
    }
    let cancelled = false;
    inspectGrob(client, buildId, first)
      .then((result) => {
        if (!cancelled) {
          setAnswered({ key, detail: result });
        }
      })
      .catch((error: unknown) => {
        log.warn('preview-hover', 'grob/inspect failed', error);
      });
    return () => {
      cancelled = true;
    };
    // `key` stands for `first`: a new object for the same grob is not a new request.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [client, buildId, key]);

  // Keep the card inside the window: placed below-right of the pointer, flipped to the other
  // side on an axis where it would run off the edge. A presentation measurement of the card's
  // own rendered box, written straight to its style — never a position in the score.
  const cardRef = useRef<HTMLDivElement | null>(null);
  useLayoutEffect(() => {
    const card = cardRef.current;
    if (!card || !hover) {
      return;
    }
    const { width, height } = card.getBoundingClientRect();
    const right = hover.clientX + POINTER_OFFSET_PX;
    const below = hover.clientY + POINTER_OFFSET_PX;
    const left = right + width > window.innerWidth ? hover.clientX - POINTER_OFFSET_PX - width : right;
    const top = below + height > window.innerHeight ? hover.clientY - POINTER_OFFSET_PX - height : below;
    card.style.left = `${String(Math.max(0, left))}px`;
    card.style.top = `${String(Math.max(0, top))}px`;
  }, [hover, detail]);

  if (!hover || !first) {
    return null;
  }

  const context = first['context-path'].join('/');
  const more = hover.hits.length - 1;

  return createPortal(
    <div
      ref={cardRef}
      className="lf-grob-hover"
      role="tooltip"
      aria-label={t('preview.hover.label')}
      style={{
        left: `${String(hover.clientX + POINTER_OFFSET_PX)}px`,
        top: `${String(hover.clientY + POINTER_OFFSET_PX)}px`,
      }}
    >
      <div className="lf-grob-hover__title">{first['grob-type']}</div>
      <dl className="lf-grob-hover__fields">
        {context !== '' && (
          <>
            <dt>{t('preview.hover.context')}</dt>
            <dd>{context}</dd>
          </>
        )}
        <dt>{t('preview.hover.moment')}</dt>
        <dd>{grobMomentLabel(first)}</dd>
        {detail?.summary['cause-engraver'] && (
          <>
            <dt>{t('preview.hover.cause')}</dt>
            <dd>{detail.summary['cause-engraver']}</dd>
          </>
        )}
        {detail?.summary.system !== undefined && detail.summary.system !== null && (
          <>
            <dt>{t('preview.hover.system')}</dt>
            <dd>{detail.summary.system}</dd>
          </>
        )}
      </dl>
      {more > 0 && (
        <div className="lf-grob-hover__more">{t('preview.hover.moreGrobs', { count: more })}</div>
      )}
      <div className="lf-grob-hover__hint">{t('preview.hover.hint')}</div>
    </div>,
    document.body,
  );
}
