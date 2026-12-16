// SPDX-License-Identifier: MIT OR Apache-2.0

//! `cargo xtask measure-conformance` — the differential-testing harness behind
//! `docs/CONFORMANCE.md` (ADR-0002's own citation of this measurement).
//!
//! For every fixture in the corpus, this compiles it with a real LilyPond
//! (`lilyfixtures::verify::verify` — the same real-compile harness `lilyforge fixtures verify`
//! and `lilyfixtures`' own gated corpus test already use, not reimplemented a third time) and
//! parses it with `lilyparse`, then classifies the pair into one of four outcomes: both accept,
//! LilyPond accepts and `lilyparse` rejects (a **false rejection** — the more concerning class,
//! since it means a file a musician can actually compile is one this crate cannot analyse at
//! all), LilyPond rejects and `lilyparse` accepts (a **false acceptance** — expected for the
//! semantic-only failures ADR-0002 already draws the line at, and a bug for anything else), and
//! both reject. [`KNOWN_LIMITATIONS`] is the hand-maintained explanation for every disagreement
//! this command's own development already investigated and confirmed is a deliberate limitation;
//! a disagreement not in that table is rendered as `**UNEXPLAINED**` rather than silently
//! dropped, so a future regression cannot hide in a document nobody re-reads closely.
//!
//! Regenerating `docs/CONFORMANCE.md` for a newer LilyPond release is running this command again
//! against that release's binary — see that document's own *Re-measuring* section.

use std::collections::BTreeMap;

use anyhow::{Context as _, Result};
use camino::Utf8PathBuf;
use lilycore::cancel::CancellationToken;
use lilycore::text::Text;
use lilycore::vfs::VfsPath;
use lilyfixtures::{verify, Category, Corpus, ExpectationKind, Fixture, FixtureFilter};
use lilyparse::builtins::{BuiltinDb, BuiltinDbVersion};
use lilyparse::parser::parse_with_builtins;
use lilytool::{DiscoveryOptions, Toolchain, ToolchainRegistry};

use crate::context::Context;
use crate::report;

/// Arguments for `measure-conformance`.
#[derive(Debug, Clone, clap::Args)]
pub(crate) struct Args {
    /// The LilyPond binary to measure against. Discovered on `PATH` and platform-conventional
    /// locations if not given.
    #[arg(long, value_name = "PATH")]
    pub(crate) lilypond: Option<Utf8PathBuf>,
    /// Where to write the report. Defaults to `docs/CONFORMANCE.md`.
    #[arg(long, value_name = "PATH")]
    pub(crate) out: Option<Utf8PathBuf>,
}

/// One fixture the corpus's own cycle-detection test already excludes from an automatic sweep —
/// `fixtures/includes/cycle-a.ly` never terminates under real LilyPond
/// (`lilyfixtures::verify`'s own module documentation measures roughly 1 GiB/s of runaway memory
/// growth), so it is excluded here on the identical, already-established precedent rather than
/// relying on `verify`'s per-fixture timeout to catch it safely at that growth rate.
const EXCLUDED: &[&str] = &["includes/cycle-a"];

