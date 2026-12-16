// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`GrobId`], [`ProbeMoment`] and the record shapes the probe writes, one per manifest line.
//!
//! # `GrobId`, resolved
//!
//! `docs/ARCHITECTURE.md` §6.3 leaves grob identity as an open design question with six named
//! constraints. This module implements the resolution recorded in `docs/GROBLENS-PROBE.md` §2:
//! identity is derived from data intrinsic to the music being engraved — grob type, the musical
//! context that created it, its musical moment, an ordinal disambiguating siblings at the same
//! moment, and which broken piece it is — never from a byte offset or a bare traversal-order
//! counter.
//!
//! # `moment` is **not** `measurePosition`
//!
//! The obvious source for [`ProbeMoment`] is `ly:context-property context 'measurePosition`, and it
//! is wrong. Measured directly (`docs/GROBLENS-PROBE.md`): `measurePosition` resets to zero at
//! every bar line, so beat one of bar one and beat one of bar five carry the *identical* value —
//! two musically distinct notes would collide under this source. The probe instead reads each
//! grob's `'when` property, recovered by walking the X-axis parent chain to the nearest ancestor
//! that carries one (a `PaperColumn`) — a value that never resets and increases monotonically
//! across the whole timeline. [`Rational`] and [`ProbeMoment`] keep exactly
//! `lilyparse::music::Moment`'s field shape and comparison semantics (main part compared first, per
//! that module's own empirical finding) without depending on `lilyparse` — `groblens`'s charter
//! permits only `lilycore`, `lilytool`, `lilybuild`.
//!
//! # The context-path fallback, also empirical
//!
//! Not every grob is reachable from the context-stamping engraver described in
//! `docs/GROBLENS-PROBE.md`: prefatory and structural grobs (`StaffSymbol`, `Clef`, `TimeSignature`,
//! and a final `BarLine` closing the piece) are measured to bypass the normal announce-to-ancestor
//! broadcast the probe relies on. Per §6.3 constraint 6 ("degrading honestly"), such a grob is
//! never assigned a fabricated context — its [`GrobId::context_path`] is exactly
//! [`UNATTACHED_CONTEXT`], and disambiguation among siblings falls entirely to `ordinal`.

use std::fmt;

/// The exact-rational type [`ProbeMoment`] is built from — deliberately the same shape as
/// `lilyparse::music::Rational`, independently declared rather than imported. See the module
/// documentation for why a shared dependency is not an option here.
pub type Rational = num_rational::Ratio<i64>;

/// An exact rational point in musical time, with its grace-note offset.
///
/// Mirrors `lilyparse::music::Moment` field-for-field and derives `Ord` the same way, for the same
/// reason: comparing `main` first, in full, before `grace` is ever consulted is exactly what a
/// derived `Ord` on a struct with `main` declared first gives for free, and is the ordering
/// `lilyparse`'s own probe of `ly:moment<?` already established empirically. This type exists
/// separately, per `docs/ARCHITECTURE.md` §3.8's charter: `groblens` may not depend on `lilyparse`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct ProbeMoment {
    /// Real musical time elapsed since the start of the timeline, read from a grob's `'when`
    /// property (or its nearest X-axis ancestor's), never from `measurePosition`. See the module
    /// documentation.
    pub main: Rational,
    /// The grace-note offset: non-positive in every real, in-context measurement, zero outside a
    /// grace sequence — matching `lilyparse::music::Moment`'s own finding for the same quantity.
    pub grace: Rational,
}

impl ProbeMoment {
    /// The moment at the very start of the timeline: `main = 0`, `grace = 0`.
    #[must_use]
    pub fn zero() -> Self {
        Self {
            main: Rational::from_integer(0),
            grace: Rational::from_integer(0),
        }
    }
}

impl fmt::Display for ProbeMoment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}/{};{}/{}",
            self.main.numer(),
            self.main.denom(),
            self.grace.numer(),
            self.grace.denom()
        )
    }
}

