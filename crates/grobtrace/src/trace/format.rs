// SPDX-License-Identifier: MIT OR Apache-2.0

//! The trace wire format's Rust-side types: [`TraceHeader`], [`TraceEvent`], [`TraceFilter`],
//! [`TraceLimits`] and [`TraceCompleteness`].
//!
//! # Two ports, two artifacts
//!
//! The grob manifest (`groblens::manifest`) and the trace stream this module reads are deliberately
//! independent files, written by independent ports inside the extended probe
//! (`xtask/src/command/gen_probe_core.scm`, the section documented above
//! `lilyforge-engraver-name`). A corrupt or truncated trace can never make the manifest unreadable,
//! and vice versa — see `docs/GROBTRACE.md`.
//!
//! # Identity, not causal order
//!
//! [`TraceEventKind::PropertyObserved`] reports a property's *already-resolved* raw value — see
//! [`ObservationPhase`] — never the moment a callback was invoked. The probe extension measured,
//! directly against real PostScript output, that forcing a callback-valued property perturbs
//! layout (`docs/GROBLENS-PROBE.md` §10.1); a non-forcing peek cannot observe an invocation that
//! has not already happened. `TraceEventKind::CallbackEntered`/`CallbackReturned` remain in this
//! enum because the API is normative in capability (a future probe generation, or a LilyPond
//! version with a genuinely safe hook, could populate them) but this collector never constructs
//! one — see [`TraceCompleteness::Unsupported`].

use std::collections::BTreeMap;
use std::fmt;

use num_rational::Ratio;

/// The exact-rational type the probe's own moments are expressed in — identical in shape to
/// `groblens::manifest::Rational`, redeclared for the same reason that type is: `grobtrace` reads
/// the trace stream directly and must not force a `groblens` dependency on `lilyparse`'s own
/// `Rational` (a different, incompatible newtype) just to share a type alias.
pub type Rational = Ratio<i64>;

/// One build's identity, stable for the lifetime of a single trace artifact. Not a cache key —
/// see the module documentation on why this crate does not reuse
/// `lilybuild::cache::BuildCacheKey` directly (private constructor) — but derived from the same
/// kind of content-addressed input, so two builds of the same source/filter/toolchain combination
/// naturally share a `BuildId`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BuildId(String);

impl BuildId {
    /// Wrap an already-computed identity string (typically a hex digest).
    #[must_use]
    pub fn new(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    /// The identity as plain text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for BuildId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A moment expressed the way the probe writes it: main position plus grace-note offset, both
/// exact rationals. Distinct from `groblens::manifest::ProbeMoment` and `lilyparse::music::Moment`
/// on purpose — see `provenance::correlate` for the checked adapter between all three.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct TraceMoment {
    /// Position within the piece, ignoring grace notes.
    pub main: Rational,
    /// Offset within a run of grace notes at `main`; zero outside one.
    pub grace: Rational,
}

impl fmt::Display for TraceMoment {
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

/// A property value as the trace stream can honestly report it — the raw, currently-stored slot,
/// never a forced one. See [`ObservationPhase`] for what "currently-stored" means at the probe's
/// one collection point.
#[derive(Debug, Clone, PartialEq)]
pub enum PropertyValue {
    /// A plain boolean.
    Bool(bool),
    /// A plain number, always carried as `f64` — the probe's own tagging convention
    /// (`groblens::manifest::PropertyValue` uses the same one).
    Number(f64),
    /// A plain symbol.
    Symbol(String),
    /// A plain string.
    Str(String),
    /// A genuine two-element cons cell (an interval, a coordinate), each side tagged the same way
    /// recursively.
    Pair(Box<PropertyValue>, Box<PropertyValue>),
    /// A shape this format cannot carry — a proper list, a record, anything the probe's tagging
    /// function does not recognise. Not an error: an honest "this crate cannot represent it",
    /// exactly `groblens::manifest::PropertyValue::Unrepresentable`'s own contract.
    Unrepresentable,
}

/// Whether an observed property's raw slot was already a resolved value, or still an unresolved
/// callback/unpure-pure container the probe declined to force. See
/// `docs/GROBLENS-PROBE.md` §10.1 for the measured basis: `ly:grob-property-data` (the accessor
/// behind every [`TraceEventKind::PropertyObserved`] event) never forces evaluation, so this is
/// the honest limit of what a `PropertyObserved` event can say — never a claim about read order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObservationPhase {
    /// The raw slot already held a plain value when the probe looked.
    Resolved,
    /// The raw slot still held a procedure or an unpure/pure container; no value is reported.
    Unresolved,
}

/// Which of a callback's two calling conventions fired — kept in the API for the reason
/// [`TraceEventKind::CallbackEntered`]/[`TraceEventKind::CallbackReturned`] are: normative capability, not
/// something this collector generation constructs. See the module documentation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallbackPurity {
    /// The cheap, non-forcing estimate.
    Pure,
    /// The real, potentially expensive computation.
    Unpure,
}

