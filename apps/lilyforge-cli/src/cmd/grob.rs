// SPDX-License-Identifier: GPL-3.0-or-later

//! `lilyforge grob inspect|query` — the headless surface over `groblens`'s geometry/model/query
//! engine.
//!
//! # The `--id` handle
//!
//! A [`groblens::manifest::GrobId`] has five fields; typing all of them out as separate flags
//! would make `--id` unusable from a shell. Both commands instead accept and print one string,
//! `TYPE|CONTEXT|MOMENT|ORDINAL|PIECE` — the same four wire fields `data-grob-*` SVG attributes
//! already use for `CONTEXT`/`MOMENT`/`ORDINAL`/`PIECE` (`groblens::svg::grob_id_from_attrs`),
//! joined with `|` instead of split across five attributes. `grob query`'s own output prints
//! every result's handle in exactly this form, so a `grob query | grob inspect --id <handle>`
//! pipeline never needs a second notation.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use camino::Utf8PathBuf;
use clap::{Args, Subcommand};
use groblens::geometry::StaffSize;
use groblens::manifest::{GrobId, GrobRecord, ManifestError, ManifestReader};
use groblens::model::{classify, Classified, DefaultGrobProperties, GrobTree};
use groblens::query::{at_moment, in_measure, QueryFilter};
use groblens::sourcemap::GrobSourceMap;
use groblens::svg::SvgIndex;
use lilybuild::request::{BuildProfile, BuildRequest};
use lilybuild::trust::Approval;
use lilycore::id::FileId;
use lilycore::vfs::{CaseSensitivity, OsFileSystem, Vfs, VfsPath};
use lilyparse::builtins::{BuiltinDb, BuiltinDbVersion};
use lilyparse::db::AnalysisHost;
use lilyparse::semantic::{collect_override_sites, ContextTree};
use lilyproject::model::{OpenOptions, Project};
use lilyproject::trust::TrustStore;
use lilytool::LilyPondVersion;

use grobtrace::override_gen::{self, DesiredValue, EditIntent, OverrideRequest, ProposalInput};
use grobtrace::provenance::{self, CorrelationIndex, ProvenanceInput, SourceSite};
use grobtrace::trace::{TraceCompleteness, TraceEvent, TraceReader};

use grobtrace::analysis::{AnalysisCompleteness, AnalysisInput};
use grobtrace::collision::{self, CollisionOptions};
use grobtrace::diff::{self, DiffPolicy};
use grobtrace::explain::{self, ExplanationInput};
use grobtrace::scheme::{self, EvalContext, SchemeRequest};
use grobtrace::spacing::{self, BreakScope};

use crate::ctx::Context;
use crate::exit::Exit;
use crate::json::{
    BreakAnalysisResponse, BreakCandidateResponse, ClaimResponse, ClassifiedPropertyResponse,
    CollisionResponse, CollisionsResponse, ColumnSpacingResponse, DiffResponse, EvalResponse,
    EvidenceRefResponse, ExplainResponse, GeometryChangeResponse, GrobIdResponse,
    GrobInspectResponse, GrobQueryResponse, OverrideResponse, ProvenanceContributionResponse,
    ProvenanceValueResponse, RemedyResponse, SpacingResponse, WhyResponse,
};

/// `lilyforge grob <action>`.
#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Every fact this crate can produce about one grob.
    Inspect(InspectArgs),
    /// The filtered query surface: by type, interface, page, measure, or moment.
    Query(QueryArgs),
    /// Explain why one property of one grob has its observed value.
    Why(WhyArgs),
    /// Propose a minimal source edit to change one property of one grob.
    Override(OverrideArgs),
    /// Skyline-based collision, contact and proximity findings.
    Collisions(CollisionsArgs),
    /// Horizontal spacing and line/page-break analysis.
    Spacing(SpacingArgs),
    /// Evidence-bound explanation and remedies.
    Explain(ExplainArgs),
    /// Evaluate a Scheme expression in a dedicated, trust-aware LilyPond process.
    Eval(EvalArgs),
    /// Geometric diff between two builds.
    Diff(DiffArgs),
}

/// Arguments for `grob inspect`.
#[derive(Debug, Args)]
pub(crate) struct InspectArgs {
    /// An already-produced manifest, from `lilyforge build --instrumented`.
    #[arg(long, value_name = "PATH")]
    manifest: Utf8PathBuf,
    /// The grob to inspect — see the module documentation for the `TYPE|CONTEXT|MOMENT|ORDINAL|PIECE`
    /// handle format.
    #[arg(long, value_name = "GROB-ID")]
    id: String,
    /// This build's own per-page SVG output, one `--svg` per page in page order — correlates the
    /// real page number in, per `crate::cmd::grob`'s own `--svg` documentation on `QueryArgs`.
    /// Without it, the reported `page` is the manifest's own always-`0` value.
    #[arg(long = "svg", value_name = "PATH")]
    svg: Vec<Utf8PathBuf>,
}

/// Arguments for `grob query`.
#[derive(Debug, Args)]
pub(crate) struct QueryArgs {
    /// An already-produced manifest, from `lilyforge build --instrumented`.
    #[arg(long, value_name = "PATH")]
    manifest: Utf8PathBuf,
    /// Keep only grobs of this type.
    #[arg(long, value_name = "T")]
    r#type: Option<String>,
    /// Keep only grobs supporting this interface.
    #[arg(long, value_name = "I")]
    interface: Option<String>,
    /// Keep only grobs on this page. Real page filtering needs `--svg` (this build's own
    /// per-page SVG output, one flag per page in page order): without it, every grob reports the
    /// manifest's own always-`0` page (`groblens::manifest::GrobRecord::page`'s own documented
    /// narrowing — the probe cannot know its eventual page), so `--page` other than `0` matches
    /// nothing.
    #[arg(long, value_name = "P")]
    page: Option<u32>,
    /// Keep only grobs in this 0-based measure, per `groblens::query::in_measure`.
    #[arg(long, value_name = "N")]
    measure: Option<u32>,
    /// Keep only grobs at this exact moment, `"main-num/main-den;grace-num/grace-den"`.
    #[arg(long, value_name = "M")]
    moment: Option<String>,
    /// This build's own per-page SVG output, one `--svg` per page in page order — the source of
    /// real page assignment `groblens::model::GrobTree::apply_svg_pages` correlates in before
    /// `--page` is applied. Without it, `--page` only ever matches page `0`.
    #[arg(long = "svg", value_name = "PATH")]
    svg: Vec<Utf8PathBuf>,
}

/// Arguments for `grob collisions`.
#[derive(Debug, Args)]
pub(crate) struct CollisionsArgs {
    /// An already-produced manifest, from `lilyforge build --instrumented`.
    #[arg(long, value_name = "PATH")]
    manifest: Utf8PathBuf,
    /// Restrict analysis to one page; every page otherwise.
    #[arg(long, value_name = "N")]
    page: Option<u32>,
    /// The proximity threshold, in staff spaces.
    #[arg(long, value_name = "STAFF-SPACES", default_value_t = 0.5)]
    proximity: f64,
    /// This build's own per-page SVG output, one `--svg` per page in page order — required for any
    /// finding at all: `grobtrace::collision::candidate::candidates_for_page` only ever considers
    /// a grob with a real, SVG-correlated position (never the honest-zero fallback every
    /// uncorrelated grob would otherwise share), matching `QueryArgs`' own `--svg` documentation.
    /// Without it, this command always reports zero findings — not because nothing collides, but
    /// because no grob has a real position to check.
    #[arg(long = "svg", value_name = "PATH")]
    svg: Vec<Utf8PathBuf>,
}

/// Arguments for `grob spacing`.
#[derive(Debug, Args)]
pub(crate) struct SpacingArgs {
    /// An already-produced manifest, from `lilyforge build --instrumented`.
    #[arg(long, value_name = "PATH")]
    manifest: Utf8PathBuf,
    /// A trace artifact collecting `grobtrace::spacing::collect::break_property_filter` — required
    /// for real permission/penalty data; without it, `--breaks`/`--pages` report
    /// `Unsupported`/`Unavailable` for those fields.
    #[arg(long, value_name = "PATH")]
    trace: Option<Utf8PathBuf>,
    /// Restrict horizontal spacing to one system.
    #[arg(long, value_name = "N")]
    system: Option<u32>,
    /// Report line-break candidates instead of horizontal spacing.
    #[arg(long)]
    breaks: bool,
    /// Report page-break candidates instead of horizontal spacing.
    #[arg(long)]
    pages: bool,
}

