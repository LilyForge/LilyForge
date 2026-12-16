// SPDX-License-Identifier: MIT OR Apache-2.0

//! Diagnostic merging.
//!
//! # The ordering choice
//!
//! When a static ([`lilyparse`]) diagnostic and a retained build ([`lilybuild`]) diagnostic
//! describe the same span, [`lilycore::diagnostic::dedup`]'s own doctest shows that whichever
//! diagnostic the caller puts **first** in the input `Vec` is the one whose wording survives. This
//! module always puts the retained **compiler** diagnostic first: it is literally what LilyPond
//! itself would say if the user ran it, which is more useful than a static wording LilyPond never
//! produces, and it matches `docs/ARCHITECTURE.md` §5.1's own phrasing — "merges these with any
//! diagnostics retained from the last real build" — describing the build's diagnostics as the ones
//! survivor status defers to. This is a deliberate choice, not an accident of call order.
//!
//! # Invalidation
//!
//! A retained build diagnostic is keyed by the `Vfs` version its file had *at the moment the build
//! that produced it was recorded*. It is used only while that version still matches
//! `Vfs::version(file)` — the moment the file changes, the recorded version is stale and the
//! diagnostic is dropped rather than shown against text it no longer describes.

use lilycore::diagnostic::{Diagnostic, Severity};
use lilycore::id::FileId;
use lilycore::text::PositionEncoding;
use rustc_hash::FxHashMap;

use crate::negotiate;
use crate::server::LanguageServer;

/// Diagnostics from the last real build that produced any, for one file, plus the `Vfs` version
/// that file had when they were recorded.
#[derive(Debug)]
pub(crate) struct RetainedDiagnostics {
    pub(crate) vfs_version: u64,
    pub(crate) diagnostics: Vec<Diagnostic>,
}

/// Called on every edit: a build's diagnostics for a file are discarded the moment that file's
/// content changes.
pub(crate) fn invalidate_build_diagnostics(server: &mut LanguageServer, file: FileId) {
    server.retained_diagnostics.remove(&file);
}

impl LanguageServer {
    /// Records a real build's diagnostics, one retained set per file the build reports on
    /// ([`BuildOutcome::files`](lilybuild::BuildOutcome::files)), replacing whatever was retained
    /// for each of those files before. `uri` identifies which build this was — informational, since
    /// every diagnostic already carries its own correct [`FileId`] via its `Span` — not the sole
    /// key used to group them, so that an error LilyPond raised in an `\include`d file lands on
    /// that file's own retained set, not the entry point's.
    pub fn record_build_outcome(
        &mut self,
        uri: &lsp_types::Uri,
        outcome: &lilybuild::BuildOutcome,
    ) {
        let _ = uri;

        let mut by_file: FxHashMap<FileId, Vec<Diagnostic>> = FxHashMap::default();
        for diagnostic in &outcome.diagnostics {
            by_file
                .entry(diagnostic.primary.file)
                .or_default()
                .push(diagnostic.clone());
        }

        // Every file the build reports on gets a fresh retained set — empty, if this build raised
        // nothing for it — so a clean rebuild actually clears a previously retained error rather
        // than leaving it to linger forever.
        for &file in outcome.files.keys() {
            let diagnostics = by_file.remove(&file).unwrap_or_default();
            let vfs_version = self.workspace.vfs().version(file);
            self.retained_diagnostics.insert(
                file,
                RetainedDiagnostics {
                    vfs_version,
                    diagnostics,
                },
            );
        }
        for (file, diagnostics) in by_file {
            let vfs_version = self.workspace.vfs().version(file);
            self.retained_diagnostics.insert(
                file,
                RetainedDiagnostics {
                    vfs_version,
                    diagnostics,
                },
            );
        }
    }

    /// The merged, deduplicated diagnostics for one open document: this file's own static
    /// diagnostics (recomputed fresh — `lilyparse`'s incremental reparse makes this cheap) plus its
    /// still-valid retained build diagnostics, compiler wording preferred where the two describe
    /// the same span (see this module's own doc comment).
    ///
    /// `None` for a document that is not open, or if `token` is already cancelled.
    #[must_use]
    pub fn diagnostics(
        &self,
        uri: &lsp_types::Uri,
        token: &lilycore::cancel::CancellationToken,
    ) -> Option<Vec<lsp_types::Diagnostic>> {
        let encoding = self.position_encoding()?;
        let path = negotiate::uri_to_vfs_path(uri).ok()?;
        let file = self.workspace.vfs().existing_file_id(&path)?;
        let merged = self.merged_diagnostics(file, &path, token)?;
        Some(
            merged
                .into_iter()
                .filter_map(|diagnostic| self.to_lsp_diagnostic(&diagnostic, encoding))
                .collect(),
        )
    }

