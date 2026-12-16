// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`ManifestReader`]: the streaming, truncation-resilient reader for the probe's own output.
//!
//! # Wire format
//!
//! One Guile `write`-emitted s-expression per line — no serialisation library on the Scheme side,
//! `write` is what a probe running inside Guile already has, and one-record-per-line is what makes
//! this module a streaming reader rather than a whole-file parser. `docs/GROBLENS-PROBE.md` records
//! the exact grammar the probe emits; this module reads a **superset** of it deliberately loosely
//! keyed, so a future probe version can add a new alist key or a new [`PropertyValue`] tag and this
//! reader — unmodified — ignores what it does not recognise rather than failing the record: the
//! format is forward-compatible.
//!
//! # Why a hand-rolled reader, not a Scheme/Lisp crate
//!
//! The grammar this module reads is a narrow, fixed subset of Scheme datum syntax — nested lists,
//! dotted pairs, strings, symbols, booleans, integers and floats; no vectors, no characters, no
//! quote syntax. A general Scheme reader crate would accept far more than the probe ever writes,
//! which is the wrong shape for a format both ends of this project control end to end. The same
//! reasoning already governs `xtask::sexpr` for the builtin-database extraction — this module is
//! independent of it (`groblens` cannot depend on `xtask`, and `xtask` cannot become a runtime
//! dependency of any published crate), not a shared implementation.
//!
//! # Truncation
//!
//! A build killed mid-write leaves a manifest whose **last** line is incomplete — an s-expression
//! with an unmatched `(`. [`ManifestReader::records`] detects exactly this (an end-of-input while a
//! list is still open) and yields one final [`ManifestError::Truncated`], then stops; every
//! complete record before it was already yielded as `Ok`. Any other malformed line yields
//! [`ManifestError::Corrupt`] for that one record and the reader continues — a single bad record
//! must not hide every record after it.

use std::io::{self, BufRead, BufReader, Read};

use crate::manifest::format::{
    GrobId, GrobRecord, ManifestHeader, ProbeMoment, PropertyValue, Rational, RawGeometry,
    UNATTACHED_CONTEXT,
};

/// Why a manifest, or one of its records, could not be read.
#[derive(Debug, thiserror::Error)]
pub enum ManifestError {
    /// The manifest has no header line at all.
    #[error("the manifest is empty")]
    Empty,
    /// The header line itself did not parse, or was missing a required field.
    #[error("the manifest header is malformed: {0}")]
    BadHeader(String),
    /// The stream ended with an s-expression still open — the normal shape of a build killed
    /// partway through writing a record. **Not necessarily fatal**: see the module documentation
    /// and this crate's *Error handling* documentation — every complete record before this one was
    /// already yielded.
    #[error("the manifest was truncated mid-record")]
    Truncated,
    /// A line parsed as a valid s-expression but not as a well-formed grob record (a required
    /// field was missing or the wrong shape). The reader continues past this to the next line.
    #[error("a manifest record is corrupt: {0}")]
    Corrupt(String),
    /// The underlying reader failed.
    #[error("reading the manifest failed: {0}")]
    Io(String),
}

/// The streaming manifest reader. Construct with [`ManifestReader::new`], which reads and returns
/// the header, then call [`ManifestReader::records`] for the rest.
#[derive(Debug)]
pub struct ManifestReader<R> {
    lines: io::Lines<BufReader<R>>,
    /// Latches once [`ManifestError::Truncated`] has been yielded, so the iterator fuses instead
    /// of trying (and failing) to read past a killed build's last, partial line more than once.
    stopped: bool,
}

impl<R: Read> ManifestReader<R> {
    /// Read the header line and construct a reader positioned at the first record.
    ///
    /// # Errors
    ///
    /// [`ManifestError::Empty`] if `reader` has no lines at all; [`ManifestError::BadHeader`] if
    /// the first line is not a well-formed `(header ...)` s-expression.
    pub fn new(reader: R) -> Result<(ManifestHeader, Self), ManifestError> {
        let mut lines = BufReader::new(reader).lines();
        let first = match lines.next() {
            None => return Err(ManifestError::Empty),
            Some(Err(err)) => return Err(ManifestError::Io(err.to_string())),
            Some(Ok(line)) => line,
        };
        if first.trim().is_empty() {
            return Err(ManifestError::Empty);
        }
        let sexpr = parse_line(&first).map_err(|err| ManifestError::BadHeader(err.to_string()))?;
        let header = header_from_sexpr(&sexpr).map_err(ManifestError::BadHeader)?;
        Ok((
            header,
            Self {
                lines,
                stopped: false,
            },
        ))
    }

