// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The installed LilyPond manuals, as the IDE browses them.
 *
 * # Three states, not two
 *
 * A documentation panel has to tell apart *no manuals installed* from *no manual says that*, and
 * most installations are the first: the Homebrew LilyPond this project develops against ships no
 * documentation at all (`docs/DOCUMENTATION-SERVICE.md` §1.1). `docs/status` therefore reports
 * `indexed`, and an empty result carries `advice` — the text `lilytool` owns, so the panel and
 * `lilyforge docs` cannot tell a user two different things. This store keeps both facts rather
 * than inferring either from an empty hit list.
 *
 * # The history is this panel's own
 *
 * Deliberately not `navigation/navigationStore.ts`. That one records *source locations* and
 * replays them by opening files in the editor; this one records manual pages, which are not places
 * in the project and cannot be reopened by the same machinery. The semantics are borrowed from it
 * — going back does not record what it replays, and opening something new truncates the abandoned
 * future — because those are the two things a back button gets wrong.
 *
 * # Two corpora
 *
 * LilyForge's own manual is embedded in the application and answers even where no LilyPond manual
 * is installed; every location therefore carries its `corpus`, which is what decides the URL it is
 * framed at. The two are never merged into one address space.
 *
 * # What the page beside the frame is
 *
 * The frame is another origin with no script, so this store cannot read the page it shows. What it
 * shows beside it — the section's examples, its catalogue references, the matches of an in-page
 * find — is asked of the bridge by the location's address, and an answer that arrives after the
 * reader has moved on is dropped rather than shown against the wrong page.
 */

import { create } from 'zustand';
import type {
  docsSearch,
  docsSearchResult,
  docsSection,
  docsSectionResult,
  docsSelectRoot,
  docsStatusResult,
  docsSymbol,
} from '@lilyforge/lilybridge-client';
import { BridgeRequestError } from '@lilyforge/lilybridge-client';

import type { BridgeClient } from '../bridge/client.js';
import { log } from '../log.js';
import i18n from '../i18n/index.js';
import i18next from '../i18n/index.js';

export type DocsHit = docsSearchResult.DocsHitDto;
export type DocsRoot = docsStatusResult.DocsRootDto;
export type DocsManual = docsStatusResult.DocsManualDto;
export type DocsSection = docsSectionResult.DocsSectionDto;
export type DocsCorpus = docsSearchResult.DocsCorpusDto;

/** The page LilyForge's manual opens at when the status has not said — its table of contents. */
const LILYFORGE_CONTENTS = 'index.html';

/** One page of a manual, as the panel shows it. */
export interface DocsLocation {
  /** Which body of documentation it belongs to, which decides how `page` is addressed. */
  corpus: DocsCorpus;
  /** Relative to the manuals directory, as `DocsHitDto.page` is — or to LilyForge's manual. */
  page: string;
  /** The section within it, or `''` for the page itself. */
  anchor: string;
  /** What to show in the history and the header. */
  title: string;
  /** Which manual it belongs to. */
  manual: string;
}

/** How many hits the panel asks for. `total` reports what was cut. */
const LIMIT = 50;

/** Two locations are the same place when they name the same section of the same corpus. */
function sameLocation(left: DocsLocation, right: DocsLocation): boolean {
  return left.corpus === right.corpus && left.page === right.page && left.anchor === right.anchor;
}

/** The location a hit points at. */
export function locationOfHit(hit: DocsHit): DocsLocation {
  return {
    corpus: hit.corpus,
    page: hit.page,
    anchor: hit.anchor,
    title: hit.title,
    manual: hit.manual,
  };
}

export interface DocsStore {
  status: 'idle' | 'loading' | 'loaded' | 'error';
  /** Whether there is an index to search at all. */
  indexed: boolean;
  /** What to tell the user when there is not. */
  advice: string | null;
  /** Every tree found, for the header's "which manuals am I reading?" line. */
  roots: DocsRoot[];
  /** The release the documentation describes, when it states one. */
  documentationVersion: string | null;
  /** The release of the LilyPond it was found beside, when there is one. */
  toolchainVersion: string | null;
  /** The HTML root actually open — what the version selector shows. */
  openRoot: string | null;
  /** Every manual that can be opened at its own contents page. */
  manuals: DocsManual[];

  /** What was typed. */
  text: string;
  /** `null` is every manual. */
  manual: string | null;
  hits: DocsHit[];
  /** How many matched before `LIMIT` cut the list. */
  total: number;
  /** The term a symbol lookup resolved, so the panel can say why these results are here. */
  resolvedSymbol: string | null;

  /** Oldest first. */
  history: DocsLocation[];
  /** Index of the page being shown, or `-1` when nothing has been opened. */
  index: number;

  /** What the bridge knows about the section being shown: its examples and references. `null`
   * for nothing open, or a page the index does not cover. */
  section: DocsSection | null;
  /** The catalogue release the section's references were resolved against, and whether it is
   * the one the manual describes. */
  catalogVersion: string | null;
  catalogExactVersion: boolean;