/// A disagreement this command's own development has investigated and attributes to a stated,
/// deliberate limitation — never to an unfixed defect. Kept
/// as `(fixture id, explanation)` rather than folded into the corpus manifest itself: this is a
/// property of the *comparison* (this crate vs. this LilyPond release), not of the fixture.
const KNOWN_LIMITATIONS: &[(&str, &str)] = &[
    (
        "errors/bad-duration",
        "a non-power-of-two duration is a semantic error, not a syntax one; ADR-0002 forbids \
         evaluating values while parsing, so the syntax alone is accepted",
    ),
    (
        "errors/bad-time-signature",
        "an out-of-range time signature is a semantic error; the syntax `\\time N/M` is generic \
         over N and M (docs/LILYPOND-GRAMMAR.md §7)",
    ),
    (
        "errors/bad-toplevel",
        "a top-level construct that is syntactically fine but semantically meaningless (per the \
         fixture's own intent) is not distinguishable from a valid one without evaluation",
    ),
    (
        "errors/empty-score",
        "an empty `\\score` is syntactically complete; LilyPond's rejection is a semantic check \
         over the score's contents, which this crate never evaluates",
    ),
    (
        "errors/invalid-version-string",
        "`crate::directives::scan_directives` deliberately does not validate a `\\version` \
         string's content (see that module's own documentation) — a malformed version is still a \
         syntactically complete `Version` node",
    ),
    (
        "errors/scheme-runtime-error",
        "the failure is a Guile runtime error inside embedded Scheme, which ADR-0002 forbids \
         this crate from ever evaluating; `SchemeExpr` is kept opaque by construction",
    ),
    (
        "errors/scheme-unbound-variable",
        "an unbound Scheme variable is a Guile evaluation-time failure, not a syntax error — the \
         same ADR-0002 boundary as the runtime-error case above",
    ),
    (
        "errors/unknown-command",
        "an unrecognised backslash command is syntactically a well-formed, generic \
         `MusicFunctionCall` (docs/LILYPOND-GRAMMAR.md §7's own honest fallback); whether the name \
         is real is `crate::diagnostics`' concern, not the parser's",
    ),
    (
        "errors/unknown-grob",
        "an unrecognised grob name in `\\override Grob.property` is syntactically a well-formed \
         `PropertyPath`; `crate::diagnostics::UNKNOWN_NAME` (LP0005), not a parse failure, is \
         where this crate reports it",
    ),
    (
        "errors/unknown-pitch",
        "an unrecognised pitch spelling is syntactically an ordinary note-mode word; \
         `crate::diagnostics::UNRESOLVED_PITCH` (LP0004), not a parse failure, is where this crate \
         reports it",
    ),
    (
        "includes/missing-include",
        "an `\\include` naming a file that does not exist is syntactically complete; resolving \
         the target is `lilyproject`'s concern (`LF3002`), never `lilyparse`'s — see \
         `crate::directives`'s own documented boundary",
    ),
    (
        "syntax/stray-tokens-in-sequence",
        "a false rejection by this comparison's own strict definition (`Parse::ok` — zero \
         recorded `SyntaxError`s), not a defect: this fixture's own manifest description states \
         the designed behaviour verbatim — lilyparse wraps each stray `@` in its own `ErrorNode` \
         with one `SyntaxError`, exactly the parser's token-level recovery model, while \
         LilyPond's own, much fuzzier lexical grammar treats a stray character as a \
         non-music expression to warn about and ignore rather than a lexical error at all. Both \
         tools recover and keep compiling the surrounding `e4 f4`; they simply disagree about \
         whether recovering from a stray token counts as \"rejecting\" at all, which is a \
         property of this measurement's binary accept/reject simplification, not of either tool's \
         correctness",
    ),
];

/// One fixture's measured outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    BothAccept,
    FalseReject,
    FalseAccept,
    BothReject,
}

impl Outcome {
    const fn label(self) -> &'static str {
        match self {
            Self::BothAccept => "both accept",
            Self::FalseReject => "false rejection (LilyPond accepts, lilyparse rejects)",
            Self::FalseAccept => "false acceptance (LilyPond rejects, lilyparse accepts)",
            Self::BothReject => "both reject",
        }
    }
}

/// One measured row.
struct Row {
    id: String,
    category: Category,
    outcome: Outcome,
    lilypond_detail: Option<String>,
}

