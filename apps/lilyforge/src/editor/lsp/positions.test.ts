// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import { fromLspPosition, fromLspRange, toLspPosition, toLspRange } from './positions.js';

describe('positions', () => {
  it('converts a Monaco (1-based) position to an LSP (0-based) one', () => {
    expect(toLspPosition({ lineNumber: 1, column: 1 })).toEqual({ line: 0, character: 0 });
    expect(toLspPosition({ lineNumber: 5, column: 12 })).toEqual({ line: 4, character: 11 });
  });

  it('converts an LSP position back to Monaco, round-tripping', () => {
    const monaco = { lineNumber: 7, column: 3 };
    expect(fromLspPosition(toLspPosition(monaco))).toEqual(monaco);
  });

  it('converts a Monaco range to an LSP range', () => {
    const range = { startLineNumber: 2, startColumn: 1, endLineNumber: 2, endColumn: 5 };
    expect(toLspRange(range)).toEqual({
      start: { line: 1, character: 0 },
      end: { line: 1, character: 4 },
    });
  });

  it('round-trips a range through both conversions', () => {
    const range = { startLineNumber: 3, startColumn: 4, endLineNumber: 6, endColumn: 1 };
    expect(fromLspRange(toLspRange(range))).toEqual(range);
  });
});
