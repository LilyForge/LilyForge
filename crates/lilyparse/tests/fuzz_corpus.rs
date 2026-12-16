// SPDX-License-Identifier: MIT OR Apache-2.0

//! The bounded, `cargo test`-integrated half of the fuzz testing: a short, local run over the
//! committed, minimised corpus at `fuzz/corpus/parse`, on stable Rust — the full libFuzzer run
//! itself needs a nightly toolchain and `cargo-fuzz` (`crates/lilyparse/fuzz/README.md`), which is
//! not this suite's concern; this test is what proves the corpus itself stays a clean regression
//! fixture on every ordinary `cargo test`, without either prerequisite.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use lilycore::text::Text;
use lilyparse::parser::parse;

/// Every file `cargo fuzz cmin` minimised into the corpus parses without panicking — the same
/// guarantee `tests/no_panic.rs` proves over the fixture corpus and over arbitrary bytes, checked
/// here against the specific inputs libFuzzer's own coverage-guided search found worth keeping.
#[test]
fn the_minimised_fuzz_corpus_never_panics() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("fuzz/corpus/parse");
    let Ok(entries) = std::fs::read_dir(&corpus) else {
        // The fuzz corpus is committed test data (see this crate's own fuzz/Cargo.toml), but a
        // vendored copy of this crate without the `fuzz/` directory is still a valid build — this
        // test simply has nothing to check in that case, rather than failing the whole suite.
        return;
    };

    let mut checked = 0usize;
    for entry in entries {
        let entry = entry.expect("a readable directory entry");
        if !entry.file_type().expect("a readable file type").is_file() {
            continue;
        }
        let bytes = std::fs::read(entry.path()).expect("a readable corpus file");
        let Ok(source) = String::from_utf8(bytes) else {
            continue; // matches `fuzz_targets/parse.rs`'s own `&str`-only contract.
        };
        let Ok(text) = Text::from_str(&source) else {
            continue;
        };
        let _ = parse(&text);
        checked += 1;
    }

    assert!(checked > 0, "the fuzz corpus at {corpus:?} is empty");
}