/// Measure and publish. See this module's own documentation for the four-outcome classification.
///
/// # Errors
///
/// Fails if no LilyPond installation can be found, if the corpus cannot be loaded, or if the
/// report cannot be written — each naming what went wrong.
pub(crate) fn run(context: &Context, args: &Args) -> Result<()> {
    let toolchain = find_toolchain(args)?;
    let version = toolchain.version();
    report::step(
        "measure-conformance",
        &format!(
            "measuring lilyparse against LilyPond {version} at {}",
            toolchain.binary()
        ),
    );

    let corpus =
        Corpus::load_from(&context.path("fixtures")).context("loading the fixture corpus")?;
    let db_version = BuiltinDbVersion::new(version.major, version.minor, version.patch);
    let db = BuiltinDb::for_version(db_version)
        .context("no builtin database is embedded in this build of xtask")?;

    let fixtures: Vec<&Fixture> = corpus
        .select(&FixtureFilter::new())
        .into_iter()
        .filter(|fixture| !EXCLUDED.contains(&fixture.id()))
        .collect();

    let compiled = verify(&toolchain, &fixtures).context("compiling the corpus")?;
    let observed: BTreeMap<&str, &verify::Verification> = compiled
        .verifications
        .iter()
        .map(|verification| (verification.id.as_str(), verification))
        .collect();

    let mut rows = Vec::new();
    for fixture in &fixtures {
        let Some(verification) = observed.get(fixture.id()) else {
            continue;
        };
        let lilypond_accepts = matches!(
            verification.observed,
            ExpectationKind::Compiles | ExpectationKind::CompilesWithWarnings
        );

        let Ok(source) = fixture.text() else { continue };
        let Ok(text) = Text::from_str(&source) else {
            continue;
        };
        let parsed = parse_with_builtins(&text, Some(db));
        let lilyparse_accepts = parsed.ok();

        let outcome = match (lilypond_accepts, lilyparse_accepts) {
            (true, true) => Outcome::BothAccept,
            (true, false) => Outcome::FalseReject,
            (false, true) => Outcome::FalseAccept,
            (false, false) => Outcome::BothReject,
        };

        rows.push(Row {
            id: fixture.id().to_owned(),
            category: fixture.metadata().category,
            outcome,
            lilypond_detail: verification.detail.clone(),
        });
    }

    let markdown = render_markdown(&version.to_string(), &rows);
    let out_path = args
        .out
        .clone()
        .unwrap_or_else(|| context.path("docs/CONFORMANCE.md"));
    std::fs::write(&out_path, &markdown).with_context(|| format!("writing {out_path}"))?;

    let disagreements = rows
        .iter()
        .filter(|row| !matches!(row.outcome, Outcome::BothAccept | Outcome::BothReject))
        .count();
    report::info(&format!(
        "wrote {out_path}: {} fixtures measured, {disagreements} disagreement(s)",
        rows.len()
    ));

    Ok(())
}

fn find_toolchain(args: &Args) -> Result<Toolchain> {
    let cache_dir = tempfile::tempdir().context("cannot create a capability-cache directory")?;
    let cache_utf8 = camino::Utf8Path::from_path(cache_dir.path())
        .context("the cache directory is not valid UTF-8")?;
    let cache_path = VfsPath::new(cache_utf8).context("the cache directory path is invalid")?;
    let mut registry = ToolchainRegistry::new(cache_path);

    let options = match &args.lilypond {
        Some(path) => {
            let vfs_path =
                VfsPath::new(path.as_str()).with_context(|| format!("`{path}` is not absolute"))?;
            DiscoveryOptions::only_explicit(vec![vfs_path])
        }
        None => DiscoveryOptions::default(),
    };

    registry
        .discover(&options, &CancellationToken::new())
        .context("discovering LilyPond installations")?;

    registry
        .default()
        .cloned()
        .context("no usable LilyPond installation was found; pass --lilypond")
}

fn render_markdown(version: &str, rows: &[Row]) -> String {
    let mut out = String::new();
    render_intro(&mut out, version);
    render_summary(&mut out, rows);
    render_by_category(&mut out, rows);
    render_disagreements(&mut out, rows);
    render_remeasuring(&mut out);
    out
}

fn render_intro(out: &mut String, version: &str) {
    use std::fmt::Write as _;

    out.push_str("# Conformance\n\n");
    out.push_str(
        "**Generated by `cargo xtask measure-conformance`. Do not hand-edit — see *Re-measuring* \
         below.**\n\n",
    );
    let _ = writeln!(out, "Measured against **GNU LilyPond {version}**.\n");
    out.push_str(
        "Measured against whichever single LilyPond installation `cargo xtask \
         measure-conformance` found on the machine that generated this report (`--lilypond` \
         picks a specific one). Where more than one supported release is installed, run the \
         command again against each and read the reports side by side — this file reflects one \
         run, not a claim about a release that was not actually measured.\n\n",
    );
    out.push_str(
        "ADR-0002's stated risk, made concrete: \"our parser will accept things LilyPond rejects \
         and reject things LilyPond accepts… mitigated by differential testing against a real \
         LilyPond, with measured conformance figures published [here].\" This document is that \
         citation's referent.\n\n",
    );
    out.push_str(
        "**\"lilyparse accepts\" means [`Parse::ok`](../crates/lilyparse/src/parser/driver.rs) — \
         zero recorded `SyntaxError`s — not merely \"produced a tree\": `crate::parser::parse` is \
         a total function that always produces *something*, including for a file lilyparse's own \
         recovery could not fully make sense of, so \"produced a tree\" would make every fixture \
         trivially \"accepted\" and this whole measurement vacuous. The corresponding LilyPond \
         side is `Compiles` **or** `CompilesWithWarnings` — a LilyPond warning and a lilyparse \
         recovered `SyntaxError` are the same kind of event, \"the tool noticed a problem and kept \
         going,\" which is why both count as \"accepts\" here. §3's own \
         `syntax/stray-tokens-in-sequence` entry is exactly the edge this definition draws, worth \
         reading once before treating any single false-rejection row as alarming.\n\n",
    );
}

