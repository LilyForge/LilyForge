// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Bracket-pair colourisation — Monaco's rainbow brackets — switched off where Monaco actually reads
 * it: the text *model*, not the editor.
 *
 * A model takes its options from Monaco's shared configuration, and an editor-construction option
 * reaches that configuration only when its name is a registered configuration key
 * (`updateConfigurationService` in `monaco-editor/esm/vs/editor/standalone/browser/
 * standaloneServices.js`). `bracketPairColorization: { enabled: false }` is not one — the key is
 * `editor.bracketPairColorization.enabled` — so the nested form set the editor's own option and no
 * model ever saw it: every document kept Monaco's default rainbow brackets. The dotted form lands in
 * the configuration, which updates the models already open and seeds every model created after.
 *
 * Monaco's `IEditorOptions` typing does not declare the dotted key (it does declare
 * `'semanticHighlighting.enabled'`, the same mechanism), so this is spread into the construction
 * options rather than written as a literal key.
 */
export const BRACKET_PAIR_COLORIZATION_OFF = { 'bracketPairColorization.enabled': false } as const;
