// SPDX-License-Identifier: MIT OR Apache-2.0

//! Verifying an [`OverrideProposal`] by recompiling in a temporary overlay.
//!
//! # The overlay, and why this module never touches the user's source
//!
//! `verify` copies every file in the caller-supplied [`BuildRequest`]'s own compilation unit
//! (`req.paths`) into a fresh temporary directory, applies the proposal's edits to the copy of
//! its target file only, and redirects `working_dir`/`output_dir`/`paths` to point at the copies
//! before handing the request to [`lilybuild::process::Builder`]. The caller's own
//! `req.unit`/`CompilationUnit` (file ids, include closure) is reused unchanged — only where those
//! ids resolve to on disk moves. This is deliberately the same "resolved-path indirection"
//! `BuildRequest::paths`'s own module documentation already describes, applied to a copy rather
//! than the original tree, which is what keeps this crate free of a `lilyproject` dependency (see
//! `Cargo.toml`) while still producing a real, isolated rebuild.

use std::collections::BTreeMap;
use std::time::Duration;

use lilybuild::outcome::BuildStatus;
use lilybuild::request::BuildRequest;
use lilybuild::Builder;
use lilycore::cancel::CancellationToken;
use lilycore::vfs::VfsPath;

use super::edit::OverrideProposal;
use crate::provenance::chain::EvidenceRef;

/// Whether a proposal's target effect, and its protected non-targets, were confirmed.
#[derive(Debug, Clone, PartialEq)]
pub enum VerificationState {
    /// Never attempted.
    NotRun,
    /// The target reached its desired value and every explicitly protected non-target had
    /// comparable, unchanged observations in complete baseline/post-edit traces. An empty
    /// protection set certifies only the target; it makes no global non-interference claim.
    Passed,
    /// The target did not reach its desired value, a protected non-target changed, or the
    /// verification build itself failed.
    Failed(Vec<EvidenceRef>),
    /// The verification build succeeded but this crate could not conclusively determine the
    /// target's post-edit value or any required protected comparison (missing observation,
    /// unrepresentable value, unresolved identity or incomplete trace). Never `Passed`.
    Inconclusive,
    /// No trust/toolchain/cancellation allowed the verification build to run at all.
    Unavailable,
}

/// Why [`verify`] could not even attempt a rebuild — distinct from [`VerificationState::Failed`],
/// which means a rebuild *did* run and the result was unfavourable.
#[derive(Debug, thiserror::Error)]
pub enum VerificationError {
    /// Copying the compilation unit into the overlay failed.
    #[error("cannot prepare the verification overlay: {0}")]
    Overlay(String),
    /// The proposal's own target file is not part of `req.paths`.
    #[error("the proposal's target file is not part of the given build request")]
    TargetNotInRequest,
    /// The underlying build itself errored (not merely failed to compile — a genuine
    /// `lilybuild::BuildError`).
    #[error("the verification build could not run: {0}")]
    Build(String),
}