/// Arguments for `grob explain`.
#[derive(Debug, Args)]
pub(crate) struct ExplainArgs {
    /// An already-produced manifest, from `lilyforge build --instrumented`.
    #[arg(long, value_name = "PATH")]
    manifest: Utf8PathBuf,
    /// A trace artifact, for spacing/break-derived claims (not yet composed into `explain`'s
    /// rules — see `docs/GROBTRACE.md`'s follow-up notes; accepted for forward compatibility).
    #[arg(long, value_name = "PATH")]
    trace: Option<Utf8PathBuf>,
    /// The proximity threshold collision candidates are evaluated at.
    #[arg(long, value_name = "STAFF-SPACES", default_value_t = 0.5)]
    proximity: f64,
    /// This build's own per-page SVG output, one `--svg` per page in page order — see
    /// `CollisionsArgs`' own `--svg` documentation; `explain` runs `collision::collisions`
    /// internally and has the identical requirement.
    #[arg(long = "svg", value_name = "PATH")]
    svg: Vec<Utf8PathBuf>,
}

/// Arguments for `grob eval`.
#[derive(Debug, Args)]
pub(crate) struct EvalArgs {
    /// The score whose LilyPond installation (from its `\version`/project settings) evaluation
    /// should use. Not `\include`d — evaluation runs in a bare top-level context; see
    /// `docs/SCHEME-DEBUGGER.md`.
    #[arg(long, value_name = "PATH")]
    source: Utf8PathBuf,
    /// The Scheme expression to evaluate. Mutually exclusive with `--expr-file`.
    #[arg(long, value_name = "SCHEME")]
    expr: Option<String>,
    /// Read the expression from a file instead of the command line.
    #[arg(long, value_name = "PATH")]
    expr_file: Option<Utf8PathBuf>,
    /// The timeout, in seconds.
    #[arg(long, value_name = "SECS", default_value_t = 10)]
    timeout: u64,
    /// Confirm evaluation despite the score not being marked trusted — required, since Scheme
    /// evaluation runs arbitrary code (`docs/SECURITY-BUILD.md` §2.2). There is no environment
    /// variable or config default that supplies this silently.
    #[arg(long)]
    trust: bool,
}

/// Arguments for `grob diff`.
#[derive(Debug, Args)]
pub(crate) struct DiffArgs {
    /// The `before` manifest.
    #[arg(long, value_name = "PATH")]
    before: Utf8PathBuf,
    /// The `after` manifest.
    #[arg(long, value_name = "PATH")]
    after: Utf8PathBuf,
    /// Movement tolerance, in staff spaces.
    #[arg(long, value_name = "STAFF-SPACES", default_value_t = 0.01)]
    tolerance: f64,
    /// Grob types to exclude from the policy (repeatable). Still reported in the raw change list.
    #[arg(long, value_name = "TYPE")]
    ignore_type: Vec<String>,
    /// Treat any line/page reflow as a policy violation on its own.
    #[arg(long)]
    reflow_is_failure: bool,
}

/// Run a `grob` subcommand.
///
/// # Errors
///
/// Whatever reading or parsing the manifest reports, or an unparseable `--id`/`--moment`.
pub(crate) fn run(context: &mut Context, command: &Command) -> Result<Exit> {
    match command {
        Command::Inspect(args) => inspect(context, args),
        Command::Query(args) => query(context, args),
        Command::Why(args) => why(context, args),
        Command::Override(args) => override_cmd(context, args),
        Command::Collisions(args) => collisions_cmd(context, args),
        Command::Spacing(args) => spacing_cmd(context, args),
        Command::Explain(args) => explain_cmd(context, args),
        Command::Eval(args) => eval_cmd(context, args),
        Command::Diff(args) => diff_cmd(context, args),
    }
}

/// A manifest, read once: its header, every record that parsed, and the tree built from them.
struct LoadedManifest {
    header: groblens::manifest::ManifestHeader,
    records: Vec<GrobRecord>,
    tree: GrobTree,
    defaults: DefaultGrobProperties,
}

fn load_manifest(context: &Context, path: &camino::Utf8Path) -> Result<LoadedManifest> {
    let file =
        std::fs::File::open(path).with_context(|| format!("cannot open the manifest at {path}"))?;
    let (header, reader) =
        ManifestReader::new(file).with_context(|| format!("reading the manifest at {path}"))?;

    let mut records = Vec::new();
    let mut corrupt = 0_usize;
    for result in reader.records() {
        match result {
            Ok(record) => records.push(record),
            Err(ManifestError::Truncated) => {
                context.output.note(
                    "the manifest ends mid-record (the build may have been killed); every \
                           complete record before it was still read",
                );
            }
            Err(_) => corrupt += 1,
        }
    }
    if corrupt > 0 {
        context.output.note(format!(
            "{corrupt} manifest record(s) were corrupt and skipped"
        ));
    }

    let staff_size = StaffSize::from_header_value(header.staff_space_points);
    let tree = GrobTree::from_manifest(&records, staff_size);

    let defaults = parse_lilypond_version(&header.lilypond_version)
        .and_then(DefaultGrobProperties::for_version)
        .cloned()
        .unwrap_or_else(DefaultGrobProperties::empty);

    Ok(LoadedManifest {
        header,
        records,
        tree,
        defaults,
    })
}

/// Correlate `loaded.tree`'s real per-page assignment and real absolute position from `svg`
/// (this build's own per-page SVG output, in page order) — the same correlation
/// `crate::grob::GrobBuildIndex` (`lilybridge`) performs automatically from a build's own
/// artifacts. A CLI invocation has no build-artifact list to draw this from, so it is opt-in via
/// `--svg`; a documented no-op, never a warning, when the caller supplies none — most
/// `grob inspect`/`grob query` invocations do not need it. Absolute position specifically is why
/// `--svg` matters even for a single-page score: the manifest/probe alone can never supply it
/// honestly (`docs/GROBLENS-PROBE.md` §4.2), so without `--svg`, `grob inspect`'s own
/// `absolute-position-*` fields stay `(0, 0)` for every grob.
fn apply_svg_pages_from_args(loaded: &mut LoadedManifest, svg: &[Utf8PathBuf]) -> Result<()> {
    if svg.is_empty() {
        return Ok(());
    }
    let mut vfs_paths = Vec::with_capacity(svg.len());
    for path in svg {
        vfs_paths.push(VfsPath::new(path).with_context(|| format!("not a usable path: {path}"))?);
    }
    let index = SvgIndex::build(&vfs_paths)
        .with_context(|| "could not read or parse the --svg files as SVG")?;
    loaded.tree.apply_svg_pages(&index);
    loaded.tree.apply_svg_positions(&index);
    Ok(())
}

/// `"2.26.0"` -> a [`LilyPondVersion`] `DefaultGrobProperties::for_version` can look up. `None`
/// for a header this crate cannot parse — degrades to an empty defaults table, never a panic.
fn parse_lilypond_version(text: &str) -> Option<LilyPondVersion> {
    let mut parts = text.splitn(3, '.');
    let major: u16 = parts.next()?.parse().ok()?;
    let minor: u16 = parts.next()?.parse().ok()?;
    let patch: u16 = parts.next().unwrap_or("0").parse().unwrap_or(0);
    Some(LilyPondVersion::new(major, minor, patch))
}

/// The module documentation's `TYPE|CONTEXT|MOMENT|ORDINAL|PIECE` handle, from a [`GrobId`].
fn grob_id_to_handle(id: &GrobId) -> String {
    format!(
        "{}|{}|{}|{}|{}",
        id.grob_type,
        id.context_path_joined(),
        id.moment,
        id.ordinal,
        id.piece.map_or_else(|| "-".to_owned(), |p| p.to_string())
    )
}

