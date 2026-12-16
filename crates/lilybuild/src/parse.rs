// SPDX-License-Identifier: MIT OR Apache-2.0

//! Turning LilyPond's output into [`Diagnostic`]s, with correct positions and file identity.
//!
//! # A pure function over lines, with one documented exception
//!
//! [`parse_output`] does no filesystem I/O, spawns no process, and reads no clock — which is what
//! lets the golden log corpus in `tests/logs/` drive it without a real LilyPond. It takes
//! `ctx: &mut ParseContext<'_>` rather than `&ParseContext<'_>` so that a diagnostic naming a file
//! **outside** the compilation unit can be given a real [`FileId`], interned into the same [`Vfs`]
//! as everything else, rather than a disconnected sentinel a caller could not resolve. Interning a
//! string in memory touches no filesystem, no process and no clock, so the property the golden
//! corpus actually needs — that this function's *output* depends only on its *input* — still holds.
//!
//! # Symlink resolution happens upstream, not here
//!
//! Every path from LilyPond is matched against the compilation unit through
//! [`lilycore::vfs::resolve_symlinks`] on both sides. That function does a real `stat`, which this
//! module must not do. The resolution instead happens once, before the child is even spawned:
//! [`crate::process::Builder`] resolves the entry point and every include path through it and
//! passes LilyPond the *resolved* paths as arguments. Because LilyPond is measured to echo an
//! absolute input path back verbatim, whatever LilyPond prints is then already in resolved form,
//! and [`ParseContext::known`] — built from the same resolved paths — matches it with plain lexical
//! [`VfsPath`] equality. Both sides are canonical; neither needs a second pass.
//!
//! # Where the parenthesised continuation and the Guile trailer go
//!
//! [`lilycore::diagnostic::Diagnostic`] has no field for "supplementary text with no location of
//! its own" — [`lilycore::diagnostic::RelatedSpan`] needs a real span, and a search path or a Guile
//! backtrace does not have one. Rather than force either into a shape that misrepresents it — or
//! extend `lilycore` for a need this narrow — both are appended to the diagnostic's own `message`,
//! on their own lines, exactly as LilyPond prints them. This is recorded as a scope decision, not
//! an oversight: a future need to structure them has a clean, additive path (a
//! `Diagnostic::detail: Vec<String>` field, say), and nothing here would need to change to adopt
//! it.

use std::collections::BTreeMap;

use lilycore::diagnostic::{CodeProducer, Diagnostic, DiagnosticCode, DiagnosticSource, Severity};
use lilycore::id::FileId;
use lilycore::span::{Span, TextRange, TextSize};
use lilycore::text::{LineCol, PositionEncoding, Text};
use lilycore::vfs::{Vfs, VfsPath};
use lilytool::LilyPondVersion;

use crate::process::LogLine;
use crate::progress::BuildPhase;

/// Every diagnostic this module raises carries this code. It does not invent a catalogue of its
/// own; `LB` is `lilybuild`'s namespace ([`CodeProducer::LilyBuild`]), and `0` is reserved as
/// "uncatalogued LilyPond diagnostic" so that real codes can be assigned without this module
/// changing shape.
pub const UNCATALOGUED: DiagnosticCode = DiagnosticCode::new(CodeProducer::LilyBuild, 0);

/// Everything [`parse_output`] learned that is not a [`Diagnostic`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BuildMeta {
    /// The files named by a `fatal error: failed files: …` summary line, exactly as LilyPond quoted
    /// them. Metadata, not a diagnostic: it names files that failed and carries no position.
    pub failed_files: Vec<String>,
    /// `false` when the log does not look like English — the expected progress and diagnostic
    /// markers never appeared in a non-empty log — which is what locale forcing failing looks
    /// like. A single [`Severity::Warning`] is also pushed onto the returned diagnostics in that
    /// case, so that a caller printing them sees the explanation rather than a suspiciously clean
    /// build.
    pub locale_understood: bool,
    /// The LilyPond version whose output this is. Copied from [`ParseContext::lilypond_version`]
    /// rather than parsed from the log itself — this crate already knows it from the `Toolchain`
    /// the build ran, and re-deriving it from output the fallback banner path might not even have
    /// produced in English would be strictly worse.
    pub lilypond_version: LilyPondVersion,
}

