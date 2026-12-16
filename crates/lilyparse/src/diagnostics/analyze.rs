// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`analyze_file`]: the one entry point that drives the whole diagnostic pipeline over a single
//! file — parse, semantic analysis, every conversion in [`super::convert`] — for a caller
//! (`lilyforge check`, `lilyls`) that wants "every diagnostic for this file" without re-deriving
//! the pipeline order itself.
//!
//! Deliberately **not** a project-wide check: this function has no notion of a project, a
//! compilation unit, or which files `\include` which — it takes an already-built
//! [`crate::index::Index`] (built by the caller over the *whole* compilation unit, via
//! [`crate::db::Snapshot::index`], per that type's own cross-file contract) and analyses one file's
//! own tree against it and against `db`. Assembling several files' worth of this into one
//! project-wide report is the caller's job, exactly as `crate::index`'s own module boundary already
//! draws it.

use lilycore::diagnostic::Diagnostic;
use lilycore::id::FileId;
use lilycore::span::{TextRange, TextSize};
use lilycore::text::Text;
use rustc_hash::FxHashSet;

use crate::ast::{AstNode, MarkupCommandCall, MusicFunctionCall, NewContext, Note, NoteKind};
use crate::builtins::schema::BuiltinDbVersion;
use crate::builtins::BuiltinDb;
use crate::directives::scan_directives;
use crate::index::Index;
use crate::music::{resolve_pitch, LanguageTimeline};
use crate::parser::parse_with_builtins;
use crate::semantic::{collect_override_sites, ContextTree, OverrideKind};
use crate::syntax::{SyntaxKind, SyntaxNode};

use super::catalogue::NameKind;
use super::convert;

/// Every static diagnostic the catalogue can raise for `text`, against `db` and the already-built
/// cross-file `index`. `db` should be the database resolved for this file's own declared (or
/// assumed) `\version`; `newest` is the newest version this build's `BuiltinDb` embeds, for
/// [`convert::missing_version_diagnostic`]/[`convert::outdated_version_diagnostic`].
#[must_use]
pub fn analyze_file(
    text: &Text,
    file: FileId,
    db: &BuiltinDb,
    newest: BuiltinDbVersion,
    index: &Index,
) -> Vec<Diagnostic> {
    let parse = parse_with_builtins(text, Some(db));
    let root = parse.syntax();
    let directives = scan_directives(&parse);

    let mut diagnostics = Vec::new();

    match &directives.version {
        None => diagnostics.push(convert::missing_version_diagnostic(file, newest)),
        Some(directive) => diagnostics.extend(convert::outdated_version_diagnostic(
            directive, file, newest,
        )),
    }

    diagnostics.extend(
        parse
            .errors()
            .iter()
            .map(|error| convert::syntax_error_to_diagnostic(error, file)),
    );

    let tree = ContextTree::build(&root, db);
    for site in collect_override_sites(&root, &tree) {
        // `\override StaffGrouper.staff-staff-spacing.padding` names a grob and a path inside
        // one of its properties, not a context.
        if db.grob(&site.grob).is_none() {
            diagnostics.extend(convert::override_site_to_diagnostic(&site, file, &tree));
        }
        diagnostics.extend(unknown_override_name_diagnostics(&site, file, db));
    }

    let timeline = LanguageTimeline::new(&root);
    for note in root.descendants().filter_map(Note::cast) {
        if !matches!(note.classify(), NoteKind::Pitch) {
            continue;
        }
        let Some(word) = note.pitch() else { continue };
        let language = timeline.active_at(word.text_range().start());
        let Some(table) = db.pitch_names(language) else {
            continue; // an unrecognised `\language` name: not this pass's concern.
        };
        if resolve_pitch(word.text(), table).is_none() {
            diagnostics.push(convert::unresolved_pitch_diagnostic(
                word.text(),
                word.text_range(),
                file,
                language,
                table,
            ));
        }
    }

    for context in root.descendants().filter_map(NewContext::cast) {
        let Some(word) = context.context_type() else {
            continue;
        };
        if db.context(word.text()).is_none() && !index.defines_context(word.text()) {
            let candidates = db.context_names();
            diagnostics.push(convert::unknown_name_diagnostic(
                NameKind::Context,
                word.text(),
                word.text_range(),
                file,
                &candidates,
            ));
        }
    }

    diagnostics.extend(unknown_markup_command_diagnostics(&root, file, db, index));

    for call in root.descendants().filter_map(MusicFunctionCall::cast) {
        // Zero-argument calls are `crate::index::Index` reference candidates, not judged here —
        // see this module's own documentation and `crate::index`'s.
        if call.argument_span().is_none() {
            continue;
        }
        let Some(word) = call.name() else { continue };
        let name = word.text().strip_prefix('\\').unwrap_or(word.text());
        diagnostics.extend(convert::unknown_music_function_diagnostic(
            name,
            word.text_range(),
            file,
            db,
        ));
    }

    let predefined = predefined_by_position(&root, db);
    for reference in index.references() {
        if reference.span.file != file || predefined.contains(&reference.span.range.start()) {
            continue;
        }
        diagnostics.extend(convert::unresolved_reference_diagnostic(
            reference, index, db,
        ));
    }

    diagnostics
}

