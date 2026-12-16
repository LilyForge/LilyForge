// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import type * as monaco from 'monaco-editor';

import { fileUri, joinPath, originRange, samePath } from './usePlaybackFollowing.js';

/** Just enough of a model for `originRange`: word boundaries on one line. */
function model(line: string): monaco.editor.ITextModel {
  return {
    getWordAtPosition: ({ column }: { column: number }) => {
      const index = column - 1;
      const isWord = (c: string | undefined) => c !== undefined && /[\w']/.test(c);
      if (!isWord(line[index]) && !isWord(line[index - 1])) {
        return null;
      }
      let start = index;
      while (start > 0 && isWord(line[start - 1])) start -= 1;
      let end = index;
      while (end < line.length && isWord(line[end])) end += 1;
      return { word: line.slice(start, end), startColumn: start + 1, endColumn: end + 1 };
    },
  } as unknown as monaco.editor.ITextModel;
}

describe('following helpers', () => {
  it('joins and compares paths across separators and drive-letter case', () => {
    expect(joinPath('/p/project', 'parts/music.ily')).toBe('/p/project/parts/music.ily');
    expect(joinPath('/p/project/', '/abs/file.ly')).toBe('/abs/file.ly');
    expect(joinPath('C:\\Scores', 'score.ly')).toBe('C:\\Scores\\score.ly');
    expect(samePath('C:\\Scores\\score.ly', 'c:/Scores/score.ly')).toBe(true);
    expect(samePath('/p/Score.ly', '/p/score.ly')).toBe(false);
  });

  it('builds point-and-click URIs', () => {
    expect(fileUri('/p/my score.ly')).toBe('file:///p/my%20score.ly');
    expect(fileUri('C:\\Scores\\score.ly')).toBe('file:///C:/Scores/score.ly');
  });

  it('decorates from the origin to the end of its word, or one character', () => {
    const text = "  c''4 <c e>4 #(make-music)";
    const pitch = originRange(model(text), { path: '/p/a.ly', line: 0, character: 2 });
    expect([pitch.startColumn, pitch.endColumn]).toEqual([3, 7]);
    const angle = originRange(model(text), { path: '/p/a.ly', line: 0, character: 7 });
    expect([angle.startColumn, angle.endColumn]).toEqual([8, 9]);
    const scheme = originRange(model(text), { path: '/p/a.ly', line: 0, character: 14 });
    expect([scheme.startColumn, scheme.endColumn]).toEqual([15, 16]);
  });
});