/// Everything [`parse_output`] needs about the compilation unit and the toolchain, assembled by
/// the caller — never by this function — so that the function itself touches no filesystem.
#[derive(Debug)]
pub struct ParseContext<'a> {
    /// The virtual filesystem every [`FileId`] in the result is drawn from.
    pub vfs: &'a mut Vfs,
    /// The entry point's own [`FileId`], used for a located-less diagnostic and for the
    /// locale-not-understood warning, both of which have no real position to attribute to.
    pub entry: FileId,
    /// Every path in the compilation unit, already resolved (see the module documentation),
    /// mapped to the [`FileId`] it denotes. A path LilyPond names that is not a key here is
    /// *external*: still interned, through [`Vfs::file_id`], into the same store.
    pub known: BTreeMap<VfsPath, FileId>,
    /// The LilyPond version whose output this is, for [`DiagnosticSource::LilyBuild`].
    pub lilypond_version: LilyPondVersion,
}

/// Turn a build's raw output into diagnostics and metadata.
///
/// See the module documentation for what makes this a pure function and for the two documented
/// scope decisions (interning external files, and where continuation text goes). Never panics: an
/// unparseable line is preserved nowhere by this function (that is the caller's raw log) and simply
/// produces no diagnostic.
#[must_use]
pub fn parse_output(lines: &[LogLine], ctx: &mut ParseContext<'_>) -> (Vec<Diagnostic>, BuildMeta) {
    let mut ordered: Vec<&LogLine> = lines.iter().collect();
    ordered.sort_by_key(|line| line.seq);

    let mut diagnostics: Vec<Diagnostic> = Vec::new();
    let mut meta = BuildMeta {
        failed_files: Vec::new(),
        locale_understood: false,
        lilypond_version: ctx.lilypond_version,
    };
    let mut recognised_anything_english = false;
    let mut index = 0usize;
    // `Vfs::contents` returns a fresh clone of the stored `Text` on every call and does not write
    // the clone's now-populated `LineIndex` back — by design, since `Vfs` never caches disk
    // content (see that method's own documentation). A diagnostic-per-line log would otherwise
    // rebuild the index from scratch for every diagnostic in the same file, turning a linear scan
    // into a quadratic one. Caching the `Text` once per file, for the lifetime of this call, is
    // what keeps the second and later diagnostic in one file cheap.
    let mut text_cache: std::collections::HashMap<FileId, Text> = std::collections::HashMap::new();

    while index < ordered.len() {
        let text = ordered[index].text.as_str();
        index += 1;

        // Checked before `BuildPhase::recognise`: that function treats any `fatal error:` line as
        // the `Finished` phase (it also covers a bare compilation failure with no summary), which
        // would otherwise swallow this more specific line before its file list was ever read.
        if let Some(rest) = text.strip_prefix("fatal error: failed files: ") {
            meta.failed_files.extend(quoted_segments(rest));
            recognised_anything_english = true;
            continue;
        }

        if BuildPhase::recognise(text).is_some() {
            recognised_anything_english = true;
            continue;
        }

        if let Some(search_paths) = search_path_continuation(text) {
            append_to_last(&mut diagnostics, &render_search_path(&search_paths));
            continue;
        }

        if text.starts_with("In procedure ") {
            append_to_last(&mut diagnostics, text);
            // A backtrace can run several lines; keep consuming lines that are themselves neither
            // a new diagnostic nor a recognised phase nor the end-of-build summary, per the "a
            // multi-line Guile backtrace is attached whole".
            while index < ordered.len() {
                let next = ordered[index].text.as_str();
                if located_diagnostic(next).is_some()
                    || located_less_diagnostic(next).is_some()
                    || BuildPhase::recognise(next).is_some()
                    || next.starts_with("fatal error: failed files: ")
                {
                    break;
                }
                append_to_last(&mut diagnostics, next);
                index += 1;
            }
            recognised_anything_english = true;
            continue;
        }

        if let Some((path, line1, col1, severity, message)) = located_diagnostic(text) {
            recognised_anything_english = true;
            let file = resolve_file(ctx, &path);
            let primary = if let Some(source_text) = cached_text(&mut text_cache, ctx.vfs, file) {
                let offset = convert_position(source_text, line1, col1);
                Span::new(file, TextRange::empty(offset))
            } else {
                Span::new(file, TextRange::empty(TextSize::ZERO))
            };

            diagnostics.push(build_diagnostic(severity, message, primary, ctx));

            // The split source echo: two lines, the text before the column and the text after it.
            // Evidence, not content — consumed here and never themselves emitted.
            if index + 1 < ordered.len() {
                let looks_like_echo = located_diagnostic(ordered[index].text.as_str()).is_none()
                    && located_less_diagnostic(ordered[index].text.as_str()).is_none()
                    && BuildPhase::recognise(ordered[index].text.as_str()).is_none()
                    && search_path_continuation(ordered[index].text.as_str()).is_none();
                if looks_like_echo {
                    index += 2;
                }
            }
            continue;
        }

        if let Some((severity, message)) = located_less_diagnostic(text) {
            recognised_anything_english = true;
            let primary = Span::empty(ctx.entry, TextSize::ZERO);
            diagnostics.push(build_diagnostic(severity, message, primary, ctx));
        }

        // Anything else — a source echo already consumed above, a progress line this build does
        // not recognise, stray text — is neither a diagnostic nor metadata, and is not this
        // function's job to preserve.
    }

    meta.locale_understood = recognised_anything_english || ordered.is_empty();
    if !meta.locale_understood {
        diagnostics.push(unrecognised_log_warning(ctx));
    }

    (diagnostics, meta)
}

