// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The documentation browser: the installed LilyPond manuals and LilyForge's own,
 * searched and read without leaving the IDE.
 *
 * # The page is the manual's own HTML
 *
 * Rendered in a frame served by `lilyforge-docs://`, not re-implemented. A page of the Notation
 * Reference is short prose plus an *engraved* example image, so a structured renderer would still
 * have to serve those images — it would pay for the protocol and reimplement Texinfo as well
 * (`docs/DOCUMENTATION-SERVICE.md` §4). Qualification confirmed both engines frame
 * the scheme. LilyForge's manual is served by the same scheme, rendered in Rust from the book the
 * application embeds, under the same policy.
 *
 * `sandbox="allow-same-origin"` and nothing else: no scripts, no forms, no popups, no navigating
 * the top window. The `allow-same-origin` is **required**, not a relaxation — a sandboxed document
 * with an opaque origin would make its own `img-src 'self'` match nothing, and the engraved
 * examples every manual page carries would silently fail to load.
 *
 * # What Back and Forward mean here
 *
 * The panel's own navigations: a search result opened, a symbol resolved, a contents page, a
 * reference, a history entry replayed. A link the reader follows *inside* the page moves the frame
 * itself, and the panel cannot see it — the frame is a different origin, which is the whole point
 * of the policy that makes framing a user-chosen directory safe. So Back returns to the last place
 * the panel opened, not to the previous page within a chain of in-page links. Said here because a
 * reader will eventually notice, and a surprise that is written down is a limitation rather than a
 * bug.
 *
 * # Why in-page find lists sections rather than highlighting words
 *
 * For the same reason: the panel cannot reach into a document of another origin that runs no
 * script. Find asks the index which sections of the page being shown match, and jumps to one —
 * the granularity the index has. The webview's own find, where a platform offers one, still works
 * inside the frame.
 *
 * # What sits beside the page
 *
 * The section's verbatim examples, each copyable and insertable at the editor's cursor as one plain
 * edit (`insertExample.ts`), and its links into the Internals Reference — opened as the
 * version-matched catalogue entry where the catalogue holds that exact name, and as the Internals
 * Reference page itself where it does not. Both come from `docs/section`, never from reading the
 * frame.
 */