/// Recompile `proposal` in a temporary overlay of `req`'s own compilation unit, and check whether
/// the target property reached its desired value without moving any of `protected_non_targets`.
///
/// `req` is the caller's already-built request for the *original* source (the same one used to
/// produce the manifest/trace this proposal was generated from) — this function never constructs
/// one from scratch (see the module documentation on why, and `Cargo.toml`'s dependency list).
///
/// # Real re-derivation, not just a compile check
///
/// A successful recompile alone cannot say whether the target actually reached its desired value:
/// `groblens::manifest::GrobRecord::properties` is always empty in this probe generation
/// (`docs/GROBLENS-PROBE.md` §4.3 — no manifest-only re-read can ever answer this). The only real
/// source is a trace: this function re-runs the **edited** overlay a second time, instrumented and
/// trace-collecting (`crate::trace::collect::prepare`, filtered narrowly to the target grob's own
/// type and property — `crate::trace::TraceFilter`'s own "one user query" design), and reads back
/// the target's actual post-edit value from the resulting `TraceEventKind::PropertyObserved`
/// stream. Confirming `protected_non_targets` were left alone needs a *second* rebuild besides —
/// the original, unedited source, instrumented and trace-collected the same way — as the baseline
/// to diff each protected grob's pre-edit value against its post-edit one. Two extra real builds,
/// on top of the plain compile-succeeds check below: a deliberate cost, since `Passed` is a claim
/// this crate does not make lightly, and `verify` is already documented (`apps/lilyforge`'s own
/// README) as "reported, not gated on a target" — never a latency-budgeted path.
///
/// `target` is the path of the file `proposal.file` names — the proposal carries only a `FileId`,
/// scoped to the caller's own `Vfs`, which `req.paths` cannot be compared against.
///
/// # Errors
///
/// See [`VerificationError`]. A build that runs but does not confirm the target is reported via
/// [`VerificationState::Failed`]/[`VerificationState::Inconclusive`] on the returned proposal, not as an `Err`.
pub async fn verify(
    mut proposal: OverrideProposal,
    target: &VfsPath,
    req: &BuildRequest,
    token: &CancellationToken,
) -> Result<OverrideProposal, VerificationError> {
    if req.paths.is_empty() {
        proposal.verification = VerificationState::Unavailable;
        return Ok(proposal);
    }

    let overlay = match build_overlay(req, Some((&proposal, target))) {
        Ok(overlay) => overlay,
        Err(VerificationError::TargetNotInRequest) => {
            proposal.verification = VerificationState::Unavailable;
            return Ok(proposal);
        }
        Err(err) => return Err(err),
    };

    if token.is_cancelled() {
        proposal.verification = VerificationState::Unavailable;
        return Ok(proposal);
    }

    let outcome = Builder::new()
        .run(&overlay.request, token)
        .await
        .map_err(|err| VerificationError::Build(err.to_string()))?;

    proposal.verification = match outcome.status {
        BuildStatus::Cancelled => VerificationState::Unavailable,
        BuildStatus::Failed | BuildStatus::TimedOut | BuildStatus::NotRun { .. } => {
            VerificationState::Failed(vec![])
        }
        BuildStatus::Succeeded | BuildStatus::SucceededWithWarnings => {
            rederive(&proposal, target, req, token).await
        }
    };

    Ok(proposal)
}

/// The property this proposal changed, and the type/property `crate::trace::TraceFilter` narrows a
/// re-derivation build to — every protected non-target shares the target's own grob type (the IDE's
/// `propose` composes `protected_non_targets` from `adjacent_same_type`), so one filter covers the
/// target and every grob this check needs.
fn trace_filter_for(
    grob: &groblens::manifest::GrobId,
    property: &str,
) -> crate::trace::TraceFilter {
    let mut properties = BTreeMap::new();
    properties.insert(grob.grob_type.clone(), vec![property.to_owned()]);
    crate::trace::TraceFilter {
        grob_types: Some(vec![grob.grob_type.clone()]),
        properties,
        ..Default::default()
    }
}

/// Run `request` instrumented and trace-collecting (`crate::trace::collect::prepare`, filtered by
/// `filter`), and read back the resulting trace stream. `None` for every reason this cannot
/// complete (no committed probe for this toolchain version, the build itself failing, the trace
/// file not opening/parsing) — the caller degrades every `None` to [`VerificationState::Inconclusive`],
/// never a guess.
async fn collect_trace(
    request: BuildRequest,
    filter: &crate::trace::TraceFilter,
    token: &CancellationToken,
) -> Option<(
    Vec<crate::trace::TraceEvent>,
    crate::trace::TraceCompleteness,
)> {
    let registry = groblens::inject::ProbeRegistry::committed();
    let (instrumented, plan) = crate::trace::collect::prepare(
        request,
        &registry,
        filter,
        crate::trace::TraceLimits::DEFAULT,
    )
    .ok()?;

    if token.is_cancelled() {
        return None;
    }

    let outcome = Builder::new()
        .with_extra_env(plan.extra_env)
        .run(&instrumented, token)
        .await
        .ok()?;
    if !matches!(
        outcome.status,
        BuildStatus::Succeeded | BuildStatus::SucceededWithWarnings
    ) {
        return None;
    }

    let file = std::fs::File::open(plan.trace_path.as_std_path()).ok()?;
    let mut reader = crate::trace::TraceReader::new(file).ok()?;
    let mut events = Vec::new();
    for record in reader.records() {
        match record {
            Ok(event) => events.push(event),
            Err(error) => tracing::warn!(%error, "incomplete verification trace"),
        }
    }
    let completeness = reader.into_header().completeness;
    Some((events, completeness))
}