fn build_diagnostic(
    severity: Severity,
    message: String,
    primary: Span,
    ctx: &ParseContext<'_>,
) -> Diagnostic {
    Diagnostic {
        severity,
        code: UNCATALOGUED,
        message,
        primary,
        related: Vec::new(),
        source: DiagnosticSource::LilyBuild {
            lilypond_version: ctx.lilypond_version.to_string(),
        },
        fixes: Vec::new(),
        tags: Vec::new(),
    }
}

fn unrecognised_log_warning(ctx: &ParseContext<'_>) -> Diagnostic {
    build_diagnostic(
        Severity::Warning,
        "this build's log does not look like English output; locale forcing may have failed, \
         and no diagnostics could be parsed from it"
            .to_owned(),
        Span::empty(ctx.entry, TextSize::ZERO),
        ctx,
    )
}

/// Resolve `path` to a [`FileId`], through [`ParseContext::known`] first and through
/// [`Vfs::file_id`] otherwise — which is what mints a real, resolvable identifier for a file
/// outside the compilation unit rather than dropping the diagnostic.
fn resolve_file(ctx: &mut ParseContext<'_>, path: &str) -> FileId {
    if let Ok(parsed) = VfsPath::new(path) {
        if let Some(&id) = ctx.known.get(&parsed) {
            return id;
        }
        tracing::warn!(
            path,
            "a diagnostic names a file outside the compilation unit"
        );
        return ctx.vfs.file_id(&parsed);
    }
    // Not even a well-formed absolute path (should not happen: LilyPond was given one). Attributed
    // to the build itself rather than dropped.
    ctx.entry
}

/// The `Text` for `file`, fetched through `vfs` once per [`parse_output`] call and reused after
/// that — see the cache's own comment at its declaration for why a second fetch would otherwise
/// silently redo `O(document length)` work.
fn cached_text<'a>(
    cache: &'a mut std::collections::HashMap<FileId, Text>,
    vfs: &Vfs,
    file: FileId,
) -> Option<&'a Text> {
    if let std::collections::hash_map::Entry::Vacant(entry) = cache.entry(file) {
        entry.insert(vfs.contents(file).ok()?);
    }
    cache.get(&file)
}

/// Convert a 1-based line and a 1-based **code-point** column — LilyPond's own units, per
/// `docs/POSITION-ENCODING.md` §6.1 — to a byte offset in `text`.
///
/// A column past the end of the line clamps to the line's end and is logged at `debug`: LilyPond
/// does emit such columns and this must not fail on them.
fn convert_position(text: &Text, line1: u32, col1: u32) -> TextSize {
    let index = text.line_index();
    let line0 = line1.saturating_sub(1);
    let mut col0 = col1.saturating_sub(1);
    // A byte-order mark is content to LilyPond (§6.4) but is stripped from `Text`'s own content, so
    // its one extra leading character on the first line is subtracted here rather than added back
    // as a byte count — `bom_len` is for byte offsets arriving from outside, and this column has
    // not become one yet.
    if line0 == 0 && text.has_bom() {
        col0 = col0.saturating_sub(1);
    }

    if let Some(offset) =
        index.line_col_to_offset(LineCol::new(line0, col0), PositionEncoding::Utf32)
    {
        return offset;
    }

    tracing::debug!(
        line = line1,
        col = col1,
        "a diagnostic's column is past the end of its line; clamping"
    );
    index
        .line_range(line0)
        .map_or(TextSize::ZERO, TextRange::end)
}

