// SPDX-License-Identifier: MIT OR Apache-2.0

//! The grob manifest: [`mod@format`]'s record shapes and [`parse`]'s streaming reader.

pub mod format;
pub mod parse;

pub use format::{
    GrobId, GrobRecord, ManifestHeader, ProbeMoment, PropertyValue, Rational, RawGeometry,
    UNATTACHED_CONTEXT,
};
pub use parse::{ManifestError, ManifestReader};
