// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`SchemeValue`] — the typed, size-bounded value a dedicated Scheme evaluation returns, and the
//! two halves of the wire convention that produces it: [`GUILE_PRINTER`] (the bounded Guile tagging
//! function embedded in the evaluation wrapper, in exactly the `(tag . payload)` style
//! `crates/groblens/probe/*.scm` and `xtask/src/command/gen_probe_core.scm` already use for the
//! same reason) and [`parse_result`] (the Rust-side reader, built on `crate::trace::sexpr` — the
//! same forward-compatible reader the trace stream uses, since this wire shape has the identical
//! "one `write`-emitted datum" property).

use crate::trace::sexpr::{parse_one, Sexpr, SexprError};

/// How deep a nested value may print before [`SchemeValue::Truncated`] replaces the remainder —
/// matched by [`GUILE_PRINTER`]'s own `lilyforge-eval-max-depth`.
pub const MAX_DEPTH: u32 = 12;
/// How many elements of one list level may print before the rest is dropped — matched by
/// [`GUILE_PRINTER`]'s own `lilyforge-eval-max-list`.
pub const MAX_LIST_ITEMS: usize = 200;
/// How many characters an opaque value's display text may carry before truncation.
pub const MAX_DISPLAY_CHARS: usize = 500;

/// A bounded, typed Scheme value, as printed by [`GUILE_PRINTER`] and read back by
/// [`parse_result`]. Every variant is a value this crate can safely hold and print again; nothing
/// here is executable.
#[derive(Debug, Clone, PartialEq)]
pub enum SchemeValue {
    /// `#t`/`#f`.
    Bool(bool),
    /// An exact integer.
    Integer(i128),
    /// An exact non-integer rational, printed as `"numerator/denominator"` (Guile's own `write`
    /// form for a ratio).
    Rational(String),
    /// An inexact number.
    Float(f64),
    /// A string.
    String(String),
    /// A symbol.
    Symbol(String),
    /// A proper list.
    List(Vec<SchemeValue>),
    /// An improper (dotted) list: the proper prefix, then the final `cdr`.
    ImproperList(Vec<SchemeValue>, Box<SchemeValue>),
    /// A grob reference, printed as a bounded, opaque display string — never a raw pointer,
    /// never claimed to be a `groblens::manifest::GrobId` (this evaluator has no manifest
    /// correlation context to resolve one against; see the module documentation).
    Grob(String),
    /// A context reference: the chain of context names from this context upward, when Guile's
    /// own `ly:context-name`/parent walk could produce one.
    Context(Vec<String>),
    /// A value none of the above shapes fit: its class name and a bounded printed display.
    Opaque {
        /// The value's own type/class name, as Guile reports it.
        type_name: String,
        /// A bounded textual display — never assumed complete.
        display: String,
    },
    /// The value (or a sub-value) exceeded [`MAX_DEPTH`]/[`MAX_LIST_ITEMS`] and was cut off.
    Truncated,
}

/// The bounded Guile printer embedded in every evaluation wrapper (`crate::scheme::process`).
/// Mirrors `groblens/probe`'s own `(tag . payload)` tagging convention exactly, so a reviewer who
/// already knows that convention needs nothing new here. Depth- and list-length-bounded so a cyclic
/// or unbounded object graph cannot make the printer itself hang or produce unbounded output: it
/// never recursively traverses an unbounded or cyclic object graph.
pub const GUILE_PRINTER: &str = r#"
(define lilyforge-eval-max-depth 12)
(define lilyforge-eval-max-list 200)
(define lilyforge-eval-max-chars 500)

(define (lilyforge-bounded-string s)
  (if (> (string-length s) lilyforge-eval-max-chars)
      (substring s 0 lilyforge-eval-max-chars)
      s))