import { useCallback, useEffect, useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import type { TFunction } from 'i18next';
import type { IDockviewPanelProps } from 'dockview-react';

import { useBridgeClient } from '../bridge/BridgeContext.js';
import { openCatalogEntry } from '../catalog/openCatalogEntry.js';
import { Button, Input, Select } from '../design-system/primitives/index.js';
import { EmptyState, StatusChip } from '../design-system/composites/index.js';
import { ICONS } from '../design-system/icons.js';
import { useActiveEditorStore } from '../editor/tabs/activeEditorStore.js';
import { useTabsStore } from '../editor/tabs/tabsStore.js';
import { useNotificationsStore } from '../stores/notificationsStore.js';
import type { CatalogKind } from '../stores/catalogStore.js';
import {
  locationOfHit,
  useDocsStore,
  type DocsHit,
  type DocsManual,
  type DocsSection,
} from '../stores/docsStore.js';
import { documentationUrl } from './docsUrl.js';
import { insertExample } from './insertExample.js';
import './DocsPanel.css';

const BackIcon = ICONS['arrow-left'];
const ForwardIcon = ICONS['arrow-right'];
const ContentsIcon = ICONS.contents;
const CopyIcon = ICONS.copy;
const InsertIcon = ICONS['insert-at-cursor'];

/** How long a query field must be quiet before searching. The index is in-process and a search
 * over the real manuals measures under seven milliseconds, so this exists to stop a request per
 * keystroke rather than to hide latency. */
const DEBOUNCE_MS = 150;

/** The manuals a search can be restricted to, in the order a reader meets them. `''` is every
 * manual, LilyPond's and LilyForge's. */
const MANUALS = [
  '',
  'learning',
  'notation',
  'usage',
  'essay',
  'extending',
  'music-glossary',
  'web',
  'changes',
  'lilyforge',
] as const;

/** The catalogue's closed set of kinds — a reference naming anything else is not opened as one. */
const CATALOG_KINDS = new Set<string>(['grob', 'property', 'interface', 'context']);

export function DocsPanel(_props: IDockviewPanelProps): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const text = useDocsStore((store) => store.text);
  const manual = useDocsStore((store) => store.manual);
  const hits = useDocsStore((store) => store.hits);
  const total = useDocsStore((store) => store.total);
  const indexed = useDocsStore((store) => store.indexed);
  const advice = useDocsStore((store) => store.advice);
  const status = useDocsStore((store) => store.status);
  const documentationVersion = useDocsStore((store) => store.documentationVersion);
  const roots = useDocsStore((store) => store.roots);
  const openRoot = useDocsStore((store) => store.openRoot);
  const manuals = useDocsStore((store) => store.manuals);
  const resolvedSymbol = useDocsStore((store) => store.resolvedSymbol);
  const history = useDocsStore((store) => store.history);
  const index = useDocsStore((store) => store.index);
  const section = useDocsStore((store) => store.section);
  const catalogVersion = useDocsStore((store) => store.catalogVersion);
  const catalogExactVersion = useDocsStore((store) => store.catalogExactVersion);
  const find = useDocsStore((store) => store.findText);
  const findHits = useDocsStore((store) => store.findHits);
  const setQuery = useDocsStore((store) => store.setQuery);
  const search = useDocsStore((store) => store.search);
  const refresh = useDocsStore((store) => store.refresh);
  const open = useDocsStore((store) => store.open);
  const back = useDocsStore((store) => store.back);
  const forward = useDocsStore((store) => store.forward);
  const selectRoot = useDocsStore((store) => store.selectRoot);
  const openContents = useDocsStore((store) => store.openContents);
  const loadSection = useDocsStore((store) => store.loadSection);
  const setFindText = useDocsStore((store) => store.setFindText);
  const findInPage = useDocsStore((store) => store.findInPage);

  const current = index >= 0 ? (history[index] ?? null) : null;
  const canGoBack = index > 0;
  const canGoForward = index >= 0 && index < history.length - 1;

  // Ask once what is installed. A tree with no manuals is the ordinary case, not an error, and the
  // panel's shape depends on which of the two empty states it is in.
  useEffect(() => {
    if (client) {
      void refresh(client);
    }
  }, [client, refresh]);

  useEffect(() => {
    // A symbol lookup puts the symbol in the field *and* answers it; searching the same text again
    // would replace the places the manuals index it with a ranked list and lose the candidates.
    if (!client || text.trim() === '' || text === resolvedSymbol) {
      return;
    }
    const timer = setTimeout(() => {
      void search(client);
    }, DEBOUNCE_MS);
    return () => {
      clearTimeout(timer);
    };
  }, [client, search, text, manual, openRoot, resolvedSymbol]);

  // What the section being shown carries. Keyed by its address, so an answer is asked for once per
  // place the reader goes, and the store drops one that arrives after they have left.
  const currentKey = current ? `${current.corpus}:${current.page}#${current.anchor}` : null;
  useEffect(() => {
    if (client && currentKey) {
      void loadSection(client);
    }
  }, [client, currentKey, loadSection]);

  useEffect(() => {
    if (!client || !currentKey) {
      return;
    }
    const timer = setTimeout(() => {
      void findInPage(client);
    }, DEBOUNCE_MS);
    return () => {
      clearTimeout(timer);
    };
  }, [client, currentKey, find, findInPage]);

  const manualOptions = useMemo(
    () =>
      MANUALS.map((value) => ({
        id: value,
        label: manualLabel(value, t),
      })),
    [t],
  );

  const htmlRoots = useMemo(() => roots.filter((root) => root.format === 'html'), [roots]);
  const openRootEntry = htmlRoots.find((root) => root.path === openRoot) ?? htmlRoots[0];
  const rootOptions = useMemo(
    () =>
      htmlRoots.map((root) => ({
        id: root.path,
        label: t('docs.rootOption', {
          version: root.version ?? t('docs.versionUnstated'),
          path: root.path,
        }),
      })),
    [htmlRoots, t],
  );

  // The manual whose contents a reader most plausibly wants: the one the search is restricted to,
  // else the one being read, else LilyForge's own, which is always there.
  const contentsManual: DocsManual | undefined =
    manuals.find((candidate) => candidate.name === manual)
    ?? manuals.find((candidate) => candidate.name === current?.manual)
    ?? manuals.find((candidate) => candidate.corpus === 'lilyforge');

  const openHit = useCallback(
    (hit: DocsHit | undefined) => {
      if (hit) {
        open(locationOfHit(hit));
      }
    },
    [open],
  );

  const frameUrl = current
    ? documentationUrl(current.page, current.anchor, undefined, current.corpus)
    : null;

  return (
    <div className="lf-docs">
      <div className="lf-panel-toolbar lf-docs__toolbar">
        <Button
          variant="ghost"
          size="sm"
          isIconOnly
          aria-label={t('docs.back')}
          isDisabled={!canGoBack}
          onPress={back}
        >
          <BackIcon aria-hidden="true" />
        </Button>
        <Button
          variant="ghost"
          size="sm"
          isIconOnly
          aria-label={t('docs.forward')}
          isDisabled={!canGoForward}
          onPress={forward}
        >
          <ForwardIcon aria-hidden="true" />
        </Button>
        <Input
          variant="bare"
          icon="search"
          className="lf-docs__search"
          label={t('docs.search')}
          placeholder={t('docs.searchPlaceholder')}
          value={text}
          onChange={(value) => {
            setQuery({ text: value });
          }}
        />
        <Select
          variant="bare"
          label={t('docs.manual')}
          items={manualOptions}
          value={manual ?? ''}
          onChange={(key) => {
            setQuery({ manual: String(key) === '' ? null : String(key) });
          }}
        />
        <Button
          variant="ghost"
          size="sm"
          isIconOnly
          aria-label={
            contentsManual
              ? t('docs.contentsOf', { manual: manualLabel(contentsManual.name, t) })
              : t('docs.contents')
          }
          isDisabled={!contentsManual?.['contents-page']}
          onPress={() => {
            if (contentsManual) {
              openContents(contentsManual);
            }
          }}
        >
          <ContentsIcon aria-hidden="true" />
        </Button>
        {htmlRoots.length > 1 && client ? (
          <Select
            variant="bare"
            label={t('docs.root')}
            items={rootOptions}
            value={openRootEntry?.path ?? ''}
            onChange={(key) => {
              void selectRoot(client, String(key));
            }}
          />
        ) : null}
        {openRootEntry ? (
          <StatusChip
            tone={openRootEntry['matches-toolchain'] ? 'info' : 'warning'}
            label={t('docs.version', {
              version: documentationVersion ?? openRootEntry.version ?? t('docs.versionUnstated'),
            })}
            detail={openRootEntry['version-match']}
          />
        ) : null}
      </div>

      <div className="lf-docs__body">
        <div className="lf-docs__side">
          {status === 'loaded' && !indexed ? (
            <div className="lf-docs__advice" role="note">
              <p className="lf-docs__advice-title">{t('docs.noManuals')}</p>
              <p className="lf-docs__advice-hint">{advice ?? t('docs.noManualsHint')}</p>
            </div>
          ) : null}
          {resolvedSymbol && hits.length > 1 && !current ? (
            <p className="lf-docs__candidates" role="status">
              {t('docs.candidates', { symbol: resolvedSymbol, count: hits.length })}
            </p>
          ) : null}
          <ol className="lf-docs__results" aria-label={t('docs.results')}>
            {hits.map((hit) => (
              <li key={`${hit.corpus}:${hit.page}#${hit.anchor}`}>
                <button
                  type="button"
                  className={
                    current?.corpus === hit.corpus
                    && current.page === hit.page
                    && current.anchor === hit.anchor
                      ? 'lf-docs__result lf-docs__result--current'
                      : 'lf-docs__result'
                  }
                  onClick={() => {
                    openHit(hit);
                  }}
                >
                  <span className="lf-docs__result-title">{hit.title}</span>
                  <span className="lf-docs__result-manual">{manualLabel(hit.manual, t)}</span>
                  {/* Why this section is in the list — an index term the manual's own author
                      wrote, a title, or the body text. */}
                  <span className="lf-docs__result-matched">{t(`docs.matched.${hit.matched}`)}</span>
                  <span className="lf-docs__result-snippet">{hit.snippet}</span>
                </button>
              </li>
            ))}
            {hits.length === 0 ? (
              <li className="lf-docs__results-empty">
                {t(text.trim() === '' ? 'docs.searchPrompt' : 'docs.noMatch')}
              </li>
            ) : null}
            {total > hits.length ? (
              <li className="lf-docs__results-more">{t('docs.more', { count: total - hits.length })}</li>
            ) : null}
          </ol>
        </div>

        <div className="lf-docs__page">
          {frameUrl && current ? (
            <>
              <div className="lf-docs__page-bar">
                <span className="lf-docs__page-title">{current.title}</span>
                <Input
                  variant="bare"
                  icon="search"
                  className="lf-docs__find"
                  label={t('docs.find')}
                  placeholder={t('docs.findPlaceholder')}
                  value={find}
                  onChange={setFindText}
                />
              </div>
              {find.trim() !== '' ? (
                <ol className="lf-docs__find-results" aria-label={t('docs.findResults')}>
                  {findHits.map((hit) => (
                    <li key={hit.anchor}>
                      <button
                        type="button"
                        className="lf-docs__find-result"
                        onClick={() => {
                          openHit(hit);
                        }}
                      >
                        <span className="lf-docs__result-title">{hit.title}</span>
                        <span className="lf-docs__result-snippet">{hit.snippet}</span>
                      </button>
                    </li>
                  ))}
                  {findHits.length === 0 ? (
                    <li className="lf-docs__results-empty">{t('docs.findNone')}</li>
                  ) : null}
                </ol>
              ) : null}
              <iframe
                className="lf-docs__frame"
                title={t('docs.frameTitle', { title: current.title })}
                src={frameUrl}
                /* See this module's own note: `allow-same-origin` is what keeps the served
                   policy's `img-src 'self'` meaningful, and nothing else is granted. */
                sandbox="allow-same-origin"
              />
              {section ? (
                <SectionDetails
                  section={section}
                  catalogVersion={catalogVersion}
                  catalogExactVersion={catalogExactVersion}
                  onOpenInternals={(name, page) => {
                    open({ corpus: 'lilypond', page, anchor: '', title: name, manual: 'internals' });
                  }}
                />
              ) : null}
            </>
          ) : (
            <EmptyState icon="book" message={t('docs.nothingOpen')} hint={t('docs.nothingOpenHint')} />
          )}
        </div>
      </div>
    </div>
  );
}