    /// The same merge [`diagnostics`](Self::diagnostics) performs, but stopping short of the
    /// `lsp_types::Diagnostic` conversion — `crate::actions::quickfix`'s only way to reach each
    /// diagnostic's own [`SuggestedFix`](lilycore::diagnostic::SuggestedFix)es, which the LSP wire
    /// shape does not carry (`to_lsp_diagnostic`'s conversion has nowhere to put them: standard
    /// `lsp_types::Diagnostic` has no fixes field, only `code`/`message`/`relatedInformation`).
    pub(crate) fn merged_diagnostics(
        &self,
        file: FileId,
        path: &lilycore::vfs::VfsPath,
        token: &lilycore::cancel::CancellationToken,
    ) -> Option<Vec<Diagnostic>> {
        if !self.documents.contains_key(&file) {
            return None;
        }
        token.check().ok()?;

        let root = crate::navigation::compilation_root_for(self, file, path, token);
        let snapshot = self.host.snapshot();
        let index = snapshot.index(root, token)?;
        token.check().ok()?;

        let text = self.workspace.vfs().contents(file).ok()?;
        let db = crate::server::builtin_db_for_text(&text);
        let mut merged: Vec<Diagnostic> = Vec::new();

        if let Some(retained) = self.retained_diagnostics.get(&file) {
            if retained.vfs_version == self.workspace.vfs().version(file) {
                merged.extend(retained.diagnostics.iter().cloned());
            }
        }

        merged.extend(lilyparse::diagnostics::analyze_file(
            &text,
            file,
            db,
            crate::server::builtin_db().version(),
            &index,
        ));

        lilycore::diagnostic::dedup(&mut merged);
        lilycore::diagnostic::sort(&mut merged);
        Some(merged)
    }

    /// `pub(crate)`, not private: `crate::actions::quickfix` needs the same conversion to attach
    /// the diagnostic a quick-fix code action resolves to its `CodeAction::diagnostics` field.
    pub(crate) fn to_lsp_diagnostic(
        &self,
        diagnostic: &Diagnostic,
        encoding: PositionEncoding,
    ) -> Option<lsp_types::Diagnostic> {
        let text = self
            .workspace
            .vfs()
            .contents(diagnostic.primary.file)
            .ok()?;
        let range = negotiate::text_range_to_lsp_range(&text, diagnostic.primary.range, encoding)?;

        let related_information = (!diagnostic.related.is_empty()).then(|| {
            diagnostic
                .related
                .iter()
                .filter_map(|related| {
                    let related_text = self.workspace.vfs().contents(related.span.file).ok()?;
                    let related_range = negotiate::text_range_to_lsp_range(
                        &related_text,
                        related.span.range,
                        encoding,
                    )?;
                    let related_path = self.workspace.vfs().path(related.span.file)?;
                    let uri = negotiate::vfs_path_to_uri(related_path).ok()?;
                    Some(lsp_types::DiagnosticRelatedInformation {
                        location: lsp_types::Location::new(uri, related_range),
                        message: related.message.clone(),
                    })
                })
                .collect::<Vec<_>>()
        });

        let help =
            diagnostic_help_target(&text, diagnostic, crate::server::builtin_db_for_text(&text));
        Some(lsp_types::Diagnostic {
            range,
            severity: Some(to_lsp_severity(diagnostic.severity)),
            code: Some(lsp_types::NumberOrString::String(
                diagnostic.code.to_string(),
            )),
            code_description: help
                .as_ref()
                .and_then(|target| target.uri().map(|href| lsp_types::CodeDescription { href })),
            source: Some(diagnostic.source.component().to_owned()),
            message: diagnostic.message.clone(),
            related_information,
            tags: None,
            data: help.as_ref().map(crate::help::HelpTarget::json),
        })
    }
}

/// A documentation destination derived from the same parsed token and versioned database that
/// produced the static diagnostic. A compiler-only diagnostic may have no source-level reference;
/// `None` is more honest than attaching a generic page that may not explain it.
fn diagnostic_help_target(
    text: &lilycore::text::Text,
    diagnostic: &Diagnostic,
    db: &lilyparse::builtins::BuiltinDb,
) -> Option<crate::help::HelpTarget> {
    if diagnostic.code == lilyparse::diagnostics::MISSING_VERSION
        || diagnostic.code == lilyparse::diagnostics::OUTDATED_VERSION
    {
        return Some(crate::help::HelpTarget::docs_symbol("version"));
    }
    let parse = lilyparse::parser::parse_with_builtins(text, Some(db));
    let token = crate::cst::token_at_offset(&parse.syntax(), diagnostic.primary.range.start())?;
    crate::help::target_for_token_or_command(db, &token)
}

