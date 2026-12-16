// SPDX-License-Identifier: MIT OR Apache-2.0

//! Property provenance: joining runtime [`crate::trace::TraceEvent`]s with `lilyparse`'s static
//! semantic model into an ordered, evidence-bearing [`chain::ProvenanceChain`].

pub mod chain;
pub mod correlate;
pub mod explain;

pub use chain::{
    provenance, ContributionDisposition, EvidenceRef, ProvenanceChain, ProvenanceContribution,
    ProvenanceError, ProvenanceInput,
};
pub use correlate::{
    Candidate, ContextCompatibility, CorrelationIndex, MomentAdapterError, SourceSite, StackFate,
    TraceMomentAdapter,
};