/// One event kind. See the module documentation for which of these this probe generation can
/// actually construct, and [`TraceCompleteness::Unsupported`] for how a filter that asks for an
/// unsupported kind is told so.
#[derive(Debug, Clone, PartialEq)]
pub enum TraceEventKind {
    /// A grob was created and acknowledged into its owning context — observed from the same
    /// already-safe acknowledger the manifest's own context-path stamping uses.
    GrobCreated {
        /// The grob's type name.
        grob_type: String,
    },
    /// A property's raw, non-forced slot was inspected. See [`ObservationPhase`].
    PropertyObserved {
        /// The grob's type name.
        grob_type: String,
        /// The property path segment observed (a single grob-property name; `grobtrace` does not
        /// probe nested Scheme alist paths beyond what the probe itself resolves).
        property: String,
        /// The value, when [`ObservationPhase::Resolved`]; `None` when
        /// [`ObservationPhase::Unresolved`].
        value: Option<PropertyValue>,
        /// Which of the two applies.
        phase: ObservationPhase,
    },
    /// A callback was invoked. Never constructed by this probe generation — see the module
    /// documentation.
    CallbackEntered {
        /// The callback's name, when known; `None` for an anonymous procedure — never invented.
        name: Option<String>,
        /// Which calling convention.
        purity: CallbackPurity,
    },
    /// A callback returned. Never constructed by this probe generation — see the module
    /// documentation.
    CallbackReturned {
        /// The callback's name, when known.
        name: Option<String>,
        /// The value it returned.
        value: PropertyValue,
        /// Which calling convention.
        purity: CallbackPurity,
    },
    /// An engraver was acknowledged as the creator of a grob — the same acknowledger
    /// [`TraceEventKind::GrobCreated`] uses, reporting the engraver's own class name instead.
    EngraverAssigned {
        /// The grob's type name.
        grob_type: String,
        /// The engraver's class name, e.g. `"Note_heads_engraver"`.
        engraver: String,
    },
}

impl TraceEventKind {
    /// The stable, lowercase-hyphenated tag the wire format and CLI filters both use.
    #[must_use]
    pub fn tag(&self) -> &'static str {
        match self {
            Self::GrobCreated { .. } => "grob-created",
            Self::PropertyObserved { .. } => "property-observed",
            Self::CallbackEntered { .. } => "callback-entered",
            Self::CallbackReturned { .. } => "callback-returned",
            Self::EngraverAssigned { .. } => "engraver-assigned",
        }
    }
}

/// Where a piece of evidence for a [`TraceEvent`] can be found again — the probe record's own
/// sequence number, and (when the event carries enough identity) the grob it concerns. Distinct
/// from `provenance::EvidenceRef`, which is the fully-resolved, cross-crate evidence pointer a
/// `ProvenanceChain` exposes; this is the narrower, trace-local pointer the parser itself can
/// always produce with no correlation step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidenceLocation {
    /// The build this record belongs to.
    pub build_id: BuildId,
    /// The record's own sequence number within that build.
    pub sequence: u64,
}

