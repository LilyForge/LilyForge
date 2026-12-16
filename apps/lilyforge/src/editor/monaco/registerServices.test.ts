// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
// Monaco exposes this runtime registry through its ESM exports but publishes no declaration for
// the internal module. Keep the deliberately tiny shape used by this regression test local.
// @ts-expect-error -- no upstream declaration for this exported runtime module.
import { EditorExtensionsRegistry } from 'monaco-editor/editor/browser/editorExtensions.js';
import './registerServices.js';

const registry = EditorExtensionsRegistry as {
  getEditorContributions: () => { id: string }[];
  getEditorActions: () => { id: string }[];
};

describe('Monaco service registration', () => {
  it('loads the suggestion controller and its manual trigger action', () => {
    expect(
      registry.getEditorContributions().some(
        (contribution) => contribution.id === 'editor.contrib.suggestController',
      ),
    ).toBe(true);
    expect(
      registry.getEditorActions().some(
        (action) => action.id === 'editor.action.triggerSuggest',
      ),
    ).toBe(true);
  });

  it('loads the contributions that consume the language providers', () => {
    const contributions = registry.getEditorContributions().map((contribution) => contribution.id);
    expect(contributions).toEqual(expect.arrayContaining([
      // Cmd/Ctrl-click on a variable, and on an `\include` path.
      'editor.contrib.gotodefinitionatposition',
      'editor.linkDetector',
      'editor.contrib.contentHover',
      'editor.contrib.folding',
      'editor.contrib.findController',
    ]));
  });

  it('loads the editing actions bound to the standard shortcuts', () => {
    const actions = registry.getEditorActions().map((action) => action.id);
    expect(actions).toEqual(expect.arrayContaining([
      // Cmd/Ctrl+D.
      'editor.action.addSelectionToNextFindMatch',
      'editor.action.commentLine',
      'editor.action.rename',
      'editor.action.formatDocument',
    ]));
  });
});