    /// The rest of the manifest, one item per grob record.
    ///
    /// Never panics. See the module documentation for what a truncated or corrupt line yields.
    pub fn records(self) -> impl Iterator<Item = Result<GrobRecord, ManifestError>> {
        RecordIter {
            lines: self.lines,
            stopped: self.stopped,
        }
    }
}

struct RecordIter<R> {
    lines: io::Lines<BufReader<R>>,
    stopped: bool,
}

impl<R: Read> Iterator for RecordIter<R> {
    type Item = Result<GrobRecord, ManifestError>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if self.stopped {
                return None;
            }
            let line = match self.lines.next()? {
                Ok(line) => line,
                Err(err) => {
                    self.stopped = true;
                    return Some(Err(ManifestError::Io(err.to_string())));
                }
            };
            if line.trim().is_empty() {
                continue;
            }
            return match parse_line(&line) {
                Ok(sexpr) => Some(record_from_sexpr(&sexpr).map_err(ManifestError::Corrupt)),
                Err(SexprError::UnexpectedEof) => {
                    self.stopped = true;
                    Some(Err(ManifestError::Truncated))
                }
                Err(err) => Some(Err(ManifestError::Corrupt(err.to_string()))),
            };
        }
    }
}

// ---------------------------------------------------------------------------------------------
// A narrow Scheme-datum reader: lists, dotted pairs, strings, symbols, `#t`/`#f`, integers,
// floats. Nothing else — see the module documentation for why this is deliberately not a general
// Lisp reader.

#[derive(Debug, Clone, PartialEq)]
enum Sexpr {
    List(Vec<Sexpr>),
    Pair(Box<Sexpr>, Box<Sexpr>),
    Symbol(String),
    Str(String),
    Integer(i64),
    Float(f64),
    Bool(bool),
}

#[derive(Debug, thiserror::Error)]
enum SexprError {
    #[error("unexpected end of input")]
    UnexpectedEof,
    #[error("unexpected character {0:?}")]
    UnexpectedChar(char),
    #[error("not a valid number: {0}")]
    BadNumber(String),
}

fn parse_line(line: &str) -> Result<Sexpr, SexprError> {
    let chars: Vec<char> = line.chars().collect();
    let mut pos = 0;
    let value = parse_datum(&chars, &mut pos)?;
    Ok(value)
}

fn skip_whitespace(chars: &[char], pos: &mut usize) {
    while *pos < chars.len() && chars[*pos].is_whitespace() {
        *pos += 1;
    }
}

fn parse_datum(chars: &[char], pos: &mut usize) -> Result<Sexpr, SexprError> {
    skip_whitespace(chars, pos);
    match chars.get(*pos) {
        None => Err(SexprError::UnexpectedEof),
        Some('(') => {
            *pos += 1;
            parse_list_tail(chars, pos)
        }
        Some('"') => parse_string(chars, pos),
        Some('#') => parse_hash(chars, pos),
        Some(')') => Err(SexprError::UnexpectedChar(')')),
        Some(_) => parse_atom(chars, pos),
    }
}

