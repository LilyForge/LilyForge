// SPDX-License-Identifier: GPL-3.0-or-later

import { beforeEach, describe, expect, it, vi } from 'vitest';

import { locationOfHit, useDocsStore, type DocsHit } from './docsStore.js';

function client(request: ReturnType<typeof vi.fn>) {
  return { request } as never;
}

function hit(overrides: Partial<DocsHit> = {}): DocsHit {
  return {
    corpus: 'lilypond',
    manual: 'notation',
    title: '1.1 Writing pitches',
    page: 'notation/writing-pitches.html',
    anchor: 'writing-pitches',
    matched: 'text',
    term: null,
    snippet: 'This section discusses how to input pitches.',
    ...overrides,
  };
}

describe('docsStore', () => {
  beforeEach(() => {
    useDocsStore.getState().reset();
  });

  it('keeps "no manuals here" and "no manual says that" apart', async () => {
    const missing = vi.fn().mockResolvedValue({
      'toolchain-version': '2.26.0',
      roots: [],
      indexed: false,
      'from-cache': false,
      entries: 0,
      terms: 0,
      refused: [],
      advice: 'Most LilyPond packages do not include the manuals.',
    });
    await useDocsStore.getState().refresh(client(missing));

    expect(useDocsStore.getState().indexed).toBe(false);
    expect(useDocsStore.getState().advice).toContain('do not include the manuals');

    // The other empty state: there is an index, and nothing in it matched.
    const nothingMatched = vi
      .fn()
      .mockResolvedValue({ 'documentation-version': '2.26.0', total: 0, hits: [], indexed: true });
    useDocsStore.getState().setQuery({ text: 'ornithology' });
    await useDocsStore.getState().search(client(nothingMatched));

    expect(useDocsStore.getState().indexed).toBe(true);
    expect(useDocsStore.getState().hits).toHaveLength(0);
  });

  it('sends the query the panel composed and keeps the release the answer described', async () => {
    const request = vi.fn().mockResolvedValue({
      'documentation-version': '2.26.0',
      total: 12,
      hits: [hit()],
      indexed: true,
    });
    useDocsStore.getState().setQuery({ text: 'pitches', manual: 'notation' });
    await useDocsStore.getState().search(client(request));

    expect(request).toHaveBeenCalledWith('docs/search', {
      text: 'pitches',
      manual: 'notation',
      limit: 50,
    });
    expect(useDocsStore.getState().total).toBe(12);
    expect(useDocsStore.getState().documentationVersion).toBe('2.26.0');
  });

  it('opens the one place a symbol resolves to, and leaves several to the user', async () => {
    const one = vi
      .fn()
      .mockResolvedValue({ 'documentation-version': '2.26.0', total: 1, hits: [hit()], indexed: true });
    await useDocsStore.getState().showSymbol(client(one), '\\fixed');

    expect(one).toHaveBeenCalledWith('docs/symbol', { symbol: '\\fixed' });
    expect(useDocsStore.getState().current()?.anchor).toBe('writing-pitches');
    expect(useDocsStore.getState().resolvedSymbol).toBe('\\fixed');

    useDocsStore.getState().reset();
    const several = vi.fn().mockResolvedValue({
      'documentation-version': '2.26.0',
      total: 2,
      hits: [hit(), hit({ page: 'learning/absolute-note-names.html', anchor: 'absolute-note-names' })],
      indexed: true,
    });
    await useDocsStore.getState().showSymbol(client(several), '\\fixed');

    expect(useDocsStore.getState().hits).toHaveLength(2);
    expect(useDocsStore.getState().current()).toBeNull();
  });

  it('falls back to ranked search when the manuals do not index the contextual term', async () => {
    const request = vi
      .fn()
      .mockResolvedValueOnce({
        'documentation-version': '2.26.0',
        total: 0,
        hits: [],
        indexed: true,
      })
      .mockResolvedValueOnce({
        'documentation-version': '2.26.0',
        total: 1,
        hits: [hit({ matched: 'title' })],
        indexed: true,
      });

    await useDocsStore.getState().showSymbol(client(request), '\\writing-pitches');

    expect(request).toHaveBeenNthCalledWith(1, 'docs/symbol', { symbol: '\\writing-pitches' });
    expect(request).toHaveBeenNthCalledWith(2, 'docs/search', {
      text: 'writing-pitches',
      manual: null,
      // A symbol under the cursor is a LilyPond question: LilyForge's manual is not a candidate.
      corpus: 'lilypond',
      limit: 50,
    });
    expect(useDocsStore.getState().current()?.page).toBe('notation/writing-pitches.html');
  });

  it('walks back and forward without recording what it replays', () => {
    const store = useDocsStore.getState();
    const first = locationOfHit(hit());
    const second = locationOfHit(hit({ page: 'notation/rhythms.html', anchor: 'rhythms' }));
    const third = locationOfHit(hit({ page: 'learning/tutorial.html', anchor: 'tutorial' }));

    store.open(first);
    store.open(second);
    store.open(third);
    expect(useDocsStore.getState().history).toHaveLength(3);
    expect(useDocsStore.getState().current()?.page).toBe('learning/tutorial.html');

    useDocsStore.getState().back();
    useDocsStore.getState().back();
    expect(useDocsStore.getState().current()?.page).toBe('notation/writing-pitches.html');
    // Going back must not append: otherwise Back twice becomes a loop between two pages, which is
    // the bug `navigationStore` records for the editor's own history.
    expect(useDocsStore.getState().history).toHaveLength(3);

    useDocsStore.getState().forward();
    expect(useDocsStore.getState().current()?.page).toBe('notation/rhythms.html');
  });

  it('truncates the future the user abandoned', () => {
    const store = useDocsStore.getState();
    store.open(locationOfHit(hit()));
    store.open(locationOfHit(hit({ page: 'notation/rhythms.html', anchor: 'rhythms' })));
    useDocsStore.getState().back();
    useDocsStore.getState().open(
      locationOfHit(hit({ page: 'usage/running.html', anchor: 'running' })),
    );

    expect(useDocsStore.getState().history.map((entry) => entry.page)).toEqual([
      'notation/writing-pitches.html',
      'usage/running.html',
    ]);
    expect(useDocsStore.getState().canGoForward()).toBe(false);
  });

  it('does not record the page it is already showing', () => {
    const store = useDocsStore.getState();
    const only = locationOfHit(hit());
    store.open(only);
    store.open({ ...only, title: 'the same section, reached from a different search' });

    expect(useDocsStore.getState().history).toHaveLength(1);
  });

  it('keeps which root is open and which manuals have contents', async () => {
    const request = vi.fn().mockResolvedValue({
      'toolchain-version': '2.26.0',
      roots: [],
      indexed: true,
      'from-cache': true,
      entries: 1349,
      terms: 3913,
      refused: [],
      'open-root': '/usr/share/doc/lilypond/html',
      manuals: [
        { name: 'notation', corpus: 'lilypond', 'contents-page': 'notation/notation_toc.html' },
        { name: 'lilyforge', corpus: 'lilyforge', 'contents-page': 'index.html' },
      ],
    });
    await useDocsStore.getState().refresh(client(request));

    expect(useDocsStore.getState().openRoot).toBe('/usr/share/doc/lilypond/html');
    const notation = useDocsStore.getState().manuals.find((manual) => manual.name === 'notation');
    expect(notation).toBeDefined();
    if (notation) {
      useDocsStore.getState().openContents(notation);
    }
    expect(useDocsStore.getState().current()).toMatchObject({
      corpus: 'lilypond',
      page: 'notation/notation_toc.html',
      anchor: '',
    });

    useDocsStore.getState().openLilyForgeManual();
    expect(useDocsStore.getState().current()).toMatchObject({
      corpus: 'lilyforge',
      page: 'index.html',
    });
  });

  it("opens LilyForge's manual even before the status has answered", () => {
    useDocsStore.getState().openLilyForgeManual();
    expect(useDocsStore.getState().current()).toMatchObject({
      corpus: 'lilyforge',
      page: 'index.html',
      manual: 'lilyforge',
    });
  });

  it('tells two corpora apart even at the same address', () => {
    const store = useDocsStore.getState();
    store.open(locationOfHit(hit({ corpus: 'lilypond', page: 'index.html', anchor: '' })));
    store.open(locationOfHit(hit({ corpus: 'lilyforge', page: 'index.html', anchor: '' })));

    expect(useDocsStore.getState().history).toHaveLength(2);
  });

  it('selects a root, and forgets what belonged to the tree that was open', async () => {
    useDocsStore.getState().open(locationOfHit(hit()));
    useDocsStore.setState({
      hits: [hit()],
      section: { corpus: 'lilypond', manual: 'notation', title: 't', page: 'p', anchor: 'a', examples: [], references: [] },
      findHits: [hit()],
    });
    const request = vi.fn().mockResolvedValue({
      roots: [],
      indexed: true,
      'from-cache': false,
      entries: 900,
      terms: 3000,
      refused: [],
      'open-root': '/opt/docs-2.24/share/doc/lilypond/html',
      manuals: [],
    });

    await useDocsStore.getState().selectRoot(client(request), '/opt/docs-2.24/share/doc/lilypond/html');

    expect(request).toHaveBeenCalledWith('docs/select-root', {
      path: '/opt/docs-2.24/share/doc/lilypond/html',
    });
    expect(useDocsStore.getState().openRoot).toBe('/opt/docs-2.24/share/doc/lilypond/html');
    expect(useDocsStore.getState().hits).toHaveLength(0);
    expect(useDocsStore.getState().section).toBeNull();
    expect(useDocsStore.getState().findHits).toHaveLength(0);
  });

  it('asks for the section by its address and drops an answer that arrives after the reader left', async () => {
    const section = {
      corpus: 'lilypond',
      manual: 'notation',
      title: '1.1.1 Absolute octave entry',
      page: 'notation/writing-pitches.html',
      anchor: 'absolute-octave-entry',
      examples: ['{\n  c4\n}'],
      references: [
        { name: 'NoteHead', page: 'internals/notehead.html', catalog: [{ kind: 'grob', name: 'NoteHead' }] },
      ],
    };
    let answer: ((value: unknown) => void) | undefined;
    const request = vi.fn().mockReturnValue(
      new Promise((resolve) => {
        answer = resolve;
      }),
    );

    useDocsStore.getState().open(locationOfHit(hit({ anchor: 'absolute-octave-entry' })));
    const pending = useDocsStore.getState().loadSection(client(request));
    expect(request).toHaveBeenCalledWith('docs/section', {
      corpus: 'lilypond',
      page: 'notation/writing-pitches.html',
      anchor: 'absolute-octave-entry',
    });

    // The reader moves on before the bridge answers.
    useDocsStore.getState().open(locationOfHit(hit({ page: 'notation/rhythms.html', anchor: 'rhythms' })));
    answer?.({ section, 'catalog-version': '2.26.0', 'catalog-exact-version': true });
    await pending;
    expect(useDocsStore.getState().section).toBeNull();

    // Asked again where the answer belongs, it is kept.
    useDocsStore.getState().back();
    const kept = vi
      .fn()
      .mockResolvedValue({ section, 'catalog-version': '2.24.4', 'catalog-exact-version': false });
    await useDocsStore.getState().loadSection(client(kept));
    expect(useDocsStore.getState().section?.examples).toEqual(['{\n  c4\n}']);
    expect(useDocsStore.getState().catalogVersion).toBe('2.24.4');
    expect(useDocsStore.getState().catalogExactVersion).toBe(false);
  });

  it('finds within the page being shown, and nowhere else', async () => {
    const empty = vi.fn();
    useDocsStore.getState().setFindText('pitch');
    await useDocsStore.getState().findInPage(client(empty));
    expect(empty).not.toHaveBeenCalled();

    useDocsStore
      .getState()
      .open(locationOfHit(hit({ corpus: 'lilyforge', manual: 'lilyforge', page: 'user-guide/snippets.html', anchor: '' })));
    const request = vi.fn().mockResolvedValue({ total: 1, hits: [hit({ corpus: 'lilyforge' })], indexed: false });
    useDocsStore.getState().setFindText('quick insert');
    await useDocsStore.getState().findInPage(client(request));

    expect(request).toHaveBeenCalledWith('docs/search', {
      text: 'quick insert',
      manual: null,
      page: 'user-guide/snippets.html',
      corpus: 'lilyforge',
      limit: 50,
    });
    expect(useDocsStore.getState().findHits).toHaveLength(1);

    // Going somewhere else clears what find was looking for, so the field does not describe a
    // page that is no longer shown.
    useDocsStore.getState().open(locationOfHit(hit()));
    expect(useDocsStore.getState().findText).toBe('');
    useDocsStore.getState().back();

    const cleared = vi.fn();
    useDocsStore.getState().setFindText('   ');
    await useDocsStore.getState().findInPage(client(cleared));
    expect(cleared).not.toHaveBeenCalled();
    expect(useDocsStore.getState().findHits).toHaveLength(0);
  });

  it('has nowhere to go before anything is opened', () => {
    expect(useDocsStore.getState().current()).toBeNull();
    expect(useDocsStore.getState().canGoBack()).toBe(false);
    expect(useDocsStore.getState().canGoForward()).toBe(false);
    useDocsStore.getState().back();
    useDocsStore.getState().forward();
    expect(useDocsStore.getState().index).toBe(-1);
  });
});