/// The inverse of [`grob_id_to_handle`].
fn parse_handle(handle: &str) -> Option<GrobId> {
    let mut parts = handle.splitn(5, '|');
    let grob_type = parts.next()?;
    let context = parts.next()?;
    let moment = parts.next()?;
    let ordinal = parts.next()?;
    let piece = parts.next()?;
    groblens::svg::grob_id_from_attrs(
        Some(grob_type),
        Some(context),
        Some(moment),
        Some(ordinal),
        Some(piece),
    )
}

fn grob_id_response(id: &GrobId) -> GrobIdResponse {
    GrobIdResponse {
        handle: grob_id_to_handle(id),
        kind: id.grob_type.clone(),
        context: id.context_path.clone(),
        moment: id.moment.to_string(),
        ordinal: id.ordinal,
        piece: id.piece,
    }
}

fn inspect(context: &mut Context, args: &InspectArgs) -> Result<Exit> {
    let mut loaded = load_manifest(context, &args.manifest)?;
    apply_svg_pages_from_args(&mut loaded, &args.svg)?;
    let Some(id) = parse_handle(&args.id) else {
        context.output.note(format!(
            "`{}` is not a valid grob handle — expected TYPE|CONTEXT|MOMENT|ORDINAL|PIECE",
            args.id
        ));
        return Ok(Exit::UserInput);
    };
    let Some(node) = loaded.tree.get(&id) else {
        context.output.note(format!(
            "no grob with handle `{}` in this manifest",
            grob_id_to_handle(&id)
        ));
        return Ok(Exit::UserInput);
    };

    let (points, svg_units) = (
        loaded.tree.absolute_position(&id).unwrap_or((
            groblens::geometry::Point(0.0),
            groblens::geometry::Point(0.0),
        )),
        loaded.tree.absolute_position_staff_space(&id).unwrap_or((
            groblens::geometry::StaffSpace(0.0),
            groblens::geometry::StaffSpace(0.0),
        )),
    );

    let pieces = loaded
        .tree
        .pieces(&id)
        .into_iter()
        .map(|node| grob_id_response(&node.id))
        .collect();

    let properties = loaded
        .records
        .iter()
        .find(|record| record.id == id)
        .map(|record| classify(record, &loaded.defaults))
        .map(|snapshot| {
            snapshot
                .values
                .into_iter()
                .map(|(name, classified)| classified_property_response(name, classified))
                .collect()
        })
        .unwrap_or_default();

    let response = GrobInspectResponse {
        id: grob_id_response(&id),
        interfaces: node.interfaces.clone(),
        x_parent: node.x_parent.as_ref().map(grob_id_response),
        y_parent: node.y_parent.as_ref().map(grob_id_response),
        page: node.page,
        system: node.system,
        extent_x: (node.extent_x.negative, node.extent_x.positive),
        extent_y: (node.extent_y.negative, node.extent_y.positive),
        absolute_position_points: (points.0 .0, points.1 .0),
        absolute_position_svg_units: (svg_units.0 .0, svg_units.1 .0),
        pieces,
        properties,
    };

    context.output.json(&response)?;
    render_inspect_human(context, &response);
    Ok(Exit::Success)
}

fn classified_property_response(
    name: String,
    classified: Classified,
) -> ClassifiedPropertyResponse {
    match classified {
        Classified::Default => ClassifiedPropertyResponse {
            name,
            classification: "default".to_owned(),
            value: None,
            callback: None,
        },
        Classified::Modified { value } => ClassifiedPropertyResponse {
            name,
            classification: "modified".to_owned(),
            value: Some(format!("{value:?}")),
            callback: None,
        },
        Classified::Computed { callback_name } => ClassifiedPropertyResponse {
            name,
            classification: "computed".to_owned(),
            value: None,
            callback: Some(callback_name),
        },
    }
}

fn query(context: &mut Context, args: &QueryArgs) -> Result<Exit> {
    let mut loaded = load_manifest(context, &args.manifest)?;
    apply_svg_pages_from_args(&mut loaded, &args.svg)?;

    let moment = if let Some(text) = args.moment.as_deref() {
        let Some(moment) = groblens::svg::parse_moment_attr(text) else {
            context.output.note(format!(
                "`{text}` is not a valid moment — expected main-num/main-den;grace-num/grace-den"
            ));
            return Ok(Exit::UserInput);
        };
        Some(moment)
    } else {
        None
    };

    let filter = QueryFilter {
        kind: args.r#type.clone(),
        interface: args.interface.clone(),
        modified_property: None,
    };

    let mut candidate_ids: Vec<GrobId> = match (moment, args.measure) {
        (Some(moment), _) => at_moment(&loaded.tree, moment),
        (None, Some(measure)) => in_measure(&loaded.tree, measure),
        (None, None) => loaded.tree.nodes().map(|node| node.id.clone()).collect(),
    };
    candidate_ids.sort();

    let grobs: Vec<GrobIdResponse> = candidate_ids
        .into_iter()
        .filter_map(|id| loaded.tree.get(&id).map(|node| (id, node)))
        .filter(|(_, node)| {
            args.page.is_none_or(|page| node.page == page) && filter.matches(node, None)
        })
        .map(|(id, _)| grob_id_response(&id))
        .collect();

    let response = GrobQueryResponse {
        count: grobs.len(),
        grobs,
    };
    context.output.json(&response)?;
    render_query_human(context, &response);
    Ok(Exit::Success)
}

fn render_inspect_human(context: &Context, response: &GrobInspectResponse) {
    let output = &context.output;
    output.heading(&response.id.handle);
    output.field(20, "kind", &response.id.kind);
    output.field(20, "context", response.id.context.join("/"));
    output.field(20, "interfaces", response.interfaces.join(", "));
    output.field(
        20,
        "x-parent",
        response
            .x_parent
            .as_ref()
            .map_or("(none)".to_owned(), |p| p.handle.clone()),
    );
    output.field(
        20,
        "y-parent",
        response
            .y_parent
            .as_ref()
            .map_or("(none)".to_owned(), |p| p.handle.clone()),
    );
    output.field(20, "page", response.page.to_string());
    output.field(
        20,
        "extent-x",
        format!("{:.3} .. {:.3}", response.extent_x.0, response.extent_x.1),
    );
    output.field(
        20,
        "extent-y",
        format!("{:.3} .. {:.3}", response.extent_y.0, response.extent_y.1),
    );
    output.field(
        20,
        "position (pt)",
        format!(
            "{:.3}, {:.3}",
            response.absolute_position_points.0, response.absolute_position_points.1
        ),
    );
    output.field(20, "pieces", response.pieces.len().to_string());
    if !response.properties.is_empty() {
        output.blank();
        output.heading("Properties");
        for property in &response.properties {
            output.line(format!("  {}: {}", property.name, property.classification));
        }
    }
}

fn render_query_human(context: &Context, response: &GrobQueryResponse) {
    let output = &context.output;
    output.heading(format!("{} grob(s)", response.count));
    for grob in &response.grobs {
        output.line(format!("  {}", grob.handle));
    }
}

// -------------------------------------------------------------------------------------------
// `grob why` / `grob override` — `grobtrace`'s property-provenance and Override-Generator
// surface. Both commands assemble the same two halves grobtrace's own `ProvenanceInput` needs:
// the *runtime* side (the manifest record, and an optional trace) and the *static* side (a
// one-file `ContextTree`/`OverrideSite` list, built through a throwaway `AnalysisHost` rather
// than a live `lilyproject::Project` — neither command opens a project, since both take a bare
// `--source` file).
// -------------------------------------------------------------------------------------------

/// Arguments for `grob why`.
#[derive(Debug, Args)]
pub(crate) struct WhyArgs {
    /// An already-produced manifest, from `lilyforge build --instrumented`.
    #[arg(long, value_name = "PATH")]
    manifest: Utf8PathBuf,
    /// A trace artifact, from a `grobtrace`-collecting build. Omitted: the chain is built from
    /// static candidates and the manifest's own observed value alone, with completeness reported
    /// `unavailable`.
    #[arg(long, value_name = "PATH")]
    trace: Option<Utf8PathBuf>,
    /// The score source `--manifest` was built from.
    #[arg(long, value_name = "PATH")]
    source: Utf8PathBuf,
    /// The grob to explain — see the module documentation for the handle format.
    #[arg(long, value_name = "GROB-ID")]
    id: String,
    /// The property path, dot-separated (`color`, `bound-details.left.text`).
    #[arg(long, value_name = "PATH")]
    property: String,
}