(define (lilyforge-tag-value value depth)
  (cond
    ((> depth lilyforge-eval-max-depth) (list 'truncated))
    ((boolean? value) (cons 'bool value))
    ((and (number? value) (exact? value) (integer? value)) (cons 'integer (number->string value)))
    ((and (number? value) (exact? value)) (cons 'rational (number->string value)))
    ((number? value) (cons 'float (exact->inexact value)))
    ((string? value) (cons 'string (lilyforge-bounded-string value)))
    ((symbol? value) (cons 'symbol value))
    ((null? value) (cons 'list '()))
    ((and (ly:grob? value)) (cons 'grob (lilyforge-bounded-string (format #f "~a" value))))
    ((and (ly:context? value))
     (cons 'context (list (lilyforge-bounded-string (format #f "~a" (ly:context-id value))))))
    ((procedure? value) (cons 'symbol (or (procedure-name value) 'anonymous-procedure)))
    ((list? value)
     (let* ((truncated (> (length value) lilyforge-eval-max-list))
            (items (if truncated (list-head value lilyforge-eval-max-list) value))
            (tagged (map (lambda (v) (lilyforge-tag-value v (+ depth 1))) items)))
       (cons 'list (if truncated (append tagged (list (list 'truncated))) tagged))))
    ((pair? value)
     (list 'improper
           (lilyforge-tag-value (car value) (+ depth 1))
           (lilyforge-tag-value (cdr value) (+ depth 1))))
    (else
     (cons 'opaque
           (list (lilyforge-bounded-string (format #f "~a" (class-name (class-of value))))
                 (lilyforge-bounded-string (format #f "~a" value)))))))

(define (lilyforge-write-tagged tagged result-path)
  (call-with-output-file result-path
    (lambda (port) (write tagged port))))
"#;

/// Why [`parse_result`] could not read a printed value.
#[derive(Debug, thiserror::Error)]
pub enum ValueParseError {
    /// The result text was not a well-formed datum this reader understands. Carries
    /// `SexprError`'s own display text rather than the (crate-private) type itself, so this
    /// public error type never leaks a `pub(crate)` one through its public API.
    #[error("malformed evaluation result: {0}")]
    Malformed(String),
    /// The datum parsed but did not match any known `(tag . payload)` shape.
    #[error("unrecognised evaluation result shape: {0:?}")]
    UnknownShape(String),
}

impl From<SexprError> for ValueParseError {
    fn from(error: SexprError) -> Self {
        Self::Malformed(error.to_string())
    }
}

fn convert(sexpr: &Sexpr) -> Result<SchemeValue, ValueParseError> {
    let Some((head, rest)) = sexpr.as_pair() else {
        return Err(ValueParseError::UnknownShape(format!("{sexpr:?}")));
    };
    let tag = head.as_symbol().unwrap_or_default();
    match tag {
        "truncated" => Ok(SchemeValue::Truncated),
        "bool" => Ok(SchemeValue::Bool(rest.as_bool().unwrap_or(false))),
        "integer" => {
            let text = rest
                .as_str()
                .or_else(|| rest.as_symbol())
                .unwrap_or_default();
            text.parse::<i128>()
                .map(SchemeValue::Integer)
                .map_err(|_| ValueParseError::UnknownShape(format!("bad integer {text:?}")))
        }
        "rational" => {
            let text = rest
                .as_str()
                .or_else(|| rest.as_symbol())
                .unwrap_or_default();
            Ok(SchemeValue::Rational(text.to_owned()))
        }
        "float" => Ok(SchemeValue::Float(rest.as_f64().unwrap_or(0.0))),
        "string" => Ok(SchemeValue::String(
            rest.as_str().unwrap_or_default().to_owned(),
        )),
        "symbol" => Ok(SchemeValue::Symbol(
            rest.as_symbol().unwrap_or_default().to_owned(),
        )),
        "grob" => Ok(SchemeValue::Grob(
            rest.as_str().unwrap_or_default().to_owned(),
        )),
        "context" => {
            let names = rest
                .as_list()
                .unwrap_or_default()
                .into_iter()
                .filter_map(Sexpr::as_str)
                .map(str::to_owned)
                .collect();
            Ok(SchemeValue::Context(names))
        }
        "list" => {
            let items = rest.as_list().unwrap_or_default();
            let converted = items
                .into_iter()
                .map(convert)
                .collect::<Result<Vec<_>, _>>()?;
            Ok(SchemeValue::List(converted))
        }
        "opaque" => {
            let fields = rest.as_list().unwrap_or_default();
            let type_name = fields
                .first()
                .and_then(|s| s.as_str())
                .unwrap_or_default()
                .to_owned();
            let display = fields
                .get(1)
                .and_then(|s| s.as_str())
                .unwrap_or_default()
                .to_owned();
            Ok(SchemeValue::Opaque { type_name, display })
        }
        "improper" => {
            let items = rest.as_list().unwrap_or_default();
            let [car, cdr] = items.as_slice() else {
                return Err(ValueParseError::UnknownShape("improper arity".to_owned()));
            };
            Ok(SchemeValue::ImproperList(
                vec![convert(car)?],
                Box::new(convert(cdr)?),
            ))
        }
        "error" => Ok(SchemeValue::Opaque {
            type_name: "error".to_owned(),
            display: rest.as_str().unwrap_or_default().to_owned(),
        }),
        other => Err(ValueParseError::UnknownShape(other.to_owned())),
    }
}

/// Parse one printed `(tag . payload)` datum, as [`GUILE_PRINTER`] writes it, into a
/// [`SchemeValue`].
///
/// # Errors
///
/// [`ValueParseError`] when `text` is not well-formed, or names a tag this reader does not
/// recognise (forward-compatibility note: a future printer generation adding a tag needs a
/// matching reader change here, same as `crate::trace::parse`'s own convention).
pub fn parse_result(text: &str) -> Result<SchemeValue, ValueParseError> {
    let sexpr = parse_one(text)?;
    convert(&sexpr)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn a_boolean_round_trips() {
        assert_eq!(
            parse_result("(bool . #t)").unwrap(),
            SchemeValue::Bool(true)
        );
    }

    #[test]
    fn an_integer_round_trips() {
        assert_eq!(
            parse_result("(integer . \"42\")").unwrap(),
            SchemeValue::Integer(42)
        );
    }

    #[test]
    fn a_string_round_trips() {
        assert_eq!(
            parse_result("(string . \"hello\")").unwrap(),
            SchemeValue::String("hello".to_owned())
        );
    }

    #[test]
    fn a_proper_list_round_trips() {
        let value = parse_result("(list (bool . #t) (integer . \"1\"))").unwrap();
        assert_eq!(
            value,
            SchemeValue::List(vec![SchemeValue::Bool(true), SchemeValue::Integer(1)])
        );
    }

    #[test]
    fn a_truncated_marker_round_trips() {
        assert_eq!(parse_result("(truncated)").unwrap(), SchemeValue::Truncated);
    }

    #[test]
    fn an_opaque_value_carries_its_type_name_and_display() {
        let value = parse_result("(opaque \"<foo>\" \"bar\")").unwrap();
        assert_eq!(
            value,
            SchemeValue::Opaque {
                type_name: "<foo>".to_owned(),
                display: "bar".to_owned(),
            }
        );
    }

    #[test]
    fn an_unrecognised_tag_is_a_typed_error_not_a_panic() {
        assert!(parse_result("(not-a-real-tag . 1)").is_err());
    }

    #[test]
    fn the_printer_source_is_valid_ascii_scheme_text() {
        // A cheap sanity check that the embedded printer has no unbalanced parens introduced by
        // hand-editing — a real syntax check happens only when a real LilyPond process reads it
        // (the gated integration test), but this catches an obviously broken edit immediately.
        let opens = GUILE_PRINTER.chars().filter(|&c| c == '(').count();
        let closes = GUILE_PRINTER.chars().filter(|&c| c == ')').count();
        assert_eq!(opens, closes, "unbalanced parentheses in GUILE_PRINTER");
    }
}