/// Parses the contents of a list after the opening `(` has already been consumed, handling both
/// `(a b c)` and `(a . b)`.
fn parse_list_tail(chars: &[char], pos: &mut usize) -> Result<Sexpr, SexprError> {
    let mut items = Vec::new();
    loop {
        skip_whitespace(chars, pos);
        match chars.get(*pos) {
            None => return Err(SexprError::UnexpectedEof),
            Some(')') => {
                *pos += 1;
                return Ok(Sexpr::List(items));
            }
            Some('.') if is_lone_dot(chars, *pos) => {
                *pos += 1;
                let tail = parse_datum(chars, pos)?;
                skip_whitespace(chars, pos);
                match chars.get(*pos) {
                    Some(')') => {
                        *pos += 1;
                        // A single-element list followed by `. tail` is a dotted pair; more than
                        // one preceding element is not part of this manifest's grammar, and is
                        // folded into a pair of the last element and the tail for tolerance.
                        let car = if items.len() == 1 {
                            items.pop().unwrap_or(Sexpr::List(Vec::new()))
                        } else {
                            Sexpr::List(items)
                        };
                        return Ok(Sexpr::Pair(Box::new(car), Box::new(tail)));
                    }
                    Some(other) => return Err(SexprError::UnexpectedChar(*other)),
                    None => return Err(SexprError::UnexpectedEof),
                }
            }
            Some(_) => items.push(parse_datum(chars, pos)?),
        }
    }
}

/// Whether the `.` at `pos` is a dotted-pair separator (surrounded by delimiters) rather than the
/// first character of a symbol or number.
fn is_lone_dot(chars: &[char], pos: usize) -> bool {
    chars[pos] == '.'
        && chars
            .get(pos + 1)
            .is_none_or(|c| c.is_whitespace() || *c == '(' || *c == ')')
}

fn parse_string(chars: &[char], pos: &mut usize) -> Result<Sexpr, SexprError> {
    *pos += 1; // opening quote
    let mut out = String::new();
    loop {
        match chars.get(*pos) {
            None => return Err(SexprError::UnexpectedEof),
            Some('"') => {
                *pos += 1;
                return Ok(Sexpr::Str(out));
            }
            Some('\\') => {
                *pos += 1;
                match chars.get(*pos) {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('r') => out.push('\r'),
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some(other) => out.push(*other),
                    None => return Err(SexprError::UnexpectedEof),
                }
                *pos += 1;
            }
            Some(c) => {
                out.push(*c);
                *pos += 1;
            }
        }
    }
}

fn parse_hash(chars: &[char], pos: &mut usize) -> Result<Sexpr, SexprError> {
    match chars.get(*pos + 1) {
        Some('t') => {
            *pos += 2;
            Ok(Sexpr::Bool(true))
        }
        Some('f') => {
            *pos += 2;
            Ok(Sexpr::Bool(false))
        }
        Some(other) => Err(SexprError::UnexpectedChar(*other)),
        None => Err(SexprError::UnexpectedEof),
    }
}

fn parse_atom(chars: &[char], pos: &mut usize) -> Result<Sexpr, SexprError> {
    let start = *pos;
    while *pos < chars.len()
        && !chars[*pos].is_whitespace()
        && chars[*pos] != '('
        && chars[*pos] != ')'
    {
        *pos += 1;
    }
    let token: String = chars[start..*pos].iter().collect();
    if token.is_empty() {
        return Err(SexprError::BadNumber(token));
    }
    if let Ok(int) = token.parse::<i64>() {
        return Ok(Sexpr::Integer(int));
    }
    if let Ok(float) = token.parse::<f64>() {
        return Ok(Sexpr::Float(float));
    }
    Ok(Sexpr::Symbol(token))
}

// ---------------------------------------------------------------------------------------------
// Sexpr -> domain types.
//
// Every alist entry this reader looks up is written, on the Scheme side, in one of exactly two
// shapes — never a mixed `(key v1 . v2)` improper list, which this hand-rolled reader does not
// attempt to round-trip correctly (see `parse_list_tail`, which only folds the single-item case):
//
// - `(key . value)` — a clean dotted pair, for a single scalar (`(page . 1)`, `(cause . #f)`).
// - `(key v1 v2 ...)` — a proper list, for zero or more sub-values (`(interfaces "a" "b")`,
//   `(id (type . "NoteHead") ...)`).
//
// [`assoc`] recognises both and reports which shape it found, so a caller cannot accidentally
// read a `Scalar` as a `List` or vice versa.

