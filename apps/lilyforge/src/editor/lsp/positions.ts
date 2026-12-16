// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Monaco positions/ranges are 1-based (`lineNumber`, `column`); LSP's are 0-based (`line`,
 * `character`). Both count in UTF-16 code units — `docs/POSITION-ENCODING.md` §3, this client
 * always negotiates UTF-16, so nothing here does any encoding conversion, only the 0-based/
 * 1-based translation every Monaco↔LSP boundary needs regardless of encoding.
 */

import type { editor, IPosition, IRange } from 'monaco-editor';
import type * as lsp from 'vscode-languageserver-protocol';

export function toLspPosition(position: IPosition): lsp.Position {
  return { line: position.lineNumber - 1, character: position.column - 1 };
}

export function fromLspPosition(position: lsp.Position): IPosition {
  return { lineNumber: position.line + 1, column: position.character + 1 };
}

export function toLspRange(range: IRange): lsp.Range {
  return {
    start: { line: range.startLineNumber - 1, character: range.startColumn - 1 },
    end: { line: range.endLineNumber - 1, character: range.endColumn - 1 },
  };
}

export function fromLspRange(range: lsp.Range): IRange {
  return {
    startLineNumber: range.start.line + 1,
    startColumn: range.start.character + 1,
    endLineNumber: range.end.line + 1,
    endColumn: range.end.character + 1,
  };
}

export function toTextDocumentIdentifier(model: editor.ITextModel): lsp.TextDocumentIdentifier {
  return { uri: model.uri.toString() };
}
