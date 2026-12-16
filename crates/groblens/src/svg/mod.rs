// SPDX-License-Identifier: MIT OR Apache-2.0

//! SVG parsing and indexing — [`parse`]'s transform composition, [`index`]'s [`SvgIndex`].

pub mod index;
pub mod parse;
mod slur_bounds;

pub use index::{SvgElement, SvgError, SvgIndex};
pub use parse::{grob_id_from_attrs, parse_moment_attr, parse_transform_attr, Affine2};
pub use slur_bounds::SvgBounds;
