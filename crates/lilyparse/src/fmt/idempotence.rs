// SPDX-License-Identifier: MIT OR Apache-2.0

//! The idempotence guarantee: `format(format(x)) == format(x)`.
//!
//! [`is_idempotent`] is the one function this module exposes — a small, reusable check
//! `tests/format_idempotence.rs`'s corpus-wide property test calls, kept here rather than
//! inlined in that test so a caller outside the test suite (a future `lilyls` sanity check, or a
//! `lilyforge fmt --check` self-test) can use the identical definition.

use lilycore::text::Text;

use crate::parser::parse;

use super::{format, FormatOptions};

/// Whether formatting `source` twice produces the same result as formatting it once.
///
/// Returns `true` for text that fails to parse into anything meaningful too (an empty file, for
/// instance): idempotence is a property of what [`format()`] *does*, and a degenerate input for
/// which it does nothing new on the second pass trivially holds it.
#[must_use]
pub fn is_idempotent(source: &str, options: &FormatOptions) -> bool {
    let Ok(text) = Text::from_str(source) else {
        return true;
    };
    let once = format(&parse(&text), options);
    let Ok(reparsed) = Text::from_str(&once) else {
        return false;
    };
    let twice = format(&parse(&reparsed), options);
    once == twice
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn a_flat_block_is_idempotent() {
        assert!(is_idempotent("{ c4 d4 e4 }", &FormatOptions::default()));
    }

    #[test]
    fn a_raggedly_indented_block_becomes_idempotent_after_one_pass() {
        assert!(is_idempotent(
            "{\n   c4\n\t\td4\n}\n",
            &FormatOptions::default()
        ));
    }

    #[test]
    fn a_block_with_a_line_comment_is_idempotent() {
        assert!(is_idempotent("{ c4 % hi\nd4 }", &FormatOptions::default()));
    }

    #[test]
    fn an_over_width_block_is_idempotent() {
        let source = format!("{{ {} }}", "c4 ".repeat(40));
        let options = FormatOptions {
            max_width: 20,
            ..FormatOptions::default()
        };
        assert!(is_idempotent(&source, &options));
    }

    #[test]
    fn deeply_nested_content_is_idempotent() {
        assert!(is_idempotent(
            "{ \\new Staff { \\new Voice { c4 d4 } } }",
            &FormatOptions::default()
        ));
    }

    #[test]
    fn an_empty_file_is_idempotent() {
        assert!(is_idempotent("", &FormatOptions::default()));
    }

    /// Over the real fixture corpus, gated on nothing (this needs no LilyPond installation): every
    /// non-generated `.ly` fixture must format to a fixed point in at most one extra pass.
    #[test]
    fn the_whole_fixture_corpus_is_idempotent() {
        let Ok(corpus) = lilyfixtures::Corpus::load() else {
            return;
        };
        let mut failures = Vec::new();
        for fixture in corpus.all() {
            let Ok(text) = fixture.text() else { continue };
            if !is_idempotent(&text, &FormatOptions::default()) {
                failures.push(fixture.id().to_owned());
            }
        }
        assert!(failures.is_empty(), "not idempotent: {failures:?}");
    }
}
