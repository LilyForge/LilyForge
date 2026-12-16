// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Services that Monaco contributions LilyForge enables expect in the standalone service
 * collection. This module must be imported before `editor.api` in both the application and the
 * presentation harness: `editor.api` snapshots delayed singleton registrations as it initializes.
 * Keeping the imports here avoids `editor.main`, whose entry point also registers every built-in
 * language and worker that LilyForge never uses.
 */
import 'monaco-editor/editor/contrib/codelens/browser/codeLensCache.js';
import 'monaco-editor/editor/contrib/inlayHints/browser/inlayHintsController.js';
import 'monaco-editor/editor/common/services/treeViewsDndService.js';
// The provider API alone only stores completion providers. The controller owns Monaco's
// `editor.action.triggerSuggest` command, trigger-character listener and suggestion widget; the
// lighter `suggestMemory` service previously imported here registered none of those, so both
// typing `\` and Ctrl/Cmd+Space silently did nothing in the real desktop editor.
import 'monaco-editor/editor/contrib/suggest/browser/suggestController.js';
import 'monaco-editor/platform/actionWidget/browser/actionWidget.js';
// The same gap, for every other provider `../lsp/providers.ts` registers: `editor.api` ships the
// `languages.register*Provider` stores but none of the editor contributions that ever call them.
// Without `goToDefinitionAtPosition` a Cmd/Ctrl-click on a variable, and without `links` a
// Cmd/Ctrl-click on an `\include` path, did nothing; `goToCommands` owns F12 and the peek and
// references actions. Hover, folding, rename, formatting, code actions, signature help, semantic
// tokens and inlay hints were equally silent. `features/register.all.js` would restore all of them
// and ~1 MB more (diff editor, colour picker, GPU rendering, …); this is the subset LilyForge uses.
import 'monaco-editor/editor/contrib/gotoSymbol/browser/goToCommands.js';
import 'monaco-editor/editor/contrib/gotoSymbol/browser/link/goToDefinitionAtPosition.js';
import 'monaco-editor/editor/standalone/browser/referenceSearch/standaloneReferenceSearch.js';
import 'monaco-editor/editor/contrib/links/browser/links.js';
import 'monaco-editor/editor/contrib/hover/browser/hoverContribution.js';
import 'monaco-editor/editor/contrib/rename/browser/rename.js';
import 'monaco-editor/editor/contrib/folding/browser/folding.js';
import 'monaco-editor/editor/contrib/format/browser/formatActions.js';
import 'monaco-editor/editor/contrib/codeAction/browser/codeActionContributions.js';
import 'monaco-editor/editor/contrib/parameterHints/browser/parameterHints.js';
import 'monaco-editor/editor/contrib/smartSelect/browser/smartSelect.js';
import 'monaco-editor/editor/contrib/semanticTokens/browser/documentSemanticTokens.js';
import 'monaco-editor/editor/contrib/inlayHints/browser/inlayHintsContribution.js';
import 'monaco-editor/editor/contrib/gotoError/browser/gotoError.js';
// Editing commands the core editor does not register either: Cmd/Ctrl+F, Cmd/Ctrl+D (next
// occurrence), Cmd/Ctrl+/, line moves, word-wise cursor movement, bracket matching, the context
// menu.
import 'monaco-editor/features/find/register.js';
import 'monaco-editor/editor/contrib/multicursor/browser/multicursor.js';
import 'monaco-editor/editor/contrib/comment/browser/comment.js';
import 'monaco-editor/editor/contrib/linesOperations/browser/linesOperations.js';
import 'monaco-editor/editor/contrib/wordOperations/browser/wordOperations.js';
import 'monaco-editor/editor/contrib/bracketMatching/browser/bracketMatching.js';
import 'monaco-editor/editor/contrib/wordHighlighter/browser/wordHighlighter.js';
import 'monaco-editor/editor/contrib/contextmenu/browser/contextmenu.js';
import 'monaco-editor/editor/contrib/clipboard/browser/clipboard.js';
import 'monaco-editor/editor/contrib/cursorUndo/browser/cursorUndo.js';