/// Parse `path:line:col: severity: message`, scanning from the right so that a Windows drive
/// letter's own colon in `path` is never mistaken for a field separator.
fn located_diagnostic(line: &str) -> Option<(String, u32, u32, Severity, String)> {
    const MARKERS: [(&str, Severity); 3] = [
        (": programming error: ", Severity::Warning),
        (": error: ", Severity::Error),
        (": warning: ", Severity::Warning),
    ];

    let (marker_at, marker, severity) = MARKERS
        .iter()
        .filter_map(|&(marker, severity)| line.find(marker).map(|at| (at, marker, severity)))
        .min_by_key(|&(at, ..)| at)?;

    let head = &line[..marker_at];
    let message = line[marker_at + marker.len()..].to_owned();

    let (rest, col_str) = head.rsplit_once(':')?;
    let (path, line_str) = rest.rsplit_once(':')?;
    if path.is_empty() {
        return None;
    }
    let line1: u32 = line_str.parse().ok()?;
    let col1: u32 = col_str.parse().ok()?;

    Some((path.to_owned(), line1, col1, severity, message))
}

/// Parse a located-less diagnostic: `severity: message`, with no `path:line:col:` prefix at all.
fn located_less_diagnostic(line: &str) -> Option<(Severity, String)> {
    for (marker, severity) in [
        ("programming error: ", Severity::Warning),
        ("error: ", Severity::Error),
        ("warning: ", Severity::Warning),
    ] {
        if let Some(rest) = line.strip_prefix(marker) {
            return Some((severity, rest.to_owned()));
        }
    }
    None
}

/// Parse the parenthesised continuation naming the search path — `(search path:` followed by a
/// colon-separated list in backtick-quotes — into its component directories.
fn search_path_continuation(line: &str) -> Option<Vec<String>> {
    let inner = line
        .strip_prefix("(search path: \u{60}")?
        .strip_suffix("')")?;
    Some(inner.split(':').map(ToOwned::to_owned).collect())
}

fn render_search_path(paths: &[String]) -> String {
    let mut rendered = String::from("search path:");
    for path in paths {
        rendered.push_str("\n  ");
        rendered.push_str(path);
    }
    rendered
}

/// Every double-quoted segment in `text`, unescaped minimally (LilyPond does not escape quotes
/// inside this particular summary line).
fn quoted_segments(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('"') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('"') else { break };
        found.push(after[..end].to_owned());
        rest = &after[end + 1..];
    }
    found
}