fn render_summary(out: &mut String, rows: &[Row]) {
    use std::fmt::Write as _;

    let total = rows.len();
    let both_accept = count(rows, Outcome::BothAccept);
    let false_reject = count(rows, Outcome::FalseReject);
    let false_accept = count(rows, Outcome::FalseAccept);
    let both_reject = count(rows, Outcome::BothReject);
    let agreements = both_accept + both_reject;
    #[allow(clippy::cast_precision_loss)]
    let agreement_rate = if total == 0 {
        0.0
    } else {
        100.0 * agreements as f64 / total as f64
    };

    out.push_str("## 1. Summary\n\n");
    let _ = writeln!(
        out,
        "Over **{total}** fixtures, lilyparse and LilyPond **agree {agreements} times \
         ({agreement_rate:.1}%)**.\n"
    );
    out.push_str("| Outcome | Count |\n|---|---|\n");
    let _ = writeln!(out, "| Both accept | {both_accept} |");
    let _ = writeln!(
        out,
        "| **False rejection** — LilyPond accepts, lilyparse rejects | {false_reject} |"
    );
    let _ = writeln!(
        out,
        "| **False acceptance** — LilyPond rejects, lilyparse accepts | {false_accept} |"
    );
    let _ = writeln!(out, "| Both reject | {both_reject} |\n");
}

fn render_by_category(out: &mut String, rows: &[Row]) {
    use std::fmt::Write as _;

    out.push_str("## 2. By category\n\n");
    out.push_str("| Category | Fixtures | Both accept | False rejection | False acceptance | Both reject |\n");
    out.push_str("|---|---|---|---|---|---|\n");
    for category in Category::ALL {
        let in_category: Vec<&Row> = rows.iter().filter(|row| row.category == category).collect();
        if in_category.is_empty() {
            continue;
        }
        let c = |outcome: Outcome| {
            in_category
                .iter()
                .filter(|row| row.outcome == outcome)
                .count()
        };
        let _ = writeln!(
            out,
            "| {category} | {} | {} | {} | {} | {} |",
            in_category.len(),
            c(Outcome::BothAccept),
            c(Outcome::FalseReject),
            c(Outcome::FalseAccept),
            c(Outcome::BothReject),
        );
    }
    out.push('\n');
}

fn render_disagreements(out: &mut String, rows: &[Row]) {
    use std::fmt::Write as _;

    out.push_str("## 3. Every disagreement\n\n");
    let mut disagreements: Vec<&Row> = rows
        .iter()
        .filter(|row| !matches!(row.outcome, Outcome::BothAccept | Outcome::BothReject))
        .collect();
    disagreements.sort_by(|a, b| a.id.cmp(&b.id));

    if disagreements.is_empty() {
        out.push_str("None. Every fixture's outcome agrees between lilyparse and LilyPond.\n\n");
        return;
    }

    out.push_str("| Fixture | Outcome | LilyPond said | Explanation |\n|---|---|---|---|\n");
    for row in &disagreements {
        let explanation = KNOWN_LIMITATIONS
            .iter()
            .find(|(id, _)| *id == row.id)
            .map_or(
                "**UNEXPLAINED** — needs investigation before this is a documented limitation"
                    .to_owned(),
                |(_, text)| (*text).to_owned(),
            );
        let detail = row
            .lilypond_detail
            .as_deref()
            .map_or_else(|| "—".to_owned(), clean_detail);
        let _ = writeln!(
            out,
            "| `{}` | {} | {} | {} |",
            row.id,
            row.outcome.label(),
            markdown_escape(&detail),
            explanation
        );
    }
    out.push('\n');
}