/// Arguments for `grob override`.
#[derive(Debug, Args)]
pub(crate) struct OverrideArgs {
    /// The score source to generate an edit against.
    #[arg(long, value_name = "PATH")]
    source: Utf8PathBuf,
    /// The target grob — see the module documentation for the handle format.
    #[arg(long, value_name = "GROB-ID")]
    id: String,
    /// The property path, dot-separated.
    #[arg(long, value_name = "PATH")]
    property: String,
    /// The desired value: `true`/`false`, a number, `'symbol`, or a quoted string.
    #[arg(long, value_name = "VALUE")]
    value: String,
    /// How far the change should reach.
    #[arg(long, value_enum, value_name = "INTENT")]
    intent: IntentArg,
    /// Recompile in a temporary overlay and check the result.
    #[arg(long)]
    verify: bool,
}

/// `--intent`'s values — [`grobtrace::override_gen::EditIntent`] without its `Range` payload,
/// which a single flag cannot carry; `--intent range` is refused with a typed message rather than
/// silently accepted and misinterpreted (a full `--range-start`/`--range-end`/`--range-context`
/// surface is left as CLI follow-up work, `docs/GROBTRACE.md` records the gap).
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum IntentArg {
    /// [`EditIntent::SingleObject`].
    SingleObject,
    /// [`EditIntent::SingleMoment`].
    SingleMoment,
    /// [`EditIntent::Range`] — refused; see the type's own documentation.
    Range,
    /// [`EditIntent::ContextRemainder`].
    ContextRemainder,
    /// [`EditIntent::ContextDefinition`].
    ContextDefinition,
}

/// The static half of a provenance query or an override proposal: a throwaway, single-file
/// analysis — never a live project, since both commands take a bare `--source` file.
struct StaticAnalysis {
    context_tree: ContextTree,
    sites: Vec<SourceSite>,
    builtin_db: &'static BuiltinDb,
    file_id: FileId,
    source_text: String,
    vfs: Vfs,
}

fn build_static_analysis(
    context: &Context,
    source: &camino::Utf8Path,
    lilypond_version: &str,
) -> Result<Option<StaticAnalysis>> {
    let source_text = std::fs::read_to_string(source.as_std_path())
        .with_context(|| format!("cannot read the source file at {source}"))?;

    let Some(version) = parse_lilypond_version(lilypond_version) else {
        return Ok(None);
    };
    let builtin_version = BuiltinDbVersion::new(version.major, version.minor, version.patch);
    let Some(builtin_db) = BuiltinDb::for_version(builtin_version) else {
        return Ok(None);
    };

    let mut vfs = Vfs::new(
        Arc::new(OsFileSystem),
        CaseSensitivity::default_for_platform(),
    );
    let source_path = VfsPath::new(source).with_context(|| format!("{source} is not absolute"))?;
    let file_id = vfs.file_id(&source_path);

    let mut host = AnalysisHost::new();
    host.set_builtin_db_version(builtin_version);
    let text = lilycore::text::Text::from_str(&source_text)
        .with_context(|| format!("{source} is not readable as text"))?;
    host.set_file_text(file_id, text);
    let snapshot = host.snapshot();

    let Some(parse) = snapshot.parse(file_id, &context.token) else {
        return Ok(None);
    };
    let root = parse.syntax();
    let context_tree = ContextTree::build(&root, builtin_db);
    let sites = collect_override_sites(&root, &context_tree)
        .into_iter()
        .map(|site| SourceSite {
            file: file_id,
            site,
            file_order: 0,
        })
        .collect();

    Ok(Some(StaticAnalysis {
        context_tree,
        sites,
        builtin_db,
        file_id,
        source_text,
        vfs,
    }))
}

/// A sibling SVG next to `manifest`, sharing its stem — the same convention
/// `lilybuild::artifact::manifest_candidate_path`/`trace_candidate_path` use for their own
/// artifacts, tried here on a best-effort basis: a `grob why` invocation that gives no manifest
/// directory with a matching SVG simply gets `source_map: None`, degrading exactly the way
/// `provenance::provenance` already handles an unavailable source map (`Unresolved` disposition
/// for event-scoped candidates rather than a hard failure).
fn find_sibling_source_map(manifest: &camino::Utf8Path, vfs: &mut Vfs) -> Option<GrobSourceMap> {
    let stem = manifest.file_stem()?;
    let svg_path = manifest.with_file_name(format!("{stem}.svg"));
    if !svg_path.as_std_path().is_file() {
        return None;
    }
    let vfs_path = VfsPath::new(&svg_path).ok()?;
    let index = SvgIndex::build(std::slice::from_ref(&vfs_path)).ok()?;
    Some(GrobSourceMap::build(&index, vfs))
}

fn read_trace_events(path: &camino::Utf8Path) -> Result<(Vec<TraceEvent>, TraceCompleteness)> {
    let file = std::fs::File::open(path.as_std_path())
        .with_context(|| format!("cannot open the trace at {path}"))?;
    let mut reader =
        TraceReader::new(file).with_context(|| format!("reading the trace at {path}"))?;
    let mut events = Vec::new();
    for event in reader.records().flatten() {
        events.push(event);
    }
    let header = reader.into_header();
    Ok((events, header.completeness))
}

fn completeness_parts(completeness: &TraceCompleteness) -> (&'static str, Option<String>) {
    match completeness {
        TraceCompleteness::Complete => ("complete", None),
        TraceCompleteness::Partial(reason) => ("partial", Some(format!("{reason:?}"))),
        TraceCompleteness::Unsupported(capability) => ("unsupported", Some(capability.clone())),
        TraceCompleteness::Unavailable(detail) => ("unavailable", Some(detail.clone())),
    }
}

fn why(context: &mut Context, args: &WhyArgs) -> Result<Exit> {
    let loaded = load_manifest(context, &args.manifest)?;
    let Some(id) = parse_handle(&args.id) else {
        context.output.note(format!(
            "`{}` is not a valid grob handle — expected TYPE|CONTEXT|MOMENT|ORDINAL|PIECE",
            args.id
        ));
        return Ok(Exit::UserInput);
    };
    let property_path: Vec<String> = args.property.split('.').map(str::to_owned).collect();

    let header = read_manifest_header(&args.manifest)?;
    let Some(mut analysis) = build_static_analysis(context, &args.source, &header)? else {
        context.output.note(
            "no builtin database is available for this manifest's LilyPond version, or the \
             source could not be parsed",
        );
        return Ok(Exit::UserInput);
    };

    let source_map = find_sibling_source_map(&args.manifest, &mut analysis.vfs);

    let (trace_events, trace_completeness) = match &args.trace {
        Some(path) => read_trace_events(path)?,
        None => (
            Vec::new(),
            TraceCompleteness::Unavailable("no --trace given".to_owned()),
        ),
    };

    let mut context_trees: HashMap<FileId, &ContextTree> = HashMap::new();
    context_trees.insert(analysis.file_id, &analysis.context_tree);
    let correlation = CorrelationIndex::build(context_trees, &analysis.sites)
        .with_source_map(source_map.as_ref());

    let grob_record = loaded.records.iter().find(|record| record.id == id);

    let input = ProvenanceInput {
        grob: id,
        property_path: property_path.clone(),
        grob_record,
        builtin_db: analysis.builtin_db,
        correlation: &correlation,
        source_map: source_map.as_ref(),
        trace_events: &trace_events,
        trace_completeness,
    };

    let chain = match provenance::provenance(input) {
        Ok(chain) => chain,
        Err(err) => {
            context.output.note(err.to_string());
            return Ok(Exit::UserInput);
        }
    };

    let response = why_response(&chain, &property_path);
    context.output.json(&response)?;
    render_why_human(context, &response);
    Ok(Exit::Success)
}

fn why_response(chain: &provenance::ProvenanceChain, property_path: &[String]) -> WhyResponse {
    let (completeness, completeness_detail) = completeness_parts(&chain.completeness);
    WhyResponse {
        id: grob_id_response(&chain.grob),
        property: property_path.join("."),
        observed: chain.observed.as_ref().map(render_observed_value),
        contributions: chain
            .contributions
            .iter()
            .map(render_contribution)
            .collect(),
        winner: chain.winner,
        completeness: completeness.to_owned(),
        completeness_detail,
        summary: provenance::explain::summarize(chain),
    }
}

