// SPDX-License-Identifier: MIT OR Apache-2.0

//! Fuzzes `lilyparse::parser::parse` — the crate's own load-bearing claim, restated throughout its
//! rustdoc: total and panic-free over arbitrary input.
//!
//! `data: &str`, not `&[u8]`: `libfuzzer-sys`'s `arbitrary` integration derives a `&str` from the
//! raw bytes and simply skips the input (never calling this closure) when the bytes are not valid
//! UTF-8, which is exactly [`lilycore::text::Text::from_str`]'s own precondition — every input
//! libFuzzer actually runs is one `parse` could plausibly be given for real, rather than the
//! corpus being half-spent on inputs `Text::from_str` would reject before this crate ever sees
//! them.

#![no_main]

use lilycore::text::Text;
use lilyparse::parser::parse;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &str| {
    if let Ok(text) = Text::from_str(data) {
        let _ = parse(&text);
    }
});
