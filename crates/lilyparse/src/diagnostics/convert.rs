// SPDX-License-Identifier: MIT OR Apache-2.0

//! Converts every fact the parser and the semantic model defer into a
//! [`lilycore::diagnostic::Diagnostic`].
//!
//! Every function here is a **pure function** from an already-computed fact (plus a
//! [`lilycore::id::FileId`] and, where the fact alone is not enough, a small amount of
//! already-computed context such as a [`crate::builtins::BuiltinDb`]) to a `Diagnostic`, or an
//! `Option<Diagnostic>` when the fact itself may or may not be a problem (a `\version` that turns
//! out not to be outdated, an override whose path carries no context redirect at all). No new
//! analysis happens in this module — see the crate rustdoc and each function's own documentation
//! for exactly which parser or semantic fact it converts.

use lilycore::diagnostic::{
    Applicability, Diagnostic, DiagnosticSource, RelatedSpan, Severity, SuggestedFix,
};
use lilycore::id::FileId;
use lilycore::span::{Span, TextRange, TextSize};
use lilycore::text::TextEdit;

use crate::builtins::schema::{BuiltinDbVersion, PitchNameTable};
use crate::builtins::BuiltinDb;
use crate::directives::VersionDirective;
use crate::index::{Index, Reference};
use crate::parser::SyntaxError;
use crate::semantic::{ContextTree, OverrideKind, OverrideSite};

use super::catalogue::{
    NameKind, MISSCOPED_OVERRIDE, MISSING_VERSION, OUTDATED_VERSION, SYNTAX_ERROR, UNKNOWN_NAME,
    UNRESOLVED_PITCH, UNRESOLVED_REFERENCE,
};

/// `crate::parser::SyntaxError` → [`super::catalogue::SYNTAX_ERROR`].
///
/// The `SyntaxError`'s own [`crate::parser::SyntaxError::message`] and
/// [`crate::parser::SyntaxError::range`] are used verbatim: `crate::parser::recovery` already
/// writes messages naming the particular ("expected `}` to close this construct, found `\score`"),
/// which is exactly what `docs/CONVENTIONS.md`'s message-writing rule asks for, and re-deriving one
/// here would either duplicate that wording or, worse, disagree with it.
#[must_use]
pub fn syntax_error_to_diagnostic(error: &SyntaxError, file: FileId) -> Diagnostic {
    Diagnostic {
        severity: Severity::Error,
        code: SYNTAX_ERROR,
        message: error.message.clone(),
        primary: Span::new(file, error.range),
        related: Vec::new(),
        source: DiagnosticSource::LilyParse,
        fixes: Vec::new(),
        tags: Vec::new(),
    }
}

/// A missing `\version` (`crate::directives::Directives::version` is `None`) →
/// [`super::catalogue::MISSING_VERSION`] (`LP0001`), with a machine-applicable
/// [`SuggestedFix`] inserting a `\version` statement naming `newest` — the newest version this
/// build's embedded [`BuiltinDb`] knows about.
///
/// `Severity::Warning`, not `Error`: a file with no `\version` still parses, and often still
/// compiles — LilyPond itself treats it as advisory. The primary span covers the start of the
/// file, since a missing statement has no site of its own to point at.
#[must_use]
pub fn missing_version_diagnostic(file: FileId, newest: BuiltinDbVersion) -> Diagnostic {
    Diagnostic {
        severity: Severity::Warning,
        code: MISSING_VERSION,
        message: "no \\version statement; convert-ly cannot know what to upgrade from".to_owned(),
        primary: Span::empty(file, TextSize::ZERO),
        related: Vec::new(),
        source: DiagnosticSource::LilyParse,
        fixes: vec![SuggestedFix::single(
            format!("insert \\version \"{newest}\""),
            file,
            TextEdit::insertion(TextSize::ZERO, format!("\\version \"{newest}\"\n")),
            Applicability::MachineApplicable,
        )],
        tags: Vec::new(),
    }
}

