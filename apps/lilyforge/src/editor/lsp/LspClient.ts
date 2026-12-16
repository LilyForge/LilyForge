// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * A typed handle onto the `ls` domain's `MessageConnection` (`../transport/
 * LilyBridgeMessageTransport.js`) — one method per `lilyls` capability `crates/lilybridge/src/../
 * ls_domain` registers, each a bare passthrough (bare LSP method name in, `sendRequest`/
 * `sendNotification` out) so the mapping to the editor's own method
 * list stays visibly 1:1. Every *LSP-specification* method here uses `vscode-languageserver-
 * protocol`'s own types, the same rule the backend's `ls` domain follows for the same reason;
 * {@link LspClient.resetWorkspace} and {@link LspClient.workspaceSearch} are this application's
 * own non-spec extensions and so declare their own minimal shapes instead (matching
 * `crates/lilyls/src/search.rs`'s `WorkspaceSearchParams`/`WorkspaceSearchMatch`/
 * `WorkspaceSearchResult` field for field — no generated TypeScript exists for this domain, per
 * `docs/BRIDGE-PROTOCOL.md`'s own note on why).
 */

import { createMessageConnection, type MessageConnection } from 'vscode-jsonrpc/browser';
import type * as lsp from 'vscode-languageserver-protocol';
import type { BridgeClient } from '../../bridge/client.js';
import { createLilyBridgeMessageTransport } from '../transport/LilyBridgeMessageTransport.js';

/** `crates/lilyls/src/search.rs::WorkspaceSearchParams`. */
export interface WorkspaceSearchParams {
  query: string;
  isRegex?: boolean;
  caseSensitive?: boolean;
}

/** `crates/lilyls/src/search.rs::WorkspaceSearchMatch`. */
export interface WorkspaceSearchMatch {
  uri: string;
  range: lsp.Range;
  lineText: string;
  revision?: string;
}

/** `crates/lilyls/src/search.rs::WorkspaceSearchResult`. */
export interface WorkspaceSearchResult {
  matches: WorkspaceSearchMatch[];
  truncated: boolean;
  error?: string;
}

export class LspClient {
  readonly #connection: MessageConnection;
  readonly #disposeTransport: () => void;

  constructor(client: BridgeClient) {
    const transport = createLilyBridgeMessageTransport(client);
    this.#connection = createMessageConnection(transport.reader, transport.writer);
    this.#disposeTransport = transport.dispose;
    this.#connection.listen();
  }

  dispose(): void {
    this.#connection.dispose();
    this.#disposeTransport();
  }

  // Lifecycle.
  initialize(params: lsp.InitializeParams): Promise<lsp.InitializeResult> {
    return this.#connection.sendRequest('initialize', params);
  }
  initialized(): void {
    void this.#connection.sendNotification('initialized', {});
  }
  shutdown(): void {
    void this.#connection.sendRequest('shutdown', undefined);
  }
  /**
   * `ls/reset-workspace`: rebind this session's
   * one `LanguageServer` instance to `root` and run the full `initialize` handshake against it —
   * unlike {@link initialize}, safe to call more than once per session, which is exactly what a
   * project switch needs (`apps/lilyforge/src-tauri/src/ls_domain/sync.rs`'s
   * `LsState::reinitialize_workspace`'s own doc explains why a second `initialize` alone cannot do
   * this). `useLspSession` calls this instead of {@link initialize} every time, including the
   * first, so there is exactly one lifecycle path rather than two that must agree.
   */
  resetWorkspace(root: string): Promise<lsp.InitializeResult> {
    return this.#connection.sendRequest('reset-workspace', { root });
  }
  /** `ls/workspace-search` — this application's other
   * non-spec `ls` extension; see this file's own top-of-file doc for why it declares its own
   * types rather than reusing `vscode-languageserver-protocol`'s. */
  workspaceSearch(params: WorkspaceSearchParams, token?: lsp.CancellationToken): Promise<WorkspaceSearchResult> {
    return this.#connection.sendRequest('workspace-search', params, token);
  }

  // Document sync.
  didOpen(params: lsp.DidOpenTextDocumentParams): void {
    void this.#connection.sendNotification('textDocument/didOpen', params);
  }
  didChange(params: lsp.DidChangeTextDocumentParams): void {
    void this.#connection.sendNotification('textDocument/didChange', params);
  }
  didClose(params: lsp.DidCloseTextDocumentParams): void {
    void this.#connection.sendNotification('textDocument/didClose', params);
  }
  onPublishDiagnostics(handler: (params: lsp.PublishDiagnosticsParams) => void): lsp.Disposable {
    return this.#connection.onNotification('textDocument/publishDiagnostics', handler);
  }

  // Completion / hover.
  completion(
    params: lsp.CompletionParams,
    token?: lsp.CancellationToken,
  ): Promise<lsp.CompletionList | lsp.CompletionItem[] | null> {
    return this.#connection.sendRequest('textDocument/completion', params, token);
  }
  hover(params: lsp.HoverParams, token?: lsp.CancellationToken): Promise<lsp.Hover | null> {
    return this.#connection.sendRequest('textDocument/hover', params, token);
  }

  // Navigation.
  definition(
    params: lsp.DefinitionParams,
    token?: lsp.CancellationToken,
  ): Promise<lsp.Location | lsp.Location[] | lsp.LocationLink[] | null> {
    return this.#connection.sendRequest('textDocument/definition', params, token);
  }
  references(params: lsp.ReferenceParams, token?: lsp.CancellationToken): Promise<lsp.Location[] | null> {
    return this.#connection.sendRequest('textDocument/references', params, token);
  }
  documentSymbols(
    params: lsp.DocumentSymbolParams,
    token?: lsp.CancellationToken,
  ): Promise<lsp.DocumentSymbol[] | lsp.SymbolInformation[] | null> {
    return this.#connection.sendRequest('textDocument/documentSymbol', params, token);
  }
  workspaceSymbols(
    params: lsp.WorkspaceSymbolParams,
    token?: lsp.CancellationToken,
  ): Promise<lsp.SymbolInformation[] | null> {
    return this.#connection.sendRequest('workspace/symbol', params, token);
  }

  // Semantic tokens.
  semanticTokensFull(
    params: lsp.SemanticTokensParams,
    token?: lsp.CancellationToken,
  ): Promise<lsp.SemanticTokens | null> {
    return this.#connection.sendRequest('textDocument/semanticTokens/full', params, token);
  }
  semanticTokensDelta(
    params: lsp.SemanticTokensDeltaParams,
    token?: lsp.CancellationToken,
  ): Promise<lsp.SemanticTokens | lsp.SemanticTokensDelta | null> {
    return this.#connection.sendRequest('textDocument/semanticTokens/full/delta', params, token);
  }

  // Formatting.
  formatting(params: lsp.DocumentFormattingParams, token?: lsp.CancellationToken): Promise<lsp.TextEdit[] | null> {
    return this.#connection.sendRequest('textDocument/formatting', params, token);
  }
  rangeFormatting(
    params: lsp.DocumentRangeFormattingParams,
    token?: lsp.CancellationToken,
  ): Promise<lsp.TextEdit[] | null> {
    return this.#connection.sendRequest('textDocument/rangeFormatting', params, token);
  }
  onTypeFormatting(
    params: lsp.DocumentOnTypeFormattingParams,
    token?: lsp.CancellationToken,
  ): Promise<lsp.TextEdit[] | null> {
    return this.#connection.sendRequest('textDocument/onTypeFormatting', params, token);
  }

  // Code actions.
  /** `token` matters here for the same reason it does on {@link inlayHint}: Monaco re-fetches
   * code actions on nearly every cursor move and selection change, more often in practice than
   * any other request this client makes — a caller that never lets a superseded fetch's own
   * `$/cancelRequest` through leaves the busiest single contributor to `lilyls`'s request queue
   * running to completion regardless. */
  codeAction(
    params: lsp.CodeActionParams,
    token?: lsp.CancellationToken,
  ): Promise<(lsp.Command | lsp.CodeAction)[] | null> {
    return this.#connection.sendRequest('textDocument/codeAction', params, token);
  }
  resolveCodeAction(action: lsp.CodeAction, token?: lsp.CancellationToken): Promise<lsp.CodeAction> {
    return this.#connection.sendRequest('codeAction/resolve', action, token);
  }

  // Rename.
  prepareRename(
    params: lsp.TextDocumentPositionParams,
    token?: lsp.CancellationToken,
  ): Promise<lsp.Range | { range: lsp.Range; placeholder: string } | null> {
    return this.#connection.sendRequest('textDocument/prepareRename', params, token);
  }
  rename(params: lsp.RenameParams, token?: lsp.CancellationToken): Promise<lsp.WorkspaceEdit | null> {
    return this.#connection.sendRequest('textDocument/rename', params, token);
  }

  // Outline.
  foldingRange(params: lsp.FoldingRangeParams, token?: lsp.CancellationToken): Promise<lsp.FoldingRange[] | null> {
    return this.#connection.sendRequest('textDocument/foldingRange', params, token);
  }
  selectionRange(
    params: lsp.SelectionRangeParams,
    token?: lsp.CancellationToken,
  ): Promise<lsp.SelectionRange[] | null> {
    return this.#connection.sendRequest('textDocument/selectionRange', params, token);
  }

  // Links / hints / signature help.
  documentLink(params: lsp.DocumentLinkParams, token?: lsp.CancellationToken): Promise<lsp.DocumentLink[] | null> {
    return this.#connection.sendRequest('textDocument/documentLink', params, token);
  }
  /** `token` matters more here than on this file's other passthroughs: Monaco's own
   * `InlayHintsController` re-fetches on nearly every edit, scroll, and cursor move, so a caller
   * that never lets a superseded fetch's `$/cancelRequest` reach the server leaves it piling up
   * behind everything else on `lilyls`'s single request lock — including, empirically, a save's
   * own `formatting` request. */
  inlayHint(params: lsp.InlayHintParams, token?: lsp.CancellationToken): Promise<lsp.InlayHint[] | null> {
    return this.#connection.sendRequest('textDocument/inlayHint', params, token);
  }
  signatureHelp(params: lsp.SignatureHelpParams, token?: lsp.CancellationToken): Promise<lsp.SignatureHelp | null> {
    return this.#connection.sendRequest('textDocument/signatureHelp', params, token);
  }
}
