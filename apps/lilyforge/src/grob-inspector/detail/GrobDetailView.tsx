// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * One grob's detail card: type, interfaces, cause (see
 * the `cause-engraver` row below for what that field actually holds), system/page, extents,
 * broken-spanner pieces, the property snapshot, and — the load-bearing requirement
 * `docs/GLOSSARY.md`'s `reference point` entry names explicitly — the X-parent and Y-parent
 * rendered as two **separate**, independently navigable fields, never merged into one "parent."
 */

import { useTranslation } from 'react-i18next';
import type { grobInspect, grobInspectResult } from '@lilyforge/lilybridge-client';
import { useBridgeClient } from '../../bridge/BridgeContext.js';
import { useLspClient } from '../../editor/lsp/LspClientContext.js';
import { useProjectStore } from '../../stores/projectStore.js';
import { useTabsStore } from '../../editor/tabs/tabsStore.js';
import { Button } from '../../design-system/primitives/index.js';
import { grobIdLabel } from '../../grob/grobId.js';
import { openGrobAtSource } from '../../grob/grobActions.js';
import { PropertySnapshotTable } from '../../property-viewer/snapshot/PropertySnapshotTable.js';
import { openCatalogEntry, openGrobPropertyCatalog } from '../../catalog/openCatalogEntry.js';
import './GrobDetailView.css';

export interface GrobDetailViewProps {
  buildId: string;
  id: grobInspect.GrobIdDto;
  detail: grobInspectResult.GrobDetailDto | undefined;
  /** Add `target` to the comparison selection — how a parent row becomes navigable without this
   * view re-implementing selection state of its own. */
  onFocusGrob: (target: grobInspect.GrobIdDto) => void;
}

export function GrobDetailView({
  buildId,
  id,
  detail,
  onFocusGrob,
}: GrobDetailViewProps): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const lsp = useLspClient();
  const root = useProjectStore((store) => store.project?.root);
  const activeGroupId = useTabsStore((store) => store.activeGroupId);

  const handleJumpToSource = (): void => {
    if (!client || !lsp || !root || !activeGroupId) {
      return;
    }
    void openGrobAtSource(client, lsp, root, buildId, id, activeGroupId);
  };

  if (!detail) {
    return (
      <div className="lf-grob-detail lf-grob-detail--loading">
        <h4>{grobIdLabel(id)}</h4>
        <p>{t('grobInspector.loadingDetail')}</p>
      </div>
    );
  }

  const { summary } = detail;
  const xParent = detail['x-parent'];
  const yParent = detail['y-parent'];

  return (
    <div className="lf-grob-detail">
      <h4>{grobIdLabel(summary.id)}</h4>
      <dl className="lf-grob-detail__fields">
        <dt>{t('grobInspector.fieldKind')}</dt>
        <dd>
          {summary.kind}
          {/* The "click from a selected grob to its supported property catalog", and its
              sibling "what *is* this grob?". Two buttons rather than one because they answer
              different questions: the entry describes this grob, the list is what `\override`
              will accept on it. */}
          <Button
            variant="ghost"
            onPress={() => {
              openCatalogEntry('grob', summary.kind);
            }}
          >
            {t('catalog.showInCatalog')}
          </Button>
          <Button
            variant="ghost"
            onPress={() => {
              openGrobPropertyCatalog(summary.kind);
            }}
          >
            {t('catalog.showProperties')}
          </Button>
        </dd>

        <dt>{t('grobInspector.fieldInterfaces')}</dt>
        <dd className="lf-grob-detail__interfaces">
          {summary.interfaces.length === 0
            ? t('grobInspector.none')
            : summary.interfaces.map((name, index) => (
                <span key={name}>
                  {index > 0 ? ', ' : ''}
                  <button
                    type="button"
                    className="lf-grob-detail__catalog-link"
                    onClick={() => {
                      openCatalogEntry('interface', name);
                    }}
                  >
                    {name}
                  </button>
                </span>
              ))}
        </dd>

        {/* The wire field is `cause-engraver`, but what it carries is never an engraver: it is the
            causing music event's name (`NoteEvent`), or the causing grob's type name (a Stem's
            cause is its NoteHead) — `docs/GROBLENS-PROBE.md` §5. The label says what the value is;
            renaming the DTO field itself is a bridge-protocol change, deliberately not made here. */}
        <dt>{t('grobInspector.fieldCauseEngraver')}</dt>
        <dd>{summary['cause-engraver'] ?? t('grobInspector.none')}</dd>

        <dt>{t('grobInspector.fieldPage')}</dt>
        <dd>{summary.page}</dd>

        <dt>{t('grobInspector.fieldSystem')}</dt>
        <dd>{summary.system ?? t('grobInspector.unknown')}</dd>

        {/* Two separate rows, never one "parent" row — see this file's own module doc. */}
        <dt>{t('grobInspector.fieldXParent')}</dt>
        <dd>
          {xParent ? (
            <>
              <span>{grobIdLabel(xParent)}</span>
              <Button
                variant="ghost"
                onPress={() => {
                  onFocusGrob(xParent);
                }}
              >
                {t('grobInspector.compare')}
              </Button>
            </>
          ) : (
            t('grobInspector.none')
          )}
        </dd>

        <dt>{t('grobInspector.fieldYParent')}</dt>
        <dd>
          {yParent ? (
            <>
              <span>{grobIdLabel(yParent)}</span>
              <Button
                variant="ghost"
                onPress={() => {
                  onFocusGrob(yParent);
                }}
              >
                {t('grobInspector.compare')}
              </Button>
            </>
          ) : (
            t('grobInspector.none')
          )}
        </dd>

        <dt>{t('grobInspector.fieldExtentX')}</dt>
        <dd>
          {t('grobInspector.range', {
            min: detail['extent-x'].negative.toFixed(3),
            max: detail['extent-x'].positive.toFixed(3),
          })}
        </dd>

        <dt>{t('grobInspector.fieldExtentY')}</dt>
        <dd>
          {t('grobInspector.range', {
            min: detail['extent-y'].negative.toFixed(3),
            max: detail['extent-y'].positive.toFixed(3),
          })}
        </dd>

        <dt>{t('grobInspector.fieldPieces')}</dt>
        <dd>{detail.pieces.length}</dd>
      </dl>

      <Button onPress={handleJumpToSource}>{t('grobInspector.jumpToSource')}</Button>

      <PropertySnapshotTable buildId={buildId} grob={summary.id} snapshot={detail.properties} />
    </div>
  );
}