fn render_observed_value(value: &provenance::chain::ObservedValue) -> ProvenanceValueResponse {
    use provenance::chain::ObservedValue as V;
    match value {
        V::Bool(b) => ProvenanceValueResponse::Bool { value: *b },
        V::Number(n) => ProvenanceValueResponse::Number { value: *n },
        V::Symbol(s) => ProvenanceValueResponse::Symbol { value: s.clone() },
        V::Str(s) => ProvenanceValueResponse::Str { value: s.clone() },
        V::Pair(a, b) => ProvenanceValueResponse::Pair {
            first: format!("{a:?}"),
            second: format!("{b:?}"),
        },
        V::Callback(name) => ProvenanceValueResponse::Callback { name: name.clone() },
        V::Unrepresentable => ProvenanceValueResponse::Unrepresentable,
    }
}

fn render_evidence(evidence: &provenance::chain::EvidenceRef) -> EvidenceRefResponse {
    use provenance::chain::EvidenceRef as E;
    match evidence {
        E::Source(span) => EvidenceRefResponse::Source {
            file: format!("{:?}", span.file),
            start: span.range.start().to_u32(),
            end: span.range.end().to_u32(),
        },
        E::Trace { sequence } => EvidenceRefResponse::Trace {
            sequence: *sequence,
        },
        E::Manifest(field) => EvidenceRefResponse::Manifest {
            field: field.clone(),
        },
        E::Builtin(name) => EvidenceRefResponse::Builtin { name: name.clone() },
        E::Geometry { grob, field } => EvidenceRefResponse::Geometry {
            grob: grob_id_response(grob),
            field: field.clone(),
        },
    }
}

fn render_contribution(
    contribution: &provenance::chain::ProvenanceContribution,
) -> ProvenanceContributionResponse {
    let origin = match contribution.origin {
        provenance::chain::ContributionOrigin::BuiltinDefault => "builtin-default",
        provenance::chain::ContributionOrigin::Override => "override",
        provenance::chain::ContributionOrigin::Once => "once",
        provenance::chain::ContributionOrigin::Tweak => "tweak",
        provenance::chain::ContributionOrigin::Revert => "revert",
        provenance::chain::ContributionOrigin::ContextSet => "context-set",
        provenance::chain::ContributionOrigin::GrobCreated => "grob-created",
        provenance::chain::ContributionOrigin::EngraverAssigned => "engraver-assigned",
        provenance::chain::ContributionOrigin::PropertyObserved => "property-observed",
    };
    let disposition = match contribution.disposition {
        provenance::chain::ContributionDisposition::Applied => "applied",
        provenance::chain::ContributionDisposition::Superseded => "superseded",
        provenance::chain::ContributionDisposition::Reverted => "reverted",
        provenance::chain::ContributionDisposition::Expired => "expired",
        provenance::chain::ContributionDisposition::OutOfScope => "out-of-scope",
        provenance::chain::ContributionDisposition::WrongContext => "wrong-context",
        provenance::chain::ContributionDisposition::DifferentTarget => "different-target",
        provenance::chain::ContributionDisposition::ObservedButNonCausal => {
            "observed-but-non-causal"
        }
        provenance::chain::ContributionDisposition::Unresolved => "unresolved",
    };
    ProvenanceContributionResponse {
        origin: origin.to_owned(),
        value: contribution.value.as_ref().map(render_observed_value),
        source_file: contribution
            .source_span
            .as_ref()
            .map(|span| format!("{:?}", span.file)),
        source_start: contribution
            .source_span
            .as_ref()
            .map(|span| span.range.start().to_u32()),
        source_end: contribution
            .source_span
            .as_ref()
            .map(|span| span.range.end().to_u32()),
        trace_events: contribution.trace_events.clone(),
        disposition: disposition.to_owned(),
        reason: contribution.reason.clone(),
        evidence: contribution.evidence.iter().map(render_evidence).collect(),
    }
}

fn render_why_human(context: &Context, response: &WhyResponse) {
    let output = &context.output;
    output.heading(format!("{} — {}", response.id.handle, response.property));
    output.field(16, "completeness", response.completeness.clone());
    output.field(16, "summary", response.summary.clone());
    output.blank();
    output.heading("Contributions");
    for (index, contribution) in response.contributions.iter().enumerate() {
        let marker = if Some(index) == response.winner {
            "*"
        } else {
            " "
        };
        output.line(format!(
            "  {marker} [{}] {} — {}",
            contribution.disposition, contribution.origin, contribution.reason
        ));
    }
}

fn override_cmd(context: &mut Context, args: &OverrideArgs) -> Result<Exit> {
    let Some(id) = parse_handle(&args.id) else {
        context.output.note(format!(
            "`{}` is not a valid grob handle — expected TYPE|CONTEXT|MOMENT|ORDINAL|PIECE",
            args.id
        ));
        return Ok(Exit::UserInput);
    };
    let property_path: Vec<String> = args.property.split('.').map(str::to_owned).collect();

    let Some(desired_value) = parse_desired_value(&args.value) else {
        context.output.note(format!(
            "`{}` is not a recognised value — expected true/false, a number, 'symbol, or a \
             quoted string",
            args.value
        ));
        return Ok(Exit::UserInput);
    };

    let intent = match args.intent {
        IntentArg::SingleObject => EditIntent::SingleObject,
        IntentArg::SingleMoment => EditIntent::SingleMoment,
        IntentArg::ContextRemainder => EditIntent::ContextRemainder,
        IntentArg::ContextDefinition => EditIntent::ContextDefinition,
        IntentArg::Range => {
            context.output.note(
                "--intent range is not yet supported from the CLI (no --range-start/--range-end \
                 surface exists); use the grobtrace API directly for a range proposal",
            );
            return Ok(Exit::UserInput);
        }
    };

    // A version is not yet known without a manifest; `grob override` is designed to run directly
    // against source, so this picks the newest committed `BuiltinDb` — matching this ecosystem's
    // own "exact/nearest-not-newer/oldest fallback" convention (`BuiltinDb::for_version`'s own
    // documentation) when no build has happened yet to say which version is actually in use.
    let Some(mut analysis) = build_static_analysis(context, &args.source, "2.26.0")? else {
        context.output.note("the source could not be parsed");
        return Ok(Exit::UserInput);
    };
    // `grob override` takes no `--manifest` of its own — `--source`'s own stem, with a
    // `.manifest` extension, is the same convention `lilybuild::artifact::manifest_candidate_path`
    // uses for an instrumented build's own output, so an SVG next to *that* path (not next to
    // `--source` itself) is the one `find_sibling_source_map` looks for.
    let source_map =
        find_sibling_source_map(&args.source.with_extension("manifest"), &mut analysis.vfs);
    let Some(source_map) = source_map else {
        context.output.note(
            "no grob source map is available (no sibling SVG next to a same-named manifest) — \
             cannot identify a safe insertion point",
        );
        return Ok(Exit::UserInput);
    };

    let request = OverrideRequest {
        grob: id.clone(),
        property_path: property_path.clone(),
        desired_value,
        intent,
        source_revision: content_revision(&analysis.source_text),
    };

    let input = ProposalInput {
        request,
        builtin_db: analysis.builtin_db,
        source_map: &source_map,
        context_tree: Some(&analysis.context_tree),
        tweak_legal: true,
        file: analysis.file_id,
        current_text: analysis.source_text.clone(),
        current_revision: content_revision(&analysis.source_text),
        adjacent_same_type: Vec::new(),
    };

    let mut proposal = match override_gen::propose(input) {
        Ok(proposal) => proposal,
        Err(err) => {
            context.output.note(err.to_string());
            return Ok(Exit::UserInput);
        }
    };

    if args.verify {
        proposal = verify_proposal(context, &args.source, proposal)?;
    }

    let response = override_response(&id, &property_path, &proposal);
    context.output.json(&response)?;
    render_override_human(context, &response);
    Ok(Exit::Success)
}

