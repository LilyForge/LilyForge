// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`TraceReader`]: the streaming, truncation-resilient reader for the trace extension's own
//! output.
//!
//! # Wire format
//!
//! One `write`-emitted s-expression per line, exactly `groblens::manifest::parse`'s own
//! convention (see that module's documentation for why one-record-per-line is what makes this a
//! streaming reader rather than a whole-file parser, and why a general Scheme reader crate is the
//! wrong tool). The trace stream's own grammar is defined entirely by
//! `xtask/src/command/gen_probe_core.scm`'s trace-extension section (documented above
//! `lilyforge-engraver-name`) and `trace::collect`'s filter encoder; this module is the other
//! half of that one shared contract.
//!
//! # Truncation and drops are different things
//!
//! A build killed mid-write leaves an unmatched `(` on the last line — [`TraceReader`] reports
//! this as [`PartialReason::Truncated`], the same shape `ManifestError::Truncated` reports, and
//! every complete record before it is still yielded. A collection that hit
//! [`TraceLimits`](crate::trace::TraceLimits) closes itself cleanly and writes one terminal
//! `trace-dropped` record instead — [`PartialReason::MaxEvents`]/`MaxBytes`, never confused with
//! truncation.

use std::io::{self, BufRead, BufReader, Read};

use super::format::{
    BuildId, CallbackPurity, EvidenceLocation, ObservationPhase, PartialReason, PropertyValue,
    Rational, TraceCompleteness, TraceEvent, TraceEventKind, TraceFilter, TraceHeader, TraceMoment,
};
use super::sexpr::{parse_one, Sexpr, SexprError};

/// Why a trace stream, or one of its records, could not be read.
#[derive(Debug, thiserror::Error)]
pub enum TraceError {
    /// The stream has no header line at all — typically because tracing was never enabled for
    /// this build (see `trace::collect`), not necessarily a defect.
    #[error("the trace stream is empty")]
    Empty,
    /// The header line itself did not parse, or was missing a required field.
    #[error("the trace header is malformed: {0}")]
    BadHeader(String),
    /// The stream ended with an s-expression still open.
    #[error("the trace stream was truncated mid-record")]
    Truncated,
    /// A line parsed as a valid s-expression but not as a well-formed trace record. The reader
    /// continues past this to the next line, exactly `ManifestError::Corrupt`'s own contract.
    #[error("a trace record is corrupt: {0}")]
    Corrupt(String),
    /// The underlying reader failed.
    #[error("reading the trace stream failed: {0}")]
    Io(String),
}

impl From<io::Error> for TraceError {
    fn from(err: io::Error) -> Self {
        Self::Io(err.to_string())
    }
}

/// The still-open fields of a [`TraceHeader`] before a reader has drained the stream — every
/// field but `completeness`, which only becomes meaningful once collection is known to have
/// ended cleanly or not.
#[derive(Debug)]
struct HeaderPartial {
    format_version: u32,
    build_id: BuildId,
    lilypond_version: String,
    probe_version: String,
    filter: TraceFilter,
}

/// A streaming reader over one trace artifact.
///
/// Mirrors `groblens::manifest::ManifestReader`'s shape closely, adapted for this format's own
/// two-phase completeness (only known after a full drain — see the module documentation):
/// [`TraceReader::new`] parses the header eagerly, [`TraceReader::records`] streams events while
/// updating an internal completeness estimate, and [`TraceReader::into_header`] — callable at any
/// point, but only authoritative once `records` has been fully drained — hands back the complete,
/// normative [`TraceHeader`].
#[derive(Debug)]
pub struct TraceReader<R: Read> {
    header: HeaderPartial,
    lines: std::iter::Peekable<std::iter::Enumerate<io::Lines<BufReader<R>>>>,
    completeness: TraceCompleteness,
    ended: bool,
    next_sequence: Option<u64>,
}

