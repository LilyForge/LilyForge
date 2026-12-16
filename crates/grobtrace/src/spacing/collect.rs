// SPDX-License-Identifier: MIT OR Apache-2.0

//! Additive trace-collection helpers for paper-column spacing/break facts — **no probe change**.
//! `PaperColumn`/`NonMusicalPaperColumn` are ordinary grobs (verified against
//! `crates/groblens/generated/default-properties-2.26.txt`), already reached by the existing
//! `after-line-breaking` collection point; `line-break-permission`, `line-break-penalty`,
//! `page-break-permission` and `page-break-penalty` are ordinary grob properties on
//! `NonMusicalPaperColumn`, observable through the existing trace mechanism
//! (`crate::trace::TraceFilter::observing`). This module only *configures* that existing mechanism;
//! it adds no new Scheme, no new manifest field, and cannot affect the byte-identical-layout gate.
//!
//! # What this cannot give you
//!
//! Spring/rod ideal-distance internals and page-breaking's global candidate-cost components are
//! not grob properties and have no existing observation point — `super::horizontal` and
//! `super::breaking` report those as
//! [`crate::analysis::AnalysisCompleteness::Unsupported`], never invented. See
//! `docs/GROBTRACE.md`'s spacing/break hook matrix for the full accounting.

use crate::trace::TraceFilter;

/// The grob types this module's collection helpers observe.
pub const PAPER_COLUMN_TYPES: [&str; 2] = ["PaperColumn", "NonMusicalPaperColumn"];

/// The break-permission/penalty properties `NonMusicalPaperColumn` actually carries
/// (`docs/GLOSSARY.md`'s `non-musical column` entry).
pub const BREAK_PROPERTIES: [&str; 4] = [
    "line-break-permission",
    "line-break-penalty",
    "page-break-permission",
    "page-break-penalty",
];

/// A [`TraceFilter`] scoped to paper-column break-permission/penalty observation — the collection
/// [`super::breaking::break_analysis`] consumes. Composable with an existing filter via
/// `TraceFilter`'s own builder methods when a caller also wants other grob types traced in the
/// same build.
#[must_use]
pub fn break_property_filter() -> TraceFilter {
    TraceFilter::everything()
        .with_grob_types(PAPER_COLUMN_TYPES)
        .observing("NonMusicalPaperColumn", BREAK_PROPERTIES)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn the_break_property_filter_names_exactly_the_documented_grob_types_and_properties() {
        let filter = break_property_filter();
        let types = filter.grob_types.expect("grob types set");
        for expected in PAPER_COLUMN_TYPES {
            assert!(types.iter().any(|t| t == expected), "{expected} missing");
        }
        let observed = filter.properties.get("NonMusicalPaperColumn").unwrap();
        for property in BREAK_PROPERTIES {
            assert!(observed.iter().any(|p| p == property), "{property} missing");
        }
    }
}
