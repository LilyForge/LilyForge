// SPDX-License-Identifier: MIT OR Apache-2.0

//! `crate::directives::scan_directives` acceptance: syntax-only extraction, no resolution, and
//! never a panic anywhere in the corpus.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lilycore::text::Text;
use lilyfixtures::{Corpus, FixtureFilter};
use lilyparse::directives::scan_directives;
use lilyparse::parser::parse;

fn directives_of(source: &str) -> lilyparse::directives::Directives {
    let text = Text::from_str(source).expect("valid text");
    scan_directives(&parse(&text))
}

#[test]
fn finds_version_and_every_include_in_order() {
    let directives =
        directives_of("\\version \"2.24.0\"\n\\include \"a.ily\"\n\\include \"sub/b.ily\"\n{ c4 }");
    assert_eq!(
        directives.version.expect("a version").version.as_str(),
        "2.24.0"
    );
    let spellings: Vec<_> = directives
        .includes
        .iter()
        .map(|site| site.spelling.clone())
        .collect();
    assert_eq!(spellings, vec!["a.ily", "sub/b.ily"]);
}

#[test]
fn a_second_version_is_not_reported_here_by_design() {
    // `scan_directives` reports only the first syntactically complete `\version`; a caller that
    // wants LilyPond's own "first one wins, note the rest" behaviour walks
    // `crate::ast::VersionDirective` itself — see `crate::directives`'s module documentation.
    let directives = directives_of("\\version \"2.24.0\"\n\\version \"2.22.0\"\n");
    assert_eq!(
        directives.version.expect("a version").version.as_str(),
        "2.24.0"
    );
}

#[test]
fn an_include_not_followed_by_a_string_is_excluded() {
    let directives = directives_of("\\include \\foo\n\\include \"real.ily\"\n");
    let spellings: Vec<_> = directives
        .includes
        .iter()
        .map(|site| site.spelling.clone())
        .collect();
    assert_eq!(spellings, vec!["real.ily"]);
}

#[test]
fn include_sites_inside_a_comment_or_string_are_excluded_by_construction() {
    let directives = directives_of(
        "% \\include \"decoy.ily\"\n\\markup \"looks like \\\\include \\\"x.ily\\\" but is not\"\n\\include \"real.ily\"\n",
    );
    let spellings: Vec<_> = directives
        .includes
        .iter()
        .map(|site| site.spelling.clone())
        .collect();
    assert_eq!(spellings, vec!["real.ily"]);
}

#[test]
fn span_covers_only_the_string_literal() {
    let source = "\\include \"a.ily\"\n";
    let directives = directives_of(source);
    let site = &directives.includes[0];
    let start = site.span.start().to_usize();
    let end = site.span.end().to_usize();
    assert_eq!(&source[start..end], "\"a.ily\"");
}

#[test]
fn escaped_quotes_unescape_in_the_spelling() {
    let directives = directives_of("\\include \"a\\\"b.ily\"\n");
    assert_eq!(directives.includes[0].spelling, "a\"b.ily");
}

/// The non-panicking contract, exercised over the whole corpus including `errors/`.
#[test]
fn scan_directives_never_panics_over_the_whole_corpus() {
    let corpus = Corpus::load().expect("corpus loads");
    for fixture in corpus.select(&FixtureFilter::new()) {
        let Ok(text) = Text::from_str(&fixture.text().unwrap_or_default()) else {
            continue;
        };
        let _ = scan_directives(&parse(&text));
    }
}