/// `grob override --verify`: recompile `source`'s own project in a temporary overlay via
/// `grobtrace::override_gen::verify`, exactly the real rebuild `apps/lilyforge`'s own
/// `trace/verify` bridge method runs.
///
/// `verify`'s own contract needs "the caller's already-built request for the *original* source";
/// since `grob override` (unlike `grob why`) takes no `--manifest` and opens no project of its
/// own, this opens one now, over `source`'s own **parent directory** — `Project::open` itself
/// requires a directory (`ProjectError::NotADirectory` otherwise), so this performs the same
/// "a standalone `.ly` file's parent directory becomes the project" resolution
/// `docs/BRIDGE-PROTOCOL.md`'s `project/open` documents for the bridge's own equivalent case,
/// rather than assuming `Project::open` does it internally. A toolchain, project root, or entry
/// point that cannot be resolved degrades to `VerificationState::Unavailable` — the same honest
/// "could not even attempt a rebuild" outcome `verify` itself reports for its own preconditions,
/// never a hard error that would discard an otherwise-valid proposal.
fn verify_proposal(
    context: &mut Context,
    source: &camino::Utf8Path,
    mut proposal: override_gen::OverrideProposal,
) -> Result<override_gen::OverrideProposal> {
    let Some(parent) = source.parent() else {
        proposal.verification = override_gen::VerificationState::Unavailable;
        return Ok(proposal);
    };
    let Ok(root) = VfsPath::new(parent) else {
        proposal.verification = override_gen::VerificationState::Unavailable;
        return Ok(proposal);
    };
    // The proposal was generated against `source`'s own text, so that is the file to patch.
    let Ok(target) = VfsPath::new(source) else {
        proposal.verification = override_gen::VerificationState::Unavailable;
        return Ok(proposal);
    };

    let mut vfs = Vfs::new(
        Arc::new(OsFileSystem),
        CaseSensitivity::default_for_platform(),
    );
    let datadir = context
        .registry()
        .ok()
        .and_then(|registry| registry.default())
        .map(|toolchain| toolchain.datadir().clone());
    let open_options = OpenOptions {
        scan_content: true,
        datadir,
        ..OpenOptions::default()
    };
    let Ok((project, _diagnostics)) = Project::open(&root, &mut vfs, &open_options, &context.token)
    else {
        proposal.verification = override_gen::VerificationState::Unavailable;
        return Ok(proposal);
    };

    let Some(toolchain) = context
        .registry()
        .ok()
        .and_then(|registry| registry.select(&project.toolchain_requirement()).cloned())
    else {
        proposal.verification = override_gen::VerificationState::Unavailable;
        return Ok(proposal);
    };
    let Some(unit) = project
        .default_entry_point()
        .and_then(|entry| project.compilation_unit(entry.file))
    else {
        proposal.verification = override_gen::VerificationState::Unavailable;
        return Ok(proposal);
    };

    let mut paths = std::collections::BTreeMap::new();
    for &file in &unit.files {
        if let Some(project_file) = project.index().by_id(file) {
            paths.insert(file, project_file.path.clone());
        }
    }

    let level = TrustStore::under(context.dirs.data_dir()).level(project.root());
    let Some(approval) = Approval::for_level(level) else {
        context.output.note(format!(
            "--verify compiles the project, and {} is not trusted: \
             run `lilyforge build --trust` there first",
            project.root()
        ));
        proposal.verification = override_gen::VerificationState::Unavailable;
        return Ok(proposal);
    };

    let request = BuildRequest {
        unit,
        paths,
        profile: BuildProfile::default_svg(),
        toolchain,
        working_dir: project.root().clone(),
        output_dir: project.output_dir(),
        include_paths: project.include_paths(),
        timeout: None,
        approval: Some(approval),
    };

    let handle = tokio::runtime::Handle::current();
    let token = context.token.clone();
    handle
        .block_on(override_gen::verify(proposal, &target, &request, &token))
        .context("verification build failed")
}

fn override_response(
    id: &GrobId,
    property_path: &[String],
    proposal: &override_gen::OverrideProposal,
) -> OverrideResponse {
    let form = match proposal.form {
        override_gen::OverrideForm::Tweak => "tweak",
        override_gen::OverrideForm::OnceOverride => "once-override",
        override_gen::OverrideForm::ScopedOverride => "scoped-override",
        override_gen::OverrideForm::PersistentOverride => "persistent-override",
        override_gen::OverrideForm::LayoutContext => "layout-context",
    };
    let verification = match proposal.verification {
        override_gen::VerificationState::NotRun => "not-run",
        override_gen::VerificationState::Passed => "passed",
        override_gen::VerificationState::Failed(_) => "failed",
        override_gen::VerificationState::Inconclusive => "inconclusive",
        override_gen::VerificationState::Unavailable => "unavailable",
    };
    OverrideResponse {
        id: grob_id_response(id),
        property: property_path.join("."),
        form: form.to_owned(),
        rationale: proposal.rationale.clone(),
        diff: proposal.diff.clone(),
        protected_non_targets: proposal
            .protected_non_targets
            .iter()
            .map(grob_id_response)
            .collect(),
        verification: verification.to_owned(),
    }
}

fn parse_desired_value(raw: &str) -> Option<DesiredValue> {
    match raw {
        "true" | "#t" => return Some(DesiredValue::Bool(true)),
        "false" | "#f" => return Some(DesiredValue::Bool(false)),
        _ => {}
    }
    if let Ok(n) = raw.parse::<f64>() {
        return Some(DesiredValue::Number(n));
    }
    if let Some(symbol) = raw.strip_prefix('\'') {
        return Some(DesiredValue::Symbol(symbol.to_owned()));
    }
    if raw.starts_with('"') && raw.ends_with('"') && raw.len() >= 2 {
        return Some(DesiredValue::Str(raw[1..raw.len() - 1].to_owned()));
    }
    None
}

/// A cheap, non-cryptographic content revision — good enough to detect "the source changed since
/// this proposal was generated", the only thing the staleness check needs it for.
///
/// Kept to 53 bits, as the bridge's is: a `--json` consumer in JavaScript reads it as a `number`,
/// which is exact only up to 2^53.
fn content_revision(text: &str) -> u64 {
    use std::hash::{Hash, Hasher as _};
    const JS_SAFE_INTEGER: u64 = (1 << 53) - 1;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish() & JS_SAFE_INTEGER
}

fn render_override_human(context: &Context, response: &OverrideResponse) {
    let output = &context.output;
    output.heading(format!("{} — {}", response.id.handle, response.property));
    output.field(16, "form", response.form.clone());
    output.field(16, "rationale", response.rationale.clone());
    output.field(16, "verification", response.verification.clone());
    output.blank();
    output.heading("Diff");
    for line in response.diff.lines() {
        output.line(line);
    }
}

fn read_manifest_header(path: &camino::Utf8Path) -> Result<String> {
    let file = std::fs::File::open(path.as_std_path())
        .with_context(|| format!("cannot open the manifest at {path}"))?;
    let (header, _reader) =
        ManifestReader::new(file).with_context(|| format!("reading the manifest at {path}"))?;
    Ok(header.lilypond_version)
}

// -------------------------------------------------------------------------------------------
// `grob collisions|spacing|explain|eval|diff` — `grobtrace`'s analysis surface, built on
// `grobtrace::{collision,spacing,explain,scheme,diff}`.
// -------------------------------------------------------------------------------------------

fn analysis_completeness_parts(
    completeness: &AnalysisCompleteness,
) -> (&'static str, Option<String>) {
    match completeness {
        AnalysisCompleteness::Complete => ("complete", None),
        AnalysisCompleteness::Partial(gaps) => (
            "partial",
            Some(
                gaps.iter()
                    .map(|g| format!("{}: {}", g.capability, g.reason))
                    .collect::<Vec<_>>()
                    .join("; "),
            ),
        ),
        AnalysisCompleteness::Unsupported(capability) => ("unsupported", Some(capability.clone())),
        AnalysisCompleteness::Unavailable(detail) => ("unavailable", Some(detail.clone())),
    }
}

/// Every result whose *whole* completeness is not `Complete` also exits
/// [`Exit::AnalysisIncomplete`] rather than [`Exit::Success`] — distinct from a single finding
/// among many carrying a narrower gap, which stays `Success` (the CLI convention documented on
/// that variant).
fn exit_for_completeness(completeness: &AnalysisCompleteness) -> Exit {
    if completeness.is_complete() {
        Exit::Success
    } else {
        Exit::AnalysisIncomplete
    }
}

