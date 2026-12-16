// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * `lilyls`'s merged diagnostics onto Monaco's marker API:
 * `Severity` mapped to Monaco's own severity levels, `Span` (already carried as an LSP `Range`
 * over the wire) converted through the position encoding this session negotiated — always
 * UTF-16 for this client (`../transport/LilyBridgeMessageTransport.js`'s own doc), so the
 * conversion here is exactly `fromLspRange`'s 0-based/1-based translation, nothing more.
 */

import * as monaco from 'monaco-editor/editor/editor.api';
import type * as lsp from 'vscode-languageserver-protocol';
import { fromLspRange } from './positions.js';
import { useDiagnosticsStore } from '../../stores/diagnosticsStore.js';

const OWNER = 'lilyls';

function severity(value: lsp.DiagnosticSeverity | undefined): monaco.MarkerSeverity {
  switch (value) {
    case 1:
      return monaco.MarkerSeverity.Error;
    case 2:
      return monaco.MarkerSeverity.Warning;
    case 3:
      return monaco.MarkerSeverity.Info;
    case 4:
      return monaco.MarkerSeverity.Hint;
    default:
      return monaco.MarkerSeverity.Error;
  }
}

function toMarker(diagnostic: lsp.Diagnostic): monaco.editor.IMarkerData {
  const range = fromLspRange(diagnostic.range);
  // `lilyls` sends plain-string messages today (`crates/lilyls/src/diagnostics.rs`); the LSP
  // spec's `MarkupContent` alternative (since 3.18) has no richer rendering surface in Monaco's
  // marker API than its own `.value` text, so both shapes end up as plain text either way.
  const message = typeof diagnostic.message === 'string' ? diagnostic.message : diagnostic.message.value;
  return {
    severity: severity(diagnostic.severity),
    message,
    source: diagnostic.source,
    code: diagnostic.code?.toString(),
    startLineNumber: range.startLineNumber,
    startColumn: range.startColumn,
    endLineNumber: range.endLineNumber,
    endColumn: range.endColumn,
  };
}

/** Apply one `textDocument/publishDiagnostics` notification to whichever open model it names —
 * a no-op if that model is not currently open (a debounced publish can arrive after the user
 * closed the tab; there is nothing to mark). */
export function applyPublishedDiagnostics(params: lsp.PublishDiagnosticsParams): void {
  const model = monaco.editor.getModel(monaco.Uri.parse(params.uri));
  if (!model) {
    return;
  }
  monaco.editor.setModelMarkers(model, OWNER, params.diagnostics.map(toMarker));
}

/** The Problems panel's half of the same notification
 * — see `stores/diagnosticsStore.ts`'s own doc for why this is a second subscriber rather than a
 * second decision about what changed. Recorded even for a model that is not open, unlike
 * {@link applyPublishedDiagnostics}: the panel aggregates "every diagnostic across every open
 * project file", and a file can be diagnosed by `lilyls` slightly before its tab finishes
 * opening. */
export function applyPublishedDiagnosticsToStore(params: lsp.PublishDiagnosticsParams): void {
  useDiagnosticsStore.getState().setForUri(params.uri, params.diagnostics);
}
