// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { documentationOrigin, documentationUrl } from './docsUrl.js';

describe('the documentation scheme URL', () => {
  it('uses the Windows spelling exactly where the shell itself is served over http', () => {
    expect(documentationOrigin({ protocol: 'http:' })).toBe('http://lilyforge-docs.localhost');
  });

  it('uses the custom-scheme spelling everywhere else', () => {
    expect(documentationOrigin({ protocol: 'tauri:' })).toBe('lilyforge-docs://localhost');
    expect(documentationOrigin({ protocol: 'https:' })).toBe('lilyforge-docs://localhost');
  });

  it('addresses a section, not merely the page it lives in', () => {
    expect(
      documentationUrl('notation/writing-pitches.html', 'absolute-octave-entry', {
        protocol: 'tauri:',
      }),
    ).toBe(
      'lilyforge-docs://localhost/Documentation/notation/writing-pitches.html#absolute-octave-entry',
    );
  });

  it('leaves the anchor off when there is none', () => {
    expect(documentationUrl('learning/tutorial.html', null, { protocol: 'tauri:' })).toBe(
      'lilyforge-docs://localhost/Documentation/learning/tutorial.html',
    );
    expect(documentationUrl('learning/tutorial.html', '', { protocol: 'tauri:' })).toBe(
      'lilyforge-docs://localhost/Documentation/learning/tutorial.html',
    );
  });

  it("addresses LilyForge's own manual under its own directory", () => {
    expect(
      documentationUrl('user-guide/snippets.html', 'quick-insert', { protocol: 'tauri:' }, 'lilyforge'),
    ).toBe('lilyforge-docs://localhost/LilyForge/user-guide/snippets.html#quick-insert');
    expect(documentationUrl('index.html', null, { protocol: 'http:' }, 'lilyforge')).toBe(
      'http://lilyforge-docs.localhost/LilyForge/index.html',
    );
  });

  it('does not re-encode an anchor the manual itself wrote', () => {
    // `texi2any` writes ids like `i_0027m-hearing-voices`; percent-encoding the underscore escape
    // would name a fragment the page does not contain.
    expect(
      documentationUrl('learning/i_0027m-hearing-voices.html', 'i_0027m-hearing-voices', {
        protocol: 'tauri:',
      }),
    ).toContain('#i_0027m-hearing-voices');
  });
});
