// SPDX-License-Identifier: MIT OR Apache-2.0

//! Preparing an instrumented [`BuildRequest`] to also collect a filtered trace.
//!
//! # Layered on top of `groblens::inject`, never duplicating it
//!
//! `groblens::inject::instrumented_request` already writes the committed, version-appropriate probe
//! file and points `-dinclude-settings` at it — and, through the trace extension of that probe
//! (`xtask/src/command/gen_probe_core.scm`, documented above `lilyforge-engraver-name`), that same
//! probe file now *also* contains the trace-collection logic, gated by two environment variables
//! `groblens::inject` does not know about. This module therefore never writes a second probe file;
//! it calls `groblens::inject::instrumented_request` for the manifest half exactly as before, then
//! layers the trace-specific filter file and environment variables on top — the same two-step
//! handoff `groblens::inject::manifest_environment` already establishes (mutate the request, then
//! hand the caller an environment variable to apply via
//! `lilybuild::process::Builder::with_extra_env`).

use groblens::inject::{self, ProbeError, ProbeRegistry};
use lilybuild::artifact::trace_candidate_path;
use lilybuild::request::BuildRequest;
use lilycore::vfs::VfsPath;

use super::format::{BuildId, TraceFilter, TraceLimits};

/// The environment variable the trace extension reads its compiled filter from.
pub const TRACE_FILTER_PATH_ENV_VAR: &str = "LILYFORGE_TRACE_FILTER_PATH";
/// The environment variable the trace extension writes its output to.
pub const TRACE_PATH_ENV_VAR: &str = "LILYFORGE_TRACE_PATH";

