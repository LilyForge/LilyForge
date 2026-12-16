// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';

import { focusWorkbenchPanel } from '../shell/workbench/actions.js';
import { useDocsStore } from '../stores/docsStore.js';
import {
  contextualHelpTargetFromUri,
  parseContextualHelpTarget,
  openContextualHelp,
  searchManualsFor,
} from './contextualHelp.js';

vi.mock('../shell/workbench/actions.js', () => ({ focusWorkbenchPanel: vi.fn() }));

describe('contextual help targets', () => {
  it('decodes documentation and exact catalogue URIs', () => {
    expect(contextualHelpTargetFromUri('lilyforge-help://docs/symbol/fixed')).toEqual({
      kind: 'docs-symbol',
      symbol: 'fixed',
    });
    expect(contextualHelpTargetFromUri('lilyforge-help://catalog/property/bound-details')).toEqual({
      kind: 'catalog',
      'catalog-kind': 'property',
      name: 'bound-details',
    });
  });

  it('rejects remote, incomplete, and unknown catalogue targets', () => {
    expect(contextualHelpTargetFromUri('https://example.com/docs')).toBeNull();
    expect(contextualHelpTargetFromUri('lilyforge-help://docs/symbol')).toBeNull();
    expect(contextualHelpTargetFromUri('lilyforge-help://docs/symbol/%ZZ')).toBeNull();
    expect(contextualHelpTargetFromUri('lilyforge-help://docs/symbol/fixed/extra')).toBeNull();
    expect(contextualHelpTargetFromUri('lilyforge-help://docs/symbol/fixed?remote=true')).toBeNull();
    expect(parseContextualHelpTarget({ kind: 'catalog', 'catalog-kind': 'plugin', name: 'x' })).toBeNull();
  });

  it('decodes searches for names outside the command namespace', () => {
    expect(contextualHelpTargetFromUri('lilyforge-help://docs/search/instrumentName')).toEqual({
      kind: 'docs-search', query: 'instrumentName',
    });
    expect(parseContextualHelpTarget({ kind: 'docs-search', query: 'Note_heads_engraver' })).toEqual({
      kind: 'docs-search', query: 'Note_heads_engraver',
    });
    expect(parseContextualHelpTarget({ kind: 'docs-search', query: ' ' })).toBeNull();
    expect(contextualHelpTargetFromUri('lilyforge-help://docs/search/%20')).toBeNull();
    expect(contextualHelpTargetFromUri('lilyforge-help://docs/search/x/extra')).toBeNull();
  });

  it('routes a context property to the manuals without inventing a backslash command', () => {
    useDocsStore.getState().reset();
    useDocsStore.getState().setQuery({ text: 'old query', manual: 'usage' });

    openContextualHelp({ kind: 'docs-search', query: 'instrumentName' });

    expect(focusWorkbenchPanel).toHaveBeenCalledWith('documentation');
    expect(useDocsStore.getState().text).toBe('instrumentName');
    expect(useDocsStore.getState().manual).toBeNull();
  });
});

describe('from a catalogue entry to the manuals', () => {
  it('searches every manual for the name rather than opening a guessed section', () => {
    useDocsStore.getState().reset();
    useDocsStore.getState().setQuery({ text: 'old query', manual: 'usage' });

    searchManualsFor('NoteHead');

    expect(focusWorkbenchPanel).toHaveBeenCalledWith('documentation');
    expect(useDocsStore.getState().text).toBe('NoteHead');
    expect(useDocsStore.getState().manual).toBeNull();
    expect(useDocsStore.getState().current()).toBeNull();
  });
});
