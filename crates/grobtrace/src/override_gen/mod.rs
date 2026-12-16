// SPDX-License-Identifier: MIT OR Apache-2.0

//! The Override Generator: [`intent::OverrideRequest`], minimal-form [`select`], lossless
//! [`edit`] generation, and [`verify::verify`] by recompiling.

pub mod edit;
pub mod intent;
pub mod select;
pub mod verify;

pub use edit::{propose, InsertionAnchor, OverrideError, OverrideProposal, ProposalInput};
pub use intent::{DesiredValue, EditIntent, MomentRange, OverrideRequest};
pub use select::{OverrideForm, SelectError};
pub use verify::{verify, VerificationError, VerificationState};