impl<R: Read> TraceReader<R> {
    /// Open a trace stream and parse its header.
    ///
    /// # Errors
    ///
    /// [`TraceError::Empty`] if the stream has no lines at all; [`TraceError::BadHeader`] if the
    /// first line is not a well-formed `trace-header` record; [`TraceError::Io`] if reading
    /// itself fails.
    pub fn new(reader: R) -> Result<Self, TraceError> {
        let mut lines = BufReader::new(reader).lines().enumerate().peekable();
        let (_, first) = lines.next().ok_or(TraceError::Empty)?;
        let first = first?;
        let header = parse_header(&first)?;
        Ok(Self {
            header,
            lines,
            completeness: TraceCompleteness::Complete,
            ended: false,
            next_sequence: Some(0),
        })
    }

    /// Stream every event record after the header, in order.
    ///
    /// A malformed line yields [`TraceError::Corrupt`] for that one record and the reader
    /// continues, recording `Partial(CorruptRecord)`; the stream ending mid-record yields one
    /// final [`TraceError::Truncated`] and stops. A `trace-dropped` record is consumed silently (it updates completeness, visible via
    /// [`TraceReader::completeness`]/[`TraceReader::into_header`]) — it is metadata about the
    /// stream, never an event a caller sees.
    pub fn records(&mut self) -> impl Iterator<Item = Result<TraceEvent, TraceError>> + '_ {
        let build_id = self.header.build_id.clone();
        std::iter::from_fn(move || loop {
            if self.ended {
                return None;
            }
            let Some((_, line)) = self.lines.next() else {
                self.ended = true;
                return None;
            };
            let line = match line {
                Ok(line) => line,
                Err(err) => {
                    self.ended = true;
                    self.completeness = TraceCompleteness::Partial(PartialReason::Truncated);
                    return Some(Err(err.into()));
                }
            };
            if line.trim().is_empty() {
                continue;
            }
            let datum = match parse_one(&line) {
                Ok(datum) => datum,
                Err(SexprError::UnexpectedEof | SexprError::UnterminatedString)
                    if self.lines.peek().is_none() =>
                {
                    self.ended = true;
                    self.completeness = TraceCompleteness::Partial(PartialReason::Truncated);
                    return Some(Err(TraceError::Truncated));
                }
                Err(err) => {
                    self.completeness = TraceCompleteness::Partial(PartialReason::CorruptRecord);
                    return Some(Err(TraceError::Corrupt(err.to_string())));
                }
            };
            match decode_record(&datum, &build_id) {
                Ok(RecordOutcome::Event(event)) => {
                    if self.next_sequence != Some(event.sequence) {
                        self.completeness =
                            TraceCompleteness::Partial(PartialReason::CorruptRecord);
                    }
                    self.next_sequence = event.sequence.checked_add(1);
                    return Some(Ok(*event));
                }
                Ok(RecordOutcome::Dropped(reason)) => {
                    // Retain an earlier, more informative corruption/truncation reason.
                    if self.completeness == TraceCompleteness::Complete {
                        self.completeness = TraceCompleteness::Partial(reason);
                    }
                }
                Ok(RecordOutcome::Ignored) => {}
                Err(err) => {
                    self.completeness = TraceCompleteness::Partial(PartialReason::CorruptRecord);
                    return Some(Err(err));
                }
            }
        })
    }

    /// The best current estimate of stream completeness. Authoritative once [`Self::records`] has
    /// been drained to `None`; before that, reflects only what has been observed so far.
    #[must_use]
    pub fn completeness(&self) -> &TraceCompleteness {
        &self.completeness
    }

    /// Consume the reader and return the complete, normative header — `completeness` reflects
    /// whatever [`Self::records`] observed before this was called; call it only after draining
    /// `records` for an authoritative value.
    #[must_use]
    pub fn into_header(self) -> TraceHeader {
        TraceHeader {
            format_version: self.header.format_version,
            build_id: self.header.build_id,
            lilypond_version: self.header.lilypond_version,
            probe_version: self.header.probe_version,
            filter: self.header.filter,
            completeness: self.completeness,
        }
    }
}

enum RecordOutcome {
    Event(Box<TraceEvent>),
    Dropped(PartialReason),
    /// A record kind this reader does not recognise — forward-compatibility, not an error.
    Ignored,
}

