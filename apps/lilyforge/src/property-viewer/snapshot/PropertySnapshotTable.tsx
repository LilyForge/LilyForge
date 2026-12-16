// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * A grob's full property snapshot: one row per
 * property, its classification rendered distinctly for all three `ClassifiedDto` cases, and — on
 * expansion — that property's full provenance chain (`property-viewer/provenance/
 * ProvenanceChainView.tsx`), fetched only once a row is actually expanded (the < 150ms fetch-and-
 * render performance budget is for *one* chain, not every property's at once).
 *
 * # Why there is a lookup field, and not only a table
 *
 * The snapshot is **empty for every grob** in the current probe generation, always — not a
 * per-grob condition a user can do anything about: `lilyforge-property-snapshot` in the committed
 * probe returns the empty list unconditionally, because reading LilyPond's property vocabulary
 * back at `after-line-breaking` perturbed real output (`docs/GROBLENS-PROBE.md` §4.3, ADR-0006).
 * This view is the only mounting point in the app for `ProvenanceChainView` *and*
 * `OverrideDialog`, so an empty-snapshot early return — what this file used to do — made both
 * features unreachable from the UI on every grob, even though neither needs the snapshot:
 * `grob why` and `grob override` take a property path directly and are answered from the manifest,
 * the parsed source and (on request) a trace. The lookup field below supplies that path, so the
 * two features stay reachable while the snapshot is empty, and remain useful once it is not — a
 * property absent from a populated snapshot is still a legitimate thing to ask about.
 */

import { Fragment, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { grobInspectResult } from '@lilyforge/lilybridge-client';
import { ProvenanceChainView } from '../provenance/ProvenanceChainView.js';
import { OverrideDialog } from '../../override-generator/OverrideDialog.js';
import { Button } from '../../design-system/primitives/index.js';
import { ICONS } from '../../design-system/icons.js';
import { PropertyNameField } from '../../catalog/PropertyNameField.js';
import { openCatalogEntry } from '../../catalog/openCatalogEntry.js';
import './PropertySnapshotTable.css';

export interface PropertySnapshotTableProps {
  buildId: string;
  grob: grobInspectResult.GrobIdDto;
  snapshot: grobInspectResult.PropertySnapshotDto | null | undefined;
}

/** A dot-separated property path, the same notation `lilyforge grob why --property` accepts
 * (`color`, `bound-details.left.text`). A snapshot row's own name never contains a dot, so this
 * leaves every row's path exactly as it was. */
function propertyPath(name: string): string[] {
  return name.split('.').filter(Boolean);
}

function formatPropertyValue(value: grobInspectResult.PropertyValueDto): string {
  switch (value.kind) {
    case 'bool':
      return String(value.value);
    case 'number':
      return String(value.value);
    case 'symbol':
    case 'str':
      return value.value;
    case 'pair':
      return `(${value.first} . ${value.second})`;
    case 'callback':
      return `#<callback ${value.name}>`;
    case 'unrepresentable':
      return '#<unrepresentable>';
  }
}

function classificationCell(
  t: (key: string) => string,
  classified: grobInspectResult.ClassifiedDto,
): React.JSX.Element {
  switch (classified.kind) {
    case 'default':
      return <span className="lf-property-snapshot__classification">{t('propertyViewer.classificationDefault')}</span>;
    case 'modified':
      return (
        <span className="lf-property-snapshot__classification lf-property-snapshot__classification--modified">
          {t('propertyViewer.classificationModified')}: {formatPropertyValue(classified.value)}
        </span>
      );
    case 'computed':
      return (
        <span className="lf-property-snapshot__classification lf-property-snapshot__classification--computed">
          {t('propertyViewer.classificationComputed')}: {classified.callback_name}
        </span>
      );
  }
}

