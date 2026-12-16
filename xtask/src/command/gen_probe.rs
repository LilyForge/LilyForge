// SPDX-License-Identifier: MIT OR Apache-2.0

//! `cargo xtask gen-probe` — generate `crates/groblens/probe/lilyforge-<major>.<minor>.ly` from a
//! real LilyPond installation.
//!
//! # Why this lives in `xtask`, and why it may depend on `lilytool`
//!
//! Exactly the reasoning `gen_builtins.rs`'s own module documentation gives for the same shape of
//! problem: the probe is inherently *about* a specific LilyPond installation, `groblens` itself
//! must never invoke LilyPond directly to produce its own committed data, and `xtask` is the one
//! place `layers.toml` permits this kind of installation-facing generator to live, named
//! explicitly in its `[[permitted]]` list.
//!
//! # Discovery, never a hand-transcribed grob-type table
//!
//! Every grob type this command instruments comes from evaluating `all-grob-descriptions` inside
//! a real, running LilyPond — the same binding `xtask gen-builtins` already reads for the same
//! reason (`scm/lily/define-grobs.scm`) — never from a list this command's own source hand-copies.
//! A future LilyPond release's new grob types are covered automatically by re-running this
//! command, not by a human remembering to add a line, per the requirement.
//!
//! # The generated file's shape
//!
//! [`PROBE_CORE`] (embedded from `gen_probe_core.scm`, itself the file this command's own
//! empirical work against a real installation produced and verified — see that file's
//! documentation and `docs/GROBLENS-PROBE.md`) is version-independent Scheme: the context-path
//! stamping engraver, moment/piece/ordinal computation, property tagging, and the
//! `lilyforge-probe` procedure every override below points at. This command appends exactly the
//! version-specific part: one `\override <Type>.after-line-breaking = #lilyforge-probe` per
//! discovered grob type, inside a `\layout { \context { \Score \consists ... } }` block — the
//! generated file is otherwise identical across every LilyPond version.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{bail, Context as _, Result};
use camino::Utf8PathBuf;
use lilycore::cancel::CancellationToken;
use lilycore::vfs::VfsPath;
use lilytool::{DiscoveryOptions, ToolchainRegistry};

use crate::context::Context;
use crate::report;

/// Arguments for `gen-probe`.
#[derive(Debug, Clone, clap::Args)]
pub(crate) struct Args {
    /// The LilyPond binary to generate against. Discovered on `PATH` and platform-conventional
    /// locations if not given.
    #[arg(long, value_name = "PATH")]
    pub(crate) lilypond: Option<Utf8PathBuf>,
    /// Where to write the generated probe file and `PROVENANCE.md`. Defaults to
    /// `crates/groblens/probe/`.
    #[arg(long, value_name = "DIR")]
    pub(crate) out: Option<Utf8PathBuf>,
    /// How long the discovery compile and the sanity-check compile may each run before being
    /// killed.
    #[arg(long, value_name = "SECONDS", default_value_t = 120)]
    pub(crate) timeout_seconds: u64,
}

/// The version-independent core of the probe: the stamping engraver and `lilyforge-probe` itself.
/// See the module documentation and this file's own header comment for provenance.
const PROBE_CORE: &str = include_str!("gen_probe_core.scm");

/// Grob types that are never instrumented, discovered by bisection against real output, not
/// guessed at. The tier-1 narrowing: merely overriding `after-line-breaking` on any of these —
/// with a **no-op** callback body, confirmed by isolating the effect from every other change this
/// probe makes — perturbed real PostScript output: `BarNumber` and `MetronomeMark` on
/// `fixtures/generated/multi-movement.ly`, `VoltaBracketSpanner` on
/// `fixtures/syntax/repeats.ly` (found by the corpus-wide sweep the design requires, which is exactly
/// what caught it — a fixture with `\repeat volta` was not part of the smaller set used to find
/// the first two). All three are auto-positioned, `outside-staff-interface` grobs; the most likely
/// explanation is that LilyPond's own outside-staff placement heuristic for exactly this class
/// reacts to the mere presence of a grob-level override, independent of what it does — but the
/// mechanism was not chased further once each empirical exclusion confirmed safe.
/// `docs/GROBLENS-PROBE.md` records every bisection. A future LilyPond release adding a new grob
/// type with the same property is not protected by this list; the corpus-wide gate is what
/// actually catches that on the next regeneration, not this list's completeness.
const NEVER_INSTRUMENT: &[&str] = &["BarNumber", "MetronomeMark", "VoltaBracketSpanner"];

