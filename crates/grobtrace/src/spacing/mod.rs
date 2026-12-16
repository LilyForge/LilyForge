// SPDX-License-Identifier: MIT OR Apache-2.0

//! Spacing and breaking analysis over paper columns. [`collect`] configures the *existing* trace
//! mechanism (no probe change) to observe break permissions/penalties; [`horizontal`] analyses
//! column-to-column distance; [`breaking`] analyses line/page break candidacy and (for lines)
//! selection.

pub mod breaking;
pub mod collect;
pub mod horizontal;

pub use breaking::{break_analysis, BreakAnalysis, BreakCandidate, BreakScope};
pub use collect::break_property_filter;
pub use horizontal::{
    horizontal_spacing, ColumnKind, ColumnSpacing, SpacingAnalysis, SpacingClassification,
};

/// Why an analysis in this module could not run at all — shared by [`horizontal_spacing`] and
/// [`break_analysis`], since both refuse on the same [`crate::analysis::AnalysisInput`] consistency check.
#[derive(Debug, thiserror::Error)]
pub enum SpacingError {
    /// [`crate::analysis::AnalysisInput::check_consistency`] rejected the input.
    #[error("inconsistent analysis input: {0}")]
    Inconsistent(#[from] crate::analysis::ConsistencyError),
}
