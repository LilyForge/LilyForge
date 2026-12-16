// SPDX-License-Identifier: MIT OR Apache-2.0

//! The `LP0001…` catalogue: every code this crate can raise, as a `const`, exactly as
//! `lilycore::diagnostic::DiagnosticCode`'s own doctest models — never assembled from a string at
//! run time.
//!
//! # `LP0001` is fixed, not chosen
//!
//! `lilycore::diagnostic::DiagnosticCode`'s own doctest already names `LP0001` as "missing
//! `\version`", reserved by `lilycore` before this crate's own catalogue existed. This module
//! honours that reservation rather than renumbering it; every other code starts from `LP0002`.
//!
//! # Why `SyntaxError` gets exactly one code
//!
//! The rule is one code per *class* of syntax problem, and no finer categories than the parser
//! itself tracks. `crate::parser::SyntaxError` is checked against that literally:
//! `crate::parser::recovery`'s own documentation names **two** recovery *shapes* — token-level
//! forgiving (`error_wrap_one`) and construct-level silent (`unclosed`) — but both produce the
//! *identical* `SyntaxError { range, message, expected }` shape, with no field distinguishing which
//! shape produced a given instance. Recovering a two-way (or finer) taxonomy would mean
//! pattern-matching on `message`'s prose, which is exactly the invented finer category the rule
//! excludes — a wording change in `crate::parser::recovery` would silently reclassify diagnostics
//! nobody asked it to. So [`SYNTAX_ERROR`] is the one code for every `SyntaxError`, matching the
//! type's own flat shape.
//!
//! # `UNKNOWN_NAME`'s shared code, decided
//!
//! Either "one code per kind" or "one shared code with a `kind` discriminant" would serve for
//! unknown grob/grob-property/interface/context/markup-command/music-function names. This crate
//! uses the shared form, [`UNKNOWN_NAME`] plus [`NameKind`]: the kinds share one message shape
//! ("unknown *kind* `name`, did you mean …") and one suggestion mechanism (edit distance against
//! the appropriate `crate::builtins::BuiltinDb` table), so several near-identical codes would not
//! help a consumer that already branches on `kind` for anything that matters — filtering, grouping,
//! wording — while doubling the catalogue for no distinction the catalogue's audience (a user
//! reading `docs/DIAGNOSTICS.md`, or a script matching on a code) would actually use.

use lilycore::diagnostic::{CodeProducer, DiagnosticCode};

/// `LP0001` — no `\version` statement. **Reserved by `lilycore`'s own doctest**; this crate's
/// catalogue does not renumber it.
pub const MISSING_VERSION: DiagnosticCode = DiagnosticCode::new(CodeProducer::LilyParse, 1);
/// `LP0002` — a syntax problem `crate::parser`'s recovery noticed. See this module's own
/// documentation for why every `crate::parser::SyntaxError` shares this one code.
pub const SYNTAX_ERROR: DiagnosticCode = DiagnosticCode::new(CodeProducer::LilyParse, 2);
/// `LP0003` — the declared `\version` predates the newest LilyPond release this build's embedded
/// `crate::builtins::BuiltinDb` knows about.
pub const OUTDATED_VERSION: DiagnosticCode = DiagnosticCode::new(CodeProducer::LilyParse, 3);
/// `LP0004` — a note-mode word did not resolve to a pitch under the active language's table.
pub const UNRESOLVED_PITCH: DiagnosticCode = DiagnosticCode::new(CodeProducer::LilyParse, 4);
/// `LP0005` — an unrecognised grob, grob property, interface, context, markup command or music
/// function name. See [`NameKind`] and this module's own documentation for why one code covers
/// all of them.
pub const UNKNOWN_NAME: DiagnosticCode = DiagnosticCode::new(CodeProducer::LilyParse, 5);
/// `LP0006` — an `\override`/`\once`/`\set`/`\revert` whose explicit `Context.Grob.property`
/// (or `Context.property`) form names a context that is not reachable from where it was issued.
pub const MISSCOPED_OVERRIDE: DiagnosticCode = DiagnosticCode::new(CodeProducer::LilyParse, 6);
/// `LP0007` — a zero-argument bare command word (`\foo`) that resolves neither to a definition in
/// the compilation unit's `crate::index::Index` nor to a builtin music function.
pub const UNRESOLVED_REFERENCE: DiagnosticCode = DiagnosticCode::new(CodeProducer::LilyParse, 7);

/// Which kind of name [`UNKNOWN_NAME`] names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NameKind {
    /// A grob type name (`crate::builtins::BuiltinDb::grob`), or — since neither is
    /// syntactically distinguishable from the other at an `\override`'s leading path segment — a
    /// grob *interface* name (`crate::builtins::BuiltinDb::interface`); either resolves it.
    Grob,
    /// A grob property name (`crate::builtins::BuiltinDb::grob_property`).
    GrobProperty,
    /// A context type name (`crate::builtins::BuiltinDb::context`).
    Context,
    /// A markup command name (`crate::builtins::BuiltinDb::markup_command`).
    MarkupCommand,
    /// A music function name (`crate::builtins::BuiltinDb::music_function`), for a
    /// [`crate::ast::MusicFunctionCall`] that takes at least one argument and is therefore
    /// unambiguously a call rather than a candidate `crate::index::Index` reference — see
    /// `crate::index`'s own documentation for that split.
    MusicFunction,
}

impl NameKind {
    /// The noun this kind names, for message text: "unknown *grob* `Fooo`".
    #[must_use]
    pub const fn noun(self) -> &'static str {
        match self {
            Self::Grob => "grob",
            Self::GrobProperty => "grob property",
            Self::Context => "context",
            Self::MarkupCommand => "markup command",
            Self::MusicFunction => "music function",
        }
    }
}

impl std::fmt::Display for NameKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.noun())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// The regression the crate rustdoc's *No panics* section names explicitly: `LP0001` must never
    /// be silently reassigned.
    #[test]
    fn lp0001_renders_exactly_and_means_missing_version() {
        assert_eq!(MISSING_VERSION.to_string(), "LP0001");
    }

    #[test]
    fn every_code_is_distinct_and_in_the_lilyparse_namespace() {
        let codes = [
            MISSING_VERSION,
            SYNTAX_ERROR,
            OUTDATED_VERSION,
            UNRESOLVED_PITCH,
            UNKNOWN_NAME,
            MISSCOPED_OVERRIDE,
            UNRESOLVED_REFERENCE,
        ];
        let mut seen = std::collections::BTreeSet::new();
        for code in codes {
            assert_eq!(code.producer(), CodeProducer::LilyParse);
            assert!(seen.insert(code), "{code} is duplicated in the catalogue");
        }
    }

    #[test]
    fn codes_render_with_four_digits_and_round_trip() {
        for code in [MISSING_VERSION, SYNTAX_ERROR, UNRESOLVED_REFERENCE] {
            let rendered = code.to_string();
            assert_eq!(rendered.len(), 6, "{rendered}"); // "LP" + 4 digits
            assert_eq!(rendered.parse::<DiagnosticCode>().unwrap(), code);
        }
    }

    #[test]
    fn every_name_kind_has_a_distinct_noun() {
        let kinds = [
            NameKind::Grob,
            NameKind::GrobProperty,
            NameKind::Context,
            NameKind::MarkupCommand,
            NameKind::MusicFunction,
        ];
        let mut seen = std::collections::BTreeSet::new();
        for kind in kinds {
            assert!(seen.insert(kind.noun()), "{kind} duplicates a noun");
            assert_eq!(kind.to_string(), kind.noun());
        }
    }
}