/// Every markup command that neither `db` nor the compilation unit defines: a command or a markup
/// variable of the unit's own is a resolved reference at that word.
fn unknown_markup_command_diagnostics(
    root: &SyntaxNode,
    file: FileId,
    db: &BuiltinDb,
    index: &Index,
) -> Vec<Diagnostic> {
    let defined: FxHashSet<TextSize> = index
        .references()
        .iter()
        .filter(|reference| reference.span.file == file && reference.resolved.is_some())
        .map(|reference| reference.span.range.start())
        .collect();
    let mut diagnostics = Vec::new();
    for markup in root.descendants().filter_map(MarkupCommandCall::cast) {
        let Some(word) = markup.name() else { continue };
        let name = word.text().strip_prefix('\\').unwrap_or(word.text());
        if db.markup_command(name).is_none() && !defined.contains(&word.text_range().start()) {
            let candidates = db.markup_command_names();
            diagnostics.push(convert::unknown_name_diagnostic(
                NameKind::MarkupCommand,
                name,
                word.text_range(),
                file,
                &candidates,
            ));
        }
    }
    diagnostics
}

/// Where a command word names something LilyPond defines only for that position: a context
/// definition opening a `\context` or `\with` block (`\Staff`), or a variable of an output
/// definition used inside that block (`\slashSeparator` in `\paper`).
fn predefined_by_position(root: &SyntaxNode, db: &BuiltinDb) -> FxHashSet<TextSize> {
    let mut found = FxHashSet::default();
    for token in root
        .descendants()
        .flat_map(|node| node.children_with_tokens().collect::<Vec<_>>())
        .filter_map(|element| element.as_token().cloned())
        .filter(|token| token.kind() == SyntaxKind::CommandWord)
    {
        let name = token.text().trim_start_matches('\\');
        let mut ancestor = token.parent();
        while let Some(node) = ancestor {
            let output = match node.kind() {
                SyntaxKind::ContextDefBlock | SyntaxKind::WithBlock => {
                    if db.context(name).is_some() {
                        found.insert(token.text_range().start());
                    }
                    None
                }
                SyntaxKind::PaperBlock => Some("paper"),
                SyntaxKind::LayoutBlock => Some("layout"),
                SyntaxKind::MidiBlock => Some("midi"),
                _ => None,
            };
            if output
                .and_then(|kind| db.output_def_variables(kind))
                .is_some_and(|variables| variables.names().contains(&name))
            {
                found.insert(token.text_range().start());
            }
            ancestor = node.parent();
        }
    }
    found
}

