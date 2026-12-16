// SPDX-License-Identifier: MIT OR Apache-2.0

//! Ids, and the LilyPond identifiers spelled from them.
//!
//! A LilyPond identifier is letters only — `violin1Music` is the variable `violin` followed by
//! the number `1` — so an id's digits are spelled as English words: `violin-1` becomes
//! `violinOne`, `horn-12` `hornTwelve`. That is the convention LilyPond's own templates and
//! LilyForge's `quartet` template already use (`violinOneMusic`), not a new one.

/// The longest id accepted. Ids name files, so they stay short enough to read in a file tree.
pub const MAX_ID_LEN: usize = 40;

/// Whether `id` is lowercase ASCII letters and digits in hyphen-separated segments, starting
/// with a letter: `flute`, `clarinet-bb`, `violin-1`.
#[must_use]
pub fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_LEN
        && id.as_bytes()[0].is_ascii_lowercase()
        && id
            .split('-')
            .all(|segment| !segment.is_empty() && segment.bytes().all(is_id_byte))
}

const fn is_id_byte(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit()
}

/// `id` in lower camel case with every digit run spelled as a word: `clarinet-bb` →
/// `clarinetBb`, `violin-1` → `violinOne`. `None` for a number above 99, which no ensemble needs.
#[must_use]
pub fn camel(id: &str) -> Option<String> {
    let mut words: Vec<String> = Vec::new();
    for segment in id.split('-') {
        let mut rest = segment;
        while !rest.is_empty() {
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            if digits > 0 {
                let number: u32 = rest[..digits].parse().ok()?;
                words.push(number_word(number)?);
                rest = &rest[digits..];
            } else {
                let letters = rest
                    .bytes()
                    .take_while(|byte| !byte.is_ascii_digit())
                    .count();
                words.push(rest[..letters].to_owned());
                rest = &rest[letters..];
            }
        }
    }
    let mut out = String::new();
    for (index, word) in words.iter().enumerate() {
        if index == 0 {
            out.push_str(&word.to_ascii_lowercase());
        } else {
            out.push_str(&capitalised(word));
        }
    }
    Some(out)
}

/// `word` with its first letter upper-cased.
#[must_use]
pub fn capitalised(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_ascii_uppercase().to_string() + chars.as_str()
    })
}

/// A number from 0 to 99 as one capitalised word: `One`, `Twelve`, `TwentyOne`.
#[must_use]
pub fn number_word(number: u32) -> Option<String> {
    const UNITS: [&str; 20] = [
        "Zero",
        "One",
        "Two",
        "Three",
        "Four",
        "Five",
        "Six",
        "Seven",
        "Eight",
        "Nine",
        "Ten",
        "Eleven",
        "Twelve",
        "Thirteen",
        "Fourteen",
        "Fifteen",
        "Sixteen",
        "Seventeen",
        "Eighteen",
        "Nineteen",
    ];
    const TENS: [&str; 10] = [
        "", "", "Twenty", "Thirty", "Forty", "Fifty", "Sixty", "Seventy", "Eighty", "Ninety",
    ];
    match number {
        0..=19 => UNITS.get(number as usize).map(|word| (*word).to_owned()),
        20..=99 => {
            let tens = TENS[(number / 10) as usize];
            let unit = number % 10;
            Some(if unit == 0 {
                tens.to_owned()
            } else {
                format!("{tens}{}", UNITS[unit as usize])
            })
        }
        _ => None,
    }
}

/// The letter naming divisi staff `index` (0-based): `A`, `B`, `C`, `D`.
#[must_use]
pub fn divisi_letter(index: u8) -> char {
    char::from(b'A' + index.min(25))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn ids_are_lowercase_segments_starting_with_a_letter() {
        for good in ["flute", "clarinet-bb", "violin-1", "horn12", "a"] {
            assert!(is_valid_id(good), "{good}");
        }
        for bad in [
            "",
            "Flute",
            "1violin",
            "violin--1",
            "violin-",
            "-violin",
            "vió",
            "a_b",
            "a b",
        ] {
            assert!(!is_valid_id(bad), "{bad}");
        }
        assert!(!is_valid_id(&"a".repeat(MAX_ID_LEN + 1)));
    }

    #[test]
    fn digits_are_spelled_as_words_because_lilypond_identifiers_are_letters() {
        assert_eq!(camel("flute").as_deref(), Some("flute"));
        assert_eq!(camel("clarinet-bb").as_deref(), Some("clarinetBb"));
        assert_eq!(camel("violin-1").as_deref(), Some("violinOne"));
        assert_eq!(camel("horn12").as_deref(), Some("hornTwelve"));
        assert_eq!(camel("part-21-b").as_deref(), Some("partTwentyOneB"));
        assert_eq!(camel("x-100"), None);
    }

    #[test]
    fn number_words_cover_what_an_ensemble_numbers() {
        assert_eq!(number_word(1).as_deref(), Some("One"));
        assert_eq!(number_word(19).as_deref(), Some("Nineteen"));
        assert_eq!(number_word(20).as_deref(), Some("Twenty"));
        assert_eq!(number_word(47).as_deref(), Some("FortySeven"));
        assert_eq!(number_word(100), None);
    }
}