fn analysis_input<'a>(
    loaded: &'a LoadedManifest,
    trace_events: &'a [TraceEvent],
) -> AnalysisInput<'a> {
    AnalysisInput {
        manifest_header: &loaded.header,
        records: &loaded.records,
        tree: &loaded.tree,
        svg: None,
        source_map: None,
        trace_header: None,
        trace_events,
        correlation: None,
    }
}

fn collisions_cmd(context: &mut Context, args: &CollisionsArgs) -> Result<Exit> {
    let mut loaded = load_manifest(context, &args.manifest)?;
    apply_svg_pages_from_args(&mut loaded, &args.svg)?;
    let input = analysis_input(&loaded, &[]);
    let options = CollisionOptions {
        page: args.page,
        proximity_threshold: args.proximity,
        ..CollisionOptions::default()
    };
    let findings = collision::collisions(&input, &options)?;

    let mut worst = AnalysisCompleteness::Complete;
    let responses: Vec<CollisionResponse> = findings
        .iter()
        .map(|c| {
            worst = worst.clone().merge(c.completeness.clone());
            collision_response(c)
        })
        .collect();
    let response = CollisionsResponse {
        count: responses.len(),
        findings: responses,
    };
    context.output.json(&response)?;
    render_collisions_human(context, &response);
    Ok(exit_for_completeness(&worst))
}

fn collision_response(c: &collision::Collision) -> CollisionResponse {
    let (completeness, completeness_detail) = analysis_completeness_parts(&c.completeness);
    CollisionResponse {
        participants: [
            grob_id_response(&c.participants[0]),
            grob_id_response(&c.participants[1]),
        ],
        contact: match c.contact {
            collision::ContactKind::Collision => "collision",
            collision::ContactKind::Contact => "contact",
            collision::ContactKind::Proximity => "proximity",
        }
        .to_owned(),
        kind: format!("{:?}", c.kind),
        penetration: c.penetration,
        interval: c.interval,
        severity: format!("{:?}", c.severity).to_lowercase(),
        responsible: c.responsible.as_ref().map(grob_id_response),
        evidence: c.evidence.iter().map(render_evidence).collect(),
        completeness: completeness.to_owned(),
        completeness_detail,
    }
}

fn render_collisions_human(context: &Context, response: &CollisionsResponse) {
    let output = &context.output;
    output.heading(format!("{} finding(s)", response.count));
    for finding in &response.findings {
        output.line(format!(
            "  [{}] {} vs {} — {} ({:.3} staff spaces, {})",
            finding.severity,
            finding.participants[0].handle,
            finding.participants[1].handle,
            finding.contact,
            finding.penetration,
            finding.completeness,
        ));
    }
}

fn spacing_cmd(context: &mut Context, args: &SpacingArgs) -> Result<Exit> {
    let loaded = load_manifest(context, &args.manifest)?;
    let (trace_events, _trace_completeness) = match &args.trace {
        Some(path) => read_trace_events(path)?,
        None => (
            Vec::new(),
            TraceCompleteness::Unavailable("no --trace given".to_owned()),
        ),
    };
    let input = analysis_input(&loaded, &trace_events);

    if args.breaks || args.pages {
        let scope = if args.pages {
            BreakScope::Page
        } else {
            BreakScope::Line
        };
        let analysis = spacing::break_analysis(&input, scope)?;
        let response = break_analysis_response(&analysis);
        context.output.json(&response)?;
        render_break_analysis_human(context, &response);
        return Ok(exit_for_completeness(&analysis.completeness));
    }

    let analysis = spacing::horizontal_spacing(&input, args.system)?;
    let response = spacing_response(&analysis);
    context.output.json(&response)?;
    render_spacing_human(context, &response);
    Ok(exit_for_completeness(&analysis.completeness))
}

fn spacing_response(analysis: &spacing::SpacingAnalysis) -> SpacingResponse {
    let (completeness, completeness_detail) = analysis_completeness_parts(&analysis.completeness);
    SpacingResponse {
        system: analysis.system,
        columns: analysis
            .columns
            .iter()
            .map(|c| ColumnSpacingResponse {
                column: grob_id_response(&c.column),
                kind: match c.kind {
                    spacing::ColumnKind::Musical => "musical",
                    spacing::ColumnKind::NonMusical => "non-musical",
                }
                .to_owned(),
                actual_distance: c.actual_distance,
                ideal_distance: c.ideal_distance,
                attached_count: c.attached.len(),
            })
            .collect(),
        classification: format!("{:?}", analysis.classification).to_lowercase(),
        completeness: completeness.to_owned(),
        completeness_detail,
    }
}

fn render_spacing_human(context: &Context, response: &SpacingResponse) {
    let output = &context.output;
    output.heading(format!(
        "{} column(s) — {}",
        response.columns.len(),
        response.classification
    ));
    for column in &response.columns {
        output.line(format!(
            "  {} [{}] distance: {}",
            column.column.handle,
            column.kind,
            column
                .actual_distance
                .map_or_else(|| "(none)".to_owned(), |d| format!("{d:.3}"))
        ));
    }
}

fn break_analysis_response(analysis: &spacing::BreakAnalysis) -> BreakAnalysisResponse {
    let (completeness, completeness_detail) = analysis_completeness_parts(&analysis.completeness);
    BreakAnalysisResponse {
        scope: match analysis.scope {
            BreakScope::Line => "line",
            BreakScope::Page => "page",
        }
        .to_owned(),
        candidates: analysis
            .candidates
            .iter()
            .map(|c| BreakCandidateResponse {
                column: grob_id_response(&c.column),
                permission: c.permission.clone(),
                penalty: c.penalty,
                selected: c.selected,
            })
            .collect(),
        completeness: completeness.to_owned(),
        completeness_detail,
    }
}

fn render_break_analysis_human(context: &Context, response: &BreakAnalysisResponse) {
    let output = &context.output;
    output.heading(format!(
        "{} {}-break candidate(s)",
        response.candidates.len(),
        response.scope
    ));
    for candidate in &response.candidates {
        output.line(format!(
            "  {} permission={} penalty={} selected={}",
            candidate.column.handle,
            candidate.permission.as_deref().unwrap_or("(unknown)"),
            candidate
                .penalty
                .map_or_else(|| "(unknown)".to_owned(), |p| p.to_string()),
            candidate
                .selected
                .map_or_else(|| "(unknown)".to_owned(), |s| s.to_string()),
        ));
    }
}

fn explain_cmd(context: &mut Context, args: &ExplainArgs) -> Result<Exit> {
    let mut loaded = load_manifest(context, &args.manifest)?;
    apply_svg_pages_from_args(&mut loaded, &args.svg)?;
    let (trace_events, _) = match &args.trace {
        Some(path) => read_trace_events(path)?,
        None => (
            Vec::new(),
            TraceCompleteness::Unavailable("no --trace given".to_owned()),
        ),
    };
    let input = analysis_input(&loaded, &trace_events);
    let options = CollisionOptions {
        proximity_threshold: args.proximity,
        ..CollisionOptions::default()
    };
    let findings = collision::collisions(&input, &options)?;

    let explanation_input = ExplanationInput {
        lilypond_version: loaded.header.lilypond_version.clone(),
        collisions: &findings,
        diff: None,
        provenance: &[],
    };
    let explanation = explain::explain(&explanation_input);
    let response = explain_response(&explanation);
    context.output.json(&response)?;
    render_explain_human(context, &response);
    Ok(exit_for_completeness(&explanation.completeness))
}

fn explain_response(explanation: &explain::Explanation) -> ExplainResponse {
    let (completeness, completeness_detail) =
        analysis_completeness_parts(&explanation.completeness);
    ExplainResponse {
        claims: explanation
            .claims
            .iter()
            .map(|claim| ClaimResponse {
                rule_id: claim.rule_id.to_string(),
                subject: format!("{:?}", claim.subject),
                predicate: claim.predicate.to_owned(),
                object: format!("{:?}", claim.object),
                evidence: claim.evidence.iter().map(render_evidence).collect(),
            })
            .collect(),
        remedies: explanation
            .remedies
            .iter()
            .map(|remedy| RemedyResponse {
                condition: remedy.condition.clone(),
                action: format!("{:?}", remedy.action),
                risk: format!("{:?}", remedy.risk).to_lowercase(),
                documentation: remedy.documentation.as_ref().map(|d| d.url.clone()),
            })
            .collect(),
        completeness: completeness.to_owned(),
        completeness_detail,
        narrative: explanation.narrative.clone(),
    }
}

