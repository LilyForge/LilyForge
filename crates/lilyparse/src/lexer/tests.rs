// SPDX-License-Identifier: MIT OR Apache-2.0

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lilycore::text::Text;

use super::*;

fn lex(src: &str) -> Vec<Token> {
    let text = Text::from_str(src).expect("test input fits in a document");
    let mut lexer = Lexer::new(&text);
    let mut tokens = Vec::new();
    while let Some(token) = lexer.next_token() {
        tokens.push(token);
    }
    tokens
}

fn non_trivia_kinds(src: &str) -> Vec<TokenKind> {
    lex(src)
        .into_iter()
        .filter(|t| !t.kind.is_trivia())
        .map(|t| t.kind)
        .collect()
}

/// Every token's text, concatenated, reproduces the source exactly — the property this whole crate
/// exists to guarantee (ADR-0001), checked here at the lexer level, below the tree.
fn assert_round_trips(src: &str) {
    let text = Text::from_str(src).expect("test input fits in a document");
    let lexer_source = {
        let lexer = Lexer::new(&text);
        lexer.source().to_owned()
    };
    let mut lexer = Lexer::new(&text);
    let mut rebuilt = String::new();
    while let Some(token) = lexer.next_token() {
        let range: std::ops::Range<usize> = token.range.into();
        rebuilt.push_str(&lexer_source[range]);
    }
    assert_eq!(rebuilt, src);
}

// ---- Finding 1: block comments do not nest ----

#[test]
fn finding1_block_comments_do_not_nest() {
    let src = "%{ outer %{ inner %} still outer? %}";
    let tokens = lex(src);
    assert_eq!(tokens[0].kind, TokenKind::BlockComment);
    let range: std::ops::Range<usize> = tokens[0].range.into();
    assert_eq!(&src[range], "%{ outer %{ inner %}");
    // What follows the first `%}` is live source: a bare word, then more words.
    assert!(non_trivia_kinds(src).contains(&TokenKind::Word));
}

// ---- Finding 2: the comment rule is mode-dependent ----

#[test]
fn finding2_percent_is_not_a_comment_marker_inside_scheme() {
    let kinds = non_trivia_kinds("#(begin %whatever)");
    // `%whatever)` is read as ordinary Scheme atom text, not swallowed as a comment: the atom
    // `%whatever` appears as its own token and the list still closes.
    assert!(kinds.contains(&TokenKind::SchemeAtom));
    assert_eq!(kinds.last(), Some(&TokenKind::SchemeRParen));
}

#[test]
fn finding2_scheme_uses_semicolon_and_nesting_block_comments() {
    let all = lex("#(+ 1 ; comment\n 2)");
    assert!(all.iter().any(|t| t.kind == TokenKind::SchemeLineComment));

    let src = "#(+ #| outer #| inner |# still-outer |# 1)";
    let tokens = lex(src);
    let comment = tokens
        .iter()
        .find(|t| t.kind == TokenKind::SchemeBlockComment)
        .expect("a nesting block comment token");
    let range: std::ops::Range<usize> = comment.range.into();
    assert_eq!(&src[range], "#| outer #| inner |# still-outer |#");
}

#[test]
fn finding2_datum_comment_elides_a_whole_datum_as_one_token() {
    let src = "#(+ 1 #;(ignored (nested)) 2)";
    let tokens = lex(src);
    let comment = tokens
        .iter()
        .find(|t| t.kind == TokenKind::SchemeDatumComment)
        .expect("a datum comment token");
    let range: std::ops::Range<usize> = comment.range.into();
    assert_eq!(&src[range], "#;(ignored (nested))");
}

// ---- Finding 3: the `#{ … #}` sandwich's reachability ----

#[test]
fn finding3_sandwich_reachable_from_an_open_scheme_read() {
    let kinds = non_trivia_kinds("#(let ((x #{ c4 d4 #})) x)");
    assert!(kinds.contains(&TokenKind::SchemeSandwichOpen));
    assert!(kinds.contains(&TokenKind::SchemeSandwichClose));
    // And the whole thing round-trips and reaches a clean end of input.
    assert_round_trips("#(let ((x #{ c4 d4 #})) x)");
}