const fn to_lsp_severity(severity: Severity) -> lsp_types::DiagnosticSeverity {
    match severity {
        Severity::Error => lsp_types::DiagnosticSeverity::ERROR,
        Severity::Warning => lsp_types::DiagnosticSeverity::WARNING,
        Severity::Information => lsp_types::DiagnosticSeverity::INFORMATION,
        Severity::Hint => lsp_types::DiagnosticSeverity::HINT,
    }
}

// Constructing a realistic `lilybuild::BuildOutcome` needs a real, `Vfs`-issued `FileId` in its
// diagnostics' `Span`s — `FileId` is deliberately an opaque handle scoped to the `Vfs` that minted
// it (`docs/ARCHITECTURE.md` AC-2), with no public way for an outside caller to look one up for a
// URI. That is exactly right for the crate's real callers (`lilybridge`, sharing the same `Vfs`
// through `lilyproject::Workspace`) and exactly why this one test — proving the dedup ordering
// choice this module documents above — lives here, inside the crate, with access to
// `LanguageServer`'s private fields, rather than in `tests/` alongside the rest of the fake-client
// suite.
#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::collections::BTreeMap;

    use lilybuild::{BuildMeta, BuildOutcome, BuildStatus, Invocation, RawLog};
    use lilycore::cancel::CancellationToken;
    use lilycore::diagnostic::{CodeProducer, DiagnosticCode};
    use lilycore::span::{Span, TextRange};
    use lilycore::text::LineCol;
    use lilycore::vfs::{Vfs, VfsPath};
    use lilytool::LilyPondVersion;

    use super::*;
    use crate::server::ServerConfig;
    use crate::test_support;

    fn severity_from_lsp(severity: lsp_types::DiagnosticSeverity) -> Severity {
        match severity {
            lsp_types::DiagnosticSeverity::WARNING => Severity::Warning,
            lsp_types::DiagnosticSeverity::INFORMATION => Severity::Information,
            lsp_types::DiagnosticSeverity::HINT => Severity::Hint,
            _ => Severity::Error,
        }
    }

    fn fake_outcome(
        diagnostics: Vec<Diagnostic>,
        files: BTreeMap<FileId, VfsPath>,
    ) -> BuildOutcome {
        let version = LilyPondVersion::new(2, 26, 0);
        BuildOutcome {
            status: BuildStatus::Failed,
            exit_code: Some(1),
            diagnostics,
            files,
            artifacts: Vec::new(),
            meta: BuildMeta {
                failed_files: Vec::new(),
                locale_understood: true,
                lilypond_version: version,
            },
            phases: Vec::new(),
            invocation: Invocation {
                binary: VfsPath::new("/usr/bin/lilypond").expect("valid path"),
                binary_version: version,
                argv: Vec::new(),
                cwd: VfsPath::new("/").expect("valid path"),
                env: Vec::new(),
                locale: "C".to_owned(),
                locale_confirmed: true,
            },
            log: RawLog::default(),
        }
    }

    /// Reproduces `lilycore::diagnostic::dedup`'s own doctest scenario end to end through
    /// `LanguageServer`: a parser diagnostic and a retained build diagnostic at the same span merge
    /// into one, with the compiler's wording surviving — this module's own documented ordering
    /// choice.
    #[test]
    fn compiler_diagnostic_wins_dedup_at_the_same_span() {
        let (vfs, fs) = Vfs::in_memory();
        let path = VfsPath::new("/score.ly").expect("valid path");
        // An unterminated string on the `\version` line: unambiguous, guaranteed to produce at
        // least one recovery diagnostic regardless of exact grammar details elsewhere.
        let content = "\\version \"2.24.0\n{ c4 }\n";
        fs.insert_str(path.clone(), content);

        let mut server = LanguageServer::new(vfs, ServerConfig::default());
        server
            .initialize(test_support::fake_initialize_params())
            .expect("first initialize succeeds");
        server.initialized();

        let uri = negotiate::vfs_path_to_uri(&path).expect("path converts to a URI");
        server.did_open(test_support::fake_did_open(uri.as_str(), content));

        let token = CancellationToken::new();
        let before = server
            .diagnostics(&uri, &token)
            .expect("an open document always answers");
        assert!(
            !before.is_empty(),
            "the unterminated string should produce at least one parser diagnostic",
        );
        // Whatever severity the parser actually chose for this diagnostic — this test's point is
        // the dedup ordering, not a claim about which severity an unterminated string deserves.
        let severity =
            severity_from_lsp(before[0].severity.expect("every diagnostic has a severity"));

        let file = server
            .workspace
            .vfs()
            .existing_file_id(&path)
            .expect("did_open interned this file");
        let encoding = server.position_encoding().expect("initialized above");
        let text = server
            .workspace
            .vfs()
            .contents(file)
            .expect("the overlay holds the opened text");
        let range = before[0].range;
        let start = text
            .line_index()
            .line_col_to_offset(
                LineCol::new(range.start.line, range.start.character),
                encoding,
            )
            .expect("the parser's own diagnostic range is a valid position");
        let end = text
            .line_index()
            .line_col_to_offset(LineCol::new(range.end.line, range.end.character), encoding)
            .expect("the parser's own diagnostic range is a valid position");
        let primary = Span::new(file, TextRange::new(start, end).expect("start <= end"));

        let compiler_wording = "syntax error, unexpected end of input";
        let compiler_diagnostic =
            Diagnostic::builder(DiagnosticCode::new(CodeProducer::LilyBuild, 1), severity)
                .message(compiler_wording)
                .primary(primary)
                .source(lilycore::diagnostic::DiagnosticSource::LilyBuild {
                    lilypond_version: "2.26.0".to_owned(),
                })
                .build()
                .expect("every required field was supplied");

        let mut files = BTreeMap::new();
        files.insert(file, path.clone());
        let outcome = fake_outcome(vec![compiler_diagnostic], files);
        server.record_build_outcome(&uri, &outcome);

        let after = server
            .diagnostics(&uri, &token)
            .expect("an open document always answers");
        assert_eq!(
            after.len(),
            before.len(),
            "the compiler diagnostic at the same span should merge with the parser's, not add to it",
        );
        assert_eq!(
            after[0].message, compiler_wording,
            "the compiler's wording should survive dedup, per this module's documented ordering choice",
        );
    }

    /// A retained build diagnostic is discarded, not shown, once the file it describes has changed.
    #[test]
    fn retained_diagnostic_is_discarded_after_the_file_changes() {
        let (vfs, fs) = Vfs::in_memory();
        let path = VfsPath::new("/score.ly").expect("valid path");
        let content = "\\version \"2.24.0\"\n{ c4 d4 }\n";
        fs.insert_str(path.clone(), content);

        let mut server = LanguageServer::new(vfs, ServerConfig::default());
        server
            .initialize(test_support::fake_initialize_params())
            .expect("first initialize succeeds");
        server.initialized();

        let uri = negotiate::vfs_path_to_uri(&path).expect("path converts to a URI");
        server.did_open(test_support::fake_did_open(uri.as_str(), content));

        let file = server
            .workspace
            .vfs()
            .existing_file_id(&path)
            .expect("did_open interned this file");
        let primary = Span::new(
            file,
            TextRange::new(0.into(), 1.into()).expect("start <= end"),
        );
        let forged = Diagnostic::builder(
            DiagnosticCode::new(CodeProducer::LilyBuild, 1),
            Severity::Warning,
        )
        .message("a retained warning")
        .primary(primary)
        .source(lilycore::diagnostic::DiagnosticSource::LilyBuild {
            lilypond_version: "2.26.0".to_owned(),
        })
        .build()
        .expect("every required field was supplied");

        let mut files = BTreeMap::new();
        files.insert(file, path.clone());
        server.record_build_outcome(&uri, &fake_outcome(vec![forged], files));

        let token = CancellationToken::new();
        let with_retained = server.diagnostics(&uri, &token).expect("open document");
        assert!(
            with_retained
                .iter()
                .any(|d| d.message == "a retained warning"),
            "the retained diagnostic should be visible before any edit",
        );

        server.did_change(test_support::fake_did_change_whole(
            uri.as_str(),
            2,
            "\\version \"2.24.0\"\n{ c4 d4 e4 }\n",
        ));

        let after_edit = server.diagnostics(&uri, &token).expect("open document");
        assert!(
            !after_edit.iter().any(|d| d.message == "a retained warning"),
            "the retained diagnostic should be discarded once the file changed",
        );
    }
}