fn append_to_last(diagnostics: &mut [Diagnostic], extra: &str) {
    if let Some(last) = diagnostics.last_mut() {
        last.message.push('\n');
        last.message.push_str(extra);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use crate::process::Stream;

    use super::*;

    fn line(seq: u64, text: &str) -> LogLine {
        LogLine {
            seq,
            stream: Stream::Stderr,
            text: text.to_owned(),
        }
    }

    #[test]
    fn a_clean_build_yields_no_diagnostics() {
        let (mut vfs, fs) = Vfs::in_memory();
        fs.insert_str(VfsPath::new("/proj/score.ly").unwrap(), "{ c4 }\n");
        let entry = vfs.file_id(&VfsPath::new("/proj/score.ly").unwrap());
        let mut known = BTreeMap::new();
        known.insert(VfsPath::new("/proj/score.ly").unwrap(), entry);
        let mut ctx = ParseContext {
            vfs: &mut vfs,
            entry,
            known,
            lilypond_version: LilyPondVersion::new(2, 26, 0),
        };
        let lines = [
            line(0, "Processing `/proj/score.ly'"),
            line(1, "Parsing..."),
            line(2, "Interpreting music..."),
            line(3, "Success: compilation successfully completed"),
        ];
        let (diagnostics, meta) = parse_output(&lines, &mut ctx);
        assert!(diagnostics.is_empty());
        assert!(meta.locale_understood);
        assert!(meta.failed_files.is_empty());
    }

    #[test]
    fn a_located_error_converts_its_code_point_column() {
        let (mut vfs, fs) = Vfs::in_memory();
        // "é" is two bytes, one code point: `\bogus` begins at code point 6 (0-based), byte 7.
        fs.insert_str(VfsPath::new("/proj/a.ly").unwrap(), "{ c4^é \\bogus }\n");
        let entry = vfs.file_id(&VfsPath::new("/proj/a.ly").unwrap());
        let mut known = BTreeMap::new();
        known.insert(VfsPath::new("/proj/a.ly").unwrap(), entry);
        let mut ctx = ParseContext {
            vfs: &mut vfs,
            entry,
            known,
            lilypond_version: LilyPondVersion::new(2, 26, 0),
        };
        let lines = [
            line(
                0,
                "/proj/a.ly:1:7: error: unknown escaped string: `\\bogus'",
            ),
            line(1, "{ c4^é "),
            line(2, "       \\bogus }"),
        ];
        let (diagnostics, _meta) = parse_output(&lines, &mut ctx);
        assert_eq!(diagnostics.len(), 1);
        let diagnostic = &diagnostics[0];
        assert_eq!(diagnostic.severity, Severity::Error);
        assert_eq!(diagnostic.primary.file, entry);
        // Byte 7: `{ c4^` is 5 bytes, `é` is 2 bytes = offset 7, the space before `\bogus`... let's
        // just assert it lands where `Text::slice` says the caret should.
        let text = vfs.contents(entry).unwrap();
        let range = TextRange::at(diagnostic.primary.range.start(), TextSize::new(1)).unwrap();
        assert_eq!(text.slice(range).unwrap(), " ");
    }

    #[test]
    fn an_unresolved_include_carries_its_search_path_and_is_not_a_diagnostic_itself() {
        let (mut vfs, fs) = Vfs::in_memory();
        fs.insert_str(VfsPath::new("/proj/a.ly").unwrap(), "\\include \"x.ily\"\n");
        let entry = vfs.file_id(&VfsPath::new("/proj/a.ly").unwrap());
        let mut known = BTreeMap::new();
        known.insert(VfsPath::new("/proj/a.ly").unwrap(), entry);
        let mut ctx = ParseContext {
            vfs: &mut vfs,
            entry,
            known,
            lilypond_version: LilyPondVersion::new(2, 26, 0),
        };
        let lines = [
            line(0, "/proj/a.ly:1:10: error: cannot find file: `x.ily'"),
            line(1, "(search path: `/proj:/data/ly')"),
            line(2, "\\include "),
            line(3, "         \"x.ily\""),
            line(4, "fatal error: failed files: \"/proj/a.ly\""),
        ];
        let (diagnostics, meta) = parse_output(&lines, &mut ctx);
        assert_eq!(diagnostics.len(), 1);
        assert!(diagnostics[0].message.contains("/data/ly"));
        assert_eq!(meta.failed_files, vec!["/proj/a.ly".to_owned()]);
    }

    #[test]
    fn a_guile_trailer_is_attached_to_the_diagnostic_above_it() {
        let (mut vfs, fs) = Vfs::in_memory();
        fs.insert_str(VfsPath::new("/proj/a.ly").unwrap(), "#(car (list))\n");
        let entry = vfs.file_id(&VfsPath::new("/proj/a.ly").unwrap());
        let mut known = BTreeMap::new();
        known.insert(VfsPath::new("/proj/a.ly").unwrap(), entry);
        let mut ctx = ParseContext {
            vfs: &mut vfs,
            entry,
            known,
            lilypond_version: LilyPondVersion::new(2, 26, 0),
        };
        let lines = [
            line(
                0,
                "/proj/a.ly:1:2: error: Guile signaled an error for the expression beginning here",
            ),
            line(1, "#"),
            line(2, " (car (list))"),
            line(3, "In procedure car: Wrong type (expecting pair): ()"),
        ];
        let (diagnostics, _meta) = parse_output(&lines, &mut ctx);
        assert_eq!(diagnostics.len(), 1);
        assert!(diagnostics[0].message.contains("In procedure car"));
    }

    #[test]
    fn a_located_less_diagnostic_is_attributed_to_the_entry_file_with_an_empty_span() {
        let (mut vfs, fs) = Vfs::in_memory();
        fs.insert_str(VfsPath::new("/proj/a.ly").unwrap(), "{ c4 }\n");
        let entry = vfs.file_id(&VfsPath::new("/proj/a.ly").unwrap());
        let mut ctx = ParseContext {
            vfs: &mut vfs,
            entry,
            known: BTreeMap::new(),
            lilypond_version: LilyPondVersion::new(2, 26, 0),
        };
        let lines = [line(0, "warning: no such program option: nosuchoption")];
        let (diagnostics, _meta) = parse_output(&lines, &mut ctx);
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].primary.file, entry);
        assert!(diagnostics[0].primary.range.is_empty());
        assert_eq!(diagnostics[0].severity, Severity::Warning);
    }

    #[test]
    fn a_diagnostic_outside_the_compilation_unit_is_interned_rather_than_dropped() {
        let (mut vfs, fs) = Vfs::in_memory();
        fs.insert_str(VfsPath::new("/proj/a.ly").unwrap(), "{ c4 }\n");
        fs.insert_str(
            VfsPath::new("/opt/lily/ly/engraver-init.ly").unwrap(),
            "\\bogus\n",
        );
        let entry = vfs.file_id(&VfsPath::new("/proj/a.ly").unwrap());
        let mut ctx = ParseContext {
            vfs: &mut vfs,
            entry,
            known: BTreeMap::new(),
            lilypond_version: LilyPondVersion::new(2, 26, 0),
        };
        let lines = [line(
            0,
            "/opt/lily/ly/engraver-init.ly:1:1: error: unknown escaped string: `\\bogus'",
        )];
        let (diagnostics, _meta) = parse_output(&lines, &mut ctx);
        assert_eq!(diagnostics.len(), 1);
        assert_ne!(diagnostics[0].primary.file, entry);
        assert_eq!(
            vfs.path(diagnostics[0].primary.file),
            Some(&VfsPath::new("/opt/lily/ly/engraver-init.ly").unwrap())
        );
    }

    #[test]
    fn a_non_english_log_is_detected_and_reported_rather_than_read_as_clean() {
        let (mut vfs, _fs) = Vfs::in_memory();
        let entry = vfs.file_id(&VfsPath::new("/proj/a.ly").unwrap());
        let mut ctx = ParseContext {
            vfs: &mut vfs,
            entry,
            known: BTreeMap::new(),
            lilypond_version: LilyPondVersion::new(2, 26, 0),
        };
        let lines = [
            line(0, "Elaborazione di «/proj/a.ly»"),
            line(1, "Analisi..."),
            line(2, "Riuscito: compilazione completata con successo"),
        ];
        let (diagnostics, meta) = parse_output(&lines, &mut ctx);
        assert!(!meta.locale_understood);
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].severity, Severity::Warning);
    }

    #[test]
    fn an_empty_log_is_understood_and_not_a_locale_warning() {
        let (mut vfs, _fs) = Vfs::in_memory();
        let entry = vfs.file_id(&VfsPath::new("/proj/a.ly").unwrap());
        let mut ctx = ParseContext {
            vfs: &mut vfs,
            entry,
            known: BTreeMap::new(),
            lilypond_version: LilyPondVersion::new(2, 26, 0),
        };
        let (diagnostics, meta) = parse_output(&[], &mut ctx);
        assert!(diagnostics.is_empty());
        assert!(meta.locale_understood);
    }

    #[test]
    fn the_parser_never_panics_on_arbitrary_bytes() {
        let (mut vfs, _fs) = Vfs::in_memory();
        let entry = vfs.file_id(&VfsPath::new("/proj/a.ly").unwrap());
        let mut ctx = ParseContext {
            vfs: &mut vfs,
            entry,
            known: BTreeMap::new(),
            lilypond_version: LilyPondVersion::new(2, 26, 0),
        };
        let junk: Vec<LogLine> = (0..50)
            .map(|i| line(i, "not : a : real : diagnostic : at : all"))
            .collect();
        let _ = parse_output(&junk, &mut ctx);
    }
}
