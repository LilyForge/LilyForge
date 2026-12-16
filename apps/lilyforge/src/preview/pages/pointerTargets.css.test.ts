// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * What in a score page takes the pointer. jsdom does no hit testing, so this proves only that the
 * rules of `PreviewPage.css` reach the elements LilyPond writes; that WebKit then shows the hand
 * there can be checked only against the system cursor over a real window.
 */

import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';

const CSS = readFileSync(join(dirname(fileURLToPath(import.meta.url)), 'PreviewPage.css'), 'utf8');

/** A staff line over a notehead, an anchored beam, and a link the score made itself. */
const PAGE = `<div class="lf-preview-page">
  <svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink">
    <a xlink:href="textedit:///score.ly:1:0:0">
      <g><path id="notehead" transform="scale(0.0040, -0.0040)" d="M0 0h300v200z" /></g>
    </a>
    <a xlink:href="textedit:///score.ly:1:2:3"><polygon id="beam" points="0,0 9,3 9,4" /></a>
    <a xlink:href="https://lilypond.org"><path id="link" transform="scale(0.0040, -0.0040)" d="M0 0h9v9z" /></a>
    <g><line id="staff-line" x1="0" y1="0" x2="40" y2="0" /></g>
    <g><path id="clef" transform="scale(0.0040, -0.0040)" d="M0 0h9v9z" /></g>
  </svg>
</div>`;

/** jsdom lowercases the keyword it computes. */
function pointerEventsOf(id: string): string {
  const element = document.getElementById(id);
  if (!element) {
    throw new Error(`the fixture has no #${id}`);
  }
  return getComputedStyle(element).getPropertyValue('pointer-events');
}

describe('preview page pointer targets', () => {
  beforeEach(() => {
    const style = document.createElement('style');
    style.textContent = CSS;
    document.head.append(style);
    document.body.innerHTML = PAGE;
  });

  afterEach(() => {
    document.head.innerHTML = '';
    document.body.innerHTML = '';
  });

  it('lets unanchored drawings pass the pointer to the glyph they cover', () => {
    expect(pointerEventsOf('staff-line')).toBe('none');
    expect(pointerEventsOf('clef')).toBe('none');
  });

  it('answers an anchored music glyph over its whole box', () => {
    expect(pointerEventsOf('notehead')).toBe('bounding-box');
  });

  it('answers other anchored shapes, and the score’s own links, on their ink only', () => {
    expect(pointerEventsOf('beam')).toBe('visiblepainted');
    expect(pointerEventsOf('link')).toBe('visiblepainted');
  });
});
