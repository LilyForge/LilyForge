// SPDX-License-Identifier: MIT OR Apache-2.0

//! The renderer-independent overlay model — declarative, styling-free primitives, semantic layers,
//! and viewport culling sharing `crate::query::SpatialIndex`.

mod primitive;
mod scene;

pub use primitive::{Axis, Layer, OverlayPrimitive};
pub use scene::{build_primitives, OverlayScene};
