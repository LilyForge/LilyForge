// SPDX-License-Identifier: MIT OR Apache-2.0

//! Contextual documentation must agree with the token's namespace and source definition.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::Write as _;

use lilycore::cancel::CancellationToken;
use lilycore::vfs::{Vfs, VfsPath};
use lilyls::test_support::{
    fake_did_change_whole, fake_did_open, fake_initialize_params_with_root,
};
use lilyls::{LanguageServer, ServerConfig};

/// Derive the coverage inventory from dispatch and mode tables, independently of the help
/// catalogue. Adding a grammar command therefore fails this test if its documentation is absent.
fn parser_commands() -> std::collections::BTreeSet<String> {
    let calls = regex::Regex::new(r#"at_command\("([^"]+)"\)"#).unwrap();
    let tables = regex::Regex::new(r"(?s)const [A-Z_]+\s*:\s*&[^=]+=(.*?);").unwrap();
    let strings = regex::Regex::new(r#""([^"]+)""#).unwrap();
    let mut commands = std::collections::BTreeSet::new();
    for source in [
        include_str!("../../lilyparse/src/parser/music.rs"),
        include_str!("../../lilyparse/src/parser/structure.rs"),
        include_str!("../../lilyparse/src/parser/modes.rs"),
        include_str!("../../lilyparse/src/parser/markup.rs"),
        include_str!("../../lilyparse/src/parser/recovery.rs"),
        include_str!("../../lilyparse/src/lexer/mod.rs"),
    ] {
        let code = source
            .lines()
            .map(|line| line.split("//").next().unwrap())
            .collect::<Vec<_>>()
            .join("\n");
        commands.extend(
            calls
                .captures_iter(&code)
                .map(|capture| capture[1].to_owned()),
        );
        for table in tables.captures_iter(&code) {
            commands.extend(
                strings
                    .captures_iter(&table[1])
                    .map(|capture| capture[1].to_owned()),
            );
        }
    }
    assert!(
        commands.len() >= 61,
        "grammar inventory unexpectedly shrank: {commands:?}"
    );
    commands
}

fn grammar_example(command: &str) -> String {
    match command {
        "version" => String::new(), // the version declaration is already prepended
        "include" => "\\include \"parts.ily\"".to_owned(),
        "language" => "\\language \"italiano\"".to_owned(),
        "score" | "book" | "bookpart" => format!("\\{command} {{ {{ c4 }} }}"),
        "header" | "paper" | "layout" | "midi" => format!("\\{command} {{ }}"),
        "new" | "context" => format!("\\{command} Staff {{ c4 }}"),
        "with" => "\\new Staff \\with { } { c4 }".to_owned(),
        "consists" | "remove" => {
            format!("\\new Staff \\with {{ \\{command} Note_heads_engraver }} {{ c4 }}")
        }
        "accepts" | "denies" | "alias" | "defaultchild" => {
            format!("\\layout {{ \\context {{ \\Staff \\{command} Voice }} }}")
        }
        "name" | "type" => format!("\\layout {{ \\context {{ \\Staff \\{command} Custom }} }}"),
        "description" => {
            "\\layout { \\context { \\Staff \\description \"Custom context\" } }".to_owned()
        }
        "override" => "{ \\override NoteHead.color = #red c4 }".to_owned(),
        "revert" => "{ \\revert NoteHead.color c4 }".to_owned(),
        "set" => "{ \\set Staff.instrumentName = \"Violin\" c4 }".to_owned(),
        "unset" => "{ \\unset Staff.instrumentName c4 }".to_owned(),
        "once" => "{ \\once \\override NoteHead.color = #red c4 }".to_owned(),
        "tweak" => "{ \\tweak color #red c4 }".to_owned(),
        "breve" | "longa" | "maxima" => format!("{{ c\\{command} }}"),
        "markup" | "markuplist" => format!("\\{command} {{ \"text\" }}"),
        "repeat" => "{ \\repeat volta 2 { c4 } }".to_owned(),
        "alternative" => "{ \\repeat volta 2 { c4 } \\alternative { { d4 } { e4 } } }".to_owned(),
        "tuplet" | "times" => format!("{{ \\{command} 3/2 {{ c4 }} }}"),
        "relative" | "fixed" => format!("{{ \\{command} c' {{ c4 }} }}"),
        "absolute" | "grace" | "acciaccatura" | "appoggiatura" => {
            format!("{{ \\{command} {{ c4 }} }}")
        }
        "afterGrace" => "{ \\afterGrace { c4 } { d16 } }".to_owned(),
        "transpose" => "{ \\transpose c d { c4 } }".to_owned(),
        "tag" | "keepWithTag" | "removeWithTag" => format!("{{ \\{command} #'part {{ c4 }} }}"),
        "clef" => "{ \\clef treble c4 }".to_owned(),
        "key" => "{ \\key c \\major c4 }".to_owned(),
        "transposition" => "{ \\transposition c c4 }".to_owned(),
        "time" => "{ \\time 4/4 c4 }".to_owned(),
        "tempo" => "{ \\tempo 4 = 60 c4 }".to_owned(),
        "lyricmode" | "addlyrics" => format!("{{ \\{command} {{ la }} }}"),
        "lyricsto" => "{ \\lyricsto \"voice\" { la } }".to_owned(),
        "chordmode" | "chords" => format!("{{ \\{command} {{ c }} }}"),
        "drummode" => "{ \\drummode { bd4 } }".to_owned(),
        "figuremode" | "figures" => format!("{{ \\{command} {{ <6> }} }}"),
        "change" => "{ \\change Staff = \"lower\" c4 }".to_owned(),
        "hide" | "omit" => format!("{{ \\{command} Stem c4 }}"),
        "accidentalStyle" => "{ \\accidentalStyle modern c4 }".to_owned(),
        "offset" => "{ \\offset Y-offset #1 TextScript c4 }".to_owned(),
        "overrideProperty" => "{ \\overrideProperty Score.NoteHead.color #red c4 }".to_owned(),
        "score-lines" => "\\markuplist \\score-lines { { c4 } }".to_owned(),
        "mm" | "cm" | "in" | "pt" | "bp" => format!("\\paper {{ indent = 3 \\{command} }}"),
        _ => panic!("new grammar command needs a syntactic hover fixture: {command}"),
    }
}

#[test]
fn every_parser_command_has_contextual_documentation_in_every_embedded_version() {
    let mut missing = Vec::new();
    let commands = parser_commands();
    for version in lilyparse::builtins::BuiltinDb::embedded_versions() {
        let db = lilyparse::builtins::BuiltinDb::for_version(version).unwrap();
        for command in &commands {
            let source = format!("\\version \"{version}\"\n{}\n", grammar_example(command));
            let text = lilycore::text::Text::from_str(&source).unwrap();
            let parse = lilyparse::parser::parse_with_builtins(&text, Some(db));
            assert!(parse.errors().is_empty(), "{command}: {:?}", parse.errors());
            let server = server(&source, Some(""));
            let needle = format!("\\{command}");
            let doc = hover(&server, &source, &needle);
            if doc
                .as_ref()
                .is_none_or(|doc| !doc.contains("Open full documentation"))
            {
                missing.push(format!("{version}: \\{command}"));
            } else {
                assert!(doc.unwrap().contains(&format!("_LilyPond {version}_")));
                assert!(
                    has_manual_action(&server, &source, &needle),
                    "{version}: {command}"
                );
            }
        }
    }
    writeln!(
        std::io::stderr().lock(),
        "grammar coverage: {} commands × {} versions; {} missing",
        commands.len(),
        lilyparse::builtins::BuiltinDb::embedded_versions().len(),
        missing.len()
    )
    .unwrap();
    assert!(
        missing.is_empty(),
        "missing contextual documentation:\n{}",
        missing.join("\n")
    );
}

#[test]
fn extracted_catalogue_families_have_contextual_documentation() {
    let mut missing = Vec::new();
    for version in lilyparse::builtins::BuiltinDb::embedded_versions() {
        let db = lilyparse::builtins::BuiltinDb::for_version(version).unwrap();
        let families = [
            ("music", db.music_function_names()),
            ("music event", db.predefined_music_event_names()),
            ("markup", db.markup_command_names()),
            ("grob", db.grob_names()),
            ("grob property", db.grob_property_names()),
            ("context", db.context_names()),
            ("context property", db.context_property_names()),
            ("translator", db.translator_names()),
        ];
        for (family, names) in families {
            let count = names.len();
            let before = missing.len();
            for name in names {
                let (example, needle) = match family {
                    "music" | "music event" => {
                        let command = if name.chars().next().is_some_and(char::is_alphabetic) {
                            format!("\\{name}")
                        } else {
                            name.to_owned()
                        };
                        (format!("{{ {command} }}"), command)
                    }
                    "markup" => (format!("\\markup {{ \\{name} }}"), format!("\\{name}")),
                    "grob" => (
                        format!("{{ \\override {name}.color = #red }}"),
                        name.to_owned(),
                    ),
                    "grob property" => (
                        format!("{{ \\override NoteHead.{name} = ##f }}"),
                        name.to_owned(),
                    ),
                    "context" => (format!("\\new {name} {{ c4 }}"), name.to_owned()),
                    "context property" => {
                        (format!("{{ \\set Staff.{name} = ##f }}"), name.to_owned())
                    }
                    "translator" => (
                        format!("\\new Staff \\with {{ \\consists {name} }} {{ c4 }}"),
                        name.to_owned(),
                    ),
                    _ => unreachable!(),
                };
                let source = format!("\\version \"{version}\"\n{example}\n");
                let server = server(&source, None);
                let doc = hover(&server, &source, &needle);
                if doc
                    .as_ref()
                    .is_none_or(|doc| !doc.contains("lilyforge-help://"))
                {
                    missing.push(format!("{version}: {family} {name}"));
                } else {
                    let doc = doc.unwrap();
                    let expected = catalogue_target(db, family, name);
                    assert_eq!(
                        manual_target(&server, &source, &needle),
                        Some(expected),
                        "{version}: {family} {name}"
                    );
                    assert!(doc.contains(&format!("_LilyPond {version}_")), "{doc}");
                    if matches!(family, "markup" | "grob property" | "context property") {
                        let kind = if family == "markup" {
                            "markup command"
                        } else {
                            family
                        };
                        assert!(
                            doc.contains(&format!("*{kind} ·")),
                            "{family} {name}: {doc}"
                        );
                    }
                }
            }
            writeln!(
                std::io::stderr().lock(),
                "{version} {family}: {}/{} documented",
                count - (missing.len() - before),
                count
            )
            .unwrap();
        }
    }
    assert!(
        missing.is_empty(),
        "missing contextual documentation:\n{}",
        missing.join("\n")
    );
}

fn catalogue_target(
    db: &lilyparse::builtins::BuiltinDb,
    family: &str,
    name: &str,
) -> serde_json::Value {
    match family {
        "grob" | "context" => {
            serde_json::json!({ "kind": "catalog", "catalog-kind": family, "name": name })
        }
        "grob property" => {
            serde_json::json!({ "kind": "catalog", "catalog-kind": "property", "name": name })
        }
        "context property" | "translator" => {
            serde_json::json!({ "kind": "docs-search", "query": name })
        }
        "music event" if !name.chars().next().is_some_and(char::is_alphabetic) => {
            let event = db.predefined_music_event(name).unwrap();
            serde_json::json!({ "kind": "docs-search", "query": if event.event_name.is_empty() { name } else { &event.event_name } })
        }
        _ => {
            serde_json::json!({ "kind": "docs-symbol", "symbol": name.trim_start_matches('\\') })
        }
    }
}

fn server(source: &str, included: Option<&str>) -> LanguageServer {
    let (vfs, fs) = Vfs::in_memory();
    fs.insert_str(VfsPath::new("/project/score.ly").unwrap(), source);
    if let Some(content) = included {
        fs.insert_str(VfsPath::new("/project/parts.ily").unwrap(), content);
    }
    let mut server = LanguageServer::new(vfs, ServerConfig::default());
    server
        .initialize(fake_initialize_params_with_root("file:///project", &[]))
        .unwrap();
    server.initialized();
    server.did_open(fake_did_open("file:///project/score.ly", source));
    server
}

fn position(source: &str, needle: &str) -> lsp_types::Position {
    let inside = if needle.chars().count() > 1 {
        needle.chars().next().unwrap().len_utf8()
    } else {
        0
    };
    let offset = source.rfind(needle).unwrap() + inside;
    let before = &source[..offset];
    lsp_types::Position::new(
        u32::try_from(before.bytes().filter(|&byte| byte == b'\n').count()).unwrap(),
        u32::try_from(before.rsplit('\n').next().unwrap().encode_utf16().count()).unwrap(),
    )
}

fn hover(server: &LanguageServer, source: &str, needle: &str) -> Option<String> {
    let result = server.hover(
        lsp_types::HoverParams {
            text_document_position_params: lsp_types::TextDocumentPositionParams {
                text_document: lsp_types::TextDocumentIdentifier {
                    uri: "file:///project/score.ly".parse().unwrap(),
                },
                position: position(source, needle),
            },
            work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
        },
        &CancellationToken::new(),
    )?;
    let lsp_types::HoverContents::Markup(content) = result.contents else {
        panic!("expected Markdown")
    };
    Some(content.value)
}

fn manual_target(server: &LanguageServer, source: &str, needle: &str) -> Option<serde_json::Value> {
    let at = position(source, needle);
    server
        .code_action(
            lsp_types::CodeActionParams {
                text_document: lsp_types::TextDocumentIdentifier {
                    uri: "file:///project/score.ly".parse().unwrap(),
                },
                range: lsp_types::Range::new(at, at),
                context: lsp_types::CodeActionContext {
                    diagnostics: vec![],
                    only: None,
                    trigger_kind: None,
                },
                work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
                partial_result_params: lsp_types::PartialResultParams::default(),
            },
            &CancellationToken::new(),
        )
        .unwrap()
        .iter()
        .find_map(|action| {
            let lsp_types::CodeActionOrCommand::CodeAction(action) = action else {
                return None;
            };
            let command = action.command.as_ref()?;
            (command.command == "lilyforge.openHelp")
                .then(|| command.arguments.as_ref()?.first().cloned())
                .flatten()
        })
}

fn has_manual_action(server: &LanguageServer, source: &str, needle: &str) -> bool {
    manual_target(server, source, needle).is_some()
}

#[test]
fn catalogue_names_in_markup_text_never_gain_builtin_documentation() {
    for version in lilyparse::builtins::BuiltinDb::embedded_versions() {
        let db = lilyparse::builtins::BuiltinDb::for_version(version).unwrap();
        let names: std::collections::BTreeSet<_> = db
            .music_function_names()
            .into_iter()
            .chain(db.markup_command_names())
            .chain(db.predefined_music_event_names())
            .chain(db.grob_names())
            .chain(db.grob_property_names())
            .chain(db.context_names())
            .chain(db.context_property_names())
            .chain(db.translator_names())
            .filter(|name| name.chars().next().is_some_and(char::is_alphabetic))
            .collect();
        for name in names {
            let source = format!("\\version \"{version}\"\n\\markup {{ {name} }}");
            let server = server(&source, None);
            assert!(
                hover(&server, &source, name).is_none(),
                "{version}: prose {name}"
            );
            assert!(
                !has_manual_action(&server, &source, name),
                "{version}: prose {name}"
            );
        }
    }
}

#[test]
fn every_markup_only_command_stays_out_of_the_music_namespace() {
    for version in lilyparse::builtins::BuiltinDb::embedded_versions() {
        let db = lilyparse::builtins::BuiltinDb::for_version(version).unwrap();
        for name in db.markup_command_names().into_iter().filter(|name| {
            db.music_function(name).is_none()
                && db.extra_command_description(name).is_none()
                && db.predefined_music_event(name).is_none()
        }) {
            let needle = format!("\\{name}");
            let source = format!("\\version \"{version}\"\n{{ {needle} }}");
            let server = server(&source, None);
            assert!(
                hover(&server, &source, &needle).is_none(),
                "{version}: {name}"
            );
            assert!(
                !has_manual_action(&server, &source, &needle),
                "{version}: {name}"
            );
        }
    }
}

#[test]
fn music_only_names_parsed_as_markup_do_not_offer_music_manual_actions() {
    for version in lilyparse::builtins::BuiltinDb::embedded_versions() {
        let db = lilyparse::builtins::BuiltinDb::for_version(version).unwrap();
        let mut checked = 0;
        for name in db
            .music_function_names()
            .into_iter()
            .chain(db.predefined_music_event_names())
            .filter(|name| {
                name.chars().next().is_some_and(char::is_alphabetic)
                    && db.markup_command(name).is_none()
            })
        {
            let needle = format!("\\{name}");
            let source = format!("\\version \"{version}\"\n\\markup {{ {needle} }}");
            let text = lilycore::text::Text::from_str(&source).unwrap();
            let parse = lilyparse::parser::parse_with_builtins(&text, Some(db));
            // Structural recovery may move a keyword out of an unfinished markup. Test only
            // tokens that the parser actually kept in the markup namespace.
            if !parse.syntax().descendants().any(|node| {
                node.kind() == lilyparse::syntax::SyntaxKind::MarkupCommandCall
                    && node
                        .first_token()
                        .is_some_and(|token| token.text() == needle)
            }) {
                continue;
            }
            checked += 1;
            let server = server(&source, None);
            assert!(
                hover(&server, &source, &needle).is_none(),
                "{version}: {name}"
            );
            assert!(
                !has_manual_action(&server, &source, &needle),
                "{version}: {name}"
            );
        }
        assert!(
            checked > 100,
            "{version}: music/markup collision inventory shrank"
        );
    }
}

#[test]
fn property_names_require_the_correct_namespace_and_path_position() {
    for (source, needle) in [
        ("{ \\set Staff.color = #red }", "color"),
        (
            "{ \\override NoteHead.instrumentName = \"Violin\" }",
            "instrumentName",
        ),
        ("{ \\tweak instrumentName \"Violin\" c4 }", "instrumentName"),
        ("{ \\override NoteHead.details.color = #red }", "color"),
        ("{ \\set Staff.instrumentName.color = #red }", "color"),
        ("\\new NoteHead { c4 }", "NoteHead"),
        ("\\new Staff \\with { \\consists Voice } { c4 }", "Voice"),
        ("{ \\clef NoteHead c4 }", "NoteHead"),
        ("\\markup { \\= }", "\\="),
        ("#(ly:grob-property grob 'color)", "ly:grob-property"),
        ("#'font-interface", "font-interface"),
    ] {
        let server = server(source, None);
        assert!(
            hover(&server, source, needle).is_none(),
            "{source}: {needle}"
        );
        assert!(
            !has_manual_action(&server, source, needle),
            "{source}: {needle}"
        );
    }
}

#[test]
fn a_context_field_and_a_music_variable_with_the_same_name_remain_distinct() {
    let source = "instrumentName = { c4 }\n\\new Staff \\with {\n  instrumentName = \"Violin\"\n} { \\instrumentName }";
    let server = server(source, None);
    let field = hover(&server, source, "instrumentName = \"Violin\"").unwrap();
    assert!(field.contains("*context property ·"), "{field}");
    assert_eq!(
        manual_target(&server, source, "instrumentName = \"Violin\""),
        Some(serde_json::json!({ "kind": "docs-search", "query": "instrumentName" }))
    );
    let variable = hover(&server, source, "\\instrumentName").unwrap();
    assert!(variable.contains("user-defined variable"), "{variable}");
    assert!(variable.contains("score.ly:1"), "{variable}");
    assert!(!has_manual_action(&server, source, "\\instrumentName"));
}

#[test]
fn context_and_with_local_assignments_remain_inside_their_block() {
    for (open, close) in [
        ("\\new Staff \\with {", "} { c4 }"),
        ("\\layout { \\context { \\Staff", "} }"),
    ] {
        let source = format!(
            "lower = {{ c4 }}\n{open}\nlower = {{ d4 }}\ninside = \\lower\n{close}\n{{ \\lower }}"
        );
        let language_server = server(&source, None);
        let inside = hover(&language_server, &source, "\\lower\n").unwrap();
        assert!(inside.contains("score.ly:3"), "{inside}");
        let outside = hover(&language_server, &source, "\\lower }").unwrap();
        assert!(outside.contains("score.ly:1"), "{outside}");

        let root = "\\include \"parts.ily\"\n{ \\lower }";
        let included = format!("{open}\nlower = {{ d4 }}\n{close}");
        assert!(hover(&server(root, Some(&included)), root, "\\lower").is_none());
    }
}

#[test]
fn lower_music_variable_wins_over_the_markup_builtin() {
    let source = "lower = { c4 }\n\\score { \\new Staff = \"lower\" \\lower }\n";
    let server = server(source, None);
    let doc = hover(&server, source, "\\lower").unwrap();
    assert!(doc.contains("user-defined variable"), "{doc}");
    assert!(doc.contains("score.ly:1"), "{doc}");
    assert!(!doc.contains("markup command"));
    assert!(!has_manual_action(&server, source, "\\lower"));
}

#[test]
fn included_definition_wins_over_builtin_and_context_alias() {
    let source = "\\include \"parts.ily\"\n\\score { \\new Staff = \"lower\" \\lower }\n";
    let server = server(source, Some("lower = { c4 }\n"));
    let doc = hover(&server, source, "\\lower").unwrap();
    assert!(doc.contains("parts.ily:1"), "{doc}");
    assert!(doc.contains("user-defined variable"), "{doc}");
    assert!(!has_manual_action(&server, source, "\\lower"));
}

#[test]
fn markup_lower_keeps_its_own_namespace() {
    let source = "lower = { c4 }\n\\markup { \\lower #2 \"text\" }\n";
    let server = server(source, None);
    let doc = hover(&server, source, "\\lower").unwrap();
    assert!(doc.contains("markup command"), "{doc}");
    assert!(has_manual_action(&server, source, "\\lower"));
}

#[test]
fn unresolved_music_name_is_not_documented_as_markup() {
    let source = "{ \\lower }\n";
    let server = server(source, None);
    assert!(hover(&server, source, "\\lower").is_none());
    assert!(!has_manual_action(&server, source, "\\lower"));
}

#[test]
fn definition_name_is_documented_as_a_variable() {
    let source = "lower = { c4 }\n";
    let server = server(source, None);
    let doc = hover(&server, source, "lower").unwrap();
    assert!(doc.contains("user-defined variable"), "{doc}");
    assert!(!has_manual_action(&server, source, "lower"));
}

#[test]
fn a_later_definition_does_not_resolve_an_earlier_reference() {
    let source = "{ \\lower }\nlower = { c4 }\n";
    assert!(hover(&server(source, None), source, "\\lower").is_none());
}

#[test]
fn latest_visible_definition_and_unsaved_changes_are_used() {
    let source = "lower = { c4 }\nlower = { d4 }\n{ \\lower }\n";
    let mut server = server(source, None);
    assert!(hover(&server, source, "\\lower")
        .unwrap()
        .contains("score.ly:2"));
    let edited = "other = { d4 }\n{ \\lower }\n";
    server.did_change(fake_did_change_whole("file:///project/score.ly", 2, edited));
    assert!(hover(&server, edited, "\\lower").is_none());
}

#[test]
fn local_fields_do_not_shadow_a_top_level_variable() {
    for block in ["header", "paper", "layout", "midi"] {
        let source = format!("lower = {{ c4 }}\n\\{block} {{ lower = 2 }}\n{{ \\lower }}\n");
        let doc = hover(&server(&source, None), &source, "\\lower").unwrap();
        assert!(doc.contains("score.ly:1"), "{block}: {doc}");
    }
}

#[test]
fn included_local_fields_do_not_leak_into_music_scope() {
    let source = "\\include \"parts.ily\"\n{ \\lower }\n";
    let server = server(source, Some("\\header { lower = 2 }\n"));
    assert!(hover(&server, source, "\\lower").is_none());
}

#[test]
fn a_user_variable_can_shadow_an_argument_free_music_builtin() {
    let source = "pageBreak = { c4 }\n{ \\pageBreak }\n";
    let server = server(source, None);
    assert!(hover(&server, source, "\\pageBreak")
        .unwrap()
        .contains("user-defined variable"));
    assert!(!has_manual_action(&server, source, "\\pageBreak"));
}

#[test]
fn structural_and_markup_score_keep_distinct_documentation() {
    for (source, markup) in [
        ("\\score { c4 }", false),
        ("\\markup { \\score { c4 } }", true),
    ] {
        let doc = hover(&server(source, None), source, "\\score").unwrap();
        assert_eq!(doc.contains("markup command"), markup, "{doc}");
    }
}

#[test]
fn markup_text_is_not_a_command() {
    let source = "\\markup { lower }\n";
    let server = server(source, None);
    assert!(hover(&server, source, "lower").is_none());
    assert!(!has_manual_action(&server, source, "lower"));
}

#[test]
fn catalogue_names_in_markup_prose_are_not_catalogue_references() {
    let source = "\\markup { NoteHead }\n";
    let server = server(source, None);
    assert!(hover(&server, source, "NoteHead").is_none());
    assert!(!has_manual_action(&server, source, "NoteHead"));
}

#[test]
fn grob_property_paths_still_link_to_the_catalogue() {
    let source = "{ \\override NoteHead.color = #red c4 }\n";
    let server = server(source, None);
    assert!(hover(&server, source, "NoteHead")
        .unwrap()
        .contains("catalog/grob/NoteHead"));
    assert!(hover(&server, source, "color")
        .unwrap()
        .contains("catalog/property/color"));
    assert!(has_manual_action(&server, source, "NoteHead"));
}

#[test]
fn context_commands_still_link_to_the_catalogue() {
    let source = "\\layout { \\context { \\Staff } }\n";
    let server = server(source, None);
    assert!(hover(&server, source, "\\Staff")
        .unwrap()
        .contains("catalog/context/Staff"));
    assert!(has_manual_action(&server, source, "\\Staff"));
}

#[test]
fn assignment_rhs_uses_the_same_scoped_definition() {
    let source = "lower = { c4 }\nother = \\lower\n";
    let server = server(source, None);
    assert!(hover(&server, source, "\\lower")
        .unwrap()
        .contains("score.ly:1"));
    assert!(!has_manual_action(&server, source, "\\lower"));
}

#[test]
fn extracted_documentation_is_formatted_without_texinfo_commands() {
    let source = "{ \\relative c' { c4 } }\n";
    let doc = hover(&server(source, None), source, "\\relative").unwrap();
    assert!(doc.starts_with("### `\\relative`"), "{doc}");
    assert!(doc.contains("*music function · 2 arguments*"), "{doc}");
    assert!(doc.contains("*music*"), "{doc}");
    assert!(!doc.contains("@var{"), "{doc}");
    assert!(
        doc.contains("\n\n---\n\n[Open full documentation]"),
        "{doc}"
    );
}

#[test]
fn new_context_keyword_has_hover_documentation() {
    let source = "\\new Staff \\with { instrumentName = \"Violin\" } { c4 }\n";
    let server = server(source, None);
    let doc = hover(&server, source, "\\new").expect("context creation has documentation");
    assert!(doc.contains("### `\\new`"), "{doc}");
    assert!(doc.contains("new context"), "{doc}");
    assert!(doc.contains("lilyforge-help://docs/symbol/new"), "{doc}");
    assert!(has_manual_action(&server, source, "\\new"));
}

#[test]
fn with_context_keyword_has_hover_documentation() {
    let source = "\\new Staff \\with { instrumentName = \"Violin\" } { c4 }\n";
    let server = server(source, None);
    let doc = hover(&server, source, "\\with").expect("context modifications have documentation");
    assert!(doc.contains("### `\\with`"), "{doc}");
    assert!(doc.contains("context properties"), "{doc}");
    assert!(doc.contains("lilyforge-help://docs/symbol/with"), "{doc}");
    assert!(has_manual_action(&server, source, "\\with"));
}

#[test]
fn music_override_keyword_has_hover_documentation() {
    let source = "{ \\override Staff.NoteHead.color = #red c4 }\n";
    let server = server(source, None);
    let doc = hover(&server, source, "\\override").expect("grob overrides have documentation");
    assert!(doc.contains("### `\\override`"), "{doc}");
    assert!(doc.contains("grob property"), "{doc}");
    assert!(!doc.contains("markup command"), "{doc}");
    assert!(
        doc.contains("lilyforge-help://docs/symbol/override"),
        "{doc}"
    );
    assert!(has_manual_action(&server, source, "\\override"));
}

#[test]
fn markup_override_retains_its_distinct_documentation() {
    let source = "\\markup { \\override #'(font-size . 2) \"text\" }\n";
    let server = server(source, None);
    let doc = hover(&server, source, "\\override").expect("markup overrides have documentation");
    assert!(doc.contains("markup command"), "{doc}");
    assert!(has_manual_action(&server, source, "\\override"));
}

#[test]
fn paper_variables_are_not_described_as_user_variables() {
    for (block, name, default) in [
        ("paper", "indent", true),
        ("paper", "line-width", false),
        ("paper", "system-system-spacing", false),
        ("layout", "ragged-right", false),
    ] {
        let source = format!("\\{block} {{\n  {name} = 0\n}}\n");
        let server = server(&source, None);
        let doc = hover(&server, &source, name).unwrap();
        assert!(doc.contains("*`\\paper` variable*"), "{doc}");
        assert_eq!(doc.contains("· default `"), default, "{doc}");
        assert!(!doc.contains("user-defined"), "{doc}");
        assert_eq!(
            manual_target(&server, &source, name),
            Some(serde_json::json!({ "kind": "docs-search", "query": name }))
        );
    }
}

#[test]
fn header_fields_are_documented_and_custom_names_stay_the_users() {
    let source = "\\header { composer = \"A\" }\n";
    let doc = hover(&server(source, None), source, "composer").unwrap();
    assert!(doc.contains("*`\\header` field*"), "{doc}");

    for source in [
        "\\header { mine = 1 }\n",
        "\\paper { mine = 1 }\n",
        "\\layout { mine = 1 }\n",
        "indent = 1\n",
    ] {
        let needle = if source.starts_with("indent") {
            "indent"
        } else {
            "mine"
        };
        let doc = hover(&server(source, None), source, needle).unwrap();
        assert!(doc.contains("user-defined variable"), "{source}: {doc}");
    }
}

#[test]
fn paper_variable_hover_carries_lilyponds_own_description() {
    let source = "\\version \"2.26.0\"\n\\paper {\n  line-width = 180\\mm\n}\n";
    let doc = hover(&server(source, None), source, "line-width").unwrap();
    assert!(doc.contains("· `positive-number?`"), "{doc}");
    assert!(doc.contains("horizontal extent"), "{doc}");
    assert!(!doc.contains("@code"), "{doc}");

    let older = source.replace("2.26.0", "2.24.4");
    let doc = hover(&server(&older, None), &older, "line-width").unwrap();
    assert!(doc.contains("*`\\paper` variable*"), "{doc}");
    assert!(!doc.contains("horizontal extent"), "{doc}");
}