/// Whether `event` is a `PropertyObserved` record concerning exactly `grob` — mirrors
/// `crate::provenance::chain::event_concerns_grob`'s own matching fields (grob type, context
/// path, moment including grace, ordinal and piece), duplicated locally rather
/// than promoted to a shared helper: the two call sites want it for different reasons (building a
/// provenance chain vs. re-deriving a post-edit value) and the match itself is a few lines.
fn observed_event_matches(
    event: &crate::trace::TraceEvent,
    grob: &groblens::manifest::GrobId,
) -> bool {
    matches!(
        &event.kind,
        crate::trace::TraceEventKind::PropertyObserved { grob_type, .. }
            if *grob_type == grob.grob_type && event.concerns(grob)
    )
}

/// The latest observation of `grob`/`property`, only if it is resolved and carries a value.
/// A later unresolved observation invalidates earlier evidence rather than reusing a stale slot.
fn last_observed_value<'a>(
    events: &'a [crate::trace::TraceEvent],
    grob: &groblens::manifest::GrobId,
    property: &str,
) -> Option<&'a crate::trace::PropertyValue> {
    let event = events.iter().rfind(|event| {
        observed_event_matches(event, grob)
            && matches!(
                &event.kind,
                crate::trace::TraceEventKind::PropertyObserved { property: p, .. } if p == property
            )
    })?;
    match &event.kind {
        crate::trace::TraceEventKind::PropertyObserved {
            value,
            phase: crate::trace::ObservationPhase::Resolved,
            ..
        } => value.as_ref(),
        _ => None,
    }
}

/// The float tolerance a desired numeric value is compared against an observed one with — Scheme
/// literals in an override are ordinarily exact, but a raw `f64` round-trip through the probe's
/// own `write`/parse pair is not guaranteed bit-identical.
const NUMBER_TOLERANCE: f64 = 1e-6;

/// Whether `desired` (what the proposal asked for) and `observed` (what the trace actually saw)
/// describe the same value — structural equality, with a small float tolerance for `Number`.
/// Callers must establish representability first: an unknown value is not a mismatch.
fn desired_matches_observed(
    desired: &super::intent::DesiredValue,
    observed: &crate::trace::PropertyValue,
) -> bool {
    use super::intent::DesiredValue as Desired;
    use crate::trace::PropertyValue as Observed;
    match (desired, observed) {
        (Desired::Bool(d), Observed::Bool(o)) => d == o,
        (Desired::Number(d), Observed::Number(o)) => (d - o).abs() < NUMBER_TOLERANCE,
        (Desired::Symbol(d), Observed::Symbol(o)) | (Desired::Str(d), Observed::Str(o)) => d == o,
        (Desired::Pair(d1, d2), Observed::Pair(o1, o2)) => {
            desired_matches_observed(d1, o1) && desired_matches_observed(d2, o2)
        }
        _ => false,
    }
}