export function PropertySnapshotTable({
  buildId,
  grob,
  snapshot,
}: PropertySnapshotTableProps): React.JSX.Element {
  const { t } = useTranslation();
  const [expanded, setExpanded] = useState<string | null>(null);
  const [overrideTarget, setOverrideTarget] = useState<string | null>(null);
  // The lookup field's draft text, kept separate from the property actually being traced: typing
  // must not fire a `grob why` per keystroke, so the chain below only ever reads `lookup`, which
  // changes on submit.
  const [lookupDraft, setLookupDraft] = useState('');
  const [lookup, setLookup] = useState<string | null>(null);

  const rows = snapshot?.values ?? [];
  const ExpandedIcon = ICONS['chevron-down'];
  const CollapsedIcon = ICONS['chevron-right'];
  const ReferenceIcon = ICONS['book-open'];
  const OverrideIcon = ICONS.pencil;

  const submitLookup = (): void => {
    const name = lookupDraft.trim();
    if (name.length === 0) {
      return;
    }
    setLookup(name);
    // A row expanded in the table above and a lookup chain below would be two chains on screen for
    // two different properties; the one the user just asked for wins.
    setExpanded(null);
  };

  return (
    <>
      {rows.length === 0 ? (
        <p className="lf-property-snapshot__empty">{t('propertyViewer.noProperties')}</p>
      ) : (
        <table className="lf-property-snapshot">
          <thead>
            <tr>
              <th>{t('propertyViewer.propertyName')}</th>
              <th>{t('propertyViewer.propertyClassification')}</th>
              <th>
                <span className="lf-visually-hidden">{t('propertyViewer.propertyActions')}</span>
              </th>
            </tr>
          </thead>
          <tbody>
            {rows.map((entry) => {
              const isExpanded = expanded === entry.name;
              return (
                <Fragment key={entry.name}>
                  <tr className="lf-property-snapshot__row">
                    <td className="lf-property-snapshot__name">
                      {/* A real button: the provenance chain is behind it, and the keyboard and a
                          screen reader have to be able to open it and hear whether it is open. */}
                      <button
                        type="button"
                        className="lf-property-snapshot__disclosure"
                        aria-expanded={isExpanded}
                        onClick={() => {
                          setExpanded(isExpanded ? null : entry.name);
                        }}
                      >
                        {isExpanded ? (
                          <ExpandedIcon aria-hidden="true" />
                        ) : (
                          <CollapsedIcon aria-hidden="true" />
                        )}
                        <span>{entry.name}</span>
                      </button>
                    </td>
                    <td
                      onClick={() => {
                        setExpanded(isExpanded ? null : entry.name);
                      }}
                    >
                      {classificationCell(t, entry.classified)}
                    </td>
                    <td className="lf-property-snapshot__actions">
                      {/* Glyphs, named for assistive technology and on hover: spelled out on
                          every row, two stacked buttons doubled the height of the table. */}
                      <Button
                        variant="ghost"
                        size="sm"
                        isIconOnly
                        aria-label={t('docs.openReference')}
                        onPress={() => {
                          openCatalogEntry('property', entry.name);
                        }}
                      >
                        <span title={t('docs.openReference')}>
                          <ReferenceIcon aria-hidden="true" />
                        </span>
                      </Button>
                      <Button
                        variant="ghost"
                        size="sm"
                        isIconOnly
                        aria-label={t('overrideGenerator.title')}
                        onPress={() => {
                          setOverrideTarget(entry.name);
                        }}
                      >
                        <span title={t('overrideGenerator.title')}>
                          <OverrideIcon aria-hidden="true" />
                        </span>
                      </Button>
                    </td>
                  </tr>
                  {isExpanded && (
                    <tr className="lf-property-snapshot__provenance-row">
                      <td colSpan={3}>
                        <ProvenanceChainView
                          buildId={buildId}
                          grob={grob}
                          propertyPath={propertyPath(entry.name)}
                        />
                      </td>
                    </tr>
                  )}
                </Fragment>
              );
            })}
          </tbody>
        </table>
      )}

      <form
        className="lf-property-snapshot__lookup"
        onSubmit={(event) => {
          event.preventDefault();
          submitLookup();
        }}
      >
        {/* Completion and validation from the installed, version-matched catalogue: this field and the Override Generator behind it used to
            answer a typo exactly as they answered a real property — with an empty result. The
            suggestions are scoped to *this grob's* interface closure, which is what `\override`
            actually accepts. */}
        <PropertyNameField
          label={t('propertyViewer.lookupLabel')}
          description={t('propertyViewer.lookupDescription')}
          placeholder={t('propertyViewer.lookupPlaceholder')}
          value={lookupDraft}
          onChange={setLookupDraft}
          grob={grob['grob-type']}
        />
        <Button type="submit" isDisabled={lookupDraft.trim().length === 0}>
          {t('propertyViewer.lookupSubmit')}
        </Button>
      </form>

      {lookup !== null && (
        <section className="lf-property-snapshot__lookup-result">
          <header className="lf-property-snapshot__lookup-header">
            <h5>{t('propertyViewer.lookupHeading', { property: lookup })}</h5>
            <Button
              variant="ghost"
              onPress={() => {
                setOverrideTarget(lookup);
              }}
            >
              {t('overrideGenerator.title')}
            </Button>
            {/* The "click from a selected grob to its supported property catalog", from the
                other end: the property being traced, in the catalogue, with its type predicate and
                which interfaces bundle it — the two facts a user needs before writing a value for
                it. The first dotted segment is the property; the rest is a path into its value. */}
            <Button
              variant="ghost"
              onPress={() => {
                openCatalogEntry('property', propertyPath(lookup)[0] ?? lookup);
              }}
            >
              {t('catalog.showInCatalog')}
            </Button>
            <Button
              variant="ghost"
              onPress={() => {
                setLookup(null);
              }}
            >
              {t('propertyViewer.lookupClear')}
            </Button>
          </header>
          <ProvenanceChainView buildId={buildId} grob={grob} propertyPath={propertyPath(lookup)} />
        </section>
      )}

      {overrideTarget !== null && (
        <OverrideDialog
          key={overrideTarget}
          onClose={() => {
            setOverrideTarget(null);
          }}
          buildId={buildId}
          grob={grob}
          propertyPath={propertyPath(overrideTarget)}
        />
      )}
    </>
  );
}