/// The sole element of [`GrobId::context_path`] for a grob the probe could not attach to a
/// context — see the module documentation's *context-path fallback* section. Chosen to be
/// unmistakably not a real LilyPond context name (which never contains parentheses), so a consumer
/// scanning manifests for this value cannot confuse it with a real one.
pub const UNATTACHED_CONTEXT: &str = "(unattached)";

/// The identity assigned to one grob by the probe.
///
/// See the module documentation for how each field is populated and why. Two `GrobId`s are equal
/// exactly when every field matches; a consumer wanting "every piece of this spanner" asks for
/// every `GrobId` sharing every field but `piece`, per §6.3 constraint 3.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GrobId {
    /// The grob's type name, exactly as LilyPond spells it (`"NoteHead"`, `"Slur"`, ...).
    pub grob_type: String,
    /// The musical context that created this grob, root-to-leaf order flattened as
    /// `"Name"` (unnamed) or `"Name=id"` (named, LilyPond's own `\new Voice = "id"` convention and
    /// its own `#<Context Voice=id>` display form) per segment — `["Voice=one", "Staff", "Score.0"]`
    /// for a note in a staff's only voice, inside the first `\score` block. [`UNATTACHED_CONTEXT`]
    /// alone when the probe could not determine one.
    pub context_path: Vec<String>,
    /// The grob's musical moment. See the module documentation for why this is not
    /// `measurePosition`.
    pub moment: ProbeMoment,
    /// Disambiguates grobs that would otherwise share every other field — the second notehead of
    /// a chord, or a second prefatory grob of the same type and (absent) context at the same
    /// degenerate moment. Assigned in the probe's own traversal order, which is deterministic for
    /// a fixed score structure and only changes when that structure genuinely changes.
    pub ordinal: u32,
    /// Which broken fragment of a spanner this is, `0`-based in left-to-right system order;
    /// `None` for a grob that was never broken (including every non-spanner). Computed from
    /// `ly:grob-original` and `ly:spanner-broken-into`, per `docs/GROBLENS-PROBE.md`'s measured
    /// broken-spanner behaviour: the callback fires once per piece, and each piece's position in
    /// its original's broken-into list is this field.
    pub piece: Option<u32>,
}

impl GrobId {
    /// Whether `self` and `other` are pieces (or the sole occurrence) of the same logical grob —
    /// every field but `piece` agrees. The §6.3 constraint-3 query: "every `GrobId` sharing every
    /// field but `piece`."
    #[must_use]
    pub fn same_logical_grob(&self, other: &Self) -> bool {
        self.grob_type == other.grob_type
            && self.context_path == other.context_path
            && self.moment == other.moment
            && self.ordinal == other.ordinal
    }

    /// The context path, joined for display and for the `data-grob-ctx` SVG attribute: segments
    /// separated by `/`. The inverse of the probe's own Scheme-side join, verified by this module's
    /// round-trip test.
    #[must_use]
    pub fn context_path_joined(&self) -> String {
        self.context_path.join("/")
    }
}

/// The first line of a manifest: format and provenance, never a grob record.
///
/// Mirrors `lilyproject::manifest::ManifestValue`'s own `manifest_version` precedent: a future
/// probe must be able to extend the record shape without breaking every existing reader, and a
/// header naming the format version is what makes that possible.
#[derive(Debug, Clone, PartialEq)]
pub struct ManifestHeader {
    /// The manifest record format's own version, independent of `probe_version` and
    /// `lilypond_version`. [`crate::manifest::parse::ManifestReader`] refuses nothing based on this
    /// value alone — an unrecognised version is read best-effort, skipping fields it does not
    /// recognise: the format is forward-compatible.
    pub format_version: u32,
    /// The LilyPond version that produced this manifest, `major.minor.patch` as reported by
    /// `lilypond --version`.
    pub lilypond_version: String,
    /// The probe's own version — see `crates/groblens/probe/PROVENANCE.md`.
    pub probe_version: String,
    /// When the build that produced this manifest ran, RFC 3339.
    pub generated_at: String,
    /// One staff space, in TeX points (1/72.27 inch), for the build that produced this manifest —
    /// see `crate::geometry::space` for the measured staff-space→point→SVG-unit chain this crate's
    /// `geometry` module implements against exactly this value.
    ///
    /// `None` for a manifest written by a probe-version-1 build, from before this field existed —
    /// never fabricated as the common-case 5pt default, since a manifest from a build that set a
    /// non-default global staff size would then silently misreport every coordinate.
    /// [`crate::geometry::StaffSize::from_header_value`] is the one place this honestly degrades,
    /// with a logged warning, to the documented default.
    ///
    /// Captured lazily, on the *first* grob probed — never at probe file load time, when a
    /// `\paper { #(set-global-staff-size N) }` block in the score being built has not yet taken
    /// effect. See `docs/GROBLENS-PROBE.md` §9 for the measurement that found the eager form wrong.
    pub staff_space_points: Option<f64>,
}