/// A `\version` older than `newest` → `Some`([`super::catalogue::OUTDATED_VERSION`]); `None` when
/// `directive`'s text does not parse as a dotted version number at all (not this crate's concern —
/// `crate::directives`'s own documentation notes it does not validate the text, and
/// `lilyproject::include::VERSION_NOTE` already covers a malformed `\version` string) or when it is
/// not, in fact, older than `newest`.
///
/// `Severity::Information`, not `Warning`: an outdated `\version` is not "probably wrong" in
/// `lilycore::diagnostic::Severity`'s own documented sense — the file most likely still compiles
/// exactly as its author intended — it is simply behind what this build could upgrade it to.
///
/// No [`SuggestedFix`] is attached, even though this diagnostic points at `lilyforge convert`: a
/// `SuggestedFix` is a set of text edits
/// ([`SuggestedFix::edits`](lilycore::diagnostic::SuggestedFix::edits)), and there is no edit that
/// honestly represents "run an external command" — fabricating one with an empty or no-op
/// [`TextEdit`] just to populate the field would give `lilyls` a code action it could not actually
/// apply. The message names `lilyforge convert` in prose instead.
#[must_use]
pub fn outdated_version_diagnostic(
    directive: &VersionDirective,
    file: FileId,
    newest: BuiltinDbVersion,
) -> Option<Diagnostic> {
    let declared = BuiltinDbVersion::parse(directive.version.as_str())?;
    if declared >= newest {
        return None;
    }
    Some(Diagnostic {
        severity: Severity::Information,
        code: OUTDATED_VERSION,
        message: format!(
            "\\version \"{}\" predates {newest}, the newest LilyPond this build knows about; run \
             `lilyforge convert` to update it",
            directive.version.as_str()
        ),
        primary: Span::new(file, directive.span),
        related: Vec::new(),
        source: DiagnosticSource::LilyParse,
        fixes: Vec::new(),
        tags: Vec::new(),
    })
}

/// `crate::music::pitch::resolve_pitch` returning `None` for `word` →
/// [`super::catalogue::UNRESOLVED_PITCH`], `Severity::Error`, with an edit-distance suggestion
/// (`super::suggest`) against `table`'s own spellings.
///
/// Takes the already-failed lookup as a precondition, per this module's own "no new analysis"
/// rule: the caller has already called
/// [`resolve_pitch`](crate::music::pitch::resolve_pitch)`(word, table)` and observed `None`.
#[must_use]
pub fn unresolved_pitch_diagnostic(
    word: &str,
    span: TextRange,
    file: FileId,
    language: &str,
    table: &PitchNameTable,
) -> Diagnostic {
    let candidates: Vec<&str> = table.0.keys().map(String::as_str).collect();
    let suggestions = super::suggest(word, candidates);
    Diagnostic {
        severity: Severity::Error,
        code: UNRESOLVED_PITCH,
        message: format!(
            "`{word}` is not a pitch in language `{language}`{}",
            super::format_suggestions(&suggestions)
        ),
        primary: Span::new(file, span),
        related: Vec::new(),
        source: DiagnosticSource::LilyParse,
        fixes: Vec::new(),
        tags: Vec::new(),
    }
}

/// An unrecognised grob/grob-property/context/markup-command/music-function name →
/// [`super::catalogue::UNKNOWN_NAME`], `Severity::Error`, with an edit-distance suggestion against
/// `candidates` (the appropriate [`BuiltinDb`] table's own name set, gathered by the caller — see
/// [`NameKind`]'s documentation for which table each kind corresponds to).
#[must_use]
pub fn unknown_name_diagnostic(
    kind: NameKind,
    word: &str,
    span: TextRange,
    file: FileId,
    candidates: &[&str],
) -> Diagnostic {
    let suggestions = super::suggest(word, candidates.iter().copied());
    // `lilyls`'s quick-fix code action reads `Diagnostic::fixes` for every
    // diagnostic uniformly — attaching the *same* edit-distance suggestions this diagnostic's own
    // message already renders as data, rather than making `lilyls` re-derive them by parsing the
    // message string (fragile) or guessing which `BuiltinDb` table `word` came from (this
    // function already knows, via `candidates`; a caller re-deriving it would not). A single
    // suggestion is `MachineApplicable` (the "confidence is high" case); two are each
    // `MaybeIncorrect`, offered as separate, non-preferred actions.
    let fixes = suggestions
        .iter()
        .map(|&candidate| {
            let applicability = if suggestions.len() == 1 {
                Applicability::MachineApplicable
            } else {
                Applicability::MaybeIncorrect
            };
            SuggestedFix::single(
                format!("Change `{word}` to `{candidate}`"),
                file,
                TextEdit::new(span, candidate.to_owned()),
                applicability,
            )
        })
        .collect();
    Diagnostic {
        severity: Severity::Error,
        code: UNKNOWN_NAME,
        message: format!(
            "unknown {kind} `{word}`{}",
            super::format_suggestions(&suggestions)
        ),
        primary: Span::new(file, span),
        related: Vec::new(),
        source: DiagnosticSource::LilyParse,
        fixes,
        tags: Vec::new(),
    }
}

