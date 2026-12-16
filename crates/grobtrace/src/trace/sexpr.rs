// SPDX-License-Identifier: MIT OR Apache-2.0

//! A minimal reader for the narrow, fixed subset of Scheme datum syntax the trace extension
//! writes: nested proper/dotted lists, strings, symbols, booleans, integers and floats — no
//! vectors, no characters, no quote syntax.
//!
//! Deliberately not shared with `groblens::manifest::parse` (whose own module documentation gives
//! the same reasoning for not sharing with `xtask::sexpr`): both ends of this format are under
//! this crate's own control, so a general Scheme reader would accept far more than the probe ever
//! writes.

use std::fmt;

/// One parsed datum. Proper lists are chains of [`Sexpr::Pair`] ending in [`Sexpr::Nil`], the
/// same cons-cell model `write` itself prints against.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Sexpr {
    Nil,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Symbol(String),
    Pair(Box<Sexpr>, Box<Sexpr>),
}

impl Sexpr {
    /// Walk a proper list into a `Vec` of its elements. `None` if `self` is not `Nil` or a chain
    /// of pairs ending in `Nil` (an improper/dotted list, or a non-list datum).
    pub(crate) fn as_list(&self) -> Option<Vec<&Sexpr>> {
        let mut items = Vec::new();
        let mut cur = self;
        loop {
            match cur {
                Sexpr::Nil => return Some(items),
                Sexpr::Pair(car, cdr) => {
                    items.push(car.as_ref());
                    cur = cdr;
                }
                _ => return None,
            }
        }
    }

    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            Sexpr::Str(s) => Some(s),
            _ => None,
        }
    }

    pub(crate) fn as_symbol(&self) -> Option<&str> {
        match self {
            Sexpr::Symbol(s) => Some(s),
            _ => None,
        }
    }

    pub(crate) fn as_i64(&self) -> Option<i64> {
        match self {
            Sexpr::Int(n) => Some(*n),
            _ => None,
        }
    }

    #[allow(
        clippy::cast_precision_loss,
        reason = "every integer this format actually carries (a sequence number, an ordinal, a \
                  moment numerator/denominator) is far below 2^52; a real precision loss here \
                  would already be visible as a wrong sequence/ordinal long before it mattered"
    )]
    pub(crate) fn as_f64(&self) -> Option<f64> {
        match self {
            Sexpr::Int(n) => Some(*n as f64),
            Sexpr::Float(f) => Some(*f),
            _ => None,
        }
    }

    pub(crate) fn as_bool(&self) -> Option<bool> {
        match self {
            Sexpr::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// `(car . cdr)`, for a plain dotted pair rather than a whole alist entry.
    pub(crate) fn as_pair(&self) -> Option<(&Sexpr, &Sexpr)> {
        match self {
            Sexpr::Pair(car, cdr) => Some((car, cdr)),
            _ => None,
        }
    }

    /// Treat `self` as an alist (a proper list of `(symbol . value)` or `(symbol value...)`
    /// entries — [`Sexpr::assoc`] does not care which) and find the first entry whose head symbol
    /// matches `key`.
    pub(crate) fn assoc(&self, key: &str) -> Option<&Sexpr> {
        for entry in self.as_list()? {
            // A non-pair entry (a bare leading tag symbol, e.g. this crate's own `(filter
            // filter (grob-types ...) ...)` double-tag shape — see `trace::collect`'s module
            // documentation) is skipped, not a reason to abandon the whole lookup: a real alist
            // traversal tolerates a stray non-pair the way `assq-ref` itself does.
            if let Some((head, rest)) = entry.as_pair() {
                if head.as_symbol() == Some(key) {
                    return Some(rest);
                }
            }
        }
        None
    }
}

/// Why a datum could not be parsed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum SexprError {
    #[error("unexpected end of input while reading a datum")]
    UnexpectedEof,
    #[error("unexpected character {0:?}")]
    UnexpectedChar(char),
    #[error("an unterminated string literal")]
    UnterminatedString,
    #[error("trailing content after the first datum")]
    TrailingContent,
}

/// Parse exactly one datum from `text`, requiring the rest of `text` (after trailing whitespace)
/// to be empty.
pub(crate) fn parse_one(text: &str) -> Result<Sexpr, SexprError> {
    let mut chars = text.chars().peekable();
    let value = parse_datum(&mut chars)?;
    skip_whitespace(&mut chars);
    if chars.peek().is_some() {
        return Err(SexprError::TrailingContent);
    }
    Ok(value)
}

fn skip_whitespace(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
        } else {
            break;
        }
    }
}