  /** What in-page find is looking for, and the sections of the current page that match. */
  findText: string;
  findHits: DocsHit[];

  error: BridgeRequestError | null;

  /** The page being shown, derived from the history rather than stored beside it. */
  current: () => DocsLocation | null;
  canGoBack: () => boolean;
  canGoForward: () => boolean;

  refresh: (client: BridgeClient) => Promise<void>;
  setQuery: (query: { text?: string; manual?: string | null }) => void;
  search: (client: BridgeClient) => Promise<void>;
  /** The *Show Documentation for Symbol*: resolve through the map the manuals' own authors
   * wrote, and open the one place it names — or leave the candidates for the user to choose. */
  showSymbol: (client: BridgeClient, symbol: string) => Promise<void>;
  open: (location: DocsLocation) => void;
  back: () => void;
  forward: () => void;
  /** The version selector: open one of the HTML roots discovery found, or the best one. */
  selectRoot: (client: BridgeClient, path: string | null) => Promise<void>;
  /** Open a manual at its own table of contents. */
  openContents: (manual: DocsManual) => void;
  /** The *Open LilyForge Manual*. */
  openLilyForgeManual: () => void;
  /** The offline example: selection, provenance, a verified override and undo. */
  openInspectionTour: () => void;
  /** Ask the bridge what the section being shown carries. */
  loadSection: (client: BridgeClient) => Promise<void>;
  /** What in-page find is looking for. Cleared whenever the reader goes somewhere else. */
  setFindText: (text: string) => void;
  /** The in-page find: `findText` over the sections of the page being shown. */
  findInPage: (client: BridgeClient) => Promise<void>;
  reset: () => void;
}

/** The part of a `docs/status` answer the store keeps. */
function statusFields(status: docsStatusResult.DocsStatusResultDto) {
  return {
    indexed: status.indexed,
    advice: status.advice ?? null,
    roots: status.roots,
    toolchainVersion: status['toolchain-version'] ?? null,
    openRoot: status['open-root'] ?? null,
    manuals: status.manuals,
  };
}

/** What stops describing the page once the reader is somewhere else. */
const LEFT_THE_PAGE = {
  section: null,
  catalogVersion: null,
  catalogExactVersion: false,
  findText: '',
  findHits: [],
};

const INITIAL = {
  status: 'idle' as const,
  indexed: false,
  advice: null,
  roots: [],
  documentationVersion: null,
  toolchainVersion: null,
  openRoot: null,
  manuals: [],
  text: '',
  manual: null,
  hits: [],
  total: 0,
  resolvedSymbol: null,
  history: [],
  index: -1,
  section: null,
  catalogVersion: null,
  catalogExactVersion: false,
  findText: '',
  findHits: [],
  error: null,
};

