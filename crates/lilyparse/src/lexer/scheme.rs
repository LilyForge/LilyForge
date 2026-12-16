// SPDX-License-Identifier: MIT OR Apache-2.0

//! The Scheme-reader-aware helpers finding 4 requires.
//!
//! **Owns**: pure, allocation-free boundary-finding functions over `&str` — a character literal's
//! payload, a block comment's matching close (nesting or not, the one rule behind both finding 1
//! and finding 2), and skipping exactly one Scheme datum (needed for `#;` datum comments).
//!
//! **Does not own**: interpreting what any of this *means*. Per ADR-0002, `lilyparse` never
//! evaluates Scheme; these functions only ever answer "where does this end", never "what is this".
//!
//! # Why datum-skipping is one loop, not a recursive-descent reader
//!
//! A textbook Scheme reader is naturally recursive: reading a list reads data, reading a datum may
//! read a list. [`skip_one_datum`] deliberately is **not** written that way.
//! `docs/LILYPOND-GRAMMAR.md`'s finding F4 fixture nests three levels deep by hand, which is
//! nothing — but the lexer must also survive *adversarial* input, and a fuzzer's favourite
//! discovery against a recursive-descent reader is a few hundred thousand nested `(` characters,
//! which blows the call stack long before it exhausts any other resource. A stack overflow in Rust
//! is not a catchable [`panic!`] — it is an abort — so it would violate this crate's no-panic
//! contract in spirit even though no line of this crate's own code technically panics.
//! [`skip_one_datum`] therefore tracks "how many data are still owed" and "how deep the current
//! list nesting is" as two `u32` counters in one `while` loop, with **no recursive call**, so its
//! stack usage is O(1) regardless of how deeply the input nests or how long a chain of
//! `'`/`` ` ``/`,`/`#;` prefixes precedes the datum.

/// Whether `ch` is whitespace by Scheme's rules, which — unlike `docs/LILYPOND-GRAMMAR.md` §4.1's
/// LilyPond-mode rule — this crate treats identically to LilyPond's (the ASCII set): Guile's own
/// reader does not treat non-ASCII space characters as whitespace either, and probing that
/// distinction was not among this document's findings, so the conservative, already-verified rule
/// is reused rather than a new one being asserted without evidence.
const fn is_scheme_whitespace(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\n' | '\r' | '\x0C' | '\x0B')
}

/// A character that ends a Scheme atom (a symbol or number run): whitespace, or one of Scheme's
/// own delimiters. `docs/LILYPOND-GRAMMAR.md` §4.4.
const fn is_scheme_delimiter(ch: char) -> bool {
    is_scheme_whitespace(ch) || matches!(ch, '(' | ')' | '"' | ';' | '\'' | '`' | ',' | '#')
}

/// The end of a maximal run of non-delimiter characters starting at `pos` — a Scheme atom
/// (symbol or number), consumed generically: this crate does not classify it further (ADR-0002).
pub(crate) fn atom_end(source: &str, pos: usize) -> usize {
    let mut end = pos;
    for (offset, ch) in source[pos..].char_indices() {
        if is_scheme_delimiter(ch) {
            break;
        }
        end = pos + offset + ch.len_utf8();
    }
    end
}

/// The end of a `#\` character literal's payload, given `pos` is the index right after `#\`.
///
/// Finding 4: `#\)`, `#\(`, `#\#`, and `#\ ` (whitespace, ordinarily written `#\space`) are each
/// one atomic token regardless of what the payload character looks like — probe `f4b` verifies
/// `#\)` does not desynchronise the surrounding list's paren count. A named form (`#\space`,
/// `#\newline`, …) is a maximal run of ASCII-alphabetic characters; anything else is exactly one
/// character, whatever it is.
pub(crate) fn char_literal_end(source: &str, pos: usize) -> usize {
    let Some(first) = source[pos..].chars().next() else {
        return pos;
    };
    if !first.is_ascii_alphabetic() {
        return pos + first.len_utf8();
    }
    let mut end = pos + first.len_utf8();
    for (offset, ch) in source[pos..].char_indices() {
        if offset == 0 {
            continue;
        }
        if ch.is_ascii_alphabetic() {
            end = pos + offset + ch.len_utf8();
        } else {
            break;
        }
    }
    end
}