/// A [`crate::ast::MusicFunctionCall`] with at least one argument, whose command word is not in
/// `db`'s music-function table → `Some`([`unknown_name_diagnostic`] with
/// [`NameKind::MusicFunction`]); `None` when it is a recognised builtin.
///
/// A separate entry point from [`unknown_name_diagnostic`] because this is the one kind whose
/// candidate set (`db.music_function`'s own keys) this module can gather itself, sparing every
/// caller from repeating the same `BuiltinDb` walk `crate::index`'s own split (zero- vs.
/// nonzero-argument `MusicFunctionCall`) already documents.
#[must_use]
pub fn unknown_music_function_diagnostic(
    word: &str,
    span: TextRange,
    file: FileId,
    db: &BuiltinDb,
) -> Option<Diagnostic> {
    if db.music_function(word).is_some() || crate::builtins::is_extra_command(word) {
        return None;
    }
    let candidates: Vec<&str> = db.music_function_names();
    Some(unknown_name_diagnostic(
        NameKind::MusicFunction,
        word,
        span,
        file,
        &candidates,
    ))
}

/// A mis-scoped `\override`/`\once`/`\set`/`\revert` → `Some`([`super::catalogue::MISSCOPED_OVERRIDE`]).
///
/// # Scope, precisely
///
/// Only the explicit **`Context.Grob.property`** (or, for `\set`, `Context.property`) form is
/// checked — `site.property_path.len() >= 2`, per `crate::semantic::overrides::split_path`'s own
/// shape, where `site.grob` is therefore the *requested context*, not a grob name at all. The bare
/// `Grob.property` form (`property_path.len() == 1`) carries no context redirect to check and is
/// never flagged here — `crate::builtins::schema::ContextDefinition` records no grob-to-context
/// association, so "does this context actually create this grob" is not data this crate has;
/// only "is the *requested* context reachable at all" is.
///
/// Returns `None` when: `site.kind` is [`OverrideKind::Tweak`] (attaches to one event, not a
/// context, per `crate::semantic::overrides`' own documentation); the path carries no context
/// redirect; `site.context.node` is `None` (the site sits at the top level with no enclosing
/// explicit `\new`/`\context` for [`ContextTree`] to check ancestry against, so it cannot determine
/// one); or the requested context *is* reachable, as the issuing context itself or one of its
/// ancestors.
#[must_use]
pub fn override_site_to_diagnostic(
    site: &OverrideSite,
    file: FileId,
    tree: &ContextTree,
) -> Option<Diagnostic> {
    if site.kind == OverrideKind::Tweak {
        return None;
    }
    if site.property_path.len() < 2 {
        return None;
    }
    let requested = site.grob.as_str();
    let node_index = site.context.node?;
    if context_is_reachable(tree, node_index, requested) {
        return None;
    }

    let issued_in = tree.nodes[node_index]
        .context_type
        .as_deref()
        .unwrap_or("(an unrecognised context)");
    let target = site.property_path.first().map_or("", String::as_str);

    Some(Diagnostic {
        severity: Severity::Warning,
        code: MISSCOPED_OVERRIDE,
        message: format!(
            "`{requested}.{target}` needs a `{requested}` context, but this was issued inside \
             `{issued_in}`, which has no `{requested}` ancestor — an override issued in the wrong \
             context is the most common source of one that appears to do nothing"
        ),
        primary: Span::new(file, site.scope),
        related: vec![RelatedSpan::new(
            Span::new(file, tree.nodes[node_index].span),
            format!("issued inside this `{issued_in}` context"),
        )],
        source: DiagnosticSource::LilyParse,
        fixes: Vec::new(),
        tags: Vec::new(),
    })
}

