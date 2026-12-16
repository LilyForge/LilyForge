// SPDX-License-Identifier: GPL-3.0-or-later

import * as monaco from 'monaco-editor';
import { afterEach, describe, expect, it } from 'vitest';

import './registerServices.js';
import { BRACKET_PAIR_COLORIZATION_OFF } from './bracketColorization.js';

/**
 * On a real standalone editor: the editor's own `bracketPairColorization` option read `false` while
 * every model — which is what draws the colours — still had colourisation on.
 */
describe('BRACKET_PAIR_COLORIZATION_OFF', () => {
  afterEach(() => {
    for (const editor of monaco.editor.getEditors()) editor.dispose();
    for (const model of monaco.editor.getModels()) model.dispose();
  });

  it('turns colourisation off on the model already open and on every model created after', () => {
    const open = monaco.editor.createModel('{ c4 }\n', undefined, monaco.Uri.file('/open.ly'));
    monaco.editor.create(document.createElement('div'), {
      model: open,
      bracketPairColorization: { enabled: false },
      ...BRACKET_PAIR_COLORIZATION_OFF,
    });
    const later = monaco.editor.createModel('#(a (b))\n', undefined, monaco.Uri.file('/later.ly'));

    expect(open.getOptions().bracketPairColorizationOptions.enabled).toBe(false);
    expect(later.getOptions().bracketPairColorizationOptions.enabled).toBe(false);
  });
});