fn parse_header(line: &str) -> Result<HeaderPartial, TraceError> {
    let datum = parse_one(line).map_err(|err| TraceError::BadHeader(err.to_string()))?;
    let list = datum
        .as_list()
        .ok_or_else(|| TraceError::BadHeader("not a list".to_owned()))?;
    if list.first().and_then(|s| s.as_symbol()) != Some("trace-header") {
        return Err(TraceError::BadHeader(
            "the first record is not a trace-header".to_owned(),
        ));
    }
    let format_version = datum
        .assoc("format-version")
        .and_then(Sexpr::as_i64)
        .ok_or_else(|| TraceError::BadHeader("missing format-version".to_owned()))?;
    let probe_version = datum
        .assoc("probe-version")
        .and_then(Sexpr::as_str)
        .ok_or_else(|| TraceError::BadHeader("missing probe-version".to_owned()))?
        .to_owned();
    let lilypond_version = datum
        .assoc("lilypond-version")
        .and_then(Sexpr::as_str)
        .unwrap_or_default()
        .to_owned();
    let filter = datum.assoc("filter").map(decode_filter).unwrap_or_default();
    Ok(HeaderPartial {
        format_version: format_version.try_into().unwrap_or_default(),
        // The build id is not itself carried on the wire (the header identifies a *filter* and
        // *toolchain*, not a build) — the caller that opened this stream already knows which
        // build it belongs to and is expected to set it; `trace::collect` does so on the header
        // it hands back after a real collection. A reader with no such caller (a bare `TraceReader::new`
        // over an arbitrary stream) gets an empty placeholder id rather than a fabricated one.
        build_id: BuildId::new(String::new()),
        lilypond_version,
        probe_version,
        filter,
    })
}

pub(super) fn decode_filter(datum: &Sexpr) -> TraceFilter {
    if matches!(datum.as_bool(), Some(false)) {
        return TraceFilter::default();
    }
    let grob_types = datum.assoc("grob-types").and_then(|v| {
        v.as_list().map(|items| {
            items
                .iter()
                .filter_map(|i| i.as_str().map(str::to_owned))
                .collect()
        })
    });
    let event_kinds = datum.assoc("event-kinds").and_then(|v| {
        v.as_list().map(|items| {
            items
                .iter()
                .filter_map(|i| i.as_symbol().map(str::to_owned))
                .collect()
        })
    });
    let mut properties = std::collections::BTreeMap::new();
    if let Some(table) = datum.assoc("properties").and_then(Sexpr::as_list) {
        for entry in table {
            if let Some((key, value)) = entry.as_pair() {
                if let Some(type_name) = key.as_str() {
                    let props: Vec<String> = value
                        .as_list()
                        .map(|items| {
                            items
                                .iter()
                                .filter_map(|i| i.as_str().map(str::to_owned))
                                .collect()
                        })
                        .unwrap_or_default();
                    properties.insert(type_name.to_owned(), props);
                }
            }
        }
    }
    let context_prefix = datum.assoc("context-prefix").and_then(|v| {
        v.as_list().map(|items| {
            items
                .iter()
                .filter_map(|i| i.as_str().map(str::to_owned))
                .collect()
        })
    });
    let moment_min = datum.assoc("moment-min").and_then(decode_rational);
    let moment_max = datum.assoc("moment-max").and_then(decode_rational);
    TraceFilter {
        grob_types,
        event_kinds,
        properties,
        context_prefix,
        moment_min,
        moment_max,
    }
}

fn decode_rational(datum: &Sexpr) -> Option<Rational> {
    let (num, den) = datum.as_pair()?;
    let denominator = den.as_i64()?;
    if denominator <= 0 {
        return None;
    }
    // Avoid Ratio normalization overflow on hostile i64::MIN input.
    let numerator = num.as_i64()?;
    if numerator == i64::MIN {
        return None;
    }
    Some(Rational::new(numerator, denominator))
}

fn decode_moment(datum: &Sexpr) -> Option<TraceMoment> {
    let parts = datum.as_list()?;
    let main = decode_rational(parts.first()?)?;
    let grace = decode_rational(parts.get(1)?)?;
    Some(TraceMoment { main, grace })
}