fn render_explain_human(context: &Context, response: &ExplainResponse) {
    let output = &context.output;
    output.heading(format!("{} claim(s)", response.claims.len()));
    if !response.narrative.is_empty() {
        for line in response.narrative.lines() {
            output.line(format!("  {line}"));
        }
    }
    if !response.remedies.is_empty() {
        output.blank();
        output.heading("Remedies");
        for remedy in &response.remedies {
            output.line(format!(
                "  [{}] {} — {}",
                remedy.risk, remedy.action, remedy.condition
            ));
        }
    }
}

fn eval_cmd(context: &mut Context, args: &EvalArgs) -> Result<Exit> {
    let expression = match (&args.expr, &args.expr_file) {
        (Some(_), Some(_)) => {
            context
                .output
                .note("--expr and --expr-file are mutually exclusive");
            return Ok(Exit::UserInput);
        }
        (Some(expr), None) => expr.clone(),
        (None, Some(path)) => std::fs::read_to_string(path.as_std_path())
            .with_context(|| format!("cannot read the expression at {path}"))?,
        (None, None) => {
            context
                .output
                .note("one of --expr or --expr-file is required");
            return Ok(Exit::UserInput);
        }
    };

    if !args.trust {
        context.output.note(
            "evaluation refused: pass --trust to confirm evaluating arbitrary Scheme in a \
             dedicated process (docs/SECURITY-BUILD.md §2.2)",
        );
        return Ok(Exit::EvaluationRefused);
    }

    let Ok(registry) = context.registry() else {
        context
            .output
            .note("no LilyPond toolchain registry is available");
        return Ok(Exit::NoToolchain);
    };
    let Some(toolchain) = registry.default().cloned() else {
        context
            .output
            .advice(Exit::NoToolchain, "install LilyPond, or pass --lilypond");
        return Ok(Exit::NoToolchain);
    };

    let scratch =
        tempfile::tempdir().context("cannot create a scratch directory for evaluation")?;
    let scratch_path = Utf8PathBuf::from_path_buf(scratch.path().to_path_buf())
        .map_err(|_| anyhow::anyhow!("the scratch directory is not valid UTF-8"))?;
    let entry_path = VfsPath::new(scratch_path.join("_lilyforge_eval.ly"))
        .context("the scratch entry path is not absolute")?;
    std::fs::write(entry_path.as_std_path(), "")
        .context("cannot create the scratch evaluation entry file")?;
    let working_dir =
        VfsPath::new(&scratch_path).context("the scratch directory is not absolute")?;

    let entry = lilyproject::model::ProjectFileId::from_raw(0);
    let mut paths = std::collections::BTreeMap::new();
    paths.insert(entry, entry_path);
    let base = BuildRequest {
        unit: lilyproject::include::CompilationUnit {
            entry,
            files: vec![entry],
            system_includes: Vec::new(),
            unresolved: Vec::new(),
        },
        paths,
        profile: BuildProfile::check(),
        toolchain,
        working_dir: working_dir.clone(),
        output_dir: working_dir,
        include_paths: Vec::new(),
        timeout: None,
        // `--trust` was required above.
        approval: Approval::for_level(lilybuild::trust::TrustLevel::Trusted),
    };

    // `--source` is accepted for future toolchain-version matching (`docs/GROBTRACE.md` records
    // the gap) but not `\include`d — see `EvalArgs::source`'s own documentation: evaluation runs
    // in a bare top-level context.
    let request = SchemeRequest::new(expression, lilybuild::trust::TrustDecision::Proceed)
        .with_context(EvalContext::bare())
        .with_limits(lilybuild::trust::ResourceLimits {
            timeout: std::time::Duration::from_secs(args.timeout),
            memory_ceiling: None,
        });

    let builder = lilybuild::Builder::new();
    let token = context.token.clone();
    let handle = tokio::runtime::Handle::current();
    let result = handle.block_on(scheme::eval(&request, base, &builder, &token));

    let result = match result {
        Ok(result) => result,
        Err(scheme::SchemeError::TrustRefused) => {
            context
                .output
                .note("evaluation refused by the trust policy");
            return Ok(Exit::EvaluationRefused);
        }
        Err(err) => return Err(err.into()),
    };

    let timed_out = matches!(&result.completeness, AnalysisCompleteness::Unavailable(reason) if reason == "timeout");
    let response = eval_response(&result);
    context.output.json(&response)?;
    render_eval_human(context, &response);
    if timed_out {
        Ok(Exit::EvaluationTimedOut)
    } else {
        Ok(exit_for_completeness(&result.completeness))
    }
}

fn eval_response(result: &scheme::SchemeResult) -> EvalResponse {
    let (completeness, completeness_detail) = analysis_completeness_parts(&result.completeness);
    EvalResponse {
        value: result.value.as_ref().map(|v| format!("{v:?}")),
        stdout: result.stdout.clone(),
        stderr: result.stderr.clone(),
        duration_ms: result.duration.as_millis(),
        completeness: completeness.to_owned(),
        completeness_detail,
    }
}

fn render_eval_human(context: &Context, response: &EvalResponse) {
    let output = &context.output;
    output.heading(format!("evaluation ({} ms)", response.duration_ms));
    output.field(16, "completeness", response.completeness.clone());
    if let Some(value) = &response.value {
        output.field(16, "value", value.clone());
    }
    if !response.stdout.is_empty() {
        output.blank();
        output.heading("stdout");
        for line in response.stdout.lines() {
            output.line(format!("  {line}"));
        }
    }
    if !response.stderr.is_empty() {
        output.blank();
        output.heading("stderr");
        for line in response.stderr.lines() {
            output.line(format!("  {line}"));
        }
    }
}

fn diff_cmd(context: &mut Context, args: &DiffArgs) -> Result<Exit> {
    let before = load_manifest(context, &args.before)?;
    let after = load_manifest(context, &args.after)?;
    let before_input = analysis_input(&before, &[]);
    let after_input = analysis_input(&after, &[]);

    let policy = DiffPolicy {
        ignored_grob_types: args.ignore_type.clone(),
        tolerance: args.tolerance,
        reflow_is_failure: args.reflow_is_failure,
        ..DiffPolicy::default()
    };

    let result = diff::diff(&before_input, &after_input, &policy)?;
    let response = diff_response(&result);
    context.output.json(&response)?;
    render_diff_human(context, &response);

    if response.policy_passed {
        Ok(exit_for_completeness(&result.completeness))
    } else {
        Ok(Exit::PolicyViolation)
    }
}

fn diff_response(result: &diff::GeometryDiff) -> DiffResponse {
    let (completeness, completeness_detail) = analysis_completeness_parts(&result.completeness);
    let changed_pages = result.by_page.len();
    DiffResponse {
        changes: result
            .changes
            .iter()
            .map(|c| GeometryChangeResponse {
                before: c.before.as_ref().map(grob_id_response),
                after: c.after.as_ref().map(grob_id_response),
                tier: c.tier.map(|t| format!("{t:?}").to_lowercase()),
                kind: format!("{:?}", c.kind),
            })
            .collect(),
        changed_pages,
        policy_passed: result.policy_result.passed(),
        violations: result.policy_result.violations.len(),
        completeness: completeness.to_owned(),
        completeness_detail,
    }
}

fn render_diff_human(context: &Context, response: &DiffResponse) {
    let output = &context.output;
    output.heading(format!(
        "{} change(s) across {} page(s) — policy {}",
        response.changes.len(),
        response.changed_pages,
        if response.policy_passed {
            "passed"
        } else {
            "failed"
        }
    ));
    for change in &response.changes {
        let label = change
            .after
            .as_ref()
            .or(change.before.as_ref())
            .map_or("(unknown)".to_owned(), |g| g.handle.clone());
        output.line(format!("  {label}: {}", change.kind));
    }
}
