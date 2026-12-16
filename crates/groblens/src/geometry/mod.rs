// SPDX-License-Identifier: MIT OR Apache-2.0

//! The coordinate-space engine — [`StaffSize`] and its measured conversion chain, [`Extent`], and
//! [`Skyline`]/[`SkylinePair`]. The measurements this module is built against are recorded in
//! `docs/GROBLENS-PROBE.md` §9.

mod extent;
mod skyline;
mod space;

pub use extent::Extent;
pub use skyline::{Skyline, SkylinePair};
pub use space::{to_screen_pixels, Point, StaffSize, StaffSpace, SvgUnit};