/// The real re-derivation `verify`'s own doc describes: confirm the target reached its desired
/// value, and that every declared protected non-target has an unchanged paired observation.
/// Missing evidence prevents `Passed`; a genuinely observed violation remains `Failed`.
async fn rederive(
    proposal: &OverrideProposal,
    target: &VfsPath,
    original_req: &BuildRequest,
    token: &CancellationToken,
) -> VerificationState {
    let grob = &proposal.request.grob;
    let Some(property) = proposal.request.property_path.first() else {
        return VerificationState::Inconclusive;
    };
    let filter = trace_filter_for(grob, property);

    let Ok(edited_overlay) = build_overlay(original_req, Some((proposal, target))) else {
        return VerificationState::Inconclusive;
    };
    let Some((post_events, post_completeness)) =
        collect_trace(edited_overlay.request, &filter, token).await
    else {
        return VerificationState::Inconclusive;
    };
    let baseline = if proposal.protected_non_targets.is_empty() {
        None
    } else if let Ok(overlay) = build_overlay(original_req, None) {
        collect_trace(overlay.request, &filter, token).await
    } else {
        None
    };
    compare_evidence(
        proposal,
        &post_events,
        &post_completeness,
        baseline
            .as_ref()
            .map(|(events, completeness)| (events.as_slice(), completeness)),
    )
}

/// Only fully representable values support either equality or inequality. Unknown nested pair
/// members (and non-finite numbers) cannot silently count as unchanged protected evidence.
fn comparable(value: &crate::trace::PropertyValue) -> bool {
    use crate::trace::PropertyValue;
    match value {
        PropertyValue::Unrepresentable => false,
        PropertyValue::Pair(a, b) => comparable(a) && comparable(b),
        PropertyValue::Number(n) => n.is_finite(),
        _ => true,
    }
}

fn compare_evidence(
    proposal: &OverrideProposal,
    post: &[crate::trace::TraceEvent],
    post_completeness: &crate::trace::TraceCompleteness,
    baseline: Option<(
        &[crate::trace::TraceEvent],
        &crate::trace::TraceCompleteness,
    )>,
) -> VerificationState {
    use crate::trace::TraceCompleteness;
    // The collector observes whole properties, not individual members of nested paths.
    let [property] = proposal.request.property_path.as_slice() else {
        return VerificationState::Inconclusive;
    };
    let grob = &proposal.request.grob;
    let mut complete = *post_completeness == TraceCompleteness::Complete;
    match last_observed_value(post, grob, property).filter(|value| comparable(value)) {
        Some(value) if !desired_matches_observed(&proposal.request.desired_value, value) => {
            return VerificationState::Failed(last_observed_value_evidence(post, grob, property));
        }
        Some(_) => {}
        None => complete = false,
    }
    if !proposal.protected_non_targets.is_empty() {
        complete &= baseline.is_some_and(|(_, c)| *c == TraceCompleteness::Complete);
    }
    for protected in &proposal.protected_non_targets {
        let before =
            baseline.and_then(|(events, _)| last_observed_value(events, protected, property));
        let after = last_observed_value(post, protected, property);
        match (
            before.filter(|v| comparable(v)),
            after.filter(|v| comparable(v)),
        ) {
            (Some(before), Some(after)) if before != after => {
                return VerificationState::Failed(last_observed_value_evidence(
                    post, protected, property,
                ));
            }
            (Some(_), Some(_)) => {}
            _ => complete = false,
        }
    }
    if complete {
        VerificationState::Passed
    } else {
        VerificationState::Inconclusive
    }
}

/// The [`EvidenceRef::Trace`] pointer for whichever event [`last_observed_value`] would have
/// picked — recomputed rather than threaded through as a second return value, since only the
/// `Failed` path ever needs it.
fn last_observed_value_evidence(
    events: &[crate::trace::TraceEvent],
    grob: &groblens::manifest::GrobId,
    property: &str,
) -> Vec<EvidenceRef> {
    events
        .iter()
        .rfind(|event| {
            observed_event_matches(event, grob)
                && matches!(
                    &event.kind,
                    crate::trace::TraceEventKind::PropertyObserved { property: p, phase: crate::trace::ObservationPhase::Resolved, .. }
                        if p == property
                )
        })
        .map(|event| vec![EvidenceRef::Trace { sequence: event.sequence }])
        .unwrap_or_default()
}

struct Overlay {
    request: BuildRequest,
}

