// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Registers Monaco's own language-provider APIs against `LspClient`
 * ("wire every the `lilyls` and advanced `lilyls` work capability"). Each provider
 * below does the same two things and nothing else: convert Monaco's own call shape into an LSP
 * request, and convert the LSP response back into what Monaco's provider interface expects — the
 * same "thin translation" the backend's `ls` domain follows, just on the other side of the wire.
 *
 * Registered once per opened workspace, not once per mounted editor (`Editor.tsx` calls this only
 * when the first editor mounts) — Monaco's `languages.register*Provider` APIs are global to a
 * language id, shared by every editor instance and every split pane showing LilyPond source.
 *
 * `workspace/symbol` has no standalone-Monaco provider surface (`registerWorkspaceSymbolProvider`
 * is a VS Code workbench command, not part of the editor's own API) — `LspClient.workspaceSymbols`
 * still exists for a future symbol-search UI to call directly; nothing here silently drops the
 * capability, it simply has no Monaco provider to attach to today.
 */

import * as monaco from 'monaco-editor/editor/editor.api';
import type * as lsp from 'vscode-languageserver-protocol';
import type { LspClient } from './LspClient.js';
import { hoverMarkdown } from './hoverMarkdown.js';
import { fromLspPosition, fromLspRange, toLspPosition, toLspRange, toTextDocumentIdentifier } from './positions.js';
import { LILYPOND_LANGUAGE_ID } from '../monaco/language/lilypond.monarch.js';
import type { BridgeClient } from '../../bridge/client.js';
import { openFile, openFileAtPosition } from '../sync/fileSync.js';
import { relativeToRoot } from '../../build/output/logLines.js';
import { useTabsStore } from '../tabs/tabsStore.js';
import { useActiveEditorStore } from '../tabs/activeEditorStore.js';
import { log } from '../../log.js';
import {
  CONTEXTUAL_HELP_COMMAND,
  CONTEXTUAL_HELP_SCHEME,
  contextualHelpTargetFromUri,
  openContextualHelp,
  parseContextualHelpTarget,
} from '../../docs/contextualHelp.js';

function positionParams(
  model: monaco.editor.ITextModel,
  position: monaco.IPosition,
): lsp.TextDocumentPositionParams {
  return { textDocument: toTextDocumentIdentifier(model), position: toLspPosition(position) };
}

/** The group whose pane `editor` is the live instance of (`../tabs/activeEditorStore.ts`) — what
 * makes a navigation started in one split land in that same split rather than in whichever group
 * happens to be first. Falls back to the active group for an editor no group has registered (a
 * peek widget's own embedded editor is one). */
function groupIdForEditor(editor: monaco.editor.ICodeEditor): string {
  const entry = Object.entries(useActiveEditorStore.getState().editors)
    .find(([, instance]) => instance === editor);
  return entry?.[0] ?? useTabsStore.getState().activeGroupId;
}

const COMPLETION_KINDS: Record<number, monaco.languages.CompletionItemKind> = {
  1: monaco.languages.CompletionItemKind.Text,
  2: monaco.languages.CompletionItemKind.Method,
  3: monaco.languages.CompletionItemKind.Function,
  4: monaco.languages.CompletionItemKind.Constructor,
  5: monaco.languages.CompletionItemKind.Field,
  6: monaco.languages.CompletionItemKind.Variable,
  7: monaco.languages.CompletionItemKind.Class,
  9: monaco.languages.CompletionItemKind.Module,
  10: monaco.languages.CompletionItemKind.Property,
  12: monaco.languages.CompletionItemKind.Value,
  13: monaco.languages.CompletionItemKind.Enum,
  14: monaco.languages.CompletionItemKind.Keyword,
  15: monaco.languages.CompletionItemKind.Snippet,
  18: monaco.languages.CompletionItemKind.File,
  21: monaco.languages.CompletionItemKind.Constant,
};

function completionItem(
  item: lsp.CompletionItem,
  range: monaco.IRange,
): monaco.languages.CompletionItem {
  return {
    label: item.label,
    kind: item.kind ? (COMPLETION_KINDS[item.kind] ?? monaco.languages.CompletionItemKind.Text) : monaco.languages.CompletionItemKind.Text,
    detail: item.detail,
    documentation: item.documentation
      ? { value: typeof item.documentation === 'string' ? item.documentation : item.documentation.value }
      : undefined,
    insertText: item.insertText ?? item.label,
    insertTextRules:
      item.insertTextFormat === 2 // Snippet
        ? monaco.languages.CompletionItemInsertTextRule.InsertAsSnippet
        : undefined,
    sortText: item.sortText,
    filterText: item.filterText,
    range,
  };
}

function documentSymbol(
  symbol: lsp.DocumentSymbol,
): monaco.languages.DocumentSymbol {
  return {
    name: symbol.name,
    detail: symbol.detail ?? '',
    kind: (symbol.kind - 1),
    tags: symbol.tags ?? [],
    range: fromLspRange(symbol.range),
    selectionRange: fromLspRange(symbol.selectionRange),
    children: symbol.children?.map(documentSymbol),
  };
}

function workspaceEdit(edit: lsp.WorkspaceEdit): monaco.languages.WorkspaceEdit {
  const edits: monaco.languages.IWorkspaceTextEdit[] = [];
  for (const [uri, textEdits] of Object.entries(edit.changes ?? {})) {
    for (const textEdit of textEdits) {
      edits.push({
        resource: monaco.Uri.parse(uri),
        textEdit: { range: fromLspRange(textEdit.range), text: textEdit.newText },
        versionId: undefined,
      });
    }
  }
  return { edits };
}

/** Register every Monaco provider `client` can serve, for `LILYPOND_LANGUAGE_ID`. Call once per
 * opened workspace (`Editor.tsx`); dispose the returned handle on teardown. */
export function registerLilyPondProviders(
  client: LspClient,
  semanticTokensLegend: lsp.SemanticTokensLegend,
  bridgeClient: BridgeClient,
  root: string,
): monaco.IDisposable {
  const disposables: monaco.IDisposable[] = [];

  // `lilyls` code actions carry this client command rather than asking a transport-neutral Rust
  // library to know how the desktop workbench opens a panel.
  disposables.push(monaco.editor.registerCommand(CONTEXTUAL_HELP_COMMAND, (_accessor, value: unknown) => {
    const target = parseContextualHelpTarget(value);
    if (target) {
      openContextualHelp(target);
    }
  }));

  disposables.push(
    monaco.languages.registerHoverProvider(LILYPOND_LANGUAGE_ID, {
      async provideHover(model, position, token) {
        const hover = await client.hover({
          textDocument: toTextDocumentIdentifier(model),
          position: toLspPosition(position),
        }, token);
        if (!hover) {
          return null;
        }
        return {
          contents: hoverMarkdown(hover.contents),
          range: hover.range ? fromLspRange(hover.range) : undefined,
        };
      },
    }),
  );

  disposables.push(
    monaco.languages.registerCompletionItemProvider(LILYPOND_LANGUAGE_ID, {
      triggerCharacters: ['\\', '.'],
      async provideCompletionItems(model, position, context, token) {
        const word = model.getWordUntilPosition(position);
        const range: monaco.IRange = {
          startLineNumber: position.lineNumber,
          endLineNumber: position.lineNumber,
          startColumn: word.startColumn,
          endColumn: word.endColumn,
        };
        const result = await client.completion({
          textDocument: toTextDocumentIdentifier(model),
          position: toLspPosition(position),
          context: {
            // Monaco's and LSP's `CompletionTriggerKind` enums share the same three numeric
            // values (Invoked=1, TriggerCharacter=2, TriggerForIncompleteCompletions=3) but are
            // declared as two distinct nominal types — a real value cast, not an unsafe one.
            triggerKind: context.triggerKind as unknown as lsp.CompletionTriggerKind,
            triggerCharacter: context.triggerCharacter,
          },
        }, token);
        const items = result ? (Array.isArray(result) ? result : result.items) : [];
        return { suggestions: items.map((item) => completionItem(item, range)) };
      },
    }),
  );

  disposables.push(
    monaco.languages.registerDefinitionProvider(LILYPOND_LANGUAGE_ID, {
      async provideDefinition(model, position, token) {
        const result = await client.definition({
          textDocument: toTextDocumentIdentifier(model),
          position: toLspPosition(position),
        }, token);
        if (!result) {
          return null;
        }
        const locations = Array.isArray(result) ? result : [result];
        return locations.map((location) => ('targetUri' in location
          ? { uri: monaco.Uri.parse(location.targetUri), range: fromLspRange(location.targetRange) }
          : { uri: monaco.Uri.parse(location.uri), range: fromLspRange(location.range) }));
      },
    }),
  );

  disposables.push(
    monaco.languages.registerReferenceProvider(LILYPOND_LANGUAGE_ID, {
      async provideReferences(model, position, context, token) {
        const result = await client.references({
          textDocument: toTextDocumentIdentifier(model),
          position: toLspPosition(position),
          context: { includeDeclaration: context.includeDeclaration },
        }, token);
        return (result ?? []).map((location) => ({
          uri: monaco.Uri.parse(location.uri),
          range: fromLspRange(location.range),
        }));
      },
    }),
  );

  disposables.push(
    monaco.languages.registerDocumentSymbolProvider(LILYPOND_LANGUAGE_ID, {
      async provideDocumentSymbols(model, token) {
        const result = await client.documentSymbols({ textDocument: toTextDocumentIdentifier(model) }, token);
        const [first] = result ?? [];
        if (!first) {
          return [];
        }
        // `DocumentSymbol[]` (hierarchical) vs `SymbolInformation[]` (flat) — `lilyls` always
        // returns the hierarchical shape (`crates/lilyls/src/navigation.rs`), told apart here by
        // the field only that shape has.
        if ('selectionRange' in first) {
          return (result as lsp.DocumentSymbol[]).map(documentSymbol);
        }
        return (result as lsp.SymbolInformation[]).map((symbol) => ({
          name: symbol.name,
          detail: '',
          kind: (symbol.kind - 1),
          tags: [],
          range: fromLspRange(symbol.location.range),
          selectionRange: fromLspRange(symbol.location.range),
          children: [],
        }));
      },
    }),
  );

  disposables.push(
    monaco.languages.registerDocumentFormattingEditProvider(LILYPOND_LANGUAGE_ID, {
      async provideDocumentFormattingEdits(model, options, token) {
        const edits = await client.formatting({
          textDocument: toTextDocumentIdentifier(model),
          options: { tabSize: options.tabSize, insertSpaces: options.insertSpaces },
        }, token);
        return (edits ?? []).map((edit) => ({ range: fromLspRange(edit.range), text: edit.newText }));
      },
    }),
  );

  disposables.push(
    monaco.languages.registerDocumentRangeFormattingEditProvider(LILYPOND_LANGUAGE_ID, {
      async provideDocumentRangeFormattingEdits(model, range, options, token) {
        const edits = await client.rangeFormatting({
          textDocument: toTextDocumentIdentifier(model),
          range: toLspRange(range),
          options: { tabSize: options.tabSize, insertSpaces: options.insertSpaces },
        }, token);
        return (edits ?? []).map((edit) => ({ range: fromLspRange(edit.range), text: edit.newText }));
      },
    }),
  );

  disposables.push(
    monaco.languages.registerOnTypeFormattingEditProvider(LILYPOND_LANGUAGE_ID, {
      autoFormatTriggerCharacters: ['}', '>', '"'],
      async provideOnTypeFormattingEdits(model, position, ch, options, token) {
        const edits = await client.onTypeFormatting({
          textDocument: toTextDocumentIdentifier(model),
          position: toLspPosition(position),
          ch,
          options: { tabSize: options.tabSize, insertSpaces: options.insertSpaces },
        }, token);
        return (edits ?? []).map((edit) => ({ range: fromLspRange(edit.range), text: edit.newText }));
      },
    }),
  );

  disposables.push(
    monaco.languages.registerCodeActionProvider(LILYPOND_LANGUAGE_ID, {
      async provideCodeActions(model, range, context, token) {
        if (token.isCancellationRequested) {
          return {
            actions: [],
            dispose: () => {
              // Nothing to release: no resource is held between `provideCodeActions` and Monaco
              // applying a chosen action.
            },
          };
        }
        const actions = await client.codeAction(
          {
            textDocument: toTextDocumentIdentifier(model),
            range: toLspRange(range),
            context: {
              diagnostics: context.markers.map((marker) => ({
                range: {
                  start: { line: marker.startLineNumber - 1, character: marker.startColumn - 1 },
                  end: { line: marker.endLineNumber - 1, character: marker.endColumn - 1 },
                },
                message: marker.message,
                severity: marker.severity as unknown as lsp.DiagnosticSeverity,
                code: marker.code as string | number | undefined,
              })),
            },
          },
          token,
        );
        const actionsList = (actions ?? []).filter((action): action is lsp.CodeAction => 'edit' in action || 'kind' in action);
        return {
          actions: actionsList.map((action) => ({
            title: action.title,
            kind: action.kind,
            isPreferred: action.isPreferred,
            edit: action.edit ? workspaceEdit(action.edit) : undefined,
            command: action.command
              ? {
                id: action.command.command,
                title: action.command.title,
                arguments: action.command.arguments,
              }
              : undefined,
          })),
          dispose: () => {
            // Nothing to release: no resource is held between `provideCodeActions` and Monaco
            // applying a chosen action.
          },
        };
      },
    }),
  );

  disposables.push(
    monaco.languages.registerRenameProvider(LILYPOND_LANGUAGE_ID, {
      async resolveRenameLocation(model, position, token) {
        const result = await client.prepareRename(positionParams(model, position), token);
        if (!result) {
          return { range: new monaco.Range(1, 1, 1, 1), text: '', rejectReason: 'nothing to rename here' };
        }
        const range = 'range' in result ? result.range : result;
        const text = 'placeholder' in result ? result.placeholder : model.getValueInRange(fromLspRange(range));
        return { range: fromLspRange(range), text };
      },
      async provideRenameEdits(model, position, newName, token) {
        const epoch = useTabsStore.getState().epoch;
        const sourceVersion = model.getVersionId();
        const groupId = useTabsStore.getState().activeGroupId;
        const activeTab = useTabsStore.getState().groups.find((group) => group.id === groupId)?.activeTab;
        const params = { textDocument: toTextDocumentIdentifier(model), position: toLspPosition(position), newName };
        const stale = () => token.isCancellationRequested || useTabsStore.getState().epoch !== epoch ||
          model.isDisposed() || model.getVersionId() !== sourceVersion;
        try {
          let versions = new Map(monaco.editor.getModels().map((target) => [target.uri.toString(), target.getVersionId()]));
          let edit = await client.rename(params, token);
          if (!edit || stale()) return { edits: [] };
          let loaded = false;
          for (const uri of Object.keys(edit.changes ?? {})) {
            const resource = monaco.Uri.parse(uri);
            if (monaco.editor.getModel(resource)) continue;
            const path = relativeToRoot(resource.fsPath, root);
            await openFile(root, path, groupId, bridgeClient, client);
            if (stale()) return { edits: [] };
            loaded = true;
          }
          // didOpen synchronises newly materialised models with the server. Recompute against
          // those contents before handing edits to standalone Monaco's bulk-edit service.
          if (loaded) {
            versions = new Map(monaco.editor.getModels().map((target) => [target.uri.toString(), target.getVersionId()]));
            edit = await client.rename(params, token);
          }
          if (!edit || stale()) return { edits: [] };
          const result = workspaceEdit(edit);
          for (const change of result.edits as monaco.languages.IWorkspaceTextEdit[]) {
            const target = monaco.editor.getModel(change.resource);
            const version = versions.get(change.resource.toString());
            if (!target || version === undefined || target.getVersionId() !== version) {
              return { edits: [], rejectReason: 'A target changed while preparing rename. Try again.' };
            }
            change.versionId = version;
          }
          return result;
        } catch (error: unknown) {
          return { edits: [], rejectReason: error instanceof Error ? error.message : String(error) };
        } finally {
          if (activeTab && useTabsStore.getState().epoch === epoch) useTabsStore.getState().setActiveTab(groupId, activeTab);
        }
      },
    }),
  );

  disposables.push(
    monaco.languages.registerFoldingRangeProvider(LILYPOND_LANGUAGE_ID, {
      async provideFoldingRanges(model, _context, token) {
        const ranges = await client.foldingRange({ textDocument: toTextDocumentIdentifier(model) }, token);
        return (ranges ?? []).map((range) => ({
          start: range.startLine + 1,
          end: range.endLine + 1,
          kind: range.kind === 'comment'
            ? monaco.languages.FoldingRangeKind.Comment
            : range.kind === 'region'
              ? monaco.languages.FoldingRangeKind.Region
              : undefined,
        }));
      },
    }),
  );

  disposables.push(
    monaco.languages.registerSelectionRangeProvider(LILYPOND_LANGUAGE_ID, {
      async provideSelectionRanges(model, positions, token) {
        const ranges = await client.selectionRange({
          textDocument: toTextDocumentIdentifier(model),
          positions: positions.map(toLspPosition),
        }, token);
        if (!ranges) {
          return positions.map((position) => [{ range: { startLineNumber: position.lineNumber, startColumn: position.column, endLineNumber: position.lineNumber, endColumn: position.column } }]);
        }
        return ranges.map((selectionRange) => {
          const chain: monaco.languages.SelectionRange[] = [];
          let current: lsp.SelectionRange | undefined = selectionRange;
          while (current) {
            chain.push({ range: fromLspRange(current.range) });
            current = current.parent;
          }
          return chain;
        });
      },
    }),
  );

  disposables.push(
    monaco.languages.registerLinkProvider(LILYPOND_LANGUAGE_ID, {
      async provideLinks(model, token) {
        const links = await client.documentLink({ textDocument: toTextDocumentIdentifier(model) }, token);
        return {
          links: (links ?? []).map((link) => ({
            range: fromLspRange(link.range),
            url: link.target,
            tooltip: link.tooltip,
          })),
        };
      },
    }),
  );

  // Monaco's default link-click behaviour (`window.open`) has nothing sensible to do with the
  // `file://` targets `provideLinks` above hands it — there is no browser tab for it to navigate,
  // so a cmd/ctrl-click on an `\include "part.ly"` link did nothing at all. This opener intercepts
  // exactly that case and routes it through the same `openFileAtPosition` helper `pointClickActions
  // .ts`'s "click a note in the preview" flow already uses, reusing its "existing tab focused, new
  // tab opened otherwise" behaviour rather than reinventing it. Any other scheme (an `http(s)://`
  // link inside a comment or string a future provider might add) is left unhandled — returning
  // `false` lets Monaco fall through to its own default opener for it.
  disposables.push(
    monaco.editor.registerLinkOpener({
      open(resource) {
        if (resource.scheme === CONTEXTUAL_HELP_SCHEME) {
          const target = contextualHelpTargetFromUri(resource.toString());
          if (!target) {
            return false;
          }
          openContextualHelp(target);
          return true;
        }
        if (resource.scheme !== 'file') {
          return false;
        }
        const path = relativeToRoot(resource.fsPath, root);
        const groupId = useTabsStore.getState().groups[0]?.id ?? 'primary';
        return openFileAtPosition(root, path, { line: 0, character: 0 }, groupId, bridgeClient, client)
          .then(() => true)
          .catch(() => false);
      },
    }),
  );

  // Go to definition (F12, cmd/ctrl-click) across an `\include` boundary, and every other
  // navigation Monaco routes through `ICodeEditorService.openCodeEditor` (peek results, the
  // references list, a rename preview): `lilyls` resolves the target file fine, but standalone
  // Monaco's own open handler (`standaloneCodeEditorService.js`'s `findModel`) refuses any
  // resource other than the URI the source editor already has open, so a definition living in an
  // `\include`d file silently did nothing at all — the same gap the link opener above closes for
  // `\include` links themselves, on the navigation side. `registerEditorOpener` is Monaco's own
  // hook for supplying that missing behaviour. Handlers run newest-first, so this one sees the
  // same-file case too and handles it through `openFileAtPosition` as well, rather than leaving
  // two navigation paths that must agree; anything not under the project root (or not a `file:`
  // resource) returns `false` and falls back to Monaco's default handler.
  disposables.push(
    monaco.editor.registerEditorOpener({
      openCodeEditor(source, resource, selectionOrPosition) {
        if (resource.scheme !== 'file') {
          return false;
        }
        const path = relativeToRoot(resource.fsPath, root);
        let target = { line: 0, character: 0 };
        if (selectionOrPosition) {
          target = 'startLineNumber' in selectionOrPosition
            ? toLspPosition({
              lineNumber: selectionOrPosition.startLineNumber,
              column: selectionOrPosition.startColumn,
            })
            : toLspPosition(selectionOrPosition);
        }
        return openFileAtPosition(root, path, target, groupIdForEditor(source), bridgeClient, client)
          .then(() => true)
          .catch(() => false);
      },
    }),
  );

  disposables.push(
    monaco.languages.registerInlayHintsProvider(LILYPOND_LANGUAGE_ID, {
      async provideInlayHints(model, range, token) {
        if (token.isCancellationRequested) {
          return {
            hints: [],
            dispose: () => {
              // Nothing held between one call and the next.
            },
          };
        }
        const lspRange = toLspRange(range);
        log.debug('inlay-hints', 'provideInlayHints called', { range: lspRange });
        const hints = await client.inlayHint(
          {
            textDocument: toTextDocumentIdentifier(model),
            range: lspRange,
          },
          token,
        );
        log.debug('inlay-hints', 'provideInlayHints resolved', {
          range: lspRange,
          count: hints?.length ?? 0,
          hints,
        });
        return {
          hints: (hints ?? []).map((hint) => ({
            position: fromLspPosition(hint.position),
            label: typeof hint.label === 'string' ? hint.label : hint.label.map((part) => part.value).join(''),
            kind: hint.kind === 1 ? monaco.languages.InlayHintKind.Type : monaco.languages.InlayHintKind.Parameter,
            tooltip: typeof hint.tooltip === 'string' ? hint.tooltip : hint.tooltip?.value,
            paddingLeft: hint.paddingLeft,
            paddingRight: hint.paddingRight,
          })),
          dispose: () => {
            // Nothing held between one call and the next.
          },
        };
      },
    }),
  );

  disposables.push(
    monaco.languages.registerSignatureHelpProvider(LILYPOND_LANGUAGE_ID, {
      signatureHelpTriggerCharacters: ['\\', ' '],
      async provideSignatureHelp(model, position, token) {
        const help = await client.signatureHelp(positionParams(model, position), token);
        if (!help) {
          return null;
        }
        return {
          value: {
            signatures: help.signatures.map((signature) => ({
              label: signature.label,
              documentation: signature.documentation
                ? { value: typeof signature.documentation === 'string' ? signature.documentation : signature.documentation.value }
                : undefined,
              parameters: (signature.parameters ?? []).map((parameter) => ({
                label: parameter.label,
              })),
            })),
            activeSignature: help.activeSignature ?? 0,
            activeParameter: help.activeParameter ?? 0,
          },
          dispose: () => {
            // Nothing held between one call and the next.
          },
        };
      },
    }),
  );

  disposables.push(
    monaco.languages.registerDocumentSemanticTokensProvider(LILYPOND_LANGUAGE_ID, {
      getLegend: () => ({
        tokenTypes: semanticTokensLegend.tokenTypes,
        tokenModifiers: semanticTokensLegend.tokenModifiers,
      }),
      async provideDocumentSemanticTokens(model, _lastResultId, token) {
        const result = await client.semanticTokensFull({ textDocument: toTextDocumentIdentifier(model) }, token);
        if (!result) {
          return null;
        }
        return { data: new Uint32Array(result.data), resultId: result.resultId };
      },
      releaseDocumentSemanticTokens() {
        // The result carries no server-side handle to release — `lilyls`'s cache is keyed by
        // document and version, not by a per-response token (`crates/lilyls/src/semtok.rs`).
      },
    }),
  );

  return {
    dispose: () => {
      for (const disposable of disposables) {
        disposable.dispose();
      }
    },
  };
}