/// What [`assoc`] found for a given key.
enum Assoc<'a> {
    /// From a `(key . value)` entry.
    Scalar(&'a Sexpr),
    /// From a `(key v1 v2 ...)` entry, the items after `key`.
    List(&'a [Sexpr]),
}

/// Finds the entry named `key` in an alist-shaped list.
fn assoc<'a>(list: &'a [Sexpr], key: &str) -> Option<Assoc<'a>> {
    for entry in list {
        match entry {
            Sexpr::Pair(car, cdr) if matches!(car.as_ref(), Sexpr::Symbol(s) if s == key) => {
                return Some(Assoc::Scalar(cdr.as_ref()));
            }
            Sexpr::List(items) => {
                if let [Sexpr::Symbol(head), tail @ ..] = items.as_slice() {
                    if head == key {
                        return Some(Assoc::List(tail));
                    }
                }
            }
            _ => {}
        }
    }
    None
}

/// [`assoc`], asserting the `(key . value)` shape.
fn assoc_scalar<'a>(list: &'a [Sexpr], key: &str) -> Option<&'a Sexpr> {
    match assoc(list, key)? {
        Assoc::Scalar(value) => Some(value),
        Assoc::List(_) => None,
    }
}

/// [`assoc`], asserting the `(key v1 v2 ...)` shape.
fn assoc_list<'a>(list: &'a [Sexpr], key: &str) -> Option<&'a [Sexpr]> {
    match assoc(list, key)? {
        Assoc::List(items) => Some(items),
        Assoc::Scalar(_) => None,
    }
}

fn as_list(sexpr: &Sexpr) -> Option<&[Sexpr]> {
    match sexpr {
        Sexpr::List(items) => Some(items),
        _ => None,
    }
}

fn as_str(sexpr: &Sexpr) -> Option<&str> {
    match sexpr {
        Sexpr::Str(s) => Some(s),
        _ => None,
    }
}

fn as_symbol(sexpr: &Sexpr) -> Option<&str> {
    match sexpr {
        Sexpr::Symbol(s) => Some(s),
        _ => None,
    }
}

fn as_i64(sexpr: &Sexpr) -> Option<i64> {
    match sexpr {
        Sexpr::Integer(n) => Some(*n),
        _ => None,
    }
}

fn as_f64(sexpr: &Sexpr) -> Option<f64> {
    match sexpr {
        #[allow(clippy::cast_precision_loss)]
        Sexpr::Integer(n) => Some(*n as f64),
        Sexpr::Float(f) => Some(*f),
        _ => None,
    }
}

fn as_bool(sexpr: &Sexpr) -> Option<bool> {
    match sexpr {
        Sexpr::Bool(b) => Some(*b),
        _ => None,
    }
}

fn header_from_sexpr(sexpr: &Sexpr) -> Result<ManifestHeader, String> {
    let items = as_list(sexpr).ok_or("the header line is not a list")?;
    let [Sexpr::Symbol(tag), rest @ ..] = items else {
        return Err("the header line does not start with a tag".to_owned());
    };
    if tag != "header" {
        return Err(format!("expected a `header` record, found `{tag}`"));
    }
    let format_version = assoc_scalar(rest, "format-version")
        .and_then(as_i64)
        .ok_or("missing or malformed `format-version`")?;
    let lilypond_version = assoc_scalar(rest, "lilypond-version")
        .and_then(as_str)
        .ok_or("missing or malformed `lilypond-version`")?
        .to_owned();
    let probe_version = assoc_scalar(rest, "probe-version")
        .and_then(as_str)
        .ok_or("missing or malformed `probe-version`")?
        .to_owned();
    let generated_at = assoc_scalar(rest, "generated-at")
        .and_then(as_str)
        .ok_or("missing or malformed `generated-at`")?
        .to_owned();
    // Absent from a probe-version-1 header — never defaulted here, per the
    // forward-compatibility contract: an old field's absence is legitimate, distinct from a
    // malformed one, and it is `StaffSize::from_header`'s job, not this reader's, to decide what
    // an absent value means to a caller.
    let staff_space_points = assoc_scalar(rest, "staff-space-points").and_then(as_f64);
    Ok(ManifestHeader {
        #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
        format_version: format_version.max(0) as u32,
        lilypond_version,
        probe_version,
        generated_at,
        staff_space_points,
    })
}

