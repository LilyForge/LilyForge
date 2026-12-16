// SPDX-License-Identifier: MIT OR Apache-2.0

//! Ad hoc performance measurement backing `crates/lilyparse/README.md`'s *Performance* section.
//! Not a benchmark harness (see `benches/lexer.rs` for that) — a quick, human-readable summary
//! run once by hand and the numbers copied into the README.

#![allow(
    missing_docs,
    clippy::print_stdout,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::cast_precision_loss
)]

use lilycore::text::Text;
use lilyfixtures::Corpus;
use lilyparse::lexer::Lexer;
use lilyparse::parse;
use std::time::Instant;

fn main() {
    let corpus = Corpus::load().expect("corpus loads");
    let mut largest: Option<(String, String)> = None;
    for fixture in corpus.all() {
        if let Ok(text) = fixture.text() {
            if largest.as_ref().map_or(0, |(_, s)| s.len()) < text.len() {
                largest = Some((fixture.id().to_owned(), text));
            }
        }
    }
    let (id, source) = largest.expect("at least one fixture");
    println!(
        "largest fixture: {id} ({} bytes, {} lines)",
        source.len(),
        source.lines().count()
    );
    let text = Text::from_str(&source).expect("valid text");

    // Lexing throughput.
    let iters = 200;
    let start = Instant::now();
    for _ in 0..iters {
        let mut lexer = Lexer::new(&text);
        while lexer.next_token().is_some() {}
    }
    let elapsed = start.elapsed();
    let per_iter = elapsed / iters;
    println!("lexing (largest fixture): {per_iter:?} per pass");
    let per_line = per_iter.as_nanos() as f64 / source.lines().count() as f64;
    println!("  -> {per_line:.1} ns/line");

    // parse() throughput: lexing plus real grammar-driven tree construction.
    let start = Instant::now();
    for _ in 0..iters {
        let _ = parse(&text);
    }
    let elapsed = start.elapsed();
    println!("parse (largest fixture): {:?} per pass", elapsed / iters);

    // Round-trip reconstruction over the whole corpus.
    let mut trees = Vec::new();
    for fixture in corpus.all() {
        if let Ok(source) = fixture.text() {
            if let Ok(text) = Text::from_str(&source) {
                trees.push((parse(&text), source));
            }
        }
    }
    let start = Instant::now();
    for (result, _) in &trees {
        let root = result.syntax();
        let _ = root.text();
    }
    println!(
        "round-trip reconstruction over whole corpus ({} fixtures): {:?}",
        trees.len(),
        start.elapsed()
    );

    // Memory: rough tree size estimate for the largest fixture via token/text byte counts.
    let result = parse(&text);
    let green = result.syntax().green().clone();
    let mut token_count = 0usize;
    let mut text_bytes = 0usize;
    walk(&green, &mut token_count, &mut text_bytes);
    println!(
        "parsed tree over largest fixture: {token_count} tokens, {text_bytes} bytes of token text \
         (source is {} bytes)",
        source.len()
    );
}

fn walk(node: &lilyparse::syntax::GreenNode, tokens: &mut usize, bytes: &mut usize) {
    for child in node.children() {
        match child {
            lilyparse::syntax::GreenChild::Node(n) => walk(n, tokens, bytes),
            lilyparse::syntax::GreenChild::Token(t) => {
                *tokens += 1;
                *bytes += t.text().len();
            }
        }
    }
}