/// Find the end of a block comment, given `after_open` is the index right after its opening
/// delimiter (already consumed by the caller). `nests` selects finding 1's rule (`false`, for
/// LilyPond's `%{ %}`) or finding 2's rule (`true`, for Scheme's `#| |#`) — the *only* difference
/// between the two forms, which is why one function serves both rather than two near-duplicates
/// that could drift apart.
///
/// Returns `(end, terminated)`, with the same meaning as [`super::strings::scan_quoted`]'s result.
pub(crate) fn block_comment_end(
    source: &str,
    after_open: usize,
    open: &str,
    close: &str,
    nests: bool,
) -> (usize, bool) {
    let mut depth: u32 = 1;
    let mut pos = after_open;
    loop {
        if pos >= source.len() {
            return (source.len(), false);
        }
        let rest = &source[pos..];
        if rest.starts_with(close) {
            depth = depth.saturating_sub(1);
            pos += close.len();
            if depth == 0 {
                return (pos, true);
            }
            continue;
        }
        if nests && rest.starts_with(open) {
            depth = depth.saturating_add(1);
            pos += open.len();
            continue;
        }
        let ch = rest.chars().next().unwrap_or('\u{0}');
        pos += ch.len_utf8().max(1);
    }
}

/// Skip exactly one Scheme datum starting at `pos` (which may itself be preceded by whitespace,
/// comments, quote-family prefixes, or nested `#;` datum comments — all consumed as part of
/// finding that one datum's end). Used only by the `#;` datum-comment trivia token, to find where
/// the elided datum ends without emitting sub-tokens for it (`docs/LILYPOND-GRAMMAR.md` §4.2).
///
/// Iterative by construction — see the module documentation for why. `owed` tracks how many
/// complete data are still needed to satisfy every pending prefix/datum-comment seen so far
/// (starts at `1`: the one datum this call was asked to skip); `depth` tracks how deep the current
/// list/vector nesting is. Returns `source.len()` (never panics, never loops forever) if input
/// ends before `owed` reaches zero.
pub(crate) fn skip_one_datum(source: &str, pos: usize) -> usize {
    let mut pos = pos;
    let mut owed: u32 = 1;
    let mut depth: u32 = 0;

    while owed > 0 {
        // Skip whitespace and comments; they are never significant to `owed`/`depth`.
        loop {
            let Some(ch) = source[pos..].chars().next() else {
                return source.len();
            };
            if is_scheme_whitespace(ch) {
                pos += ch.len_utf8();
            } else if ch == ';' {
                pos += source[pos..].find('\n').map_or(source.len() - pos, |i| i);
            } else if source[pos..].starts_with("#|") {
                let (end, _) = block_comment_end(source, pos + 2, "#|", "|#", true);
                pos = end;
            } else {
                break;
            }
        }

        let Some(ch) = source[pos..].chars().next() else {
            return source.len();
        };

        if depth > 0 {
            // Inside an open list/vector: only parens (and atomic strings/chars, which cannot
            // contain an unescaped delimiter that would desynchronise the count — finding 4)
            // affect `depth`; everything else just advances.
            if source[pos..].starts_with("#(") {
                depth += 1;
                pos += 2;
            } else if ch == '(' {
                depth += 1;
                pos += 1;
            } else if ch == ')' {
                depth -= 1;
                pos += 1;
                if depth == 0 {
                    owed -= 1;
                }
            } else if ch == '"' {
                let (end, _) = super::strings::scan_quoted(source, pos);
                pos = end;
            } else if source[pos..].starts_with("#\\") {
                pos = char_literal_end(source, pos + 2);
            } else {
                pos += ch.len_utf8();
            }
            continue;
        }

        // `depth == 0`, `owed > 0`: about to read one fresh datum.
        if source[pos..].starts_with("#;") {
            // A nested datum comment: it is itself trivia (does not consume an `owed` slot) but
            // demands skipping one *further* datum before the original one is reached.
            pos += 2;
            owed += 1;
            continue;
        }
        match ch {
            '\'' | '`' => pos += 1,
            ',' => {
                pos += 1;
                if source[pos..].starts_with('@') {
                    pos += 1;
                }
            }
            '(' => {
                depth = 1;
                pos += 1;
            }
            '"' => {
                let (end, _) = super::strings::scan_quoted(source, pos);
                pos = end;
                owed -= 1;
            }
            '#' if source[pos + ch.len_utf8()..].starts_with('(') => {
                depth = 1;
                pos += 2;
            }
            '#' if source[pos + ch.len_utf8()..].starts_with('\\') => {
                pos = char_literal_end(source, pos + 2);
                owed -= 1;
            }
            _ => {
                pos = atom_end(source, pos).max(pos + ch.len_utf8());
                owed -= 1;
            }
        }
    }

    pos
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn char_literal_reads_a_delimiter_shaped_payload_atomically() {
        // The evidence behind finding 4's `#\)` claim: `pos` here is right after `#\`.
        assert_eq!(char_literal_end(")x", 0), 1);
        assert_eq!(char_literal_end("(x", 0), 1);
        assert_eq!(char_literal_end("#x", 0), 1);
    }

    #[test]
    fn char_literal_reads_a_named_form_greedily() {
        assert_eq!(char_literal_end("space)", 0), "space".len());
        assert_eq!(char_literal_end("newline more", 0), "newline".len());
        assert_eq!(char_literal_end("a)", 0), 1);
    }

    #[test]
    fn block_comment_non_nesting_stops_at_the_first_close() {
        let src = "outer %{ inner %} still outer? %}";
        let (end, terminated) = block_comment_end(src, 0, "%{", "%}", false);
        assert!(terminated);
        assert_eq!(&src[..end], "outer %{ inner %}");
    }

    #[test]
    fn block_comment_nesting_requires_the_matching_close() {
        let src = " outer #| inner |# still-outer |# tail";
        let (end, terminated) = block_comment_end(src, 0, "#|", "|#", true);
        assert!(terminated);
        assert_eq!(&src[..end], " outer #| inner |# still-outer |#");
    }

    #[test]
    fn block_comment_unterminated_reaches_end_of_input() {
        let src = "unclosed comment";
        let (end, terminated) = block_comment_end(src, 0, "%{", "%}", false);
        assert!(!terminated);
        assert_eq!(end, src.len());
    }

    #[test]
    fn skip_one_datum_handles_a_simple_atom() {
        let src = "foo bar";
        assert_eq!(skip_one_datum(src, 0), 3);
    }

    #[test]
    fn skip_one_datum_handles_a_nested_list() {
        let src = "(a (b c) d) tail";
        assert_eq!(skip_one_datum(src, 0), "(a (b c) d)".len());
    }

    #[test]
    fn skip_one_datum_handles_a_vector_and_a_delimiter_shaped_char_literal() {
        let src = "#(1 #\\) 3) tail";
        assert_eq!(skip_one_datum(src, 0), "#(1 #\\) 3)".len());
    }

    #[test]
    fn skip_one_datum_handles_a_quote_prefix_chain() {
        let src = "'''foo tail";
        assert_eq!(skip_one_datum(src, 0), "'''foo".len());
    }

    #[test]
    fn skip_one_datum_handles_a_nested_datum_comment() {
        // `#;` elides `1`, so the datum this call is asked to skip is `2`.
        let src = "#;1 2 tail";
        assert_eq!(skip_one_datum(src, 0), src.find("2 tail").unwrap_or(0) + 1);
    }

    #[test]
    fn skip_one_datum_does_not_panic_on_deep_nesting() {
        let mut src = "(".repeat(50_000);
        src.push_str(&")".repeat(50_000));
        assert_eq!(skip_one_datum(&src, 0), src.len());
    }

    #[test]
    fn skip_one_datum_reports_end_of_input_when_unterminated() {
        let src = "(a b";
        assert_eq!(skip_one_datum(src, 0), src.len());
    }
}
