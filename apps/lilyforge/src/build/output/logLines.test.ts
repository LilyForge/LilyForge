// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import { findLogLocation, relativeToRoot, linesFromRenderedLog } from './logLines.js';

describe('findLogLocation', () => {
  it('finds a path:line:column reference and converts to 0-based', () => {
    const location = findLogLocation('score.ly:3:5: warning: barcheck failed');
    expect(location).toEqual({ path: 'score.ly', line: 2, character: 4 });
  });

  it('finds a path:line reference with no column, defaulting to character 0', () => {
    const location = findLogLocation('/abs/path/score.ly:10: error: unterminated string');
    expect(location).toEqual({ path: '/abs/path/score.ly', line: 9, character: 0 });
  });

  it('returns null when the line names no location', () => {
    expect(findLogLocation('Processing music...')).toBeNull();
  });
});

describe('relativeToRoot', () => {
  it('strips the project root prefix', () => {
    expect(relativeToRoot('/project/score.ly', '/project')).toBe('score.ly');
  });

  it('leaves an unrelated path unchanged', () => {
    expect(relativeToRoot('/usr/share/lilypond/ly/init.ly', '/project')).toBe(
      '/usr/share/lilypond/ly/init.ly',
    );
  });

  it('with no known root, returns the path unchanged', () => {
    expect(relativeToRoot('score.ly', undefined)).toBe('score.ly');
  });

  // Found on a real Windows machine: `monaco.Uri.fsPath`
  // hands this backslashes and whatever drive-letter case the URI carried, while `root` arrives
  // from the backend's `VfsPath` with forward slashes — so every "jump to this file" route
  // (point-and-click, grob actions, override apply, provenance, Output panel) opened a *second*
  // tab titled with the whole absolute path instead of focusing the file already open.
  it('matches a Windows path against a forward-slashed root despite separator mismatch', () => {
    expect(relativeToRoot('C:\\Users\\Anna\\project\\score.ly', 'C:/Users/Anna/project'))
      .toBe('score.ly');
  });

  it('ignores drive-letter case on Windows, where the filesystem does too', () => {
    expect(relativeToRoot('c:\\Users\\Anna\\project\\score.ly', 'C:/Users/Anna/project'))
      .toBe('score.ly');
  });

  it('returns a nested Windows path relative, with forward slashes', () => {
    expect(relativeToRoot('C:\\proj\\parts\\violin.ily', 'C:/proj')).toBe('parts/violin.ily');
  });

  it('still leaves an unrelated Windows path unchanged', () => {
    expect(relativeToRoot('D:\\elsewhere\\score.ly', 'C:/proj')).toBe('D:\\elsewhere\\score.ly');
  });

  // POSIX paths are genuinely case-sensitive: `/Foo` and `/foo` are different files, so the
  // Windows-only case-insensitivity above must not leak into them.
  it('stays case-sensitive for POSIX roots', () => {
    expect(relativeToRoot('/Project/score.ly', '/project')).toBe('/Project/score.ly');
  });
});

describe('linesFromRenderedLog', () => {
  it('splits a rendered log into lines, dropping only the final empty line from the trailing newline', () => {
    const lines = linesFromRenderedLog('line one\nline two\n');
    expect(lines.map((line) => line.text)).toEqual(['line one', 'line two']);
  });

  it('preserves a genuine blank line in the middle', () => {
    const lines = linesFromRenderedLog('a\n\nb\n');
    expect(lines.map((line) => line.text)).toEqual(['a', '', 'b']);
  });
});
