// SPDX-License-Identifier: MIT OR Apache-2.0

//! Golden tree tests: for a representative fixture in every corpus category, snapshot the
//! resulting tree's shape, so a grammar regression is visible as a diff.
//!
//! One fixture per category (`Category::ALL`), following `lilyfixtures::snapshot_name`'s
//! convention. The `large/` category's fixtures are thousands of lines — a full per-token
//! snapshot of one would be unreviewable — so that category's "shape" is a node-kind census
//! instead of a full tree, which is still a meaningful regression signal without the noise.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::fmt::Write as _;

use lilycore::text::Text;
use lilyfixtures::{insta_settings, snapshot_name, Category, Corpus};
use lilyparse::builtins::{BuiltinDb, BuiltinDbVersion};
use lilyparse::parse_with_builtins;
use lilyparse::syntax::{GreenChild, GreenNode};

/// One representative, committed (non-generated) fixture per category — chosen for how much of
/// that category's grammar it exercises, not merely the first alphabetically.
const REPRESENTATIVE: &[(Category, &str)] = &[
    (Category::Minimal, "minimal/bare-note"),
    (Category::Syntax, "syntax/durations"),
    (Category::Scheme, "scheme/music-function"),
    (Category::Markup, "markup/nested"),
    (Category::Lyrics, "lyrics/hyphens"),
    (Category::Structure, "structure/book"),
    (Category::Includes, "includes/nested-include"),
    (Category::Overrides, "overrides/simple-override"),
    (Category::Errors, "errors/unbalanced-brace-toplevel-cascade"),
    (Category::Unicode, "unicode/astral-plane-identifier"),
    (Category::Encoding, "encoding/utf8-bom"),
    (Category::Collisions, "collisions/articulation-on-notehead"),
];

fn render_tree(green: &GreenNode) -> String {
    let mut out = String::new();
    render_node(green, 0, &mut out);
    out
}

fn render_node(green: &GreenNode, depth: usize, out: &mut String) {
    let indent = "  ".repeat(depth);
    let _ = writeln!(out, "{indent}{:?}", green.kind());
    for child in green.children() {
        match child {
            GreenChild::Node(node) => render_node(node, depth + 1, out),
            GreenChild::Token(token) => {
                let child_indent = "  ".repeat(depth + 1);
                let _ = writeln!(out, "{child_indent}{:?} {:?}", token.kind(), token.text());
            }
        }
    }
}

/// A node-kind census — how many nodes/tokens of each [`SyntaxKind`](lilyparse::syntax::SyntaxKind)
/// the tree contains — for categories too large to snapshot token-by-token.
fn render_census(green: &GreenNode) -> String {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    census(green, &mut counts);
    let mut out = String::new();
    for (kind, count) in counts {
        let _ = writeln!(out, "{kind}: {count}");
    }
    out
}

fn census(green: &GreenNode, counts: &mut BTreeMap<String, usize>) {
    *counts.entry(format!("{:?}", green.kind())).or_default() += 1;
    for child in green.children() {
        match child {
            GreenChild::Node(node) => census(node, counts),
            GreenChild::Token(token) => {
                *counts.entry(format!("{:?}", token.kind())).or_default() += 1;
            }
        }
    }
}

#[test]
fn one_representative_fixture_per_category_has_a_stable_tree_shape() {
    let db = BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0))
        .expect("2.26.0 is embedded in this crate");
    let corpus = Corpus::load().expect("the fixture corpus loads");
    let settings = insta_settings("lilyparse", "one golden tree per fixture corpus category");

    let mut covered = std::collections::BTreeSet::new();

    for &(category, id) in REPRESENTATIVE {
        covered.insert(category);
        let fixture = corpus
            .get(id)
            .unwrap_or_else(|| panic!("fixture {id} exists in the corpus"));
        assert_eq!(fixture.metadata().category, category);
        let source = fixture.text().expect("fixture is readable UTF-8");
        let text = Text::from_str(&source).expect("valid text");
        let result = parse_with_builtins(&text, Some(db));
        let green = result.syntax().green().clone();

        let rendered = render_tree(&green);
        settings.bind(|| {
            insta::assert_snapshot!(snapshot_name("lilyparse", id), rendered);
        });
    }

    // `large/` fixtures are generated, multi-thousand-line files; a per-token snapshot of one
    // would be unreviewable, so this category gets a node-kind census instead.
    covered.insert(Category::Large);
    let large = corpus
        .select(&lilyfixtures::FixtureFilter::new().with_category(Category::Large))
        .into_iter()
        .min_by_key(|f| f.id())
        .expect("at least one large fixture");
    let source = large.text().expect("fixture is readable UTF-8");
    let text = Text::from_str(&source).expect("valid text");
    let result = parse_with_builtins(&text, Some(db));
    let green = result.syntax().green().clone();
    let census_rendered = render_census(&green);
    settings.bind(|| {
        insta::assert_snapshot!(
            snapshot_name("lilyparse", &format!("{}-census", large.id())),
            census_rendered
        );
    });

    assert_eq!(
        covered,
        std::collections::BTreeSet::from_iter(Category::ALL),
        "every corpus category must have a golden-tree representative"
    );
}