/// One grob's raw geometry, in staff-space units, exactly as the probe read it from the grob at
/// `after-line-breaking`.
///
/// Deliberately unstructured relative to a page or system — [`crate::model`] gives these numbers
/// meaning; the manifest only collects them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RawGeometry {
    /// `Some((negative, positive))` when this grob's raw `X-extent` slot already held a plain,
    /// resolved value at `after-line-breaking`; `None` when it was still a procedure or an
    /// unpure/pure container (`docs/GLOSSARY.md`'s `unpure/pure containers` entry) — genuinely
    /// unresolved at this hook, not forced to find out, and therefore honestly absent rather than
    /// guessed. Read via `ly:grob-property-data`, the same non-forcing accessor
    /// [`crate::manifest`]'s trace-adjacent property observation already uses — **plainly** reading
    /// via `ly:grob-property` was measured, directly, to force evaluation and perturb real
    /// PostScript output (the finding [`RawGeometry::x_offset`] shares); the non-forcing read was
    /// measured, separately and directly, to be byte-identical across the full fixture corpus. See
    /// `docs/GROBLENS-PROBE.md` §4.1 for both measurements. Resolved in practice for common types
    /// (`NoteHead`, `LyricText`, `Stem`'s own `X-extent`); unresolved for others (`Stem`'s
    /// `Y-extent`, `LyricHyphen`) — a real, per-grob split, not a blanket placeholder.
    pub x_extent: Option<(f64, f64)>,
    /// The same finding, same mechanism, Y axis.
    pub y_extent: Option<(f64, f64)>,
    /// Always `0.0` as written by the probe — a different finding from [`RawGeometry::x_extent`]'s,
    /// and not yet revisited. **A collection point dropped because reading it perturbed layout,
    /// measured directly**: calling `ly:grob-relative-coordinate` at `after-line-breaking` time —
    /// on either axis — perturbed real PostScript output on LilyPond 2.24.4 (a vertical shift in
    /// lyric baselines) while leaving 2.26.0 byte-identical. Rather than ship a probe that is safe
    /// on one supported version and not the other, this collection point was dropped entirely; see
    /// `docs/GROBLENS-PROBE.md` §4.2. Unlike extent, a non-forcing `ly:grob-property-data` read of
    /// the raw `X-offset`/`Y-offset` slot was later measured to be safe too — but is left unwired:
    /// offset is a plain `f64` on the wire, not `Option<f64>`, so carrying a genuine "unresolved"
    /// state needs a manifest field-type change that has not been made, and the raw slot was
    /// observed unresolved (a procedure or unpure/pure container) far more often than extent's own
    /// slot in the same corpus. `docs/GROBLENS-PROBE.md` §4.2 records the measurement as the
    /// concrete next step.
    pub x_offset: f64,
    /// The same finding, same value, Y axis.
    pub y_offset: f64,
}