fn record_from_sexpr(sexpr: &Sexpr) -> Result<GrobRecord, String> {
    let items = as_list(sexpr).ok_or("a record line is not a list")?;
    let [Sexpr::Symbol(tag), rest @ ..] = items else {
        return Err("a record line does not start with a tag".to_owned());
    };
    if tag != "grob" {
        return Err(format!("expected a `grob` record, found `{tag}`"));
    }

    let id_items = assoc_list(rest, "id").ok_or("missing or malformed `id`")?;
    let id = grob_id_from_sexpr(id_items)?;

    let interfaces = assoc_list(rest, "interfaces")
        .map(|items| items.iter().filter_map(as_str).map(str::to_owned).collect())
        .unwrap_or_default();

    let cause_context = match assoc_scalar(rest, "cause") {
        Some(Sexpr::Bool(false)) | None => None,
        Some(other) => as_str(other).map(str::to_owned),
    };

    let page = assoc_scalar(rest, "page")
        .and_then(as_i64)
        .ok_or("missing or malformed `page`")?;
    let system = match assoc_scalar(rest, "system") {
        Some(Sexpr::Bool(false)) | None => None,
        Some(other) => as_i64(other),
    };

    let geometry = assoc_list(rest, "geometry")
        .map(geometry_from_items)
        .ok_or("missing or malformed `geometry`")?;

    let properties = assoc_list(rest, "properties")
        .map(|items| items.iter().filter_map(property_from_sexpr).collect())
        .unwrap_or_default();

    // Absent from a probe-version-1 record: every grob in such a manifest degrades to `obj_id
    // = 0` with no parent ever resolving to it (every real probe-version-2 tag is also permitted
    // to be `0`, but `groblens::model` only ever resolves a *specific* `Some(id)` against records
    // that exist in the same manifest, so a coincidental `0` from an old-format record is never
    // looked up as anyone's parent unless another record in the same manifest actually claims it —
    // which a probe-version-1 record, having no `x-parent-obj-id`/`y-parent-obj-id` field at all,
    // never does).
    let obj_id = assoc_scalar(rest, "obj-id").and_then(as_i64).unwrap_or(0);
    let parent_obj_id = |key: &str| -> Option<u64> {
        match assoc_scalar(rest, key) {
            Some(Sexpr::Bool(false)) | None => None,
            #[allow(clippy::cast_sign_loss)]
            Some(other) => as_i64(other).map(|n| n.max(0) as u64),
        }
    };

    Ok(GrobRecord {
        id,
        interfaces,
        cause_context,
        #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
        page: page.max(0) as u32,
        #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
        system: system.map(|n| n.max(0) as u32),
        geometry,
        properties,
        #[allow(clippy::cast_sign_loss)]
        obj_id: obj_id.max(0) as u64,
        x_parent_obj_id: parent_obj_id("x-parent-obj-id"),
        y_parent_obj_id: parent_obj_id("y-parent-obj-id"),
    })
}