/** A manual's name as a reader sees it: LilyForge's is a product name, LilyPond's are the short
 * names the manuals themselves use, and `''` is all of them. */
function manualLabel(name: string, t: TFunction): string {
  if (name === '') {
    return t('docs.allManuals');
  }
  return name === 'lilyforge' ? t('docs.lilyforgeManual') : name;
}

interface SectionDetailsProps {
  section: DocsSection;
  catalogVersion: string | null;
  catalogExactVersion: boolean;
  onOpenInternals: (name: string, page: string) => void;
}

/** The section's examples and references, beside the page they belong to. */
function SectionDetails({
  section,
  catalogVersion,
  catalogExactVersion,
  onOpenInternals,
}: SectionDetailsProps): React.JSX.Element | null {
  const { t } = useTranslation();
  const push = useNotificationsStore((store) => store.push);
  // Re-evaluated when the active editor changes, so *Insert* is offered exactly when there is
  // somewhere to insert.
  const activeGroupId = useTabsStore((store) => store.activeGroupId);
  const editor = useActiveEditorStore((store) => store.editors[activeGroupId]);
  const canInsert = Boolean(editor?.getModel()) && editor?.getRawOptions().readOnly !== true;

  if (section.examples.length === 0 && section.references.length === 0) {
    return null;
  }

  return (
    <section className="lf-docs__details" aria-label={t('docs.details', { title: section.title })}>
      {section.examples.length > 0 ? (
        <div className="lf-docs__examples">
          <h3 className="lf-docs__details-heading">
            {t('docs.examples', { count: section.examples.length })}
          </h3>
          <ol className="lf-docs__example-list">
            {section.examples.map((example, position) => (
              // Position is the identity: the same source can legitimately be printed twice.
              <li key={position} className="lf-docs__example">
                <pre className="lf-docs__example-source">{example}</pre>
                <div className="lf-docs__example-actions">
                  <Button
                    variant="ghost"
                    size="sm"
                    onPress={() => {
                      void navigator.clipboard.writeText(example).then(() => {
                        push({ level: 'info', title: t('docs.copied') });
                      });
                    }}
                  >
                    <CopyIcon aria-hidden="true" />
                    {t('docs.copyExample')}
                  </Button>
                  <Button
                    variant="ghost"
                    size="sm"
                    isDisabled={!canInsert}
                    onPress={() => {
                      if (!insertExample(example)) {
                        push({ level: 'warning', title: t('docs.insertUnavailable') });
                      }
                    }}
                  >
                    <InsertIcon aria-hidden="true" />
                    {t('docs.insertExample')}
                  </Button>
                </div>
              </li>
            ))}
          </ol>
        </div>
      ) : null}
      {section.references.length > 0 ? (
        <div className="lf-docs__references">
          <h3 className="lf-docs__details-heading">{t('docs.references')}</h3>
          {catalogVersion && !catalogExactVersion ? (
            <p className="lf-docs__catalog-note">
              {t('docs.catalogApproximate', { version: catalogVersion })}
            </p>
          ) : null}
          <ul className="lf-docs__reference-list">
            {section.references.flatMap((reference) =>
              reference.catalog.length > 0
                ? reference.catalog
                    .filter((target) => CATALOG_KINDS.has(target.kind))
                    .map((target) => (
                      <li key={`${reference.page}:${target.kind}`}>
                        <Button
                          variant="secondary"
                          size="sm"
                          onPress={() => {
                            openCatalogEntry(target.kind as CatalogKind, target.name);
                          }}
                        >
                          {t('docs.referenceKind', {
                            name: target.name,
                            kind: t(`docs.catalogKind.${target.kind}`),
                          })}
                        </Button>
                      </li>
                    ))
                : [
                    <li key={reference.page}>
                      <Button
                        variant="ghost"
                        size="sm"
                        onPress={() => {
                          onOpenInternals(reference.name, reference.page);
                        }}
                      >
                        {t('docs.referencePage', { name: reference.name })}
                      </Button>
                    </li>,
                  ],
            )}
          </ul>
        </div>
      ) : null}
    </section>
  );
}
