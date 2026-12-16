// SPDX-License-Identifier: MIT OR Apache-2.0

//! Exact-rational musical time: pitch resolution, durations, moments, and whole-unit spanner
//! pairing.
//!
//! # Never floating point
//!
//! `docs/GLOSSARY.md`'s own rule for [moment](../../../docs/GLOSSARY.md#moment): musical time is
//! exact rationals throughout. [`Rational`] is `num_rational::Ratio<i64>`, never `f32`/`f64` —
//! `i64` rather than a bignum because every rational this crate ever constructs is built from
//! LilyPond duration logs (`-10..=10` in practice), dot counts (small `u8`s) and multiplier
//! fractions a user typed by hand; there is no operation in this module that grows a denominator
//! without bound the way, say, continued-fraction arithmetic would.
//!
//! # The static half only
//!
//! Everything here is computed by walking the AST, never by executing Scheme (ADR-0002). A
//! duration's `length()` and a moment's arithmetic are exact per LilyPond's own documented
//! formulas, verified against a real installation's `ly:duration->number`/`ly:moment-main`/
//! `ly:moment-grace` (this module's test suite, gated by `require_lilypond`) — but a callback-
//! computed grob property, or anything that depends on running a music function, is out of reach
//! here by construction and is `groblens`/`grobtrace`'s job.
//!
//! # Example
//!
//! ```
//! use lilyparse::music::{Duration, Moment, Rational};
//!
//! // A dotted eighth note (`8.`) starting at the beginning of a piece.
//! let dotted_eighth = Duration::new(3).with_dots(1);
//! assert_eq!(dotted_eighth.length(), Rational::new(3, 16));
//!
//! let start = Moment::zero();
//! let after = start.advance_main(dotted_eighth.length());
//! assert_eq!(after.main, Rational::new(3, 16));
//! assert_eq!(after.grace, Rational::from_integer(0));
//! ```

pub mod analysis;
pub mod duration;
pub mod moment;
pub mod pitch;
pub mod relative;
pub mod spanner;
pub mod transpose;

/// The exact-rational type every musical-time quantity in this crate is built from.
///
/// `i64` numerator and denominator: see this module's own documentation for why a bignum is not
/// needed here.
pub type Rational = num_rational::Ratio<i64>;

pub use duration::Duration;
pub use moment::Moment;
pub use pitch::{resolve_pitch, LanguageTimeline, Pitch, DEFAULT_LANGUAGE};
pub use relative::{nearest_octave, octave_marks_for_relative, resolve_relative_pitch};
pub use spanner::{SpannerMatch, SpannerPairing, TieMatch};