#[test]
fn finding3_bare_sandwich_is_rejected_not_recognised() {
    let kinds = non_trivia_kinds("melody = #{ c4 d4 e4 f4 #}");
    assert!(!kinds.contains(&TokenKind::SchemeSandwichOpen));
    assert!(kinds.contains(&TokenKind::UnrecognizedSchemeExtendedSymbol));
}

#[test]
fn finding3_three_levels_of_nesting_round_trips() {
    let src = "\
deeplyNested =
#(define-music-function () ()
   #{
     c4
     #(make-sequential-music
        (list #{
                d4
                #(make-sequential-music (list #{ e4 f4 #}))
              #}))
     g4
   #})
{ \\deeplyNested }
";
    assert_round_trips(src);
    let kinds = non_trivia_kinds(src);
    assert_eq!(
        kinds
            .iter()
            .filter(|k| **k == TokenKind::SchemeSandwichOpen)
            .count(),
        3
    );
    assert_eq!(
        kinds
            .iter()
            .filter(|k| **k == TokenKind::SchemeSandwichClose)
            .count(),
        3
    );
}

// ---- Finding 4: embedded Scheme is genuinely Scheme ----

#[test]
fn finding4_vector_literal_does_not_confuse_paren_depth() {
    let kinds = non_trivia_kinds("#(let ((v #(1 2 3))) v)");
    assert!(kinds.contains(&TokenKind::SchemeVectorOpen));
    assert_eq!(kinds.last(), Some(&TokenKind::SchemeRParen));
    assert_round_trips("#(let ((v #(1 2 3))) v)");
}

#[test]
fn finding4_delimiter_shaped_char_literal_is_one_atomic_token() {
    let src = "#(let ((ch #\\))) ch)";
    let tokens = lex(src);
    let char_token = tokens
        .iter()
        .find(|t| t.kind == TokenKind::SchemeChar)
        .expect("a char literal token");
    let range: std::ops::Range<usize> = char_token.range.into();
    assert_eq!(&src[range], "#\\)");
    // Depth must still close correctly afterward.
    assert_round_trips(src);
    assert!(non_trivia_kinds(src)
        .last()
        .is_some_and(|k| *k == TokenKind::SchemeRParen));
}

#[test]
fn finding4_block_comment_containing_a_paren_does_not_desync_depth() {
    let src = "#(+ 1 #| (unbalanced |# 2)";
    assert_round_trips(src);
    assert_eq!(non_trivia_kinds(src).last(), Some(&TokenKind::SchemeRParen));
}

#[test]
fn finding4_datum_comment_containing_a_paren_does_not_desync_depth() {
    let src = "#(+ 1 #;(ignored (nested)) 2)";
    assert_round_trips(src);
    assert_eq!(non_trivia_kinds(src).last(), Some(&TokenKind::SchemeRParen));
}

// ---- Finding 5: note-mode words are lexed generically ----

#[test]
fn finding5_note_mode_word_is_opaque() {
    let tokens = non_trivia_kinds("{ do4 re mi }");
    assert_eq!(
        tokens,
        vec![
            TokenKind::LBrace,
            TokenKind::Word,
            TokenKind::Unsigned,
            TokenKind::Word,
            TokenKind::Word,
            TokenKind::RBrace,
        ]
    );
}

// ---- Finding 6: LilyPond string escapes (boundary-finding only) ----

#[test]
fn finding6_escapes_never_terminate_the_string_early() {
    let src = r#"lilyforgeStr = "a\xb\n\t\"\\c""#;
    let tokens = lex(src);
    let string_token = tokens
        .iter()
        .find(|t| t.kind == TokenKind::String)
        .expect("a string token");
    let range: std::ops::Range<usize> = string_token.range.into();
    assert_eq!(&src[range], r#""a\xb\n\t\"\\c""#);
}

// ---- Pathological cases beyond the six seeds ----

#[test]
fn unterminated_string_reaches_end_of_input() {
    let tokens = lex("lilyforgeStr = \"abc");
    let last = tokens.last().expect("at least one token");
    assert_eq!(last.kind, TokenKind::UnterminatedString);
    assert_eq!(last.range.end().to_usize(), "lilyforgeStr = \"abc".len());
}

#[test]
fn unterminated_block_comment_reaches_end_of_input() {
    let tokens = lex("{ c4 } %{ unclosed");
    let last = tokens.last().expect("at least one token");
    assert_eq!(last.kind, TokenKind::UnterminatedBlockComment);
}

#[test]
fn unterminated_scheme_region_leaves_the_mode_stack_open() {
    let text = Text::from_str("melody = #(list 1 2").expect("valid text");
    let mut lexer = Lexer::new(&text);
    while lexer.next_token().is_some() {}
    assert!(lexer.mode_depth() > 1, "the Scheme frame was never closed");
}

#[test]
fn a_bom_never_reaches_the_lexer() {
    // `lilycore::text::Text` strips the BOM before the lexer sees anything (§4.2).
    let text = Text::from_str("\u{feff}{ c4 }").expect("valid text");
    assert!(text.has_bom());
    let mut lexer = Lexer::new(&text);
    let first = lexer.next_token().expect("at least one token");
    assert_eq!(first.kind, TokenKind::LBrace);
}

#[test]
fn comment_before_a_mode_switch_does_not_disturb_the_transition() {
    let src = "c4^\\markup % a comment right before markup braces open\n  { \"hi\" }";
    assert_round_trips(src);
    let kinds = non_trivia_kinds(src);
    assert!(kinds.contains(&TokenKind::LBrace));
    assert!(kinds.contains(&TokenKind::String));
    assert!(kinds.contains(&TokenKind::RBrace));
}

#[test]
fn crlf_and_mixed_line_endings_round_trip_unchanged() {
    assert_round_trips("lilyforgeStr = \"line one\r\nline two\"\r\n{ c4 }\r\n");
    assert_round_trips("{ c4 }\r\n{ d4 }\n{ e4 }\r");
}

// ---- Non-ASCII and astral-plane identifiers ----

#[test]
fn cafe_is_one_word_token() {
    let kinds = non_trivia_kinds("caf\u{e9} = { c4 }");
    assert_eq!(kinds[0], TokenKind::Word);
}

#[test]
fn astral_plane_identifier_is_one_word_token() {
    // U+1D11E MUSICAL SYMBOL G CLEF: a surrogate pair in UTF-16, four bytes in UTF-8.
    let src = "\u{1d11e}melody = { c4 }";
    let tokens = lex(src);
    assert_eq!(tokens[0].kind, TokenKind::Word);
    let range: std::ops::Range<usize> = tokens[0].range.into();
    assert_eq!(&src[range], "\u{1d11e}melody");
}

// ---- The identifier-charset correction (`docs/LILYPOND-GRAMMAR.md` §4.1) ----

#[test]
fn hyphen_and_underscore_continue_a_word_but_never_start_one() {
    assert_eq!(non_trivia_kinds("my_var")[0], TokenKind::Word);
    assert_eq!(non_trivia_kinds("my-var")[0], TokenKind::Word);
    // A leading `_` is never swept into a following word.
    let kinds = non_trivia_kinds("_var");
    assert_eq!(kinds[0], TokenKind::Punct);
    assert_eq!(kinds[1], TokenKind::Word);
}

#[test]
fn digits_are_never_part_of_a_word() {
    let kinds = non_trivia_kinds("var1");
    assert_eq!(kinds, vec![TokenKind::Word, TokenKind::Unsigned]);
    let kinds = non_trivia_kinds("\\1var");
    assert_eq!(kinds, vec![TokenKind::Shorthand, TokenKind::Word]);
}

// ---- Mode-stack nesting ----

#[test]
fn markup_nested_three_levels_deep_pushes_and_pops_cleanly() {
    let src = "\\markup { \\bold { \\italic \"x\" } }";
    assert_round_trips(src);
    let text = Text::from_str(src).expect("valid text");
    let mut lexer = Lexer::new(&text);
    while lexer.next_token().is_some() {}
    assert_eq!(lexer.mode_depth(), 1, "every mode frame should have closed");
}

#[test]
fn a_bare_markup_argument_does_not_push_a_mode_that_could_never_pop() {
    // No `{` follows `\markup`, so per this lexer's documented scope boundary, no mode is
    // pushed at all — see `crate::lexer`'s module documentation.
    let text = Text::from_str("c4^\\markup \\bold c4 d4").expect("valid text");
    let mut lexer = Lexer::new(&text);
    while lexer.next_token().is_some() {}
    assert_eq!(lexer.mode_depth(), 1);
}

// ---- Cross-mode transition matrix (`docs/LILYPOND-GRAMMAR.md` §2) ----

#[test]
fn cross_mode_transition_matrix() {
    struct Case {
        src: &'static str,
        expect_open_frames_beyond_top: usize,
    }
    let cases = [
        Case {
            src: "{ c4 }",
            expect_open_frames_beyond_top: 0,
        },
        Case {
            src: "\\chordmode { c1:m7 }",
            expect_open_frames_beyond_top: 0,
        },
        Case {
            src: "\\lyricmode { al -- le }",
            expect_open_frames_beyond_top: 0,
        },
        Case {
            src: "\\drummode { bd4 sn }",
            expect_open_frames_beyond_top: 0,
        },
        Case {
            src: "\\figuremode { <6 4> }",
            expect_open_frames_beyond_top: 0,
        },
        Case {
            src: "\\markup { \\bold \"x\" }",
            expect_open_frames_beyond_top: 0,
        },
        Case {
            src: "#(+ 1 2)",
            expect_open_frames_beyond_top: 0,
        },
        Case {
            src: "#(let ((x #{ c4 #})) x)",
            expect_open_frames_beyond_top: 0,
        },
    ];
    for case in cases {
        let text = Text::from_str(case.src).expect("valid text");
        let mut lexer = Lexer::new(&text);
        while lexer.next_token().is_some() {}
        assert_eq!(
            lexer.mode_depth(),
            1 + case.expect_open_frames_beyond_top,
            "{}",
            case.src
        );
        assert_round_trips(case.src);
    }
}

// ---- Structural / punctuation sanity ----

#[test]
fn chord_drum_figure_lyric_constructs_round_trip() {
    for src in [
        "{ \\chordmode { c1:m7 d:sus4 e:6.9- } }",
        "{ \\drummode { bd4 sn hh } }",
        "{ \\figuremode { <6 4> <5> } }",
        "words = \\lyricmode { al -- le sun __ }",
        "{ \\once \\override NoteHead.color = #red c4 \\tweak color #blue d4 }",
    ] {
        assert_round_trips(src);
    }
}

#[test]
fn no_panic_smoke_over_a_grab_bag_of_edge_case_strings() {
    // An unpaired surrogate cannot appear in a Rust `&str` literal at all — the compiler refuses
    // it — which is independent, compile-time confirmation of the same guarantee
    // `crate::error::LexError::InvalidUtf8`'s documentation relies on: `Lexer` only ever sees
    // text `lilycore::text::Text` has already proven is valid UTF-8.
    for src in [
        "", "\0", "{", "}", "\"", "\\", "#", "$", "#{", "#}", "#|", "|#", "%{", "\u{feff}",
    ] {
        let text = Text::from_str(src).expect("every case here is valid UTF-8");
        let mut lexer = Lexer::new(&text);
        while lexer.next_token().is_some() {}
    }
}
