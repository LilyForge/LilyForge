// SPDX-License-Identifier: MIT OR Apache-2.0

//! A minimal reader for the fixed, tagged S-expression shape `gen_builtins`'s Scheme probe emits.
//!
//! This is deliberately narrow: the probe never emits a dotted pair, a character literal, or a
//! quote shorthand, and every number the probe wants read back is written as a plain digit run
//! (never with `#e`/`#i` exactness prefixes) — so this reader supports exactly three shapes
//! (list, quoted string, bareword atom), not the whole of Scheme's `read` syntax. Reading is
//! deliberately not the inverse of Guile's full `write`; it is the inverse of *this crate's own*
//! normalised subset of it, produced by `PROBE_SCRIPT`'s `lilyforge-tag` helper
//! (see `gen_builtins`).

use anyhow::{bail, Result};

/// One S-expression, in the narrow shape described in this module's documentation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Sexpr {
    /// A bareword: a symbol, `#t`/`#f`, or a plain integer.
    Atom(String),
    /// A quoted string.
    Str(String),
    /// A parenthesised list.
    List(Vec<Sexpr>),
}

impl Sexpr {
    pub(crate) fn as_list(&self) -> Option<&[Sexpr]> {
        match self {
            Self::List(items) => Some(items),
            _ => None,
        }
    }

    pub(crate) fn as_atom(&self) -> Option<&str> {
        match self {
            Self::Atom(text) => Some(text),
            _ => None,
        }
    }

    /// This value read as a string, whether the probe wrote it as a Scheme string or a bareword
    /// (a symbol is content this crate wants as plain text just as often as a string is).
    pub(crate) fn as_text(&self) -> Option<&str> {
        match self {
            Self::Str(text) | Self::Atom(text) => Some(text),
            Self::List(_) => None,
        }
    }
}

/// Read the single top-level S-expression `input` contains, ignoring surrounding whitespace.
///
/// # Errors
///
/// Fails if `input` is not exactly one well-formed S-expression in this module's narrow shape.
pub(crate) fn parse_one(input: &str) -> Result<Sexpr> {
    let mut reader = Reader::new(input);
    let value = reader.read()?;
    reader.skip_ws();
    if reader.peek_char().is_some() {
        bail!("trailing content after the first s-expression");
    }
    Ok(value)
}

struct Reader<'a> {
    iter: std::iter::Peekable<std::str::CharIndices<'a>>,
}

impl<'a> Reader<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            iter: input.char_indices().peekable(),
        }
    }

    fn skip_ws(&mut self) {
        while let Some(&(_, c)) = self.iter.peek() {
            if c.is_whitespace() {
                self.iter.next();
            } else {
                break;
            }
        }
    }

    fn peek_char(&mut self) -> Option<char> {
        self.iter.peek().map(|&(_, c)| c)
    }

    fn read(&mut self) -> Result<Sexpr> {
        self.skip_ws();
        match self.peek_char() {
            Some('(') => self.read_list(),
            Some('"') => self.read_string(),
            Some(_) => self.read_atom(),
            None => bail!("unexpected end of input while reading an s-expression"),
        }
    }

    fn read_list(&mut self) -> Result<Sexpr> {
        self.iter.next(); // '('
        let mut items = Vec::new();
        loop {
            self.skip_ws();
            match self.peek_char() {
                Some(')') => {
                    self.iter.next();
                    break;
                }
                Some(_) => items.push(self.read()?),
                None => bail!("unterminated list in s-expression"),
            }
        }
        Ok(Sexpr::List(items))
    }

    fn read_string(&mut self) -> Result<Sexpr> {
        self.iter.next(); // opening quote
        let mut text = String::new();
        loop {
            match self.iter.next() {
                Some((_, '"')) => break,
                Some((_, '\\')) => match self.iter.next() {
                    Some((_, 'n')) => text.push('\n'),
                    Some((_, 't')) => text.push('\t'),
                    Some((_, other)) => text.push(other),
                    None => bail!("unterminated escape at end of string"),
                },
                Some((_, c)) => text.push(c),
                None => bail!("unterminated string in s-expression"),
            }
        }
        Ok(Sexpr::Str(text))
    }

    fn read_atom(&mut self) -> Result<Sexpr> {
        let mut text = String::new();
        while let Some(&(_, c)) = self.iter.peek() {
            if c.is_whitespace() || c == '(' || c == ')' {
                break;
            }
            text.push(c);
            self.iter.next();
        }
        if text.is_empty() {
            bail!("empty atom while reading an s-expression");
        }
        Ok(Sexpr::Atom(text))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn a_flat_list_of_atoms_and_strings_parses() {
        let parsed = parse_one(r#"(foo "bar baz" 3 #f)"#).unwrap();
        let items = parsed.as_list().unwrap();
        assert_eq!(items.len(), 4);
        assert_eq!(items[0].as_atom(), Some("foo"));
        assert_eq!(items[1].as_text(), Some("bar baz"));
        assert_eq!(items[2].as_atom(), Some("3"));
        assert_eq!(items[3].as_atom(), Some("#f"));
    }

    #[test]
    fn nested_lists_parse() {
        let parsed = parse_one("(a (b c) (d (e)))").unwrap();
        let items = parsed.as_list().unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(items[1].as_list().unwrap().len(), 2);
    }

    #[test]
    fn an_embedded_newline_in_a_string_is_kept_literally() {
        let parsed = parse_one("(\"line one\nline two\")").unwrap();
        let items = parsed.as_list().unwrap();
        assert_eq!(items[0].as_text(), Some("line one\nline two"));
    }

    #[test]
    fn an_escaped_quote_and_backslash_round_trip() {
        let parsed = parse_one(r#"("a \"quoted\" \\word")"#).unwrap();
        let items = parsed.as_list().unwrap();
        assert_eq!(items[0].as_text(), Some("a \"quoted\" \\word"));
    }

    #[test]
    fn trailing_content_is_refused() {
        assert!(parse_one("(a) (b)").is_err());
    }

    #[test]
    fn an_unterminated_list_is_refused() {
        assert!(parse_one("(a b").is_err());
    }
}