/// One property value the probe observed, tagged by shape.
///
/// The tag is written explicitly on the wire (`docs/GROBLENS-PROBE.md`'s manifest grammar) so that
/// [`crate::manifest::parse::ManifestReader`] can skip a tag it does not recognise — a future probe
/// version's new value shape — without discarding the rest of the record.
#[derive(Debug, Clone, PartialEq)]
pub enum PropertyValue {
    /// A real number, written by Guile's own `write` and read back as `f64`.
    Number(f64),
    /// A bare Scheme symbol, e.g. `black`, `#t`'s sibling values like direction symbols.
    Symbol(String),
    /// `#t`/`#f`.
    Bool(bool),
    /// A Scheme string, already unescaped.
    Str(String),
    /// A Scheme pair whose car and cdr are themselves tagged values — the shape a color triple or
    /// an extent-as-property takes.
    Pair(Box<PropertyValue>, Box<PropertyValue>),
    /// A property whose default is a Scheme procedure, recorded **by name only** — never
    /// executable data. `docs/GROBLENS-PROBE.md`'s callback-naming convention: the procedure's own
    /// name, or `"anonymous"` when Guile reports none.
    Callback(String),
    /// A value the probe could not serialise plainly — a compound object with no useful textual
    /// form. Distinct from a property that was never set (which is simply absent from
    /// [`GrobRecord::properties`]): this is a real, observed value the probe is honestly unable to
    /// show. See the module documentation on `PropertyValue::Unrepresentable` in
    /// `docs/ARCHITECTURE.md` *Data models*.
    Unrepresentable,
}