fn render_remeasuring(out: &mut String) {
    out.push_str("## 4. Re-measuring\n\n");
    out.push_str(
        "To re-run this measurement against a different or newer LilyPond release, following \
         `docs/TOOLCHAIN.md`'s own precedent for \"what to re-verify against a new release\":\n\n\
         ```bash\n\
         cargo xtask measure-conformance --lilypond /path/to/lilypond\n\
         ```\n\n\
         This overwrites this file. Review the diff: a new disagreement that is not already in \
         `KNOWN_LIMITATIONS` (`xtask/src/command/measure_conformance.rs`) renders as \
         `**UNEXPLAINED**` above and must be triaged — either a genuine bug in `lilyparse` (fixed \
         before the regenerated report is committed) or a newly discovered deliberate limitation \
         (added to `KNOWN_LIMITATIONS` with the same one-line-explanation discipline as every \
         existing entry, then re-run). The LilyPond version measured against is recorded in \
         *§1's* own byline above, generated from the toolchain actually used — never hand-typed.\n",
    );
}

fn count(rows: &[Row], outcome: Outcome) -> usize {
    rows.iter().filter(|row| row.outcome == outcome).count()
}

fn markdown_escape(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

/// Strip `lilyfixtures::harness::materialise`'s temporary-directory prefix from a compile
/// detail line, so the published report stays stable across re-measurements instead of churning
/// on a fresh random directory name every run — the prefix is this workspace's own fixed naming
/// convention (`TempTree`'s own documentation), not a coincidence this function relies on
/// fragilely.
fn clean_detail(detail: &str) -> String {
    const MARKER: &str = "lilyforge-fixtures-";
    let Some(marker_at) = detail.find(MARKER) else {
        return detail.to_owned();
    };
    let after_marker = &detail[marker_at + MARKER.len()..];
    match after_marker.find('/') {
        Some(slash) => after_marker[slash + 1..].to_owned(),
        None => detail.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code; the allowance is an
    // inner attribute on the `#[cfg(test)]` module and nowhere wider.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn clean_detail_strips_the_temp_directory_prefix() {
        let raw = "/var/folders/xx/T/lilyforge-fixtures-aB3xY/errors/bad-duration.ly:2:7: error: not a duration";
        assert_eq!(
            clean_detail(raw),
            "errors/bad-duration.ly:2:7: error: not a duration"
        );
    }

    #[test]
    fn clean_detail_is_the_identity_without_the_marker() {
        let raw = "error: Missing music in \\score";
        assert_eq!(clean_detail(raw), raw);
    }

    #[test]
    fn markdown_escape_neutralises_table_delimiters_and_newlines() {
        assert_eq!(markdown_escape("a | b\nc"), "a \\| b c");
    }

    #[test]
    fn every_known_limitation_id_is_unique() {
        let mut seen = std::collections::BTreeSet::new();
        for (id, _) in KNOWN_LIMITATIONS {
            assert!(seen.insert(id), "{id} is duplicated in KNOWN_LIMITATIONS");
        }
    }

    #[test]
    fn outcome_labels_name_which_side_disagreed() {
        assert!(Outcome::FalseReject.label().contains("lilyparse rejects"));
        assert!(Outcome::FalseAccept.label().contains("lilyparse accepts"));
    }

    #[test]
    fn render_markdown_with_no_rows_still_produces_every_section() {
        let markdown = render_markdown("2.26.0", &[]);
        assert!(markdown.contains("## 1. Summary"));
        assert!(markdown.contains("## 2. By category"));
        assert!(markdown.contains("## 3. Every disagreement"));
        assert!(markdown.contains("## 4. Re-measuring"));
        assert!(markdown.contains("agree 0 times"));
    }

    #[test]
    fn render_markdown_reports_an_unmapped_disagreement_as_unexplained() {
        let rows = [Row {
            id: "made-up/fixture".to_owned(),
            category: Category::Minimal,
            outcome: Outcome::FalseAccept,
            lilypond_detail: Some("error: something new".to_owned()),
        }];
        let markdown = render_markdown("2.26.0", &rows);
        assert!(markdown.contains("**UNEXPLAINED**"));
        assert!(markdown.contains("made-up/fixture"));
    }
}