/// The Scheme fragment run once, in a throwaway compile, to list every real grob type by name.
const DISCOVER_GROBS_SCRIPT: &str = "\
#(let ((port (open-output-file (getenv \"LILYFORGE_GEN_PROBE_GROBS_OUT\"))))
   (write (map (lambda (entry) (symbol->string (car entry))) all-grob-descriptions) port)
   (close-port port))
";

/// The Scheme fragment run once, in a throwaway compile, to extract every grob type's own default
/// property alist — `all-grob-descriptions` (the same binding [`DISCOVER_GROBS_SCRIPT`] reads, and
/// the same one `groblens` names: "the same category of generator
/// the probe already built for the probe's per-grob-type override scaffolding, which already has
/// to enumerate every grob type"). Each entry's alist pairs a property name with either a plain
/// default value or a procedure (a callback) — `meta` itself (interfaces, class, description) is
/// skipped, since it is not a property default.
///
/// Writes one `GROB_TYPE\tPROPERTY\tTAG\tVALUE` line per default — the wire format
/// `crates/groblens/src/model/properties.rs`'s `parse_generated` reads — tagging each value with
/// the same vocabulary `gen_probe_core.scm`'s own `lilyforge-tag-value` uses for the probe's
/// property snapshots, so a reader only needs to learn one tagging scheme for this whole crate. A
/// proper list default (for example `parenthesis-friends`'s `(accidental-grob dot)`) is tagged
/// `unrepresentable` rather than forced into the `pair` shape, mirroring
/// `docs/GROBLENS-PROBE.md`'s own documented reason `PropertyValue` has no list variant.
const DEFAULT_PROPERTIES_SCRIPT: &str = "\
#(let ((port (open-output-file (getenv \"LILYFORGE_GEN_PROBE_DEFAULTS_OUT\"))))
   (define (lilyforge-gen-tag-value v)
     (cond
       ((boolean? v) (cons \"bool\" (if v \"true\" \"false\")))
       ((number? v) (cons \"number\" (number->string (exact->inexact v))))
       ((symbol? v) (cons \"symbol\" (symbol->string v)))
       ((string? v) (cons \"string\" v))
       ((procedure? v)
        (cons \"callback\" (let ((name (procedure-name v))) (if name (symbol->string name) \"anonymous\"))))
       (else (cons \"unrepresentable\" \"\"))))
   (for-each
    (lambda (entry)
      (let ((type-name (symbol->string (car entry))))
        (for-each
         (lambda (prop)
           (if (not (eq? (car prop) 'meta))
               (let* ((tagged (lilyforge-gen-tag-value (cdr prop)))
                      (tag (car tagged))
                      (value (cdr tagged)))
                 (display type-name port)
                 (display \"\t\" port)
                 (display (symbol->string (car prop)) port)
                 (display \"\t\" port)
                 (display tag port)
                 (display \"\t\" port)
                 (display value port)
                 (newline port))))
         (cdr entry))))
    all-grob-descriptions)
   (close-port port))
";

/// Generate the probe file for one real LilyPond installation.
///
/// # Errors
///
/// Fails if no installation can be found, if either throwaway compile does not finish within the
/// timeout or does not produce its expected output, or if the generated probe fails its own
/// sanity-check compile — each naming what went wrong, matching `gen_builtins`'s own "fail loudly
/// and specifically" discipline.
pub(crate) fn run(context: &Context, args: &Args) -> Result<()> {
    let toolchain = find_toolchain(args)?;
    let version = toolchain.version();
    report::step(
        "gen-probe",
        &format!(
            "generating the probe for LilyPond {version} at {}",
            toolchain.binary()
        ),
    );

    let grob_types = discover_grob_types(&toolchain, Duration::from_secs(args.timeout_seconds))?;
    if grob_types.is_empty() {
        bail!("LilyPond {version} reported zero grob types; refusing to write an empty probe");
    }

    let generated_at = chrono_like_timestamp();
    let rendered = render_probe_file(&version.to_string(), &generated_at, &grob_types);

    sanity_check(
        &toolchain,
        &rendered,
        Duration::from_secs(args.timeout_seconds),
    )?;

    let output_dir = args
        .out
        .clone()
        .unwrap_or_else(|| context.path("crates/groblens/probe"));
    std::fs::create_dir_all(&output_dir).with_context(|| format!("creating {output_dir}"))?;

    let file_name = format!("lilyforge-{}.{}.ly", version.major, version.minor);
    let out_path = output_dir.join(&file_name);
    std::fs::write(&out_path, &rendered).with_context(|| format!("writing {out_path}"))?;

    let instrumented_count = grob_types
        .iter()
        .filter(|t| !NEVER_INSTRUMENT.contains(&t.as_str()))
        .count();
    update_provenance(
        &output_dir,
        &toolchain,
        &file_name,
        &generated_at,
        instrumented_count,
    )?;

    report::info(&format!(
        "wrote {out_path} ({} bytes, {} of {} discovered grob types instrumented — {} excluded, \
         see NEVER_INSTRUMENT)",
        rendered.len(),
        instrumented_count,
        grob_types.len(),
        grob_types.len() - instrumented_count,
    ));

    // Extend this same generator, rather than build a
    // second pipeline, to also emit `groblens`'s own `DefaultGrobProperties` table.
    let raw_defaults =
        extract_default_properties(&toolchain, Duration::from_secs(args.timeout_seconds))?;
    let defaults_rendered =
        render_default_properties_file(&version.to_string(), &generated_at, &raw_defaults);
    let defaults_output_dir = context.path("crates/groblens/generated");
    std::fs::create_dir_all(&defaults_output_dir)
        .with_context(|| format!("creating {defaults_output_dir}"))?;
    let defaults_file_name = format!("default-properties-{}.{}.txt", version.major, version.minor);
    let defaults_out_path = defaults_output_dir.join(&defaults_file_name);
    std::fs::write(&defaults_out_path, &defaults_rendered)
        .with_context(|| format!("writing {defaults_out_path}"))?;
    let grob_type_count = defaults_rendered
        .lines()
        .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
        .filter_map(|line| line.split('\t').next())
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    update_default_properties_provenance(
        &defaults_output_dir,
        &toolchain,
        &defaults_file_name,
        &generated_at,
        grob_type_count,
    )?;
    report::info(&format!(
        "wrote {defaults_out_path} ({} bytes, defaults for {grob_type_count} grob types)",
        defaults_rendered.len(),
    ));

    Ok(())
}

/// Find and identify the installation to generate against — identical in structure to
/// `gen_builtins::find_toolchain`, duplicated rather than shared because each command owns its
/// own throwaway cache directory and neither is a library other `xtask` commands should import.
fn find_toolchain(args: &Args) -> Result<lilytool::Toolchain> {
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

    if let Some(toolchain) = registry.default() {
        return Ok(toolchain.clone());
    }

    bail!(
        "no usable LilyPond installation found{}",
        args.lilypond
            .as_ref()
            .map(|path| format!(" at `{path}`"))
            .unwrap_or_default(),
    );
}

/// Ask `all-grob-descriptions` for every grob type name, sorted for a deterministic, reviewable
/// diff on regeneration.
fn discover_grob_types(toolchain: &lilytool::Toolchain, timeout: Duration) -> Result<Vec<String>> {
    let scratch = tempfile::tempdir().context("cannot create a scratch directory")?;
    let scratch_path = camino::Utf8Path::from_path(scratch.path())
        .context("the scratch directory is not valid UTF-8")?;
    let ly_file = scratch_path.join("discover.ly");
    let out_file = scratch_path.join("grobs.sexpr");

    std::fs::write(
        &ly_file,
        format!(
            "\\version \"{}\"\n{DISCOVER_GROBS_SCRIPT}\n{{ c4 }}\n",
            toolchain.version()
        ),
    )
    .with_context(|| format!("writing {ly_file}"))?;

    run_lilypond(
        toolchain.binary().as_str(),
        &ly_file,
        scratch_path,
        &[],
        &[("LILYFORGE_GEN_PROBE_GROBS_OUT", out_file.as_str())],
        timeout,
    )
    .context("discovering grob types")?;

    let raw = std::fs::read_to_string(&out_file)
        .with_context(|| format!("the discovery probe never wrote {out_file}"))?;
    let list = crate::sexpr::parse_one(&raw).context("parsing the discovered grob-type list")?;
    let items = list
        .as_list()
        .context("the discovered grob-type list was not a list")?;
    let mut names: Vec<String> = items
        .iter()
        .map(|item| {
            item.as_text()
                .map(str::to_owned)
                .context("a discovered grob-type entry was not text")
        })
        .collect::<Result<_>>()?;
    names.sort();
    names.dedup();
    Ok(names)
}

/// Run [`DEFAULT_PROPERTIES_SCRIPT`] and return its raw TSV output — every grob type's default
/// property alist, tagged the same way the probe's own property snapshots are.
fn extract_default_properties(
    toolchain: &lilytool::Toolchain,
    timeout: Duration,
) -> Result<String> {
    let scratch = tempfile::tempdir().context("cannot create a scratch directory")?;
    let scratch_path = camino::Utf8Path::from_path(scratch.path())
        .context("the scratch directory is not valid UTF-8")?;
    let ly_file = scratch_path.join("defaults.ly");
    let out_file = scratch_path.join("defaults.tsv");

    std::fs::write(
        &ly_file,
        format!(
            "\\version \"{}\"\n{DEFAULT_PROPERTIES_SCRIPT}\n{{ c4 }}\n",
            toolchain.version()
        ),
    )
    .with_context(|| format!("writing {ly_file}"))?;

    run_lilypond(
        toolchain.binary().as_str(),
        &ly_file,
        scratch_path,
        &[],
        &[("LILYFORGE_GEN_PROBE_DEFAULTS_OUT", out_file.as_str())],
        timeout,
    )
    .context("extracting default grob properties")?;

    std::fs::read_to_string(&out_file)
        .with_context(|| format!("the defaults-extraction probe never wrote {out_file}"))
}

/// Render the committed, embedded wire-format file `crates/groblens/src/model/properties.rs`
/// reads via `include_str!` — a header comment matching the probe files' own provenance
/// discipline, then one sorted `GROB_TYPE\tPROPERTY\tTAG\tVALUE` line per default. Sorted (not
/// written in `all-grob-descriptions`'s own iteration order) for a deterministic, reviewable diff
/// on regeneration, the same reasoning [`discover_grob_types`] already applies to the type list.
fn render_default_properties_file(version: &str, generated_at: &str, raw_tsv: &str) -> String {
    use std::fmt::Write as _;

    let mut lines: Vec<&str> = raw_tsv
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    lines.sort_unstable();
    lines.dedup();

    let mut out = String::new();
    out.push_str("# GENERATED by `cargo xtask gen-probe` (default-properties extension).\n");
    out.push_str("# Do not hand-edit — re-run the generator instead. See PROVENANCE.md and\n");
    out.push_str(
        "# crates/groblens/src/model/properties.rs for the wire format and how this is embedded.\n",
    );
    out.push_str("#\n");
    let _ = writeln!(
        out,
        "# GENERATED against LilyPond {version} on {generated_at}."
    );
    out.push('\n');
    for line in lines {
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn update_default_properties_provenance(
    output_dir: &camino::Utf8Path,
    toolchain: &lilytool::Toolchain,
    file_name: &str,
    generated_at: &str,
    grob_type_count: usize,
) -> Result<()> {
    let path = output_dir.join("PROVENANCE.md");
    let mut existing = std::fs::read_to_string(&path).unwrap_or_default();
    if existing.is_empty() {
        existing.push_str(
            "# Default-property table provenance\n\n\
             Which real installation generated each `default-properties-<major>.<minor>.txt`, \
             and when. Regenerate a stale entry with `cargo xtask gen-probe --lilypond <path>` \
             (the same command that regenerates the Scheme probe — this table is an extension of \
             that generator, not a second pipeline; see \
             `crates/groblens/src/model/properties.rs`).\n\n",
        );
    }
    let heading = format!("## `{file_name}`\n");
    let mut sections: Vec<String> = existing
        .split("\n## ")
        .enumerate()
        .map(|(i, part)| {
            if i == 0 {
                part.to_owned()
            } else {
                format!("## {part}")
            }
        })
        .collect();
    sections.retain(|section| !section.starts_with(&heading));
    sections.push(format!(
        "{heading}\n- LilyPond version: {}\n- Generator binary: {}\n- Generated at: {generated_at}\n- Grob types with at least one default recorded: {grob_type_count}\n",
        toolchain.version(),
        toolchain.binary(),
    ));
    std::fs::write(&path, sections.join("\n")).with_context(|| format!("writing {path}"))?;
    Ok(())
}

/// Compile a minimal fixture with the just-generated probe attached, as a sanity check that it
/// loads at all before it is ever committed — catching a Scheme mistake here, immediately, rather
/// than at the first real corpus run.
fn sanity_check(toolchain: &lilytool::Toolchain, content: &str, timeout: Duration) -> Result<()> {
    let scratch = tempfile::tempdir().context("cannot create a scratch directory")?;
    let scratch_path = camino::Utf8Path::from_path(scratch.path())
        .context("the scratch directory is not valid UTF-8")?;
    let probe_file = scratch_path.join("probe.ly");
    let ly_file = scratch_path.join("check.ly");
    let manifest_file = scratch_path.join("manifest.sexpr");

    std::fs::write(&probe_file, content).with_context(|| format!("writing {probe_file}"))?;
    std::fs::write(
        &ly_file,
        format!(
            "\\version \"{}\"\n\\score {{ \\new Staff {{ c'4( d') e'2 f' }} }}\n",
            toolchain.version()
        ),
    )
    .with_context(|| format!("writing {ly_file}"))?;

    run_lilypond(
        toolchain.binary().as_str(),
        &ly_file,
        scratch_path,
        &[format!("-dinclude-settings={probe_file}")],
        &[("LILYFORGE_MANIFEST_PATH", manifest_file.as_str())],
        timeout,
    )
    .context("the generated probe failed its own sanity-check compile")?;

    let manifest = std::fs::read_to_string(&manifest_file).with_context(|| {
        format!("the sanity-check compile never wrote a manifest to {manifest_file}")
    })?;
    if !manifest
        .lines()
        .any(|line| line.trim_start().starts_with("(grob"))
    {
        bail!(
            "the sanity-check compile produced a manifest with no grob records at all — the \
             probe loaded but every override silently failed to fire"
        );
    }
    Ok(())
}

/// Render the SPDX-headed, provenance-commented, version-independent-core-plus-overrides file.
fn render_probe_file(version: &str, generated_at: &str, grob_types: &[String]) -> String {
    use std::fmt::Write as _;

    let mut out = String::new();
    out.push_str("% SPDX-License-Identifier: GPL-3.0-or-later\n");
    out.push_str("%\n");
    let _ = writeln!(
        out,
        "% GENERATED by `cargo xtask gen-probe` against LilyPond {version} on {generated_at}."
    );
    out.push_str("% Do not hand-edit — re-run the generator instead. See PROVENANCE.md and\n");
    out.push_str("% docs/GROBLENS-PROBE.md, and this crate's probe/README.md for the licence\n");
    out.push_str("% split this file is part of.\n");
    out.push_str("%\n");
    out.push_str("% Loaded via `-dinclude-settings`; observes grob state and must never\n");
    out.push_str("% participate in layout. See docs/adr/0006-scheme-probe.md.\n\n");
    out.push_str(PROBE_CORE);
    out.push('\n');
    out.push_str(
        "\\layout {\n  \\context {\n    \\Score\n    \\consists #Lilyforge_stamp_engraver\n",
    );
    for grob_type in grob_types {
        if NEVER_INSTRUMENT.contains(&grob_type.as_str()) {
            continue;
        }
        let _ = writeln!(
            out,
            "    \\override {grob_type}.after-line-breaking = #lilyforge-probe"
        );
    }
    out.push_str("  }\n}\n");
    out
}

fn update_provenance(
    output_dir: &camino::Utf8Path,
    toolchain: &lilytool::Toolchain,
    file_name: &str,
    generated_at: &str,
    grob_count: usize,
) -> Result<()> {
    let path = output_dir.join("PROVENANCE.md");
    let mut existing = std::fs::read_to_string(&path).unwrap_or_default();
    if existing.is_empty() {
        existing.push_str(
            "# Probe provenance\n\n\
             Which real installation generated each committed probe file, and when. Regenerate a \
             stale entry with `cargo xtask gen-probe --lilypond <path>`.\n\n",
        );
    }
    let heading = format!("## `{file_name}`\n");
    // Replace a prior entry for the same file rather than appending a duplicate, so regenerating
    // one version's probe does not grow this file without bound.
    let mut sections: Vec<String> = existing
        .split("\n## ")
        .enumerate()
        .map(|(i, part)| {
            if i == 0 {
                part.to_owned()
            } else {
                format!("## {part}")
            }
        })
        .collect();
    sections.retain(|section| !section.starts_with(&heading));
    sections.push(format!(
        "{heading}\n- LilyPond version: {}\n- Generator binary: {}\n- Generated at: {generated_at}\n- Grob types instrumented: {grob_count}\n",
        toolchain.version(),
        toolchain.binary(),
    ));
    std::fs::write(&path, sections.join("\n")).with_context(|| format!("writing {path}"))?;
    Ok(())
}

/// An RFC 3339 timestamp without pulling in a dedicated date/time crate for one call site —
/// `SystemTime` plus `libc`-free arithmetic over days-since-epoch, good enough for a provenance
/// comment nobody parses programmatically.
#[allow(clippy::cast_possible_wrap)]
fn chrono_like_timestamp() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = now.as_secs();
    let days = secs / 86400;
    let rem = secs % 86400;
    let (hour, minute, second) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let (year, month, day) = civil_from_days(days as i64);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Howard Hinnant's `civil_from_days`: days-since-epoch to a proleptic Gregorian date, the
/// standard small, well-known algorithm for this — chosen over a date/time dependency for a
/// single provenance timestamp.
#[allow(
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_possible_truncation
)]
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Run `lilypond` against `ly_file` with `extra_args` and `extra_env` set, killing it if it
/// exceeds `timeout` — the same invocation discipline as `gen_builtins::run_lilypond`, reproduced
/// rather than shared for the same reason that one gives for not sharing it with `lilytool`'s own
/// probing.
fn run_lilypond(
    binary: &str,
    ly_file: &camino::Utf8Path,
    cwd: &camino::Utf8Path,
    extra_args: &[String],
    extra_env: &[(&str, &str)],
    timeout: Duration,
) -> Result<()> {
    let mut command = Command::new(binary);
    command
        .arg("-dno-point-and-click")
        .arg("-dno-print-pages")
        .args(extra_args)
        .arg(ly_file.as_str())
        .current_dir(cwd)
        .env("LC_ALL", "C")
        .env("LANG", "C")
        .env("LANGUAGE", "")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in extra_env {
        command.env(key, value);
    }
    let mut child = command
        .spawn()
        .with_context(|| format!("cannot execute `{binary}`"))?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (sender, receiver) = std::sync::mpsc::channel::<String>();
    spawn_reader(stdout, sender.clone());
    spawn_reader(stderr, sender);

    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait().context("waiting for lilypond to exit")? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("`{binary}` did not finish within {timeout:?}");
        }
        std::thread::sleep(Duration::from_millis(20));
    };

    let mut output = String::new();
    let collect_deadline = Instant::now() + Duration::from_secs(5);
    while let Ok(chunk) =
        receiver.recv_timeout(collect_deadline.saturating_duration_since(Instant::now()))
    {
        output.push_str(&chunk);
    }

    if !status.success() {
        bail!("`{binary}` exited with {status}; output:\n{output}");
    }
    Ok(())
}

fn spawn_reader(
    pipe: Option<impl std::io::Read + Send + 'static>,
    sender: std::sync::mpsc::Sender<String>,
) {
    if let Some(mut pipe) = pipe {
        std::thread::spawn(move || {
            let mut buf = [0_u8; 4096];
            loop {
                match pipe.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let _ = sender.send(String::from_utf8_lossy(&buf[..n]).into_owned());
                    }
                }
            }
        });
    }
}