/// One record in the trace stream, with its common envelope.
#[derive(Debug, Clone, PartialEq)]
pub struct TraceEvent {
    /// Monotonically increasing within one build; gaps mean dropped events (see
    /// [`TraceCompleteness::Partial`]), never reused, never reordered.
    pub sequence: u64,
    /// Which build produced it.
    pub build_id: BuildId,
    /// The grob context path, when the event kind carries one. `PropertyObserved` always does;
    /// `GrobCreated`/`EngraverAssigned` do not — see `docs/GROBTRACE.md` for why (they run from
    /// the acknowledger, before the context-path cache the manifest itself relies on is written
    /// for *this* grob in every case a broken spanner's piece needs its original's cache entry).
    pub context_path: Vec<String>,
    /// The musical moment, when known. `GrobCreated`/`EngraverAssigned` do not carry one for the
    /// same reason they lack a context path.
    pub moment: Option<TraceMoment>,
    /// The grob's ordinal and broken-spanner piece index, when known — present only on
    /// `PropertyObserved`, whose collection point (`lilyforge-probe`, not the acknowledger) has
    /// already computed both.
    pub ordinal: Option<u32>,
    /// See `ordinal`.
    pub piece: Option<u32>,
    /// What happened.
    pub kind: TraceEventKind,
    /// Where to find this record again.
    pub evidence: EvidenceLocation,
}

impl TraceEvent {
    /// Whether this event was recorded about `grob` — the same context path, moment, ordinal and
    /// piece. The grob type lives in [`TraceEventKind`] and is the caller's to compare.
    ///
    /// The moment is part of the identity: `ordinal` only tells apart grobs that share every
    /// *other* field, so the notes of one voice all have ordinal 0 and differ by moment alone. An
    /// event that carries no moment is about no particular grob.
    #[must_use]
    pub fn concerns(&self, grob: &groblens::manifest::GrobId) -> bool {
        self.context_path == grob.context_path
            && self.moment.is_some_and(|moment| {
                moment.main == grob.moment.main && moment.grace == grob.moment.grace
            })
            && self.ordinal == Some(grob.ordinal)
            && self.piece == grob.piece
    }
}

/// Which grobs, properties, event kinds, contexts and moments a trace collection asked for.
///
/// Compiled to a Scheme datum and written to a file the probe extension reads at
/// `LILYFORGE_TRACE_FILTER_PATH` before collection begins — see `trace::collect`. Every `None`
/// field means "no restriction on this dimension", matching the probe's own `#f`-means-unfiltered
/// convention.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TraceFilter {
    /// Keep only these grob types. `None` keeps every type.
    pub grob_types: Option<Vec<String>>,
    /// Keep only these event kinds (by [`TraceEventKind::tag`]). `None` keeps every kind this
    /// probe generation can produce.
    pub event_kinds: Option<Vec<String>>,
    /// For `PropertyObserved`: which property names to observe per grob type. A grob type absent
    /// from this map is never observed, even if it passes `grob_types` — `PropertyObserved` is
    /// opt-in per property: by default a trace is narrowed to one user query.
    pub properties: BTreeMap<String, Vec<String>>,
    /// Keep only grobs whose context path starts with this prefix. `None` keeps every context.
    pub context_prefix: Option<Vec<String>>,
    /// Inclusive lower bound on a grob's main moment. `None` means unbounded below.
    pub moment_min: Option<Rational>,
    /// Inclusive upper bound on a grob's main moment. `None` means unbounded above.
    pub moment_max: Option<Rational>,
}

impl TraceFilter {
    /// A filter matching every grob, at every moment, in every context — `event_kinds` is `None`
    /// (every producible kind) but `properties` is empty, so `PropertyObserved` still reports
    /// nothing until at least one grob type/property pair is named. This mirrors the probe's own
    /// default: a broad trace by grob presence, but zero property observation, unless asked for.
    #[must_use]
    pub fn everything() -> Self {
        Self::default()
    }