fn grob_id_from_sexpr(items: &[Sexpr]) -> Result<GrobId, String> {
    let grob_type = assoc_scalar(items, "type")
        .and_then(as_str)
        .ok_or("missing or malformed `id.type`")?
        .to_owned();
    let context_path = assoc_list(items, "context")
        .map(|items| {
            items
                .iter()
                .filter_map(as_str)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .filter(|path| !path.is_empty())
        .unwrap_or_else(|| vec![UNATTACHED_CONTEXT.to_owned()]);
    let moment = assoc_list(items, "moment")
        .map(moment_from_items)
        .ok_or("missing or malformed `id.moment`")?;
    let ordinal = assoc_scalar(items, "ordinal")
        .and_then(as_i64)
        .ok_or("missing or malformed `id.ordinal`")?;
    let piece = match assoc_scalar(items, "piece") {
        Some(Sexpr::Bool(false)) | None => None,
        Some(other) => as_i64(other),
    };
    Ok(GrobId {
        grob_type,
        context_path,
        moment,
        #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
        ordinal: ordinal.max(0) as u32,
        #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
        piece: piece.map(|n| n.max(0) as u32),
    })
}

/// `((main-num . main-den) (grace-num . grace-den))`.
fn moment_from_items(items: &[Sexpr]) -> ProbeMoment {
    let pair = |sexpr: Option<&Sexpr>| -> Rational {
        match sexpr {
            Some(Sexpr::Pair(num, den)) => {
                let num = as_i64(num).unwrap_or(0);
                let den = as_i64(den).unwrap_or(1);
                if den == 0 {
                    Rational::from_integer(0)
                } else {
                    Rational::new(num, den)
                }
            }
            _ => Rational::from_integer(0),
        }
    };
    ProbeMoment {
        main: pair(items.first()),
        grace: pair(items.get(1)),
    }
}

/// `(x-extent (NUM . NUM))` when present, `(x-extent . #f)` when not — never the ambiguous
/// three-token `(x-extent NUM . NUM)` improper-list form, which this reader's dotted-pair handling
/// does not attempt to fold correctly (see [`parse_list_tail`]'s single-item restriction).
fn geometry_from_items(items: &[Sexpr]) -> RawGeometry {
    let extent = |key: &str| -> Option<(f64, f64)> {
        match assoc(items, key)? {
            Assoc::List([Sexpr::Pair(left, right)]) => Some((as_f64(left)?, as_f64(right)?)),
            _ => None,
        }
    };
    let offset = |key: &str| -> f64 { assoc_scalar(items, key).and_then(as_f64).unwrap_or(0.0) };
    RawGeometry {
        x_extent: extent("x-extent"),
        y_extent: extent("y-extent"),
        x_offset: offset("x-offset"),
        y_offset: offset("y-offset"),
    }
}

/// `(name PAYLOAD)`, where `PAYLOAD` is `(TAG . value)` for a scalar tag, the bare symbol
/// `unrepresentable`, or `(pair PAYLOAD PAYLOAD)` for a nested pair — see the module
/// documentation's note on why every entry is one of these two clean shapes and never a mixed
/// improper list.
fn property_from_sexpr(sexpr: &Sexpr) -> Option<(String, PropertyValue)> {
    let items = as_list(sexpr)?;
    let [Sexpr::Symbol(name), payload] = items else {
        return None;
    };
    Some((name.clone(), value_from_payload(payload)?))
}

fn value_from_payload(payload: &Sexpr) -> Option<PropertyValue> {
    match payload {
        Sexpr::Symbol(s) if s == "unrepresentable" => Some(PropertyValue::Unrepresentable),
        Sexpr::Pair(tag, value) => match as_symbol(tag)? {
            "number" => Some(PropertyValue::Number(as_f64(value)?)),
            "symbol" => Some(PropertyValue::Symbol(as_symbol(value)?.to_owned())),
            "bool" => Some(PropertyValue::Bool(as_bool(value)?)),
            "string" => Some(PropertyValue::Str(as_str(value)?.to_owned())),
            "callback" => Some(PropertyValue::Callback(as_str(value)?.to_owned())),
            // An unrecognised tag from a newer probe version: skip this one property rather than
            // the whole record, per the design.
            _ => None,
        },
        Sexpr::List(items) => match items.as_slice() {
            [Sexpr::Symbol(tag), car, cdr] if tag == "pair" => Some(PropertyValue::Pair(
                Box::new(value_from_payload(car)?),
                Box::new(value_from_payload(cdr)?),
            )),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn sample_header() -> String {
        r#"(header (format-version . 1) (lilypond-version . "2.26.0") (probe-version . "1") (generated-at . "2026-08-08T00:00:00Z"))"#.to_owned()
    }

    fn sample_record() -> String {
        r#"(grob (id (type . "NoteHead") (context "Voice=one" "Staff") (moment (1 . 4) (0 . 1)) (ordinal . 0) (piece . #f)) (interfaces "note-head-interface") (cause . "Voice") (page . 1) (system . 0) (geometry (x-extent (-0.1 . 0.9)) (y-extent (-0.5 . 0.5)) (x-offset . 12.3) (y-offset . -4.5)) (properties (thickness (number . 0.1)) (color (symbol . black)) (visible (bool . #t)) (label (string . "hi")) (cb (callback . "proc")) (weird unrepresentable)))"#.to_owned()
    }

    #[test]
    fn a_well_formed_manifest_reads_header_and_records() {
        let text = format!("{}\n{}\n", sample_header(), sample_record());
        let (header, reader) = ManifestReader::new(text.as_bytes()).unwrap();
        assert_eq!(header.format_version, 1);
        assert_eq!(header.lilypond_version, "2.26.0");

        let records: Vec<_> = reader.records().collect();
        assert_eq!(records.len(), 1);
        let record = records[0].as_ref().unwrap();
        assert_eq!(record.id.grob_type, "NoteHead");
        assert_eq!(record.id.context_path, vec!["Voice=one", "Staff"]);
        assert_eq!(record.id.moment.main, Rational::new(1, 4));
        assert_eq!(record.id.piece, None);
        assert_eq!(record.page, 1);
        assert_eq!(record.system, Some(0));
        assert_eq!(record.cause_context.as_deref(), Some("Voice"));
        assert_eq!(record.geometry.x_extent, Some((-0.1, 0.9)));
        // A probe-version-1 manifest predates `staff-space-points`/`obj-id`/`x-parent-obj-id`/
        // `y-parent-obj-id` entirely: forward compatibility means this must read best-effort,
        // never fail the record, with a legitimately absent value rather than a fabricated one.
        assert_eq!(header.staff_space_points, None);
        assert_eq!(record.obj_id, 0);
        assert_eq!(record.x_parent_obj_id, None);
        assert_eq!(record.y_parent_obj_id, None);
        assert_eq!(
            record.properties,
            vec![
                ("thickness".to_owned(), PropertyValue::Number(0.1)),
                (
                    "color".to_owned(),
                    PropertyValue::Symbol("black".to_owned())
                ),
                ("visible".to_owned(), PropertyValue::Bool(true)),
                ("label".to_owned(), PropertyValue::Str("hi".to_owned())),
                ("cb".to_owned(), PropertyValue::Callback("proc".to_owned())),
                ("weird".to_owned(), PropertyValue::Unrepresentable),
            ]
        );
    }

    #[test]
    fn an_empty_manifest_is_reported_as_empty_not_a_panic() {
        let err = ManifestReader::new("".as_bytes()).unwrap_err();
        assert!(matches!(err, ManifestError::Empty));
    }

    #[test]
    fn a_manifest_truncated_mid_record_yields_every_complete_record_first() {
        let text = format!(
            "{}\n{}\n(grob (id (type . \"Stem\"",
            sample_header(),
            sample_record()
        );
        let (_header, reader) = ManifestReader::new(text.as_bytes()).unwrap();
        let records: Vec<_> = reader.records().collect();
        assert_eq!(records.len(), 2);
        assert!(records[0].is_ok());
        assert!(matches!(records[1], Err(ManifestError::Truncated)));
    }

    #[test]
    fn a_record_from_an_unrecognised_future_format_version_is_read_best_effort() {
        let header = r#"(header (format-version . 99) (lilypond-version . "9.9.9") (probe-version . "9") (generated-at . "later") (a-future-field . 42))"#;
        let text = format!("{header}\n{}\n", sample_record());
        let (header, reader) = ManifestReader::new(text.as_bytes()).unwrap();
        assert_eq!(header.format_version, 99);
        let records: Vec<_> = reader.records().collect();
        assert_eq!(records.len(), 1);
        assert!(records[0].is_ok());
    }

    #[test]
    fn an_empty_manifest_body_after_a_header_yields_no_records_and_no_panic() {
        let text = format!("{}\n", sample_header());
        let (_header, reader) = ManifestReader::new(text.as_bytes()).unwrap();
        assert!(reader.records().collect::<Vec<_>>().is_empty());
    }

    #[test]
    fn a_property_with_an_unrecognised_tag_is_skipped_not_fatal() {
        let record = r#"(grob (id (type . "X") (context "Staff") (moment (0 . 1) (0 . 1)) (ordinal . 0) (piece . #f)) (interfaces) (cause . #f) (page . 1) (system . #f) (geometry (x-extent . #f) (y-extent . #f) (x-offset . 0) (y-offset . 0)) (properties (mystery (future-tag . 1)) (known (number . 2.0))))"#;
        let text = format!("{}\n{record}\n", sample_header());
        let (_header, reader) = ManifestReader::new(text.as_bytes()).unwrap();
        let records: Vec<_> = reader.records().collect();
        let record = records[0].as_ref().unwrap();
        assert_eq!(
            record.properties,
            vec![("known".to_owned(), PropertyValue::Number(2.0))]
        );
    }

    #[test]
    fn a_grob_with_no_captured_context_falls_back_to_the_unattached_sentinel() {
        let record = r#"(grob (id (type . "StaffSymbol") (context) (moment (0 . 1) (0 . 1)) (ordinal . 0) (piece . #f)) (interfaces) (cause . #f) (page . 1) (system . #f) (geometry (x-extent . #f) (y-extent . #f) (x-offset . 0) (y-offset . 0)) (properties))"#;
        let text = format!("{}\n{record}\n", sample_header());
        let (_header, reader) = ManifestReader::new(text.as_bytes()).unwrap();
        let records: Vec<_> = reader.records().collect();
        let record = records[0].as_ref().unwrap();
        assert_eq!(record.id.context_path, vec![UNATTACHED_CONTEXT.to_owned()]);
    }

    #[test]
    fn a_nested_pair_property_value_round_trips() {
        let record = r#"(grob (id (type . "X") (context "Staff") (moment (0 . 1) (0 . 1)) (ordinal . 0) (piece . #f)) (interfaces) (cause . #f) (page . 1) (system . #f) (geometry (x-extent . #f) (y-extent . #f) (x-offset . 0) (y-offset . 0)) (properties (position (pair (number . 1) (number . 2)))))"#;
        let text = format!("{}\n{record}\n", sample_header());
        let (_header, reader) = ManifestReader::new(text.as_bytes()).unwrap();
        let records: Vec<_> = reader.records().collect();
        let record = records[0].as_ref().unwrap();
        assert_eq!(
            record.properties,
            vec![(
                "position".to_owned(),
                PropertyValue::Pair(
                    Box::new(PropertyValue::Number(1.0)),
                    Box::new(PropertyValue::Number(2.0))
                )
            )]
        );
    }

    #[test]
    fn a_probe_version_2_header_carries_the_staff_space_in_points() {
        let header = r#"(header (format-version . 2) (lilypond-version . "2.26.0") (probe-version . "2") (generated-at . "2026-08-09T00:00:00Z") (staff-space-points . 5.0))"#;
        let text = format!("{header}\n");
        let (header, _reader) = ManifestReader::new(text.as_bytes()).unwrap();
        assert_eq!(header.format_version, 2);
        assert_eq!(header.staff_space_points, Some(5.0));
    }

    #[test]
    fn a_probe_version_2_record_s_parent_obj_ids_resolve_when_present_and_none_when_false() {
        let header = r#"(header (format-version . 2) (lilypond-version . "2.26.0") (probe-version . "2") (generated-at . "later") (staff-space-points . 5.0))"#;
        let parent_record = r#"(grob (id (type . "NoteColumn") (context "Voice=one" "Staff") (moment (0 . 1) (0 . 1)) (ordinal . 0) (piece . #f)) (interfaces) (cause . #f) (page . 0) (system . #f) (geometry (x-extent . #f) (y-extent . #f) (x-offset . 0) (y-offset . 0)) (properties) (obj-id . 7) (x-parent-obj-id . #f) (y-parent-obj-id . #f))"#;
        let child_record = r#"(grob (id (type . "NoteHead") (context "Voice=one" "Staff") (moment (0 . 1) (0 . 1)) (ordinal . 0) (piece . #f)) (interfaces) (cause . #f) (page . 0) (system . #f) (geometry (x-extent . #f) (y-extent . #f) (x-offset . 0) (y-offset . 0)) (properties) (obj-id . 12) (x-parent-obj-id . 7) (y-parent-obj-id . 7))"#;
        let text = format!("{header}\n{parent_record}\n{child_record}\n");
        let (_header, reader) = ManifestReader::new(text.as_bytes()).unwrap();
        let records: Vec<_> = reader.records().map(Result::unwrap).collect();
        assert_eq!(records[0].obj_id, 7);
        assert_eq!(records[0].x_parent_obj_id, None);
        assert_eq!(records[1].obj_id, 12);
        assert_eq!(records[1].x_parent_obj_id, Some(7));
        assert_eq!(records[1].y_parent_obj_id, Some(7));
    }
}