/// Whether `context_type` names `tree.nodes[start]` itself or one of its ancestors.
fn context_is_reachable(tree: &ContextTree, start: usize, context_type: &str) -> bool {
    let mut current = Some(start);
    while let Some(index) = current {
        let Some(node) = tree.nodes.get(index) else {
            return false;
        };
        if node.context_type.as_deref() == Some(context_type) {
            return true;
        }
        current = node.parent;
    }
    false
}

/// An unresolved [`crate::index::Reference`] → `Some`([`super::catalogue::UNRESOLVED_REFERENCE`]);
/// `None` when `reference` did resolve, or when its name is a recognised builtin music function
/// (a real, argument-free call such as `\pageBreak` — `crate::index`'s own documentation notes
/// this index carries no `BuiltinDb` dependency and always records such a call as "unresolved" at
/// the `Index` layer, deferring exactly this judgement to this function), a predefined music-event
/// identifier ([`BuiltinDb::predefined_music_event`] — a plain value, not a function, such as
/// `\sustainOn`/`\sustainOff`), or one of [`crate::builtins::is_extra_command`]'s
/// articulations/structural keywords (`\accent`, `\markup`, `\score`, …), which LilyPond's own
/// introspection cannot surface.
///
/// Suggestions are drawn from `index`'s own [`Index::definitions`] only, never from `db`: a typo'd
/// variable name is not a builtin-name problem.
///
/// Takes no separate [`FileId`]: `reference.span` already carries the one it was found in
/// (`crate::index::Index::build` stamps every span with its own file at construction).
#[must_use]
pub fn unresolved_reference_diagnostic(
    reference: &Reference,
    index: &Index,
    db: &BuiltinDb,
) -> Option<Diagnostic> {
    if reference.resolved.is_some() {
        return None;
    }
    if db.music_function(&reference.name).is_some() {
        return None;
    }
    if db.predefined_music_event(&reference.name).is_some() {
        return None;
    }
    if crate::builtins::is_extra_command(&reference.name) {
        return None;
    }
    let candidates: Vec<&str> = index
        .definitions()
        .iter()
        .map(|definition| definition.name.as_str())
        .collect();
    let suggestions = super::suggest(&reference.name, candidates);
    Some(Diagnostic {
        severity: Severity::Error,
        code: UNRESOLVED_REFERENCE,
        message: format!(
            "unresolved reference to `{}`{}",
            reference.name,
            super::format_suggestions(&suggestions)
        ),
        primary: reference.span,
        related: Vec::new(),
        source: DiagnosticSource::LilyParse,
        fixes: Vec::new(),
        tags: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::collections::BTreeMap;

    use lilycore::text::Text;

    use super::*;
    use crate::builtins::BuiltinDbVersion as Version;
    use crate::music::pitch::Pitch;
    use crate::parser::parse;
    use crate::semantic::{collect_override_sites, ContextTree as Tree};

    fn file() -> FileId {
        FileId::from_raw(0)
    }

    fn db() -> &'static BuiltinDb {
        BuiltinDb::for_version(Version::new(2, 26, 0)).expect("2.26.0 is embedded")
    }

    #[test]
    fn a_syntax_error_carries_its_own_message_and_range_at_error_severity() {
        // `{ c4` never closes, which is `crate::parser::recovery::Parser::unclosed`'s own
        // construct-level shape — a real `SyntaxError`, not a hand-built stand-in.
        let text = Text::from_str("{ c4").expect("valid text");
        let parsed = parse(&text);
        let error = parsed
            .errors()
            .first()
            .expect("an unclosed sequence errors");

        let diagnostic = syntax_error_to_diagnostic(error, file());
        assert_eq!(diagnostic.code, SYNTAX_ERROR);
        assert_eq!(diagnostic.severity, Severity::Error);
        assert_eq!(diagnostic.message, error.message);
        assert_eq!(diagnostic.primary, Span::new(file(), error.range));
    }

    #[test]
    fn missing_version_is_a_warning_with_a_machine_applicable_fix() {
        let diagnostic = missing_version_diagnostic(file(), Version::new(2, 26, 0));
        assert_eq!(diagnostic.code, MISSING_VERSION);
        assert_eq!(diagnostic.code.to_string(), "LP0001");
        assert_eq!(diagnostic.severity, Severity::Warning);
        assert_eq!(diagnostic.fixes.len(), 1);
        assert_eq!(
            diagnostic.fixes[0].applicability,
            Applicability::MachineApplicable
        );
        assert_eq!(
            diagnostic.fixes[0].edits[0].1.new_text,
            "\\version \"2.26.0\"\n"
        );
    }

    /// A real `VersionDirective`, from actually scanning `\version "{version}"`, since
    /// `crate::directives::LilyPondVersionText` has no public constructor of its own — this
    /// module's own "no new analysis" rule extends to test setup: build the fact the way the real
    /// pipeline would, not with a hand-assembled stand-in.
    fn version_directive(version: &str) -> VersionDirective {
        let source = format!("\\version \"{version}\"\n");
        let text = Text::from_str(&source).expect("valid text");
        let parsed = parse(&text);
        crate::directives::scan_directives(&parsed)
            .version
            .expect("the directive just written parses")
    }

    #[test]
    fn an_outdated_version_is_information_naming_convert() {
        let directive = version_directive("2.20.0");
        let diagnostic = outdated_version_diagnostic(&directive, file(), Version::new(2, 26, 0))
            .expect("2.20.0 predates 2.26.0");
        assert_eq!(diagnostic.code, OUTDATED_VERSION);
        assert_eq!(diagnostic.severity, Severity::Information);
        assert!(diagnostic.message.contains("lilyforge convert"));
        assert!(diagnostic.fixes.is_empty());
    }

    #[test]
    fn a_current_version_is_not_outdated() {
        let directive = version_directive("2.26.0");
        assert!(outdated_version_diagnostic(&directive, file(), Version::new(2, 26, 0)).is_none());
    }

    #[test]
    fn an_unparseable_version_string_is_not_judged_outdated() {
        let directive = version_directive("not-a-version");
        assert!(outdated_version_diagnostic(&directive, file(), Version::new(2, 26, 0)).is_none());
    }

    #[test]
    fn an_unresolved_pitch_suggests_the_closest_spelling() {
        let mut map = BTreeMap::new();
        map.insert(
            "ces".to_owned(),
            Pitch {
                octave: -1,
                notename: 0,
                alteration: crate::music::Rational::from_integer(0),
            },
        );
        let table = PitchNameTable(map);
        let span = TextRange::new(TextSize::ZERO, TextSize::new(2)).unwrap();
        let diagnostic = unresolved_pitch_diagnostic("ce", span, file(), "nederlands", &table);
        assert_eq!(diagnostic.code, UNRESOLVED_PITCH);
        assert_eq!(diagnostic.severity, Severity::Error);
        assert!(diagnostic.message.contains("ces"), "{}", diagnostic.message);
    }

    #[test]
    fn an_unknown_name_reports_the_kind_and_bounded_suggestions() {
        let span = TextRange::new(TextSize::ZERO, TextSize::new(4)).unwrap();
        let diagnostic = unknown_name_diagnostic(
            NameKind::Grob,
            "NoteHed",
            span,
            file(),
            &["NoteHead", "Stem", "Beam"],
        );
        assert_eq!(diagnostic.code, UNKNOWN_NAME);
        assert!(diagnostic.message.contains("grob"));
        assert!(
            diagnostic.message.contains("NoteHead"),
            "{}",
            diagnostic.message
        );
        // A single, close candidate: `lilyls`'s quick-fix code action reads
        // this directly, machine-applicable since there is exactly one suggestion.
        assert_eq!(diagnostic.fixes.len(), 1);
        assert_eq!(
            diagnostic.fixes[0].applicability,
            Applicability::MachineApplicable
        );
        assert_eq!(diagnostic.fixes[0].edits[0].1.new_text, "NoteHead");
    }

    #[test]
    fn an_unknown_name_with_two_candidates_attaches_two_non_preferred_fixes() {
        let span = TextRange::new(TextSize::ZERO, TextSize::new(3)).unwrap();
        let diagnostic = unknown_name_diagnostic(
            NameKind::Grob,
            "Stm",
            span,
            file(),
            &["Stem", "Stm2", "TotallyUnrelated"],
        );
        assert_eq!(diagnostic.fixes.len(), 2);
        assert!(diagnostic
            .fixes
            .iter()
            .all(|fix| fix.applicability == Applicability::MaybeIncorrect));
    }

    #[test]
    fn a_recognised_music_function_produces_no_diagnostic() {
        let name = db()
            .music_function_names()
            .first()
            .copied()
            .expect("2.26.0 defines at least one music function")
            .to_owned();
        let span = TextRange::new(TextSize::ZERO, TextSize::new(1)).unwrap();
        assert!(unknown_music_function_diagnostic(&name, span, file(), db()).is_none());
    }

    #[test]
    fn an_unrecognised_music_function_is_reported() {
        let span = TextRange::new(TextSize::ZERO, TextSize::new(1)).unwrap();
        let diagnostic =
            unknown_music_function_diagnostic("totallyNotARealFunction", span, file(), db())
                .expect("not a real builtin");
        assert_eq!(diagnostic.code, UNKNOWN_NAME);
    }

    fn sites_for(source: &str) -> (Vec<OverrideSite>, Tree) {
        let text = Text::from_str(source).expect("valid text");
        let parsed = parse(&text);
        let tree = Tree::build(&parsed.syntax(), db());
        let sites = collect_override_sites(&parsed.syntax(), &tree);
        (sites, tree)
    }

    #[test]
    fn a_bare_grob_property_override_is_never_flagged_mis_scoped() {
        let (sites, tree) = sites_for("{ \\override NoteHead.color = #red c4 }");
        assert_eq!(sites.len(), 1);
        assert!(override_site_to_diagnostic(&sites[0], file(), &tree).is_none());
    }

    #[test]
    fn an_override_naming_an_unreachable_context_is_mis_scoped() {
        let (sites, tree) =
            sites_for("{ \\new Voice { \\override Staff.StaffSymbol.color = #red c4 } }");
        assert_eq!(sites.len(), 1);
        let diagnostic = override_site_to_diagnostic(&sites[0], file(), &tree)
            .expect("Staff is not an ancestor of the issuing Voice");
        assert_eq!(diagnostic.code, MISSCOPED_OVERRIDE);
        assert_eq!(diagnostic.severity, Severity::Warning);
        assert!(diagnostic.message.contains("Staff"));
        assert!(diagnostic.message.contains("Voice"));
        assert_eq!(diagnostic.related.len(), 1);
    }

    #[test]
    fn an_override_naming_its_own_enclosing_context_is_not_mis_scoped() {
        let (sites, tree) =
            sites_for("{ \\new Staff { \\override Staff.StaffSymbol.color = #red c4 } }");
        assert_eq!(sites.len(), 1);
        assert!(override_site_to_diagnostic(&sites[0], file(), &tree).is_none());
    }

    #[test]
    fn an_override_naming_a_true_ancestor_is_not_mis_scoped() {
        let (sites, tree) = sites_for(
            "{ \\new Staff { \\new Voice { \\override Staff.StaffSymbol.color = #red c4 } } }",
        );
        assert_eq!(sites.len(), 1);
        assert!(override_site_to_diagnostic(&sites[0], file(), &tree).is_none());
    }

    #[test]
    fn a_tweak_is_never_checked_for_mis_scoping() {
        let (sites, tree) = sites_for("{ \\tweak Staff.NoteHead.color #red c4 }");
        assert_eq!(sites.len(), 1);
        assert!(override_site_to_diagnostic(&sites[0], file(), &tree).is_none());
    }

    #[test]
    fn an_override_with_no_enclosing_new_context_is_not_checked_for_lack_of_ancestry_data() {
        // A bare `{ … }` sequential-music block is not a `\new`/`\context` construct, so
        // `crate::semantic::context_tree::enclosing_context` finds none — exactly the "`ContextTree`
        // cannot determine one" case this function documents itself skipping.
        let (sites, tree) = sites_for("{ \\override Staff.StaffSymbol.color = #red c4 }");
        assert_eq!(sites.len(), 1);
        assert_eq!(sites[0].context.node, None);
        assert!(override_site_to_diagnostic(&sites[0], file(), &tree).is_none());
    }

    fn index_for(source: &str) -> Index {
        let text = Text::from_str(source).expect("valid text");
        let parsed = parse(&text);
        Index::build(&[(file(), parsed.syntax())])
    }

    #[test]
    fn a_resolved_reference_produces_no_diagnostic() {
        let index = index_for("melody = { c4 }\n{ \\melody }\n");
        let reference = &index.references()[0];
        assert!(unresolved_reference_diagnostic(reference, &index, db()).is_none());
    }

    #[test]
    fn a_call_to_a_real_builtin_music_function_produces_no_diagnostic() {
        // Needs a genuinely zero-argument builtin — the alphabetically-first name (`\%`) takes
        // two, which would parse with a non-empty `argument_span` and never reach `crate::index`
        // as a candidate reference at all (see `crate::index`'s own zero-vs-nonzero-argument
        // split), so the name is filtered by its real declared arity instead of picked blindly.
        let name = db()
            .music_function_names()
            .into_iter()
            .find(|candidate| db().music_function(candidate).is_some_and(|f| f.arity == 0))
            .expect("2.26.0 defines at least one zero-argument music function")
            .to_owned();
        let source = format!("{{ \\{name} }}\n");
        let index = index_for(&source);
        assert_eq!(index.references().len(), 1);
        assert!(unresolved_reference_diagnostic(&index.references()[0], &index, db()).is_none());
    }

    #[test]
    fn a_genuinely_unresolved_reference_is_reported_with_a_suggestion_from_the_index_only() {
        let index = index_for("melodie = { c4 }\n{ \\melody }\n");
        let reference = &index.references()[0];
        assert!(reference.resolved.is_none());
        let diagnostic = unresolved_reference_diagnostic(reference, &index, db())
            .expect("neither a definition nor a builtin");
        assert_eq!(diagnostic.code, UNRESOLVED_REFERENCE);
        assert_eq!(diagnostic.severity, Severity::Error);
        assert!(
            diagnostic.message.contains("melodie"),
            "{}",
            diagnostic.message
        );
    }

    /// A key mode is a scale definition — neither a music function nor a music event — so it is
    /// exactly the shape of name this check reports. It never reaches the check: `\key` declares
    /// two arguments, and `crate::index` collects no reference inside a music function's argument
    /// span. Pinned because the opposite would be a false error on a line every score has, and
    /// because the fix, if the collection rule ever changes, is `BuiltinDb::key_modes` rather than
    /// a new special case.
    #[test]
    fn a_key_mode_is_never_reported_as_an_unresolved_reference() {
        for mode in ["major", "minor", "dorian"] {
            let source = format!("{{ \\key c \\{mode} c4 }}\n");
            let index = index_for(&source);
            assert!(
                index.references().is_empty(),
                "{source}: {:?}",
                index.references()
            );
            for reference in index.references() {
                assert!(
                    unresolved_reference_diagnostic(reference, &index, db()).is_none(),
                    "\\{mode} is a key mode this release defines"
                );
            }
            assert!(
                db().key_modes().iter().any(|known| known == mode),
                "\\{mode} must be in the extracted vocabulary"
            );
        }
    }

    #[test]
    fn known_articulations_do_not_produce_unresolved_reference_diagnostics() {
        for articulation in &["accent", "staccato", "marcato", "tenuto"] {
            let source = format!("{{ c4\\{articulation} }}\n");
            let index = index_for(&source);
            assert_eq!(
                index.references().len(),
                1,
                "should find one reference for \\{articulation}"
            );
            let reference = &index.references()[0];
            let diagnostic = unresolved_reference_diagnostic(reference, &index, db());
            assert!(
                diagnostic.is_none(),
                "articulation \\{articulation} should not produce an error"
            );
        }
    }
}
