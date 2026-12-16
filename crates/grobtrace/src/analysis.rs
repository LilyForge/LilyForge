// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`AnalysisInput`] and [`AnalysisCompleteness`] — the shared input and completeness shape every
//! analysis in [`crate::collision`], [`crate::spacing`], [`crate::explain`] and [`crate::diff`] is
//! built from.
//!
//! # Why a new completeness enum, not a reuse of [`crate::trace::TraceCompleteness`]
//!
//! [`crate::trace::TraceCompleteness`] states whether *one trace stream* was fully collected.
//! [`AnalysisCompleteness`] states whether *one analysis result* — which may also depend on the
//! manifest, the spatial index, or a skyline that a given probe generation does not yet supply —
//! is trustworthy as a whole. The two are related (a `Partial`/`Unavailable` trace commonly causes
//! a `Partial`/`Unavailable` analysis) but are not the same value: an analysis can be `Partial` for
//! reasons a trace stream has no vocabulary for at all, such as a grob whose absolute position
//! could not be resolved. Both enums share their shape on purpose — `Complete`, `Partial`,
//! `Unsupported`, `Unavailable` — so a caller who already understands one immediately understands
//! the other.

use groblens::manifest::{GrobId, GrobRecord, ManifestHeader};
use groblens::model::GrobTree;
use groblens::sourcemap::GrobSourceMap;
use groblens::svg::SvgIndex;

use crate::provenance::CorrelationIndex;
use crate::trace::{TraceEvent, TraceHeader};

/// One named gap in the evidence an analysis would otherwise need.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingEvidence {
    /// A stable, machine-matchable name for the missing capability or datum — e.g.
    /// `"grob-extent"`, `"spring-rod"`, `"break-candidate-cost"`. Never a free-form sentence: a
    /// caller filtering or counting gaps needs to match on this, not parse prose.
    pub capability: String,
    /// A human-readable reason, for display alongside `capability`.
    pub reason: String,
}

impl MissingEvidence {
    /// Construct a named gap.
    #[must_use]
    pub fn new(capability: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            capability: capability.into(),
            reason: reason.into(),
        }
    }
}

/// Whether an analysis result covers everything it was asked to, and if not, exactly what is
/// missing — never inferred optimistically. See the module documentation for why this is not
/// [`crate::trace::TraceCompleteness`] reused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnalysisCompleteness {
    /// Every fact the analysis needed was available.
    Complete,
    /// The analysis produced a result, but one or more named gaps limit what it can honestly
    /// claim. Never empty — an empty `Partial` is a bug, since it carries no information a `Complete`
    /// result does not already carry; construction helpers on this module enforce that.
    Partial(Vec<MissingEvidence>),
    /// The requested capability cannot be provided by this probe/toolchain generation at all
    /// (e.g. spring/rod internals, page-breaking candidate costs, `CallbackEntered`/
    /// `CallbackReturned`). Named explicitly so a caller never mistakes "cannot be observed" for
    /// "observed as absent".
    Unsupported(String),
    /// No analysis could be produced at all — the artifact was missing, unreadable, or the inputs
    /// did not pass [`AnalysisInput::check_consistency`].
    Unavailable(String),
}

impl AnalysisCompleteness {
    /// Build a [`AnalysisCompleteness::Partial`] from one or more gaps; panics-free even when
    /// `gaps` is empty by degrading to [`AnalysisCompleteness::Complete`] — an analysis with no
    /// actual gap is complete, not partially-complete-for-no-reason.
    #[must_use]
    pub fn partial_or_complete(gaps: Vec<MissingEvidence>) -> Self {
        if gaps.is_empty() {
            Self::Complete
        } else {
            Self::Partial(gaps)
        }
    }

    /// Whether every fact was available — the only state in which a caller may treat a result as
    /// exhaustive over its declared scope.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        matches!(self, Self::Complete)
    }

    /// Merge two completeness values into the honest worst case: `Unavailable` dominates
    /// `Unsupported`, which dominates `Partial`, which dominates `Complete`. Gaps from two
    /// `Partial` values are concatenated rather than one replacing the other.
    #[must_use]
    pub fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::Unavailable(a), _) | (_, Self::Unavailable(a)) => Self::Unavailable(a),
            (Self::Unsupported(a), _) | (_, Self::Unsupported(a)) => Self::Unsupported(a),
            (Self::Partial(mut a), Self::Partial(b)) => {
                a.extend(b);
                Self::Partial(a)
            }
            (Self::Partial(a), Self::Complete) | (Self::Complete, Self::Partial(a)) => {
                Self::Partial(a)
            }
            (Self::Complete, Self::Complete) => Self::Complete,
        }
    }
}

/// Why two artifacts cannot be correlated into one [`AnalysisInput`] or compared by
/// [`crate::diff::diff`].
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ConsistencyError {
    /// The manifest and trace stream (when both are present) name different builds.
    #[error("manifest build {manifest_build:?} does not match trace build {trace_build:?}")]
    BuildIdMismatch {
        /// The manifest's own identity, when it has one to compare (manifests do not currently
        /// carry a `BuildId`, so this is the toolchain/version fingerprint used instead).
        manifest_build: String,
        /// The trace stream's `BuildId`.
        trace_build: String,
    },
    /// The manifest and trace stream disagree on which LilyPond version produced them.
    #[error(
        "manifest LilyPond version {manifest:?} does not match trace LilyPond version {trace:?}"
    )]
    ToolchainMismatch {
        /// The manifest header's `lilypond_version`.
        manifest: String,
        /// The trace header's `lilypond_version`.
        trace: String,
    },
}

