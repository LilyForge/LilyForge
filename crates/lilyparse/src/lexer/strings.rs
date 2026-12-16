// SPDX-License-Identifier: MIT OR Apache-2.0

//! Finding the end of a quoted string — LilyPond-mode or Scheme-mode.
//!
//! **Owns**: [`scan_quoted`], the one rule both [`super::Mode::String`] and
//! [`super::Mode::SchemeString`] use to find a string's terminator.
//!
//! # One boundary rule for two different escape tables
//!
//! `docs/LILYPOND-GRAMMAR.md` §5.2 establishes that LilyPond-mode and Scheme-mode strings decode
//! escapes differently (LilyPond leaves an unrecognised `\X` as two literal characters; Guile's own
//! reader is stricter about some escapes, such as `\x`, and can reject them outright). This crate
//! does not decode string content at all — per `docs/LILYPOND-GRAMMAR.md` §5.2's closing note and
//! this crate's *Error handling* boundary, escape **meaning** is not the lexer's concern. What the
//! lexer must get right is **where the string ends**, and for that purpose a single rule suffices
//! for both dialects, because both agree that a backslash escapes exactly the next character,
//! whatever it is: `\"` never closes the string, and `\\` never becomes a lone backslash that could
//! pair with a following `"` to look like an escaped quote. That is the only property
//! boundary-finding needs, and it holds regardless of which dialect's *meaning* table applies to
//! the two characters once decoded — a job left entirely to the parser and the semantic model.

/// Scan a quoted string starting at `start`, which must be the index of the opening `"`.
///
/// Returns `(end, terminated)`: `end` is one past the closing `"` if `terminated` is `true`, or
/// `source.len()` (end of input) if `terminated` is `false`. A literal, un-escaped newline inside
/// the quotes is ordinary content, never a terminator on its own — `docs/LILYPOND-GRAMMAR.md` §5.2
/// verifies a real multi-line string compiles.
///
/// # Panics
///
/// None. `start` past `source.len()` returns `(source.len(), false)` rather than indexing out of
/// bounds.
pub(crate) fn scan_quoted(source: &str, start: usize) -> (usize, bool) {
    if start >= source.len() {
        return (source.len(), false);
    }
    // Skip the opening quote itself; the caller has already established it is there.
    let mut chars = source[start..].char_indices();
    let Some((_, opening)) = chars.next() else {
        return (source.len(), false);
    };
    debug_assert_eq!(opening, '"');
    let mut pos = start + opening.len_utf8();

    loop {
        let Some(ch) = source[pos..].chars().next() else {
            return (source.len(), false);
        };
        match ch {
            '"' => return (pos + 1, true),
            '\\' => {
                pos += 1;
                // The escaped character, whatever it is — including another backslash or a
                // quote — is consumed unconditionally and never terminates the string. If the
                // backslash is the very last byte of input, there is no character to skip and
                // the next loop iteration correctly reports "unterminated" via the `None` arm.
                if let Some(escaped) = source[pos..].chars().next() {
                    pos += escaped.len_utf8();
                }
            }
            other => pos += other.len_utf8(),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn a_simple_string_closes_at_the_matching_quote() {
        let src = r#""abc" tail"#;
        let (end, terminated) = scan_quoted(src, 0);
        assert!(terminated);
        assert_eq!(&src[..end], r#""abc""#);
    }

    #[test]
    fn an_escaped_quote_does_not_terminate() {
        let src = r#""a\"b" tail"#;
        let (end, terminated) = scan_quoted(src, 0);
        assert!(terminated);
        assert_eq!(&src[..end], r#""a\"b""#);
    }

    #[test]
    fn an_unrecognised_escape_still_finds_the_real_terminator() {
        // `\x` is not decoded here at all — only its effect on terminator-finding matters.
        let src = r#""a\xb" tail"#;
        let (end, terminated) = scan_quoted(src, 0);
        assert!(terminated);
        assert_eq!(&src[..end], r#""a\xb""#);
    }

    #[test]
    fn an_unterminated_string_reports_end_of_input() {
        let src = "\"abc";
        let (end, terminated) = scan_quoted(src, 0);
        assert!(!terminated);
        assert_eq!(end, src.len());
    }

    #[test]
    fn a_trailing_backslash_at_eof_does_not_panic() {
        let src = "\"abc\\";
        let (end, terminated) = scan_quoted(src, 0);
        assert!(!terminated);
        assert_eq!(end, src.len());
    }

    #[test]
    fn a_literal_newline_is_ordinary_content() {
        let src = "\"line one\nline two\" tail";
        let (end, terminated) = scan_quoted(src, 0);
        assert!(terminated);
        assert_eq!(&src[..end], "\"line one\nline two\"");
    }

    #[test]
    fn non_ascii_content_is_handled_by_byte_length_not_char_count() {
        let src = "\"café\" tail";
        let (end, terminated) = scan_quoted(src, 0);
        assert!(terminated);
        assert_eq!(&src[..end], "\"café\"");
    }
}