/// Copy `req`'s own compilation unit into a fresh scratch directory, applying the proposal's edits
/// to the file at its target path when `edit` is `Some` — `None` produces a plain, unedited copy of the
/// original source, the baseline [`rederive`] compiles against to learn a protected non-target's
/// *pre*-edit value (it never re-reads or re-runs `req` in place, for the same "never touch the
/// user's source" reason the edited overlay never does either).
fn build_overlay(
    req: &BuildRequest,
    edit: Option<(&OverrideProposal, &VfsPath)>,
) -> Result<Overlay, VerificationError> {
    let scratch = tempfile::tempdir().map_err(|err| VerificationError::Overlay(err.to_string()))?;
    let scratch_root = camino::Utf8Path::from_path(scratch.path()).ok_or_else(|| {
        VerificationError::Overlay("the overlay directory is not UTF-8".to_owned())
    })?;
    // Leak the tempdir's lifetime into the process: `Builder::run` needs the directory to outlive
    // this function's own await point, and `TempDir`'s `Drop` would otherwise race the spawned
    // `lilypond` process. The verification build is a short-lived, one-shot diagnostic operation
    // (never part of the ordinary cache-backed build loop), so leaking one directory per call is
    // the same trade-off `lilybuild`'s own isolated-working-directory tests already accept.
    let scratch_root =
        VfsPath::new(scratch_root).map_err(|err| VerificationError::Overlay(err.to_string()))?;
    std::mem::forget(scratch);

    // Every file in the compilation unit is copied verbatim except the edit's target, which gets
    // the proposal's edits applied. Each file keeps its place relative to the working directory, so
    // `\include "scr/music.ily"` still resolves in the copy; a file outside it lands at the
    // overlay's root under its own name.
    let mut new_paths = BTreeMap::new();
    let mut target_found = false;
    for (id, original_path) in &req.paths {
        let relative = original_path
            .as_utf8_path()
            .strip_prefix(req.working_dir.as_utf8_path())
            .ok()
            .map(camino::Utf8Path::to_path_buf)
            .or_else(|| original_path.as_utf8_path().file_name().map(Into::into))
            .unwrap_or_else(|| "score.ly".into());
        let dest = scratch_root
            .join(relative.as_str())
            .map_err(|err| VerificationError::Overlay(err.to_string()))?;
        if let Some(parent) = dest.as_std_path().parent() {
            std::fs::create_dir_all(parent)
                .map_err(|err| VerificationError::Overlay(err.to_string()))?;
        }
        let mut contents = std::fs::read_to_string(original_path.as_std_path())
            .map_err(|err| VerificationError::Overlay(err.to_string()))?;
        if let Some((proposal, target)) = edit {
            if original_path == target {
                contents = apply_edits(&contents, proposal);
                target_found = true;
            }
        }
        std::fs::write(dest.as_std_path(), contents)
            .map_err(|err| VerificationError::Overlay(err.to_string()))?;
        new_paths.insert(*id, dest);
    }
    if edit.is_some() && !target_found {
        return Err(VerificationError::TargetNotInRequest);
    }

    let output_dir = scratch_root
        .join("out")
        .map_err(|err| VerificationError::Overlay(err.to_string()))?;

    let mut request = req.clone();
    request.paths = new_paths;
    request.working_dir = scratch_root.clone();
    request.output_dir = output_dir;
    request.timeout = request.timeout.or(Some(Duration::from_secs(120)));

    Ok(Overlay { request })
}