/// Why an instrumented-with-trace request could not be prepared.
#[derive(Debug, thiserror::Error)]
pub enum TraceCollectError {
    /// `groblens::inject::instrumented_request` itself failed — no committed probe for this
    /// toolchain version, or the probe file could not be written.
    #[error(transparent)]
    Probe(#[from] ProbeError),
    /// `req` has no resolvable entry file, so no trace artifact path could be derived.
    #[error("the build request has no resolvable entry point")]
    NoEntry,
    /// The filter file could not be written to the output directory.
    #[error("cannot write the trace filter to {path}: {detail}")]
    Io {
        /// Where the write was attempted.
        path: VfsPath,
        /// What went wrong.
        detail: String,
    },
}

/// The extra environment variables and paths a caller must apply on top of the request
/// [`prepare`] returns.
#[derive(Debug, Clone)]
pub struct TraceCollectionPlan {
    /// This collection's identity — stable for as long as this one build runs.
    pub build_id: BuildId,
    /// Environment variables to set on the spawned process, via
    /// `lilybuild::process::Builder::with_extra_env` — the manifest's own variable (from
    /// `groblens::inject::manifest_environment`, when the probe could still write one) plus this
    /// module's two trace-specific variables.
    pub extra_env: Vec<(String, String)>,
    /// Where the trace artifact will be written, once the build actually runs. Not predicted or
    /// confirmed automatically by `lilybuild::artifact` — see `ArtifactKind::Trace`'s own
    /// documentation — a caller reads this path directly after the build completes.
    pub trace_path: VfsPath,
}

/// Extend an already-instrumented-for-manifest build request (or a plain one) to also collect a
/// filtered trace.
///
/// Calls [`groblens::inject::instrumented_request`] itself, so `base` need not already be
/// instrumented — this is the single entry point a caller uses whether or not it also wants the
/// grob manifest (it always gets both; the manifest is not opt-out, matching
/// `groblens::inject`'s own unconditional behaviour).
///
/// # Errors
///
/// See [`TraceCollectError`].
pub fn prepare(
    base: BuildRequest,
    registry: &ProbeRegistry,
    filter: &TraceFilter,
    limits: TraceLimits,
) -> Result<(BuildRequest, TraceCollectionPlan), TraceCollectError> {
    let instrumented = inject::instrumented_request(base, registry)?;

    let trace_path = trace_candidate_path(&instrumented).ok_or(TraceCollectError::NoEntry)?;

    let filter_path = instrumented
        .output_dir
        .join("_lilyforge_trace_filter.sexpr")
        .map_err(|err| TraceCollectError::Io {
            path: instrumented.output_dir.clone(),
            detail: err.to_string(),
        })?;
    let encoded = encode_filter(filter, limits);
    if let Some(parent) = filter_path.as_utf8_path().parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(filter_path.as_std_path(), encoded).map_err(|err| TraceCollectError::Io {
        path: filter_path.clone(),
        detail: err.to_string(),
    })?;

    let build_id = BuildId::new(format!(
        "{}:{}",
        instrumented.output_dir,
        instrumented
            .entry_path()
            .map(ToString::to_string)
            .unwrap_or_default()
    ));

    let mut extra_env = Vec::new();
    if let Some((name, value)) = inject::manifest_environment(&instrumented) {
        extra_env.push((name.to_owned(), value));
    }
    extra_env.push((
        TRACE_FILTER_PATH_ENV_VAR.to_owned(),
        filter_path.to_string(),
    ));
    extra_env.push((TRACE_PATH_ENV_VAR.to_owned(), trace_path.to_string()));

    Ok((
        instrumented,
        TraceCollectionPlan {
            build_id,
            extra_env,
            trace_path,
        },
    ))
}

/// Encode `filter`/`limits` as the Scheme datum
/// `xtask/src/command/gen_probe_core.scm`'s `lilyforge-trace-load-filter!` reads back — the
/// canonical, only encoder for this shape; `trace::parse::decode_filter` is its exact inverse for
/// the copy the probe echoes into the trace header.
fn encode_filter(filter: &TraceFilter, limits: TraceLimits) -> String {
    use std::fmt::Write as _;
    let mut out = String::from("(filter\n");
    write_string_list_field(&mut out, "grob-types", filter.grob_types.as_deref());
    write_symbol_list_field(&mut out, "event-kinds", filter.event_kinds.as_deref());
    write_properties_field(&mut out, &filter.properties);
    write_string_list_field(&mut out, "context-prefix", filter.context_prefix.as_deref());
    write_rational_field(&mut out, "moment-min", filter.moment_min);
    write_rational_field(&mut out, "moment-max", filter.moment_max);
    let _ = writeln!(out, "  (max-events . {})", limits.max_events);
    let _ = writeln!(out, "  (max-bytes . {}))", limits.max_bytes);
    out
}

fn scheme_quote(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('"');
    for c in raw.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

fn write_string_list_field(out: &mut String, name: &str, values: Option<&[String]>) {
    use std::fmt::Write as _;
    match values {
        None => {
            let _ = writeln!(out, "  ({name} . #f)");
        }
        Some(values) => {
            let items: Vec<String> = values.iter().map(|v| scheme_quote(v)).collect();
            let _ = writeln!(out, "  ({name} . ({}))", items.join(" "));
        }
    }
}

fn write_symbol_list_field(out: &mut String, name: &str, values: Option<&[String]>) {
    use std::fmt::Write as _;
    match values {
        None => {
            let _ = writeln!(out, "  ({name} . #f)");
        }
        Some(values) => {
            let _ = writeln!(out, "  ({name} . ({}))", values.join(" "));
        }
    }
}

fn write_properties_field(
    out: &mut String,
    properties: &std::collections::BTreeMap<String, Vec<String>>,
) {
    use std::fmt::Write as _;
    if properties.is_empty() {
        out.push_str("  (properties . #f)\n");
        return;
    }
    let entries: Vec<String> = properties
        .iter()
        .map(|(grob_type, props)| {
            let quoted: Vec<String> = props.iter().map(|p| scheme_quote(p)).collect();
            format!("({} . ({}))", scheme_quote(grob_type), quoted.join(" "))
        })
        .collect();
    let _ = writeln!(out, "  (properties . ({}))", entries.join(" "));
}

fn write_rational_field(out: &mut String, name: &str, value: Option<super::format::Rational>) {
    use std::fmt::Write as _;
    match value {
        None => {
            let _ = writeln!(out, "  ({name} . #f)");
        }
        Some(r) => {
            let _ = writeln!(out, "  ({name} . ({} . {}))", r.numer(), r.denom());
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::super::parse::decode_filter;
    use super::super::sexpr::parse_one;
    use super::*;

    #[test]
    fn filter_round_trips_through_the_decoder() {
        let filter = TraceFilter::everything()
            .with_grob_types(["NoteHead", "Stem"])
            .with_event_kinds(["grob-created", "property-observed"])
            .observing("NoteHead", ["color"]);
        let encoded = encode_filter(&filter, TraceLimits::DEFAULT);

        let datum = parse_one(&encoded).expect("the encoder emits a well-formed datum");
        let decoded = decode_filter(&datum);
        assert_eq!(decoded.grob_types, filter.grob_types);
        assert_eq!(decoded.event_kinds, filter.event_kinds);
        assert_eq!(decoded.properties, filter.properties);
    }

    /// The probe echoes the filter into the header as `(cons 'filter lilyforge-trace-filter)`,
    /// where the value is itself the whole `(filter ...)` datum read from the filter file —
    /// printing as the double-tagged `(filter filter (grob-types ...) ...)` shape confirmed
    /// against real LilyPond output (`docs/GROBTRACE.md`). `decode_filter` must tolerate the
    /// stray leading `filter` symbol rather than aborting the whole lookup on it.
    #[test]
    fn decoder_tolerates_the_probes_double_tagged_echo() {
        let filter = TraceFilter::everything().with_grob_types(["NoteHead"]);
        let encoded = encode_filter(&filter, TraceLimits::DEFAULT);
        // Splice: `(filter . (filter (grob-types ...) ...))` prints as `(filter filter
        // (grob-types ...) ...)` — reproduce that exact splice by re-wrapping the encoded datum's
        // own top-level list with one extra leading `filter` symbol.
        let inner = encoded.trim_start_matches('(').trim_end();
        let doubled = format!("(filter {inner}\n");
        let datum = parse_one(&doubled).expect("a well-formed double-tagged datum");
        let decoded = decode_filter(&datum);
        assert_eq!(decoded.grob_types, filter.grob_types);
    }
}