/// Everything one analysis over one build needs, borrowed for the call's duration. Every field but
/// `manifest_header` is optional: an analysis that does not need a trace, an SVG index or a
/// correlation index still receives an `AnalysisInput`, simply with those fields `None`, and
/// reports the resulting gap through [`AnalysisCompleteness`] rather than refusing to run.
#[derive(Debug)]
pub struct AnalysisInput<'a> {
    /// The manifest header this build produced — the one field every analysis needs, since every
    /// coordinate conversion is staff-size-aware and every consistency check starts here.
    pub manifest_header: &'a ManifestHeader,
    /// Every grob record the manifest reader could parse.
    pub records: &'a [GrobRecord],
    /// The tree built from `records` — callers typically build this once
    /// (`GrobTree::from_manifest`) and share it across every analysis in one CLI invocation.
    pub tree: &'a GrobTree,
    /// The correlated SVG index, when the caller has one — real absolute positions and
    /// `textedit:` anchors live here, not in `tree` (see `groblens::model::tree`'s own module
    /// documentation on why `GrobTree::absolute_position` is currently degenerate).
    pub svg: Option<&'a SvgIndex>,
    /// The bidirectional source map, when available — grob-to-span lookups for evidence and
    /// explanation.
    pub source_map: Option<&'a GrobSourceMap>,
    /// The trace stream's header, when a trace was collected for this build.
    pub trace_header: Option<&'a TraceHeader>,
    /// Every trace event, already parsed, when a trace was collected.
    pub trace_events: &'a [TraceEvent],
    /// The runtime/static correlation index, when the caller built one (needed by
    /// [`crate::explain`] rules that cite provenance).
    pub correlation: Option<&'a CorrelationIndex<'a>>,
}

impl AnalysisInput<'_> {
    /// Check that every artifact present belongs to the same build/toolchain closure: mixed-build
    /// evidence is rejected rather than correlated by path alone.
    ///
    /// # Errors
    ///
    /// [`ConsistencyError`] naming the exact mismatch. A caller with no trace present gets `Ok(())`
    /// unconditionally — there is nothing to mismatch against.
    pub fn check_consistency(&self) -> Result<(), ConsistencyError> {
        let Some(trace) = self.trace_header else {
            return Ok(());
        };
        if self.manifest_header.lilypond_version != trace.lilypond_version {
            return Err(ConsistencyError::ToolchainMismatch {
                manifest: self.manifest_header.lilypond_version.clone(),
                trace: trace.lilypond_version.clone(),
            });
        }
        Ok(())
    }

    /// Every grob on `page`, per `groblens::model::GrobNode::page` — the per-page scoping every
    /// collision broad phase and per-system spacing and breaking analysis needs.
    pub fn grobs_on_page(&self, page: u32) -> impl Iterator<Item = &GrobId> + '_ {
        self.tree
            .nodes()
            .filter(move |node| node.page == page)
            .map(|node| &node.id)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn partial_or_complete_degrades_to_complete_for_no_gaps() {
        assert_eq!(
            AnalysisCompleteness::partial_or_complete(Vec::new()),
            AnalysisCompleteness::Complete
        );
    }

    #[test]
    fn partial_or_complete_carries_the_gaps_it_was_given() {
        let gaps = vec![MissingEvidence::new("grob-extent", "always zero today")];
        assert_eq!(
            AnalysisCompleteness::partial_or_complete(gaps.clone()),
            AnalysisCompleteness::Partial(gaps)
        );
    }

    #[test]
    fn merge_takes_the_honest_worst_case() {
        let complete = AnalysisCompleteness::Complete;
        let partial = AnalysisCompleteness::Partial(vec![MissingEvidence::new("a", "b")]);
        let unsupported = AnalysisCompleteness::Unsupported("x".to_owned());
        let unavailable = AnalysisCompleteness::Unavailable("y".to_owned());

        assert_eq!(complete.clone().merge(complete.clone()), complete);
        assert!(matches!(
            complete.clone().merge(partial.clone()),
            AnalysisCompleteness::Partial(_)
        ));
        assert!(matches!(
            partial.clone().merge(unsupported.clone()),
            AnalysisCompleteness::Unsupported(_)
        ));
        assert!(matches!(
            unsupported.merge(unavailable.clone()),
            AnalysisCompleteness::Unavailable(_)
        ));
    }

    #[test]
    fn merge_concatenates_gaps_from_two_partial_results() {
        let a = AnalysisCompleteness::Partial(vec![MissingEvidence::new("a", "a")]);
        let b = AnalysisCompleteness::Partial(vec![MissingEvidence::new("b", "b")]);
        let AnalysisCompleteness::Partial(gaps) = a.merge(b) else {
            panic!("expected Partial");
        };
        assert_eq!(gaps.len(), 2);
    }
}