    /// Restrict to exactly these grob types.
    #[must_use]
    pub fn with_grob_types(mut self, types: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.grob_types = Some(types.into_iter().map(Into::into).collect());
        self
    }

    /// Restrict to exactly these event kinds ([`TraceEventKind::tag`] values).
    #[must_use]
    pub fn with_event_kinds(mut self, kinds: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.event_kinds = Some(kinds.into_iter().map(Into::into).collect());
        self
    }

    /// Observe `properties` on `grob_type` whenever a `PropertyObserved` event would otherwise
    /// fire for it.
    #[must_use]
    pub fn observing(
        mut self,
        grob_type: impl Into<String>,
        properties: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.properties
            .entry(grob_type.into())
            .or_default()
            .extend(properties.into_iter().map(Into::into));
        self
    }
}

/// Hard resource limits enforced *inside* Scheme collection, before memory exhaustion — never
/// after the fact in Rust. See `docs/GROBTRACE.md` for the measured enforcement (a filter capping
/// `max_events` at 5 produced exactly 5 events and one terminal drop record).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TraceLimits {
    /// Maximum number of events collected before collection closes.
    pub max_events: u64,
    /// Maximum total bytes of event payload (measured as the written s-expression text, not file
    /// size) before collection closes.
    pub max_bytes: u64,
}

impl TraceLimits {
    /// A conservative default: enough for one user query on a real score, small enough that a
    /// malformed filter cannot make a build hang writing an unbounded trace.
    pub const DEFAULT: Self = Self {
        max_events: 100_000,
        max_bytes: 16 * 1024 * 1024,
    };
}

impl Default for TraceLimits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Why collection stopped short of covering the whole build, when it did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PartialReason {
    /// [`TraceLimits::max_events`] was reached.
    MaxEvents,
    /// [`TraceLimits::max_bytes`] was reached.
    MaxBytes,
    /// The stream ended with a record still open, or an I/O error prevented a full read.
    Truncated,
    /// A malformed record was rejected, or event sequence numbers revealed missing/reordered data.
    CorruptRecord,
}

/// Whether a [`TraceHeader`]'s stream is a complete, exhaustive record of everything the filter
/// asked for. Never inferred optimistically: `Complete` is only reported once a reader has
/// actually drained the stream to a clean end with no drop record and no open final record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TraceCompleteness {
    /// Every event the filter could have produced was collected.
    Complete,
    /// Collection stopped early.
    Partial(PartialReason),
    /// The filter asked for a capability this probe generation cannot honestly provide — for
    /// example `callback-entered`/`callback-returned`. Named explicitly so `provenance::chain`
    /// never describes a `CallbackEntered`-shaped gap as merely "no events found".
    Unsupported(String),
    /// No trace stream is available at all — the artifact was never produced, or could not be
    /// opened.
    Unavailable(String),
}

/// The trace stream's header: format identity, the build it belongs to, and the filter and
/// completeness that shaped it.
#[derive(Debug, Clone, PartialEq)]
pub struct TraceHeader {
    /// The trace wire format's own version, independent of the manifest's `format_version`.
    pub format_version: u32,
    /// Which build produced this stream.
    pub build_id: BuildId,
    /// The LilyPond version that produced it.
    pub lilypond_version: String,
    /// The trace *extension*'s own version — independent of `groblens`'s manifest probe-version,
    /// since the trace adds fields to a second artifact rather than changing the manifest's own
    /// record shape.
    pub probe_version: String,
    /// The filter that was active during collection, echoed from the stream itself so a reader
    /// with no access to the original build request still knows what was (and was not) collected.
    pub filter: TraceFilter,
    /// Populated once a reader has fully drained the stream — see [`TraceCompleteness`] and
    /// `trace::parse::TraceReader`.
    pub completeness: TraceCompleteness,
}