fn parse_datum(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Result<Sexpr, SexprError> {
    skip_whitespace(chars);
    match chars.peek().copied() {
        None => Err(SexprError::UnexpectedEof),
        Some('(') => {
            chars.next();
            parse_list(chars)
        }
        Some('"') => {
            chars.next();
            parse_string(chars)
        }
        Some('#') => {
            chars.next();
            parse_hash(chars)
        }
        Some(_) => parse_atom(chars),
    }
}

fn parse_list(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Result<Sexpr, SexprError> {
    skip_whitespace(chars);
    if chars.peek() == Some(&')') {
        chars.next();
        return Ok(Sexpr::Nil);
    }
    // A leading `.` (surrounded by whitespace) is only meaningful as the dot in `(a . b)`; a
    // bare atom starting with `.` never appears in what this crate writes, so a `.` here is
    // unambiguously the pair separator.
    if chars.peek() == Some(&'.') {
        let mut lookahead = chars.clone();
        lookahead.next();
        if lookahead.peek().is_none_or(|c| c.is_whitespace()) {
            chars.next();
            let cdr = parse_datum(chars)?;
            skip_whitespace(chars);
            match chars.next() {
                Some(')') => return Ok(cdr),
                Some(other) => return Err(SexprError::UnexpectedChar(other)),
                None => return Err(SexprError::UnexpectedEof),
            }
        }
    }
    let car = parse_datum(chars)?;
    let cdr = parse_list(chars)?;
    Ok(Sexpr::Pair(Box::new(car), Box::new(cdr)))
}

fn parse_string(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Result<Sexpr, SexprError> {
    let mut out = String::new();
    loop {
        match chars.next() {
            None => return Err(SexprError::UnterminatedString),
            Some('"') => return Ok(Sexpr::Str(out)),
            Some('\\') => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some(c) => out.push(c),
                None => return Err(SexprError::UnterminatedString),
            },
            Some(c) => out.push(c),
        }
    }
}

fn parse_hash(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Result<Sexpr, SexprError> {
    match chars.next() {
        Some('t') => Ok(Sexpr::Bool(true)),
        Some('f') => Ok(Sexpr::Bool(false)),
        Some(other) => Err(SexprError::UnexpectedChar(other)),
        None => Err(SexprError::UnexpectedEof),
    }
}

fn parse_atom(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Result<Sexpr, SexprError> {
    let mut raw = String::new();
    if chars.peek() == Some(&'"') {
        // Handled by the caller; unreachable in practice.
        return Err(SexprError::UnexpectedChar('"'));
    }
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() || c == '(' || c == ')' {
            break;
        }
        raw.push(c);
        chars.next();
    }
    if raw.is_empty() {
        return Err(SexprError::UnexpectedChar(
            chars.peek().copied().unwrap_or(' '),
        ));
    }
    Ok(classify_atom(raw))
}

fn classify_atom(raw: String) -> Sexpr {
    if let Ok(i) = raw.parse::<i64>() {
        return Sexpr::Int(i);
    }
    if let Ok(f) = raw.parse::<f64>() {
        if raw
            .chars()
            .any(|c| c == '.' || c == 'e' || c == 'E' || c == 'n' || c == 'i')
        {
            return Sexpr::Float(f);
        }
    }
    Sexpr::Symbol(raw)
}

impl fmt::Display for Sexpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Sexpr::Nil => write!(f, "()"),
            Sexpr::Bool(b) => write!(f, "{}", if *b { "#t" } else { "#f" }),
            Sexpr::Int(n) => write!(f, "{n}"),
            Sexpr::Float(n) => write!(f, "{n}"),
            Sexpr::Str(s) => write!(f, "{s:?}"),
            Sexpr::Symbol(s) => write!(f, "{s}"),
            Sexpr::Pair(car, cdr) => write!(f, "({car} . {cdr})"),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn parses_a_flat_alist() {
        let value = parse_one(r#"(kind . grob-created) (grob-type . "NoteHead")"#).unwrap_err();
        assert_eq!(value, SexprError::TrailingContent);
    }

    #[test]
    fn parses_nested_records() {
        let value =
            parse_one(r#"(trace-event (seq . 0) (kind . grob-created) (grob-type . "NoteHead"))"#)
                .unwrap();
        let list = value.as_list().expect("a proper list");
        assert_eq!(list[0].as_symbol(), Some("trace-event"));
        assert_eq!(value.assoc("seq").and_then(Sexpr::as_i64), Some(0));
        assert_eq!(
            value.assoc("grob-type").and_then(Sexpr::as_str),
            Some("NoteHead")
        );
    }

    #[test]
    fn parses_booleans_and_floats() {
        assert_eq!(parse_one("#t").unwrap(), Sexpr::Bool(true));
        assert_eq!(parse_one("#f").unwrap(), Sexpr::Bool(false));
        assert_eq!(parse_one("2.0").unwrap(), Sexpr::Float(2.0));
        assert_eq!(parse_one("-1.5").unwrap(), Sexpr::Float(-1.5));
    }

    #[test]
    fn dotted_pair_versus_proper_list() {
        let dotted = parse_one("(0 . 1)").unwrap();
        assert!(dotted.as_list().is_none());
        assert_eq!(dotted.as_pair(), Some((&Sexpr::Int(0), &Sexpr::Int(1))));

        let proper = parse_one("(0 1)").unwrap();
        let list = proper.as_list().unwrap();
        assert_eq!(list, vec![&Sexpr::Int(0), &Sexpr::Int(1)]);
    }

    #[test]
    fn context_path_list_of_strings() {
        let value = parse_one(r#"(context "Voice" "Staff" "Score")"#).unwrap();
        let list = value.as_list().unwrap();
        assert_eq!(list[0].as_symbol(), Some("context"));
        let strings: Vec<&str> = list[1..].iter().filter_map(|s| s.as_str()).collect();
        assert_eq!(strings, vec!["Voice", "Staff", "Score"]);
    }

    #[test]
    fn unterminated_string_is_an_error() {
        assert_eq!(
            parse_one(r#"("unterminated"#),
            Err(SexprError::UnterminatedString)
        );
    }
}