fn apply_edits(original: &str, proposal: &OverrideProposal) -> String {
    let mut offset = 0usize;
    let mut patched = String::new();
    for edit in &proposal.edits {
        let start: usize = edit.range.start().to_usize();
        let end: usize = edit.range.end().to_usize();
        patched.push_str(&original[offset..start.min(original.len())]);
        patched.push_str(&edit.new_text);
        offset = end.min(original.len());
    }
    patched.push_str(&original[offset.min(original.len())..]);
    patched
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use groblens::manifest::{GrobId, ProbeMoment};

    use super::*;
    use crate::override_gen::intent::DesiredValue;
    use crate::trace::{
        BuildId, EvidenceLocation, ObservationPhase, PropertyValue, TraceEvent, TraceEventKind,
    };

    fn grob(ordinal: u32) -> GrobId {
        GrobId {
            grob_type: "NoteHead".to_owned(),
            context_path: vec!["Voice=one".to_owned(), "Staff".to_owned()],
            moment: ProbeMoment::zero(),
            ordinal,
            piece: None,
        }
    }

    fn property_observed(
        grob: &GrobId,
        sequence: u64,
        property: &str,
        value: Option<PropertyValue>,
        phase: ObservationPhase,
    ) -> TraceEvent {
        TraceEvent {
            sequence,
            build_id: BuildId::new("build-1"),
            context_path: grob.context_path.clone(),
            moment: Some(crate::trace::TraceMoment {
                main: grob.moment.main,
                grace: grob.moment.grace,
            }),
            ordinal: Some(grob.ordinal),
            piece: grob.piece,
            kind: TraceEventKind::PropertyObserved {
                grob_type: grob.grob_type.clone(),
                property: property.to_owned(),
                value,
                phase,
            },
            evidence: EvidenceLocation {
                build_id: BuildId::new("build-1"),
                sequence,
            },
        }
    }

    #[test]
    fn desired_matches_observed_agrees_on_every_scalar_shape() {
        assert!(desired_matches_observed(
            &DesiredValue::Bool(true),
            &PropertyValue::Bool(true)
        ));
        assert!(!desired_matches_observed(
            &DesiredValue::Bool(true),
            &PropertyValue::Bool(false)
        ));
        assert!(desired_matches_observed(
            &DesiredValue::Number(1.0),
            &PropertyValue::Number(1.0 + NUMBER_TOLERANCE / 2.0)
        ));
        assert!(!desired_matches_observed(
            &DesiredValue::Number(1.0),
            &PropertyValue::Number(2.0)
        ));
        assert!(desired_matches_observed(
            &DesiredValue::Symbol("red".to_owned()),
            &PropertyValue::Symbol("red".to_owned())
        ));
        assert!(desired_matches_observed(
            &DesiredValue::Str("hello".to_owned()),
            &PropertyValue::Str("hello".to_owned())
        ));
    }

    #[test]
    fn desired_matches_observed_recurses_into_pairs() {
        let desired = DesiredValue::Pair(
            Box::new(DesiredValue::Number(1.0)),
            Box::new(DesiredValue::Number(2.0)),
        );
        let matching = PropertyValue::Pair(
            Box::new(PropertyValue::Number(1.0)),
            Box::new(PropertyValue::Number(2.0)),
        );
        let mismatching = PropertyValue::Pair(
            Box::new(PropertyValue::Number(1.0)),
            Box::new(PropertyValue::Number(3.0)),
        );
        assert!(desired_matches_observed(&desired, &matching));
        assert!(!desired_matches_observed(&desired, &mismatching));
    }

    #[test]
    fn desired_matches_observed_never_matches_an_unrepresentable_observation() {
        // `DesiredValue` has no `Unrepresentable` case at all (there is nothing a caller could
        // even ask for that would mean "whatever shape this crate cannot represent") — every
        // scalar `DesiredValue` therefore refuses to match it, by construction.
        assert!(!desired_matches_observed(
            &DesiredValue::Symbol("red".to_owned()),
            &PropertyValue::Unrepresentable
        ));
    }

    #[test]
    fn observed_event_matches_only_the_exact_grob() {
        let target = grob(0);
        let other_ordinal = grob(1);
        let event = property_observed(
            &target,
            0,
            "color",
            Some(PropertyValue::Symbol("red".to_owned())),
            ObservationPhase::Resolved,
        );
        assert!(observed_event_matches(&event, &target));
        assert!(!observed_event_matches(&event, &other_ordinal));
    }

    /// The Override Generator report: a `\\tweak` on the second note of a staff verified as failed,
    /// because the last observation in that voice — its last note's, uncoloured — was read as the
    /// target's. Notes of one voice share every identity field but their moment.
    #[test]
    fn a_later_note_in_the_same_voice_is_not_the_target() {
        let target = grob(0);
        let later_note = GrobId {
            moment: ProbeMoment {
                main: num_rational::Ratio::new(2, 1),
                grace: num_rational::Ratio::new(0, 1),
            },
            ..grob(0)
        };
        let events = vec![
            property_observed(
                &target,
                0,
                "color",
                Some(PropertyValue::Symbol("red".to_owned())),
                ObservationPhase::Resolved,
            ),
            property_observed(
                &later_note,
                1,
                "color",
                Some(PropertyValue::Unrepresentable),
                ObservationPhase::Resolved,
            ),
        ];
        assert_eq!(
            last_observed_value(&events, &target, "color"),
            Some(&PropertyValue::Symbol("red".to_owned()))
        );
    }

    #[test]
    fn observed_event_matches_rejects_a_different_kind() {
        let target = grob(0);
        let event = TraceEvent {
            sequence: 0,
            build_id: BuildId::new("build-1"),
            context_path: target.context_path.clone(),
            moment: None,
            ordinal: Some(target.ordinal),
            piece: target.piece,
            kind: TraceEventKind::GrobCreated {
                grob_type: target.grob_type.clone(),
            },
            evidence: EvidenceLocation {
                build_id: BuildId::new("build-1"),
                sequence: 0,
            },
        };
        assert!(!observed_event_matches(&event, &target));
    }

    #[test]
    fn last_observed_value_picks_the_most_recent_resolved_observation() {
        let target = grob(0);
        let events = vec![
            property_observed(
                &target,
                0,
                "color",
                Some(PropertyValue::Symbol("blue".to_owned())),
                ObservationPhase::Resolved,
            ),
            // An unresolved intermediate observation is superseded by the final resolved one.
            property_observed(&target, 1, "color", None, ObservationPhase::Unresolved),
            property_observed(
                &target,
                2,
                "color",
                Some(PropertyValue::Symbol("red".to_owned())),
                ObservationPhase::Resolved,
            ),
        ];
        let value = last_observed_value(&events, &target, "color");
        assert_eq!(value, Some(&PropertyValue::Symbol("red".to_owned())));
    }

    #[test]
    fn last_observed_value_ignores_a_different_property_on_the_same_grob() {
        let target = grob(0);
        let events = vec![property_observed(
            &target,
            0,
            "thickness",
            Some(PropertyValue::Number(1.5)),
            ObservationPhase::Resolved,
        )];
        assert_eq!(last_observed_value(&events, &target, "color"), None);
    }

    #[test]
    fn last_observed_value_is_none_when_every_observation_is_unresolved() {
        let target = grob(0);
        let events = vec![property_observed(
            &target,
            0,
            "color",
            None,
            ObservationPhase::Unresolved,
        )];
        assert_eq!(last_observed_value(&events, &target, "color"), None);
    }

    fn evidence_fixture() -> (OverrideProposal, Vec<TraceEvent>, Vec<TraceEvent>) {
        let proposal = OverrideProposal {
            request: super::super::intent::OverrideRequest {
                grob: grob(0),
                property_path: vec!["font-size".into()],
                desired_value: DesiredValue::Number(3.0),
                intent: super::super::intent::EditIntent::SingleObject,
                source_revision: 0,
            },
            form: super::super::select::OverrideForm::Tweak,
            edits: lilycore::text::TextEdits::new(vec![]).unwrap(),
            file: lilycore::id::FileId::from_raw(0),
            diff: String::new(),
            rationale: String::new(),
            protected_non_targets: vec![grob(1), grob(2)],
            verification: VerificationState::NotRun,
        };
        let baseline = (1..=2)
            .map(|n| {
                property_observed(
                    &grob(n),
                    u64::from(n),
                    "font-size",
                    Some(PropertyValue::Number(0.0)),
                    ObservationPhase::Resolved,
                )
            })
            .collect::<Vec<_>>();
        let mut post = vec![property_observed(
            &grob(0),
            0,
            "font-size",
            Some(PropertyValue::Number(3.0)),
            ObservationPhase::Resolved,
        )];
        post.extend(baseline.clone());
        (proposal, post, baseline)
    }

    #[test]
    fn every_missing_required_pair_is_inconclusive() {
        use crate::trace::TraceCompleteness::Complete;
        let (proposal, post, baseline) = evidence_fixture();
        assert_eq!(
            compare_evidence(&proposal, &post, &Complete, Some((&baseline, &Complete))),
            VerificationState::Passed
        );
        for value in [
            None,
            Some(PropertyValue::Unrepresentable),
            Some(PropertyValue::Pair(
                Box::new(PropertyValue::Number(1.0)),
                Box::new(PropertyValue::Unrepresentable),
            )),
            Some(PropertyValue::Number(f64::NAN)),
        ] {
            for before_missing in [false, true] {
                let mut before = baseline.clone();
                let mut after = post.clone();
                let event = if before_missing {
                    &mut before[0]
                } else {
                    &mut after[1]
                };
                if let TraceEventKind::PropertyObserved { value: v, .. } = &mut event.kind {
                    *v = value.clone();
                }
                assert_eq!(
                    compare_evidence(&proposal, &after, &Complete, Some((&before, &Complete))),
                    VerificationState::Inconclusive
                );
            }
        }
        assert_eq!(
            compare_evidence(&proposal, &post, &Complete, None),
            VerificationState::Inconclusive
        );
    }

    #[test]
    fn partial_traces_abstain_but_observed_violations_still_fail() {
        use crate::trace::{PartialReason, TraceCompleteness};
        let complete = TraceCompleteness::Complete;
        let partial = TraceCompleteness::Partial(PartialReason::Truncated);
        let (proposal, mut post, baseline) = evidence_fixture();
        for (before, after) in [(&partial, &complete), (&complete, &partial)] {
            assert_eq!(
                compare_evidence(&proposal, &post, after, Some((&baseline, before))),
                VerificationState::Inconclusive
            );
        }
        post[1] = property_observed(&grob(1), 1, "font-size", None, ObservationPhase::Unresolved);
        post[2] = property_observed(
            &grob(2),
            2,
            "font-size",
            Some(PropertyValue::Number(3.0)),
            ObservationPhase::Resolved,
        );
        // Missing evidence for one object cannot hide a violation witnessed on another.
        assert_eq!(
            compare_evidence(&proposal, &post, &partial, Some((&baseline, &complete))),
            VerificationState::Failed(vec![EvidenceRef::Trace { sequence: 2 }])
        );
    }

    #[test]
    fn unrepresentable_target_is_inconclusive_and_empty_protection_is_target_only() {
        use crate::trace::TraceCompleteness::Complete;
        let (mut proposal, mut post, _) = evidence_fixture();
        proposal.protected_non_targets.clear();
        assert_eq!(
            compare_evidence(&proposal, &post, &Complete, None),
            VerificationState::Passed
        );
        post[0] = property_observed(
            &grob(0),
            0,
            "font-size",
            Some(PropertyValue::Pair(
                Box::new(PropertyValue::Unrepresentable),
                Box::new(PropertyValue::Number(0.0)),
            )),
            ObservationPhase::Resolved,
        );
        assert_eq!(
            compare_evidence(&proposal, &post, &Complete, None),
            VerificationState::Inconclusive
        );
    }

    #[test]
    fn a_later_unresolved_value_cannot_reuse_stale_evidence() {
        let target = grob(0);
        let events = vec![
            property_observed(
                &target,
                0,
                "font-size",
                Some(PropertyValue::Number(0.0)),
                ObservationPhase::Resolved,
            ),
            property_observed(&target, 1, "font-size", None, ObservationPhase::Unresolved),
        ];
        assert_eq!(last_observed_value(&events, &target, "font-size"), None);
    }
}