fn decode_record(datum: &Sexpr, build_id: &BuildId) -> Result<RecordOutcome, TraceError> {
    let list = datum
        .as_list()
        .ok_or_else(|| TraceError::Corrupt("not a list".to_owned()))?;
    match list.first().and_then(|s| s.as_symbol()) {
        Some("trace-event") => {
            decode_event(datum, build_id).map(|event| RecordOutcome::Event(Box::new(event)))
        }
        Some("trace-dropped") => Ok(RecordOutcome::Dropped(decode_drop_reason(datum))),
        Some("trace-header") => Err(TraceError::Corrupt(
            "a second trace-header appeared mid-stream".to_owned(),
        )),
        _ => Ok(RecordOutcome::Ignored),
    }
}

fn decode_drop_reason(datum: &Sexpr) -> PartialReason {
    match datum.assoc("reason").and_then(Sexpr::as_str) {
        Some("max-events") => PartialReason::MaxEvents,
        Some("max-bytes") => PartialReason::MaxBytes,
        _ => PartialReason::Truncated,
    }
}

/// Decode optional wire identity numbers without clamping invalid values onto real objects.
fn optional_u32(datum: &Sexpr, field: &str) -> Result<Option<u32>, TraceError> {
    match datum.assoc(field) {
        None | Some(Sexpr::Bool(false)) => Ok(None),
        Some(value) => value
            .as_i64()
            .and_then(|n| u32::try_from(n).ok())
            .map(Some)
            .ok_or_else(|| TraceError::Corrupt(format!("invalid {field}"))),
    }
}

fn validate_observation(
    datum: &Sexpr,
    grob_type: &str,
    context_path: &[String],
    moment: Option<&TraceMoment>,
    ordinal: Option<u32>,
) -> Result<(), TraceError> {
    if grob_type.is_empty()
        || context_path.is_empty()
        || moment.is_none()
        || ordinal.is_none()
        || datum.assoc("property").and_then(Sexpr::as_str).is_none()
        || datum.assoc("value").is_none()
    {
        return Err(TraceError::Corrupt(
            "incomplete property observation identity/value".to_owned(),
        ));
    }
    Ok(())
}