export const useDocsStore = create<DocsStore>((set, get) => ({
  ...INITIAL,

  current: () => {
    const { history, index } = get();
    return index >= 0 ? (history[index] ?? null) : null;
  },
  canGoBack: () => get().index > 0,
  canGoForward: () => get().index >= 0 && get().index < get().history.length - 1,

  refresh: async (client) => {
    set({ status: 'loading', error: null });
    try {
      const status = await client.request<null, docsStatusResult.DocsStatusResultDto>(
        'docs/status',
        null,
      );
      set({ status: 'loaded', ...statusFields(status) });
    } catch (error: unknown) {
      log.error('docs', 'documentation status failed', error);
      set({
        status: 'error',
        indexed: false,
        roots: [],
        error: error instanceof BridgeRequestError ? error : null,
      });
    }
  },

  setQuery: (query) => {
    set({
      text: query.text ?? get().text,
      manual: query.manual === undefined ? get().manual : query.manual,
    });
  },

  search: async (client) => {
    const { text, manual } = get();
    set({ status: 'loading', error: null, resolvedSymbol: null });
    try {
      const result = await client.request<
        docsSearch.DocsSearchParamsDto,
        docsSearchResult.DocsSearchResultDto
      >('docs/search', { text, manual, limit: LIMIT });
      set({
        status: 'loaded',
        indexed: result.indexed,
        hits: result.hits,
        total: result.total,
        documentationVersion: result['documentation-version'] ?? null,
      });
    } catch (error: unknown) {
      log.error('docs', 'documentation search failed', error);
      set({
        status: 'error',
        hits: [],
        total: 0,
        error: error instanceof BridgeRequestError ? error : null,
      });
    }
  },

  showSymbol: async (client, symbol) => {
    set({ status: 'loading', error: null, text: symbol, resolvedSymbol: symbol });
    try {
      const result = await client.request<
        docsSymbol.DocsSymbolParamsDto,
        docsSearchResult.DocsSearchResultDto
      >('docs/symbol', { symbol });
      let shown = result;
      // The manuals' index spells commands with a leading backslash, while catalogue/property
      // names and some generated indexes do not. A direct contextual lookup may therefore have
      // no symbol hit even though the manual contains the term. Fall back to the same ranked
      // full-text search the visible search box uses; this is explicitly a candidate list, never
      // a guessed page.
      if (result.indexed && result.hits.length === 0) {
        shown = await client.request<
          docsSearch.DocsSearchParamsDto,
          docsSearchResult.DocsSearchResultDto
        >('docs/search', {
          text: symbol.replace(/^\\/, ''),
          manual: null,
          // A symbol under the cursor is a LilyPond question; LilyForge's manual is not a
          // candidate for what `\partCombine` means.
          corpus: 'lilypond',
          limit: LIMIT,
        });
      }
      set({
        status: 'loaded',
        indexed: shown.indexed,
        hits: shown.hits,
        total: shown.total,
        documentationVersion: shown['documentation-version'] ?? null,
      });
      // One place: go there. Several: the manuals index this symbol more than once, and choosing
      // for the user would be guessing which occurrence they meant.
      const [only] = shown.hits;
      if (only && shown.hits.length === 1) {
        get().open(locationOfHit(only));
      }
    } catch (error: unknown) {
      log.error('docs', 'documentation symbol lookup failed', error);
      set({
        status: 'error',
        hits: [],
        total: 0,
        error: error instanceof BridgeRequestError ? error : null,
      });
    }
  },

  open: (location) => {
    const { history, index } = get();
    const currently = index >= 0 ? history[index] : undefined;
    if (currently && sameLocation(currently, location)) {
      return;
    }
    // Everything after the current entry is a future the user abandoned by going somewhere else.
    const kept = history.slice(0, index + 1);
    kept.push(location);
    set({ history: kept, index: kept.length - 1, ...LEFT_THE_PAGE });
  },

  back: () => {
    if (get().canGoBack()) {
      set({ index: get().index - 1, ...LEFT_THE_PAGE });
    }
  },

  forward: () => {
    if (get().canGoForward()) {
      set({ index: get().index + 1, ...LEFT_THE_PAGE });
    }
  },

  selectRoot: async (client, path) => {
    set({ status: 'loading', error: null });
    try {
      const status = await client.request<
        docsSelectRoot.DocsSelectRootParamsDto,
        docsStatusResult.DocsStatusResultDto
      >('docs/select-root', { path });
      // Another release's manuals: what was shown, found and resolved belonged to the tree that
      // is no longer open.
      set({
        status: 'loaded',
        ...statusFields(status),
        hits: [],
        total: 0,
        documentationVersion: null,
        ...LEFT_THE_PAGE,
      });
    } catch (error: unknown) {
      log.error('docs', 'selecting a documentation root failed', error);
      set({ status: 'error', error: error instanceof BridgeRequestError ? error : null });
    }
  },

  openContents: (manual) => {
    if (!manual['contents-page']) {
      return;
    }
    get().open({
      corpus: manual.corpus,
      page: manual['contents-page'],
      anchor: '',
      title: manual.name,
      manual: manual.name,
    });
  },

  openLilyForgeManual: () => {
    const manual = get().manuals.find((candidate) => candidate.corpus === 'lilyforge');
    get().open({
      corpus: 'lilyforge',
      page: manual?.['contents-page'] ?? LILYFORGE_CONTENTS,
      anchor: '',
      title: i18next.t('docs.lilyforgeManualTitle'),
      manual: 'lilyforge',
    });
  },

  openInspectionTour: () => {
    get().open({
      corpus: 'lilyforge',
      page: 'user-guide/inspection-tour.html',
      anchor: '',
      title: i18n.t('onboarding.inspectionTour'),
      manual: 'lilyforge',
    });
  },

  loadSection: async (client) => {
    const location = get().current();
    if (!location) {
      set({ section: null });
      return;
    }
    try {
      const result = await client.request<
        docsSection.DocsSectionParamsDto,
        docsSectionResult.DocsSectionResultDto
      >('docs/section', { corpus: location.corpus, page: location.page, anchor: location.anchor });
      const still = get().current();
      if (!still || !sameLocation(still, location)) {
        return;
      }
      set({
        section: result.section ?? null,
        catalogVersion: result['catalog-version'] ?? null,
        catalogExactVersion: result['catalog-exact-version'],
      });
    } catch (error: unknown) {
      log.error('docs', 'documentation section lookup failed', error);
      set({ section: null });
    }
  },

  setFindText: (text) => {
    set({ findText: text });
  },

  findInPage: async (client) => {
    const location = get().current();
    const text = get().findText;
    if (!location || text.trim() === '') {
      set({ findHits: [] });
      return;
    }
    try {
      const result = await client.request<
        docsSearch.DocsSearchParamsDto,
        docsSearchResult.DocsSearchResultDto
      >('docs/search', {
        text,
        manual: null,
        page: location.page,
        corpus: location.corpus,
        limit: LIMIT,
      });
      const still = get().current();
      if (!still || !sameLocation(still, location) || get().findText !== text) {
        return;
      }
      set({ findHits: result.hits });
    } catch (error: unknown) {
      log.error('docs', 'in-page find failed', error);
      set({ findHits: [] });
    }
  },

  reset: () => {
    set({ ...INITIAL });
  },
}));