/// One grob, exactly as the probe observed it at `after-line-breaking`.
#[derive(Debug, Clone, PartialEq)]
pub struct GrobRecord {
    /// This grob's identity.
    pub id: GrobId,
    /// Every interface this grob implements, from `(ly:grob-property grob 'meta)`'s `interfaces`
    /// entry.
    pub interfaces: Vec<String>,
    /// What caused this grob to exist, best-effort: the name of the causing music event
    /// (`NoteEvent`, `SlurEvent` — read from the `Stream_event`'s `music-cause`, with its event
    /// *class* as a lower-cased fallback for an event LilyPond synthesised without one), or the
    /// type name of the causing grob when `(ly:grob-property grob 'cause)` names a `Grob` rather
    /// than an event (a `Stem`'s cause is its `NoteHead`). `None` for a grob LilyPond synthesised
    /// without a direct cause (an automatic bar line, a default-inserted clef).
    ///
    /// **Not "which context"**, despite the field's name — [`GrobId::context_path`] is the
    /// authoritative answer to that, and this field is deliberately secondary to it.
    /// `docs/GROBLENS-PROBE.md` §5 has the reasoning, and §5.1/§5.2 the two probe-side defects
    /// that once left this `None` for every event-caused grob and, for a handful of others, set it
    /// to the literal string `"#f"`.
    pub cause_context: Option<String>,
    /// Always `0` as written by the probe. **Not the grob's real page number** — measured directly
    /// (`docs/GROBLENS-PROBE.md`): LilyPond's page-breaking pass runs *after* every grob's
    /// `after-line-breaking` has already fired for the whole book, so no probe callback can ever
    /// know its eventual page. [`crate::svg::SvgIndex::by_page`], built from the real per-page SVG
    /// files (`lilybuild`'s one-SVG-per-page artefact naming), is the authoritative source of page
    /// assignment — this field is kept (rather than dropped from the wire format) only so a future
    /// probe version has somewhere to put a real value if a page-breaking-aware collection point is
    /// ever found.
    pub page: u32,
    /// A **global** system ordinal — the order in which the probe first saw this grob's
    /// `ly:grob-system` object, across the whole book, **not** an index within a page. `None` for
    /// a grob `ly:grob-system` reports none for (title text, page furniture, anything outside a
    /// music system). Like `page`, page-relative system grouping is [`crate::svg::SvgIndex`]'s job
    /// once real page boundaries are known from the SVG files themselves.
    pub system: Option<u32>,
    /// Raw geometry; structured further by [`crate::model`].
    pub geometry: RawGeometry,
    /// Always empty as written by the probe. **A third, and the largest, collection point dropped
    /// because reading it perturbed layout, measured directly**: the probe originally iterated
    /// every name in `all-user-grob-properties` and read each one back, exactly as this field's
    /// shape implies — and that blind iteration perturbed real PostScript output on both supported
    /// versions, persisting even with `X-extent`, `Y-extent` and both offsets already excluded. A
    /// great many grob properties are unpure/pure-container-backed (`docs/GLOSSARY.md`'s own entry)
    /// or otherwise callback-driven, and bisecting the full vocabulary one name at a time to find
    /// every safe one was judged not worth the risk of missing one. Per ADR-0006 — "a smaller
    /// honest dataset is acceptable; a complete corrupted one is not" — the snapshot is empty in
    /// this generation of the probe. `PropertyValue` and this field's shape are kept, unremoved,
    /// because a future non-forcing read or a tier-2 two-pass build (`docs/GROBLENS-PROBE.md`) can
    /// populate them without changing this type. `GrobId`, `interfaces` and `cause_context` are
    /// unaffected.
    pub properties: Vec<(String, PropertyValue)>,
    /// This grob's own opaque, per-build object tag — never a [`GrobId`] field, never stable
    /// across a rebuild, and meaningful only as the target of another record's
    /// [`GrobRecord::x_parent_obj_id`]/[`GrobRecord::y_parent_obj_id`] within the *same* manifest.
    /// See `docs/GROBLENS-PROBE.md` §9 for why this exists instead of a full parent [`GrobId`]
    /// captured directly on the wire: computing one from the parent's own type/context/moment/piece
    /// at every child's probe call measured over 35x slower on a large fixture (an uncached,
    /// per-reference recursive moment-walk), while this cheap `eq?`-keyed tag adds negligible
    /// overhead beyond the probe's own already-accepted baseline cost.
    pub obj_id: u64,
    /// The [`GrobRecord::obj_id`] of this grob's X-parent (`docs/GLOSSARY.md`'s `reference point`
    /// entry) within this manifest, when it has one and that parent was itself probed. `None`
    /// either for a grob with no X-parent, or for one whose parent's grob type was never
    /// instrumented (`NEVER_INSTRUMENT`, `docs/GROBLENS-PROBE.md` §4.4) and so produced no record
    /// to resolve against — [`crate::model::GrobTree::from_manifest`] is what turns a `Some` here
    /// into a real [`GrobId`], and degrades a resolution miss to `None` rather than a guess.
    pub x_parent_obj_id: Option<u64>,
    /// The same, for the Y-parent.
    pub y_parent_obj_id: Option<u64>,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn ord_compares_the_main_part_before_the_grace_part() {
        let earlier = ProbeMoment {
            main: Rational::new(1, 8),
            grace: Rational::from_integer(0),
        };
        let later_by_main_but_earlier_by_naive_total = ProbeMoment {
            main: Rational::new(1, 4),
            grace: Rational::new(-1, 2),
        };
        assert!(earlier < later_by_main_but_earlier_by_naive_total);
    }

    #[test]
    fn same_logical_grob_ignores_only_piece() {
        let base = GrobId {
            grob_type: "Slur".to_owned(),
            context_path: vec!["Voice=one".to_owned(), "Staff".to_owned()],
            moment: ProbeMoment::zero(),
            ordinal: 0,
            piece: Some(0),
        };
        let other_piece = GrobId {
            piece: Some(1),
            ..base.clone()
        };
        let different_moment = GrobId {
            moment: ProbeMoment {
                main: Rational::from_integer(1),
                grace: Rational::from_integer(0),
            },
            ..base.clone()
        };
        assert!(base.same_logical_grob(&other_piece));
        assert!(!base.same_logical_grob(&different_moment));
    }

    #[test]
    fn context_path_joins_with_a_slash() {
        let id = GrobId {
            grob_type: "NoteHead".to_owned(),
            context_path: vec![
                "Voice=one".to_owned(),
                "Staff".to_owned(),
                "Score.0".to_owned(),
            ],
            moment: ProbeMoment::zero(),
            ordinal: 0,
            piece: None,
        };
        assert_eq!(id.context_path_joined(), "Voice=one/Staff/Score.0");
    }
}