/// The grob/grob-property names an `\override`/`\once \override`/`\revert` site's *bare*
/// `Grob.property` path (`site.property_path.len() == 1` — see
/// `convert::override_site_to_diagnostic`'s own documentation for why the redirect form is
/// excluded here too) names, checked against `db`.
///
/// Both diagnostics use the site's whole `scope` as their span: `OverrideSite` does not carry a
/// per-segment span (only `crate::semantic::overrides::OverrideSite::scope`, the whole
/// statement's), so pointing precisely at just the grob word or just the property word is not data
/// this function has — a documented, bounded approximation, not a missing check.
fn unknown_override_name_diagnostics(
    site: &crate::semantic::OverrideSite,
    file: FileId,
    db: &BuiltinDb,
) -> Vec<Diagnostic> {
    if matches!(site.kind, OverrideKind::Tweak | OverrideKind::Set) || site.property_path.len() != 1
    {
        return Vec::new();
    }
    // `\once \set Staff.instrumentName`, `\override Staff.NoteHead`: a context comes first.
    if site.grob.is_empty() || db.context(&site.grob).is_some() {
        return Vec::new();
    }

    let mut diagnostics = Vec::new();
    let scope: TextRange = site.scope;
    if db.grob(&site.grob).is_none() && db.interface(&site.grob).is_none() {
        let candidates = db.grob_names();
        diagnostics.push(convert::unknown_name_diagnostic(
            NameKind::Grob,
            &site.grob,
            scope,
            file,
            &candidates,
        ));
    }
    if let Some(property) = site.property_path.first() {
        if db.grob_property(property).is_none() {
            let candidates = db.grob_property_names();
            diagnostics.push(convert::unknown_name_diagnostic(
                NameKind::GrobProperty,
                property,
                scope,
                file,
                &candidates,
            ));
        }
    }
    diagnostics
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::index::Index;

    fn db() -> &'static BuiltinDb {
        BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).expect("2.26.0 is embedded")
    }

    fn file() -> FileId {
        FileId::from_raw(0)
    }

    fn analyze(source: &str) -> Vec<Diagnostic> {
        let text = Text::from_str(source).expect("valid text");
        let parse = crate::parser::parse(&text);
        let index = Index::build(&[(file(), parse.syntax())]);
        analyze_file(&text, file(), db(), db().version(), &index)
    }

    #[test]
    fn a_clean_file_reports_only_the_missing_version_warning() {
        let diagnostics = analyze("{ c4 d4 }\n");
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].code, super::super::MISSING_VERSION);
    }

    #[test]
    fn a_versioned_clean_file_reports_nothing() {
        let diagnostics = analyze("\\version \"2.26.0\"\n{ c4 d4 }\n");
        assert!(diagnostics.is_empty(), "{diagnostics:#?}");
    }

    #[test]
    fn a_syntax_error_is_reported() {
        let diagnostics = analyze("\\version \"2.26.0\"\n{ c4");
        assert!(diagnostics
            .iter()
            .any(|d| d.code == super::super::SYNTAX_ERROR));
    }

    #[test]
    fn an_unresolved_pitch_is_reported() {
        let diagnostics = analyze("\\version \"2.26.0\"\n{ xyz4 }\n");
        assert!(diagnostics
            .iter()
            .any(|d| d.code == super::super::UNRESOLVED_PITCH));
    }

    #[test]
    fn an_unknown_context_type_is_reported() {
        let diagnostics = analyze("\\version \"2.26.0\"\n{ \\new NotAContext { c4 } }\n");
        assert!(diagnostics
            .iter()
            .any(|d| d.code == super::super::UNKNOWN_NAME && d.message.contains("context")));
    }

    #[test]
    fn an_unknown_grob_in_an_override_is_reported() {
        let diagnostics =
            analyze("\\version \"2.26.0\"\n{ \\override NotAGrob.color = #red c4 }\n");
        assert!(diagnostics
            .iter()
            .any(|d| d.code == super::super::UNKNOWN_NAME && d.message.contains("grob")));
    }

    #[test]
    fn a_mis_scoped_override_is_reported() {
        let diagnostics = analyze(
            "\\version \"2.26.0\"\n{ \\new Voice { \\override Staff.StaffSymbol.color = #red c4 } }\n",
        );
        assert!(diagnostics
            .iter()
            .any(|d| d.code == super::super::MISSCOPED_OVERRIDE));
    }

    #[test]
    fn an_unresolved_reference_is_reported() {
        let diagnostics = analyze("\\version \"2.26.0\"\n{ \\notDefinedAnywhere }\n");
        assert!(diagnostics
            .iter()
            .any(|d| d.code == super::super::UNRESOLVED_REFERENCE));
    }

    #[test]
    fn a_call_to_a_real_music_function_with_arguments_is_not_reported_as_unknown() {
        let name = db()
            .music_function_names()
            .into_iter()
            .find(|candidate| db().music_function(candidate).is_some_and(|f| f.arity > 0))
            .expect("2.26.0 defines at least one music function taking an argument");
        // `\clef` itself is a plain word argument, not a note, so no unresolved-pitch noise.
        let source = format!("\\version \"2.26.0\"\n{{ \\{name} treble c4 }}\n");
        let diagnostics = analyze(&source);
        assert!(
            !diagnostics
                .iter()
                .any(|d| d.code == super::super::UNKNOWN_NAME),
            "{diagnostics:#?}"
        );
    }

    #[test]
    fn a_real_markup_command_is_looked_up_without_its_source_backslash() {
        let diagnostics = analyze("\\version \"2.26.0\"\n\\markup \\bold x\n");
        assert!(
            !diagnostics
                .iter()
                .any(|d| d.code == super::super::UNKNOWN_NAME),
            "\\bold is in the extracted markup database: {diagnostics:#?}"
        );
    }
}