fn decode_event(datum: &Sexpr, build_id: &BuildId) -> Result<TraceEvent, TraceError> {
    let sequence = datum
        .assoc("seq")
        .and_then(Sexpr::as_i64)
        .and_then(|n| u64::try_from(n).ok())
        .ok_or_else(|| TraceError::Corrupt("missing or invalid seq".to_owned()))?;
    let grob_type = datum
        .assoc("grob-type")
        .and_then(Sexpr::as_str)
        .unwrap_or_default()
        .to_owned();
    let context_path = match datum.assoc("context") {
        None => Vec::new(),
        Some(value) => value
            .as_list()
            .and_then(|items| {
                items
                    .iter()
                    .map(|item| item.as_str().map(str::to_owned))
                    .collect::<Option<Vec<_>>>()
            })
            .ok_or_else(|| TraceError::Corrupt("invalid context".to_owned()))?,
    };
    let moment = datum
        .assoc("moment")
        .map(|value| {
            decode_moment(value).ok_or_else(|| TraceError::Corrupt("invalid moment".to_owned()))
        })
        .transpose()?;
    let ordinal = optional_u32(datum, "ordinal")?;
    let piece = optional_u32(datum, "piece")?;

    let kind_tag = datum
        .assoc("kind")
        .and_then(Sexpr::as_symbol)
        .ok_or_else(|| TraceError::Corrupt("missing kind".to_owned()))?;
    let kind = match kind_tag {
        "grob-created" => TraceEventKind::GrobCreated { grob_type },
        "engraver-assigned" => TraceEventKind::EngraverAssigned {
            grob_type,
            engraver: datum
                .assoc("engraver")
                .and_then(Sexpr::as_str)
                .unwrap_or_default()
                .to_owned(),
        },
        "property-observed" => {
            validate_observation(datum, &grob_type, &context_path, moment.as_ref(), ordinal)?;
            let (value, phase) = datum
                .assoc("value")
                .map_or((None, ObservationPhase::Unresolved), decode_observed_value);
            TraceEventKind::PropertyObserved {
                grob_type,
                property: datum
                    .assoc("property")
                    .and_then(Sexpr::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                value,
                phase,
            }
        }
        "callback-entered" => TraceEventKind::CallbackEntered {
            name: datum
                .assoc("name")
                .and_then(Sexpr::as_str)
                .map(str::to_owned),
            purity: decode_purity(datum),
        },
        "callback-returned" => TraceEventKind::CallbackReturned {
            name: datum
                .assoc("name")
                .and_then(Sexpr::as_str)
                .map(str::to_owned),
            value: datum
                .assoc("value")
                .map_or(PropertyValue::Unrepresentable, decode_tagged_value),
            purity: decode_purity(datum),
        },
        other => return Err(TraceError::Corrupt(format!("unknown event kind {other:?}"))),
    };

    Ok(TraceEvent {
        sequence,
        build_id: build_id.clone(),
        context_path,
        moment,
        ordinal,
        piece,
        kind,
        evidence: EvidenceLocation {
            build_id: build_id.clone(),
            sequence,
        },
    })
}

fn decode_purity(datum: &Sexpr) -> CallbackPurity {
    match datum.assoc("purity").and_then(Sexpr::as_symbol) {
        Some("pure") => CallbackPurity::Pure,
        _ => CallbackPurity::Unpure,
    }
}

fn decode_observed_value(inner: &Sexpr) -> (Option<PropertyValue>, ObservationPhase) {
    if inner.as_symbol() == Some("unresolved") {
        return (None, ObservationPhase::Unresolved);
    }
    (Some(decode_tagged_value(inner)), ObservationPhase::Resolved)
}

fn decode_tagged_value(value: &Sexpr) -> PropertyValue {
    if value.as_symbol() == Some("unrepresentable") {
        return PropertyValue::Unrepresentable;
    }
    let Some((tag, payload)) = value.as_pair() else {
        return PropertyValue::Unrepresentable;
    };
    match tag.as_symbol() {
        Some("bool") => payload
            .as_bool()
            .map_or(PropertyValue::Unrepresentable, PropertyValue::Bool),
        Some("number") => payload
            .as_f64()
            .map_or(PropertyValue::Unrepresentable, PropertyValue::Number),
        Some("symbol") => payload
            .as_symbol()
            .map_or(PropertyValue::Unrepresentable, |s| {
                PropertyValue::Symbol(s.to_owned())
            }),
        Some("string") => payload
            .as_str()
            .map_or(PropertyValue::Unrepresentable, |s| {
                PropertyValue::Str(s.to_owned())
            }),
        Some("pair") => {
            if let Some(items) = payload.as_list() {
                if let [a, b] = items[..] {
                    return PropertyValue::Pair(
                        Box::new(decode_tagged_value(a)),
                        Box::new(decode_tagged_value(b)),
                    );
                }
            }
            PropertyValue::Unrepresentable
        }
        _ => PropertyValue::Unrepresentable,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    const HEADER: &str = "(trace-header (format-version . 1) (probe-version . \"1\"))\n";
    fn event(seq: u64) -> String {
        format!("(trace-event (seq . {seq}) (kind . grob-created) (grob-type . \"NoteHead\"))\n")
    }
    fn read(body: &str) -> (Vec<Result<TraceEvent, TraceError>>, TraceCompleteness) {
        let text = format!("{HEADER}{body}");
        let mut reader = TraceReader::new(text.as_bytes()).unwrap();
        let records = reader.records().collect();
        (records, reader.into_header().completeness)
    }

    #[test]
    fn valid_stream_stays_complete_and_unknown_records_are_forward_compatible() {
        let (records, complete) = read(&format!(
            "{}(future-record (field . 1))\n{}",
            event(0),
            event(1)
        ));
        assert_eq!(records.len(), 2);
        assert!(records.iter().all(Result::is_ok));
        assert_eq!(complete, TraceCompleteness::Complete);
    }

    #[test]
    fn corrupt_records_make_the_stream_partial_without_losing_later_events() {
        for corrupt in [
            "(trace-event (kind . grob-created))\n",
            ")\n",
            "(trace-event\n",
            "(trace-header)\n",
            "42\n",
            "(trace-event (seq . 1) (kind . unknown))\n",
        ] {
            let (records, complete) = read(&format!("{}{corrupt}{}", event(0), event(2)));
            assert_eq!(
                records
                    .iter()
                    .filter_map(|r| r.as_ref().ok())
                    .map(|e| e.sequence)
                    .collect::<Vec<_>>(),
                [0, 2],
                "{corrupt}"
            );
            assert_eq!(records.iter().filter(|r| r.is_err()).count(), 1);
            assert!(
                matches!(complete, TraceCompleteness::Partial(_)),
                "{corrupt}: {complete:?}"
            );
        }
    }

    #[test]
    fn truncated_final_list_and_string_preserve_prior_records_and_signal_partial() {
        for last in ["(trace-event (seq .", "(trace-event (grob-type . \"Note"] {
            let (records, complete) = read(&format!("{}{last}", event(0)));
            assert_eq!(records.len(), 2);
            assert!(records[0].is_ok());
            assert!(matches!(records[1], Err(TraceError::Truncated)));
            assert_eq!(
                complete,
                TraceCompleteness::Partial(PartialReason::Truncated)
            );
        }
    }

    #[test]
    fn clean_sequence_gap_is_detected_as_data_loss() {
        let (records, complete) = read(&format!("{}{}", event(0), event(2)));
        assert_eq!(records.iter().filter(|r| r.is_ok()).count(), 2);
        assert!(matches!(complete, TraceCompleteness::Partial(_)));
    }

    #[test]
    fn a_drop_record_cannot_erase_a_prior_corruption() {
        let (records, complete) =
            read("(trace-event)\n(trace-dropped (reason . \"max-events\"))\n");
        assert_eq!(records.len(), 1);
        assert!(matches!(complete, TraceCompleteness::Partial(_)));
    }

    #[test]
    fn invalid_identity_fields_are_rejected_without_panics_or_aliases() {
        for body in [
            "(trace-event (seq . -1) (kind . grob-created))\n",
            "(trace-event (seq . 0) (kind . grob-created) (ordinal . -1))\n",
            "(trace-event (seq . 0) (kind . grob-created) (piece . 4294967296))\n",
            "(trace-event (seq . 0) (kind . grob-created) (moment (0 . 0) (0 . 1)))\n",
            "(trace-event (seq . 0) (kind . grob-created) (moment (-9223372036854775808 . 1) (0 . 1)))\n",
            "(trace-event (seq . 0) (kind . grob-created) (context \"Voice\" 42))\n",
            "(trace-event (seq . 0) (kind . property-observed) (grob-type . \"NoteHead\"))\n",
        ] {
            let (records, complete) = read(body);
            assert!(matches!(records.as_slice(), [Err(TraceError::Corrupt(_))]), "{body}: {records:?}");
            assert_eq!(complete, TraceCompleteness::Partial(PartialReason::CorruptRecord));
        }
    }

    #[test]
    fn io_failure_is_partial_and_preserves_the_records_already_read() {
        struct BrokenRead(io::Cursor<Vec<u8>>);
        impl Read for BrokenRead {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                match self.0.read(buf)? {
                    0 => Err(io::Error::other("injected read failure")),
                    n => Ok(n),
                }
            }
        }
        let bytes = format!("{HEADER}{}", event(0)).into_bytes();
        let mut reader = TraceReader::new(BrokenRead(io::Cursor::new(bytes))).unwrap();
        let records = reader.records().collect::<Vec<_>>();
        assert!(matches!(
            records.as_slice(),
            [Ok(_), Err(TraceError::Io(_))]
        ));
        assert_eq!(
            reader.into_header().completeness,
            TraceCompleteness::Partial(PartialReason::Truncated)
        );
    }
}
