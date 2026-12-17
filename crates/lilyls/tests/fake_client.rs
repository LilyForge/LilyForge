// SPDX-License-Identifier: MIT OR Apache-2.0

//! The fake-client harness: every test here constructs `lsp_types` request values directly and
//! calls [`LanguageServer`]'s methods, asserting on the returned values — no transport, no process,
//! no `apps/lilyls-server`.

// `unwrap`/`expect`/`panic!` are exactly how a test reports "this precondition I set up myself
// didn't hold" — `docs/CONVENTIONS.md` §1.4 bans them from library code, not from tests. `eprintln!`
// is a deliberate, visible skip notice for the `parts`-fixture tests when the fixture is not
// materialisable in this environment, not application logging.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr
)]

use std::str::FromStr;
use std::sync::Arc;

use lilycore::cancel::CancellationToken;
use lilycore::vfs::{CaseSensitivity, OsFileSystem, Vfs, VfsPath};
use lilyls::test_support::{
    fake_did_change_range, fake_did_change_whole, fake_did_open, fake_initialize_params,
    fake_initialize_params_with_root,
};
use lilyls::{LanguageServer, ServerConfig};

fn uri_for(path: &VfsPath) -> lsp_types::Uri {
    lsp_types::Uri::from_str(&path.to_uri()).expect("valid file:// URI")
}

fn new_server() -> (
    LanguageServer,
    VfsPath,
    Arc<lilycore::vfs::MemoryFileSystem>,
) {
    let (vfs, fs) = Vfs::in_memory();
    let path = VfsPath::new("/score.ly").unwrap();
    (LanguageServer::new(vfs, ServerConfig::default()), path, fs)
}

// ---------------------------------------------------------------------------------------------
// Lifecycle and position-encoding negotiation
// ---------------------------------------------------------------------------------------------

#[test]
fn no_stated_preference_negotiates_the_mandatory_utf16() {
    let (mut server, _path, _fs) = new_server();
    let result = server.initialize(fake_initialize_params()).unwrap();
    assert_eq!(
        result.capabilities.position_encoding,
        Some(lsp_types::PositionEncodingKind::UTF16),
    );
}

#[test]
fn a_client_offering_utf8_first_negotiates_utf8() {
    let (mut server, _path, _fs) = new_server();
    let params = fake_initialize_params_with_root(
        "file:///workspace",
        &[
            lsp_types::PositionEncodingKind::UTF8,
            lsp_types::PositionEncodingKind::UTF16,
        ],
    );
    let result = server.initialize(params).unwrap();
    assert_eq!(
        result.capabilities.position_encoding,
        Some(lsp_types::PositionEncodingKind::UTF8),
    );
}

#[test]
fn a_client_offering_only_utf32_negotiates_utf32() {
    let (mut server, _path, _fs) = new_server();
    let params = fake_initialize_params_with_root(
        "file:///workspace",
        &[lsp_types::PositionEncodingKind::UTF32],
    );
    let result = server.initialize(params).unwrap();
    assert_eq!(
        result.capabilities.position_encoding,
        Some(lsp_types::PositionEncodingKind::UTF32),
    );
}

/// What editors are told the server can do. A line that disappears here takes a feature away from
/// every editor, so a change to the snapshot is a change to a contract: see `docs/COMPATIBILITY.md`.
#[test]
fn the_advertised_capabilities_are_the_recorded_ones() {
    let (mut server, _path, _fs) = new_server();
    let result = server.initialize(fake_initialize_params()).unwrap();
    insta::assert_snapshot!(serde_json::to_string_pretty(&result.capabilities).unwrap());
}

#[test]
fn initialize_twice_is_refused() {
    let (mut server, _path, _fs) = new_server();
    server.initialize(fake_initialize_params()).unwrap();
    let error = server.initialize(fake_initialize_params()).unwrap_err();
    assert!(matches!(error, lilyls::ServerError::AlreadyInitialized));
}

#[test]
fn the_editing_capabilities_are_all_advertised() {
    let (mut server, _path, _fs) = new_server();
    let result = server.initialize(fake_initialize_params()).unwrap();
    let capabilities = result.capabilities;

    assert!(capabilities.document_formatting_provider.is_some());
    assert!(capabilities.document_range_formatting_provider.is_some());
    assert!(capabilities.document_on_type_formatting_provider.is_some());
    assert!(capabilities.code_action_provider.is_some());
    match capabilities.rename_provider {
        Some(lsp_types::OneOf::Right(options)) => {
            assert_eq!(options.prepare_provider, Some(true));
        }
        other => panic!("expected rename options with prepare support, got {other:?}"),
    }
    assert!(capabilities.folding_range_provider.is_some());
    assert!(capabilities.selection_range_provider.is_some());
    assert!(capabilities.document_link_provider.is_some());
    assert!(capabilities.inlay_hint_provider.is_some());
    assert!(capabilities.signature_help_provider.is_some());
    let commands = capabilities
        .execute_command_provider
        .expect("execute_command_provider");
    assert!(commands
        .commands
        .contains(&lilyls::CONVERT_LY_COMMAND.to_owned()));
}

// ---------------------------------------------------------------------------------------------
// Document sync and diagnostics at a byte-correct, encoding-converted position
// ---------------------------------------------------------------------------------------------

#[test]
fn a_syntax_error_is_reported_at_the_correct_position_in_utf8() {
    let (mut server, path, fs) = new_server();
    let content = "\\version \"2.24.0\n{ c4 }\n";
    fs.insert_str(path.clone(), content);

    let params =
        fake_initialize_params_with_root("file:///", &[lsp_types::PositionEncodingKind::UTF8]);
    server.initialize(params).unwrap();
    server.initialized();

    let uri = uri_for(&path);
    server.did_open(fake_did_open(uri.as_str(), content));

    let token = CancellationToken::new();
    let diagnostics = server.diagnostics(&uri, &token).unwrap();
    assert!(
        !diagnostics.is_empty(),
        "an unterminated string should be flagged"
    );
    // The unterminated quote is on line 0; the diagnostic must land there, not past it.
    assert_eq!(diagnostics[0].range.start.line, 0);
}

#[test]
fn a_clean_file_has_no_diagnostics() {
    let (mut server, path, _fs) = new_server();
    let content = "\\version \"2.26.0\"\n{ c4 d4 e4 f4 }\n";

    server.initialize(fake_initialize_params()).unwrap();
    server.initialized();
    let uri = uri_for(&path);
    server.did_open(fake_did_open(uri.as_str(), content));

    let token = CancellationToken::new();
    let diagnostics = server.diagnostics(&uri, &token).unwrap();
    assert!(
        diagnostics.is_empty(),
        "a well-formed file should have no diagnostics: {diagnostics:?}"
    );
}

#[test]
fn a_static_problem_carries_an_offline_contextual_reference() {
    let (mut server, path, _fs) = new_server();
    server.initialize(fake_initialize_params()).unwrap();
    server.initialized();
    let uri = uri_for(&path);
    server.did_open(fake_did_open(
        uri.as_str(),
        "\\version \"2.24.0\"\n{ c4 }\n",
    ));

    let diagnostics = server
        .diagnostics(&uri, &CancellationToken::new())
        .expect("open document");
    let outdated = diagnostics
        .iter()
        .find(|diagnostic| {
            matches!(
                diagnostic.code.as_ref(),
                Some(lsp_types::NumberOrString::String(code)) if code == "LP0003"
            )
        })
        .expect("2.24 predates the newest embedded database");
    assert_eq!(
        outdated
            .code_description
            .as_ref()
            .map(|description| description.href.as_str()),
        Some("lilyforge-help://docs/symbol/version")
    );
    assert_eq!(
        outdated.data,
        Some(serde_json::json!({ "kind": "docs-symbol", "symbol": "version" }))
    );
}

#[test]
fn unknown_command_diagnostics_use_the_documents_declared_version() {
    let older = lilyparse::builtins::BuiltinDb::for_version(
        lilyparse::builtins::BuiltinDbVersion::new(2, 24, 4),
    )
    .unwrap();
    let newer = lilyparse::builtins::BuiltinDb::for_version(
        lilyparse::builtins::BuiltinDbVersion::new(2, 26, 0),
    )
    .unwrap();
    let name = newer
        .markup_command_names()
        .into_iter()
        .find(|candidate| older.markup_command(candidate).is_none())
        .expect("the two extracted markup vocabularies differ");

    let diagnostics_for = |version: &str| {
        let (mut server, path, _fs) = new_server();
        server.initialize(fake_initialize_params()).unwrap();
        server.initialized();
        let uri = uri_for(&path);
        let content = format!("\\version \"{version}\"\n\\markup \\{name} x\n");
        server.did_open(fake_did_open(uri.as_str(), &content));
        server
            .diagnostics(&uri, &CancellationToken::new())
            .expect("open document")
    };

    let older_diagnostics = diagnostics_for("2.24.4");
    assert!(
        older_diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("unknown markup command")),
        "a command absent from 2.24 must not be accepted from the 2.26 database: {older_diagnostics:?}"
    );
    let newer_diagnostics = diagnostics_for("2.26.0");
    assert!(
        !newer_diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("unknown markup command")),
        "the same command is supported by the declared 2.26 database: {newer_diagnostics:?}"
    );
}

#[test]
fn diagnostics_is_none_for_a_document_that_was_never_opened() {
    let (mut server, path, _fs) = new_server();
    server.initialize(fake_initialize_params()).unwrap();
    server.initialized();
    let uri = uri_for(&path);
    let token = CancellationToken::new();
    assert!(server.diagnostics(&uri, &token).is_none());
}

#[test]
fn incremental_did_change_updates_the_document() {
    let (mut server, path, _fs) = new_server();
    let content = "\\version \"2.26.0\"\n{ c4 d4 }\n";
    server.initialize(fake_initialize_params()).unwrap();
    server.initialized();
    let uri = uri_for(&path);
    server.did_open(fake_did_open(uri.as_str(), content));

    // Replace "d4" (line 1, columns 5..7) with "e4".
    let range = lsp_types::Range {
        start: lsp_types::Position {
            line: 1,
            character: 5,
        },
        end: lsp_types::Position {
            line: 1,
            character: 7,
        },
    };
    server.did_change(fake_did_change_range(uri.as_str(), 2, range, "e4"));

    let token = CancellationToken::new();
    // The document should still be well-formed (no diagnostics) after the incremental edit.
    let diagnostics = server.diagnostics(&uri, &token).unwrap();
    assert!(
        diagnostics.is_empty(),
        "expected a clean edit result: {diagnostics:?}"
    );
}

#[test]
fn did_close_makes_the_document_unqueryable_again() {
    let (mut server, path, _fs) = new_server();
    let content = "\\version \"2.24.0\"\n{ c4 }\n";
    server.initialize(fake_initialize_params()).unwrap();
    server.initialized();
    let uri = uri_for(&path);
    server.did_open(fake_did_open(uri.as_str(), content));

    let token = CancellationToken::new();
    assert!(server.diagnostics(&uri, &token).is_some());

    server.did_close(lsp_types::DidCloseTextDocumentParams {
        text_document: lsp_types::TextDocumentIdentifier { uri: uri.clone() },
    });
    assert!(server.diagnostics(&uri, &token).is_none());
}

#[test]
fn a_whole_document_replace_is_also_handled() {
    let (mut server, path, _fs) = new_server();
    server.initialize(fake_initialize_params()).unwrap();
    server.initialized();
    let uri = uri_for(&path);
    server.did_open(fake_did_open(
        uri.as_str(),
        "\\version \"2.26.0\"\n{ c4 }\n",
    ));
    server.did_change(fake_did_change_whole(
        uri.as_str(),
        2,
        "\\version \"2.26.0\"\n{ c4 d4 e4 }\n",
    ));

    let token = CancellationToken::new();
    let diagnostics = server.diagnostics(&uri, &token).unwrap();
    assert!(
        diagnostics.is_empty(),
        "expected a clean whole-document replace: {diagnostics:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// Cancellation
// ---------------------------------------------------------------------------------------------

#[test]
fn an_already_cancelled_token_yields_no_diagnostics() {
    let (mut server, path, _fs) = new_server();
    server.initialize(fake_initialize_params()).unwrap();
    server.initialized();
    let uri = uri_for(&path);
    server.did_open(fake_did_open(
        uri.as_str(),
        "\\version \"2.24.0\"\n{ c4 }\n",
    ));

    let token = CancellationToken::new();
    token.cancel();
    assert!(server.diagnostics(&uri, &token).is_none());
    assert!(server
        .hover(
            lsp_types::HoverParams {
                text_document_position_params: lsp_types::TextDocumentPositionParams {
                    text_document: lsp_types::TextDocumentIdentifier { uri: uri.clone() },
                    position: lsp_types::Position {
                        line: 0,
                        character: 0
                    },
                },
                work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
            },
            &token,
        )
        .is_none());
}

// ---------------------------------------------------------------------------------------------
// the design against the `parts` project fixture: multi-file, real filesystem
// ---------------------------------------------------------------------------------------------

struct PartsFixture {
    root: camino::Utf8PathBuf,
}

impl PartsFixture {
    fn open() -> Option<Self> {
        let fixture = lilyfixtures::projects::get("parts").ok()??;
        let tree = lilyfixtures::projects::materialise_project(&fixture).ok()?;
        Some(Self { root: tree.keep() })
    }

    fn path(&self, relative: &str) -> VfsPath {
        VfsPath::new(self.root.join(relative)).unwrap()
    }

    fn read(&self, relative: &str) -> String {
        std::fs::read_to_string(self.root.join(relative).as_std_path()).unwrap()
    }
}

fn os_server() -> LanguageServer {
    let vfs = Vfs::new(
        Arc::new(OsFileSystem),
        CaseSensitivity::default_for_platform(),
    );
    LanguageServer::new(vfs, ServerConfig::default())
}

#[test]
fn goto_definition_crosses_an_include_boundary_in_the_parts_fixture() {
    let Some(fixture) = PartsFixture::open() else {
        eprintln!("skipping: fixtures/projects/parts not available");
        return;
    };

    let mut server = os_server();
    let params = fake_initialize_params_with_root(&fixture.path(".").to_uri(), &[]);
    server.initialize(params).unwrap();
    server.initialized();

    let violin_path = fixture.path("parts/violin.ly");
    let violin_uri = uri_for(&violin_path);
    let violin_content = fixture.read("parts/violin.ly");
    server.did_open(fake_did_open(violin_uri.as_str(), &violin_content));

    // Line 5 (0-indexed) is `  \new Staff \violinMusic`; column 18 sits inside `violinMusic`.
    let token = CancellationToken::new();
    let response = server
        .goto_definition(
            lsp_types::GotoDefinitionParams {
                text_document_position_params: lsp_types::TextDocumentPositionParams {
                    text_document: lsp_types::TextDocumentIdentifier { uri: violin_uri },
                    position: lsp_types::Position {
                        line: 5,
                        character: 18,
                    },
                },
                work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
                partial_result_params: lsp_types::PartialResultParams::default(),
            },
            &token,
        )
        .expect("violinMusic should resolve to its definition in lib/music.ily");

    let lsp_types::GotoDefinitionResponse::Scalar(location) = response else {
        panic!("expected a single resolved location");
    };
    assert!(
        location.uri.as_str().ends_with("lib/music.ily"),
        "definition should be attributed to lib/music.ily, got {}",
        location.uri.as_str(),
    );
    assert_eq!(
        location.range.start.line, 2,
        "violinMusic is defined on line 2 of lib/music.ily"
    );
}

#[test]
fn an_error_in_an_included_file_is_published_against_that_files_own_uri() {
    let Some(fixture) = PartsFixture::open() else {
        eprintln!("skipping: fixtures/projects/parts not available");
        return;
    };

    let mut server = os_server();
    let params = fake_initialize_params_with_root(&fixture.path(".").to_uri(), &[]);
    server.initialize(params).unwrap();
    server.initialized();

    let lib_path = fixture.path("lib/music.ily");
    let lib_uri = uri_for(&lib_path);
    let broken = "\\version \"2.24.0\n\nviolinMusic = \\relative c'' { c4 d e f }\n";
    server.did_open(fake_did_open(lib_uri.as_str(), broken));

    let token = CancellationToken::new();
    let diagnostics = server.diagnostics(&lib_uri, &token).unwrap();
    assert!(
        !diagnostics.is_empty(),
        "the unterminated string in lib/music.ily should be reported against its own URI",
    );
}

#[test]
fn document_symbols_reports_the_score_hierarchy() {
    let Some(fixture) = PartsFixture::open() else {
        eprintln!("skipping: fixtures/projects/parts not available");
        return;
    };

    let mut server = os_server();
    let params = fake_initialize_params_with_root(&fixture.path(".").to_uri(), &[]);
    server.initialize(params).unwrap();
    server.initialized();

    let cello_path = fixture.path("parts/cello.ly");
    let cello_uri = uri_for(&cello_path);
    server.did_open(fake_did_open(
        cello_uri.as_str(),
        &fixture.read("parts/cello.ly"),
    ));

    let token = CancellationToken::new();
    let response = server
        .document_symbols(
            lsp_types::DocumentSymbolParams {
                text_document: lsp_types::TextDocumentIdentifier { uri: cello_uri },
                work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
                partial_result_params: lsp_types::PartialResultParams::default(),
            },
            &token,
        )
        .unwrap();
    let lsp_types::DocumentSymbolResponse::Nested(symbols) = response else {
        panic!("expected a hierarchical response");
    };
    assert!(
        !symbols.is_empty(),
        "a \\score with a Staff should produce at least one symbol"
    );
}

/// The outline names assignments, books, bookparts, scores, contexts and relevant definitions — not
/// contexts alone.
#[test]
fn document_symbols_outline_names_assignments_books_and_scores() {
    let (mut server, path, _fs) = new_server();
    server.initialize(fake_initialize_params()).unwrap();
    server.initialized();
    let uri = uri_for(&path);
    let content = concat!(
        "\\version \"2.24.0\"\n",
        "melody = { c'4 d'4 }\n",
        "\\book {\n",
        "  \\bookpart {\n",
        "    \\header { title = \"A\" }\n",
        "    \\score {\n",
        "      \\new Staff = \"upper\" { \\melody }\n",
        "      \\layout { }\n",
        "    }\n",
        "  }\n",
        "}\n",
    );
    server.did_open(fake_did_open(uri.as_str(), content));

    let token = CancellationToken::new();
    let response = server
        .document_symbols(
            lsp_types::DocumentSymbolParams {
                text_document: lsp_types::TextDocumentIdentifier { uri },
                work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
                partial_result_params: lsp_types::PartialResultParams::default(),
            },
            &token,
        )
        .unwrap();
    let lsp_types::DocumentSymbolResponse::Nested(symbols) = response else {
        panic!("expected a hierarchical response");
    };

    let top: Vec<&str> = symbols.iter().map(|symbol| symbol.name.as_str()).collect();
    assert_eq!(top, vec!["melody", "\\book"], "top level: {top:?}");

    // Containment is the CST's own, so the chain is book > bookpart > {header, score}.
    let bookpart = symbols[1].children.as_ref().unwrap();
    assert_eq!(bookpart.len(), 1);
    assert_eq!(bookpart[0].name, "\\bookpart");
    let inside: Vec<&str> = bookpart[0]
        .children
        .as_ref()
        .unwrap()
        .iter()
        .map(|symbol| symbol.name.as_str())
        .collect();
    assert_eq!(
        inside,
        vec!["\\header", "\\score"],
        "in bookpart: {inside:?}"
    );

    // `\new Staff = "upper"` reads under its own name, detailed by its type, and sits under the
    // score even though sequential-music nodes lie between them in the tree.
    let score = &bookpart[0].children.as_ref().unwrap()[1];
    let in_score: Vec<&str> = score
        .children
        .as_ref()
        .unwrap()
        .iter()
        .map(|symbol| symbol.name.as_str())
        .collect();
    assert_eq!(
        in_score,
        vec!["upper", "\\layout"],
        "in score: {in_score:?}"
    );
    assert_eq!(
        score.children.as_ref().unwrap()[0].detail.as_deref(),
        Some("Staff")
    );

    // Every span is real source, and the selection range is inside the full range.
    for symbol in &symbols {
        assert!(symbol.selection_range.start >= symbol.range.start);
        assert!(symbol.selection_range.end <= symbol.range.end);
    }
    // `title = "A"` is an assignment too: the header block is not a leaf.
    let header = &bookpart[0].children.as_ref().unwrap()[0];
    let fields: Vec<&str> = header
        .children
        .as_ref()
        .unwrap()
        .iter()
        .map(|symbol| symbol.name.as_str())
        .collect();
    assert_eq!(fields, vec!["title"]);
}

// ---------------------------------------------------------------------------------------------
// Completion
// ---------------------------------------------------------------------------------------------

#[test]
fn completion_after_backslash_offers_known_commands() {
    let (mut server, path, _fs) = new_server();
    server.initialize(fake_initialize_params()).unwrap();
    server.initialized();
    let uri = uri_for(&path);
    let content = "\\version \"2.24.0\"\n{ \\clef }\n";
    server.did_open(fake_did_open(uri.as_str(), content));

    let token = CancellationToken::new();
    let response = server
        .completion(
            lsp_types::CompletionParams {
                text_document_position: lsp_types::TextDocumentPositionParams {
                    text_document: lsp_types::TextDocumentIdentifier { uri },
                    position: lsp_types::Position {
                        line: 1,
                        character: 7,
                    },
                },
                work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
                partial_result_params: lsp_types::PartialResultParams::default(),
                context: None,
            },
            &token,
        )
        .unwrap();
    let lsp_types::CompletionResponse::Array(items) = response else {
        panic!("expected a plain array response");
    };
    assert!(
        items.iter().any(|item| item.label == "\\clef"),
        "expected \\clef among the offered commands: {items:?}",
    );
    let clef = items
        .iter()
        .find(|item| item.label == "\\clef")
        .expect("clef was found above");
    assert!(
        clef.detail
            .as_deref()
            .is_some_and(|detail| detail.contains("LilyPond 2.24.4")),
        "completion must label the database selected by the document's version: {clef:?}",
    );
    let Some(lsp_types::Documentation::MarkupContent(documentation)) = &clef.documentation else {
        panic!("completion must link to the full local reference: {clef:?}");
    };
    assert!(documentation
        .value
        .contains("lilyforge-help://docs/symbol/clef"));
}

#[test]
fn completion_after_override_grob_dot_offers_its_properties() {
    let (mut server, path, _fs) = new_server();
    server.initialize(fake_initialize_params()).unwrap();
    server.initialized();
    let uri = uri_for(&path);
    let content = "\\version \"2.24.0\"\n{ \\override NoteHead. }\n";
    server.did_open(fake_did_open(uri.as_str(), content));

    let token = CancellationToken::new();
    let response = server
        .completion(
            lsp_types::CompletionParams {
                text_document_position: lsp_types::TextDocumentPositionParams {
                    text_document: lsp_types::TextDocumentIdentifier { uri },
                    position: lsp_types::Position {
                        line: 1,
                        character: 21,
                    },
                },
                work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
                partial_result_params: lsp_types::PartialResultParams::default(),
                context: None,
            },
            &token,
        )
        .unwrap();
    let lsp_types::CompletionResponse::Array(items) = response else {
        panic!("expected a plain array response");
    };
    assert!(
        !items.is_empty(),
        "expected NoteHead's own properties to be offered, got none",
    );
}

#[test]
fn completion_after_backslash_offers_structural_keywords_and_articulations() {
    let (mut server, path, _fs) = new_server();
    server.initialize(fake_initialize_params()).unwrap();
    server.initialized();
    let uri = uri_for(&path);
    let content = "\\version \"2.24.0\"\n{ \\mark }\n";
    server.did_open(fake_did_open(uri.as_str(), content));

    let token = CancellationToken::new();
    let response = server
        .completion(
            lsp_types::CompletionParams {
                text_document_position: lsp_types::TextDocumentPositionParams {
                    text_document: lsp_types::TextDocumentIdentifier { uri },
                    position: lsp_types::Position {
                        line: 1,
                        character: 7,
                    },
                },
                work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
                partial_result_params: lsp_types::PartialResultParams::default(),
                context: None,
            },
            &token,
        )
        .unwrap();
    let lsp_types::CompletionResponse::Array(items) = response else {
        panic!("expected a plain array response");
    };
    assert!(
        items.iter().any(|item| item.label == "\\markup"),
        "expected \\markup (a structural keyword, not a real music function) among the offered commands: {items:?}",
    );
}

/// One completion request against a freshly opened document, for the vocabulary-driven situations.
/// The situation tests above predate this helper and are deliberately left spelled out, so that a
/// change to it can never silently alter what they assert.
fn complete_at(content: &str, line: u32, character: u32) -> Vec<lsp_types::CompletionItem> {
    let (mut server, path, _fs) = new_server();
    server.initialize(fake_initialize_params()).unwrap();
    server.initialized();
    let uri = uri_for(&path);
    server.did_open(fake_did_open(uri.as_str(), content));

    let token = CancellationToken::new();
    let response = server
        .completion(
            lsp_types::CompletionParams {
                text_document_position: lsp_types::TextDocumentPositionParams {
                    text_document: lsp_types::TextDocumentIdentifier { uri },
                    position: lsp_types::Position { line, character },
                },
                work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
                partial_result_params: lsp_types::PartialResultParams::default(),
                context: None,
            },
            &token,
        )
        .expect("an open document always answers");
    let lsp_types::CompletionResponse::Array(items) = response else {
        panic!("expected a plain array response");
    };
    items
}

fn labels(items: &[lsp_types::CompletionItem]) -> Vec<&str> {
    items.iter().map(|item| item.label.as_str()).collect()
}

#[test]
fn completion_inside_a_with_block_offers_context_properties() {
    let items = complete_at(
        "\\version \"2.24.0\"\n\\new Staff \\with {\n  \n} { c4 }\n",
        2,
        2,
    );
    assert!(
        labels(&items).contains(&"instrumentName"),
        "a \\with block must offer context properties: {:?}",
        labels(&items),
    );
    let property = items
        .iter()
        .find(|item| item.label == "instrumentName")
        .expect("found above");
    assert_eq!(property.kind, Some(lsp_types::CompletionItemKind::PROPERTY));
    assert!(
        property.detail.as_deref().is_some_and(
            |detail| detail.contains("cheap-markup?") && detail.contains("LilyPond 2.24.4")
        ),
        "a context property must carry its predicate and its release: {property:?}",
    );
}

/// The `\with` block is opened on one line and typed into on another, which is exactly the case a
/// line-prefix read cannot see and the CST can — and it holds while the block is still unclosed,
/// which is the state it is in for most of the time anyone is typing in it.
#[test]
fn completion_inside_an_unterminated_with_block_still_offers_context_properties() {
    let items = complete_at("\\version \"2.24.0\"\n\\new Staff \\with {\n  \n", 2, 2);
    assert!(
        labels(&items).contains(&"instrumentName"),
        "{:?}",
        labels(&items)
    );
}

#[test]
fn completion_inside_a_with_block_filters_by_what_has_been_typed() {
    let items = complete_at(
        "\\version \"2.24.0\"\n\\new Staff \\with {\n  instr\n} { c4 }\n",
        2,
        7,
    );
    assert!(
        labels(&items).contains(&"instrumentName"),
        "{:?}",
        labels(&items)
    );
    assert!(
        !labels(&items).contains(&"midiInstrument"),
        "a partial word must filter the list: {:?}",
        labels(&items),
    );
}

/// Ranked, never filtered, at the surface a user sees: the properties a `Staff`'s own engravers
/// declare sort first, and the ones no translator declares are still offered behind them rather
/// than hidden.
#[test]
fn completion_inside_a_with_block_ranks_the_contexts_own_properties_first() {
    let items = complete_at(
        "\\version \"2.24.0\"\n\\new Staff \\with {\n  \n} { c4 }\n",
        2,
        2,
    );
    let sort_text = |label: &str| {
        items
            .iter()
            .find(|item| item.label == label)
            .unwrap_or_else(|| panic!("{label} must be offered"))
            .sort_text
            .clone()
            .unwrap_or_else(|| panic!("{label} must be ranked"))
    };
    assert!(
        sort_text("instrumentName") < sort_text("midiInstrument"),
        "a Staff's own declared properties rank first",
    );
    assert!(
        sort_text("midiInstrument").starts_with('1'),
        "an undeclared property is ranked last, never dropped",
    );
}

#[test]
fn completion_inside_a_with_block_offers_the_block_commands_first() {
    let items = complete_at(
        "\\version \"2.24.0\"\n\\new Staff \\with {\n  \\c\n} { c4 }\n",
        2,
        4,
    );
    let consists = items
        .iter()
        .find(|item| item.label == "\\consists")
        .expect("a \\with block must offer \\consists");
    let other = items
        .iter()
        .find(|item| item.label != "\\consists" && item.label != "\\override")
        .expect("the general command list is kept behind the block's own");
    assert!(
        consists.sort_text < other.sort_text,
        "block commands rank ahead of the general list: {consists:?} vs {other:?}",
    );
}

#[test]
fn completion_inside_a_context_definition_offers_its_definition_commands() {
    let items = complete_at(
        "\\version \"2.24.0\"\n\\layout {\n  \\context {\n    \\a\n  }\n}\n",
        3,
        6,
    );
    assert!(
        labels(&items).contains(&"\\accepts"),
        "a \\context definition takes \\accepts, which a \\with block does not: {:?}",
        labels(&items),
    );
}

#[test]
fn completion_after_set_offers_contexts_and_context_properties() {
    let items = complete_at("\\version \"2.24.0\"\n{ \\set  }\n", 1, 7);
    assert!(labels(&items).contains(&"Staff"), "{:?}", labels(&items));
    assert!(
        labels(&items).contains(&"instrumentName"),
        "{:?}",
        labels(&items),
    );
}

#[test]
fn completion_after_set_with_a_context_path_offers_properties_only() {
    let items = complete_at("\\version \"2.24.0\"\n{ \\set Staff. }\n", 1, 13);
    assert!(
        labels(&items).contains(&"instrumentName"),
        "{:?}",
        labels(&items),
    );
    assert!(
        !labels(&items).contains(&"Staff"),
        "a context name after a context path is not a legal continuation: {:?}",
        labels(&items),
    );
}

#[test]
fn completion_after_unset_offers_context_properties() {
    let items = complete_at("\\version \"2.24.0\"\n{ \\unset Staff. }\n", 1, 15);
    assert!(
        labels(&items).contains(&"instrumentName"),
        "{:?}",
        labels(&items),
    );
}

/// `\settingsFrom` starts with `\set`, and must not be mistaken for it.
#[test]
fn a_longer_command_starting_with_set_is_not_treated_as_set() {
    let items = complete_at("\\version \"2.24.0\"\n{ \\settingsFrom  }\n", 1, 16);
    assert!(
        !labels(&items).contains(&"instrumentName"),
        "\\settingsFrom is not \\set: {:?}",
        labels(&items),
    );
}

#[test]
fn completion_after_consists_offers_translators() {
    let items = complete_at(
        "\\version \"2.24.0\"\n\\new Staff \\with {\n  \\consists \n} { c4 }\n",
        2,
        12,
    );
    let engraver = items
        .iter()
        .find(|item| item.label == "Ambitus_engraver")
        .unwrap_or_else(|| panic!("expected engravers to be offered: {:?}", labels(&items)));
    assert!(
        engraver
            .detail
            .as_deref()
            .is_some_and(|detail| detail.starts_with("engraver")),
        "a translator item names which kind it is: {engraver:?}",
    );
}

#[test]
fn completion_after_consists_offers_translators_inside_a_string_too() {
    let items = complete_at(
        "\\version \"2.24.0\"\n\\new Staff \\with {\n  \\consists \"Amb\n} { c4 }\n",
        2,
        16,
    );
    assert!(
        labels(&items).contains(&"Ambitus_engraver"),
        "both spellings of the argument are legal: {:?}",
        labels(&items),
    );
}

#[test]
fn completion_after_remove_offers_translators() {
    let items = complete_at(
        "\\version \"2.24.0\"\n\\new Staff \\with {\n  \\remove \n} { c4 }\n",
        2,
        10,
    );
    assert!(
        labels(&items).contains(&"Ambitus_engraver"),
        "{:?}",
        labels(&items),
    );
}

#[test]
fn a_boolean_context_property_offers_its_two_values() {
    let items = complete_at(
        "\\version \"2.24.0\"\n\\new Staff \\with {\n  autoBeaming = \n} { c4 }\n",
        2,
        16,
    );
    assert_eq!(labels(&items), vec!["#t", "#f"]);
}

/// The remaining completion situations, the ones the extracted closed vocabularies exist to answer.
#[test]
fn completion_after_clef_offers_clef_names() {
    let items = complete_at("\\version \"2.24.0\"\n{ \\clef  }\n", 1, 9);
    assert!(labels(&items).contains(&"treble"), "{:?}", labels(&items));
    assert!(labels(&items).contains(&"bass"), "{:?}", labels(&items));
    let treble = items
        .iter()
        .find(|item| item.label == "treble")
        .expect("found above");
    assert!(
        treble
            .detail
            .as_deref()
            .is_some_and(|detail| detail.contains("clef") && detail.contains("LilyPond 2.24.4")),
        "{treble:?}",
    );
}

/// `\clef "treble"` and `\clef treble` are both legal, so both spellings complete.
#[test]
fn completion_after_clef_offers_clef_names_inside_a_string_too() {
    let items = complete_at("\\version \"2.24.0\"\n{ \\clef \"tr }\n", 1, 11);
    assert_eq!(labels(&items), vec!["treble"], "{:?}", labels(&items));
}

/// A finished argument is not a word being typed: completing there would replace a name the user
/// has already chosen.
#[test]
fn completion_after_a_finished_clef_argument_offers_no_clefs() {
    let items = complete_at("\\version \"2.24.0\"\n{ \\clef \"treble\" }\n", 1, 16);
    assert!(!labels(&items).contains(&"treble"), "{:?}", labels(&items));
}

/// The modes rank ahead of the general command list rather than replacing it: `\key c \myScale`
/// is legal, and a user-defined scale must stay reachable.
#[test]
fn completion_after_key_and_a_tonic_offers_the_modes_first() {
    let items = complete_at("\\version \"2.24.0\"\n{ \\key c \\m }\n", 1, 11);
    let major = items
        .iter()
        .find(|item| item.label == "\\major")
        .unwrap_or_else(|| panic!("expected \\major: {:?}", labels(&items)));
    assert_eq!(major.insert_text.as_deref(), Some("major"));
    let other = items
        .iter()
        .find(|item| !item.label.starts_with("\\m") || item.label == "\\markup")
        .or_else(|| items.iter().find(|item| item.label != "\\major"))
        .expect("the general command list is kept behind the modes");
    assert!(
        major.sort_text < other.sort_text,
        "{major:?} must rank ahead of {other:?}",
    );
}

#[test]
fn completion_after_repeat_offers_the_repeat_types() {
    let items = complete_at("\\version \"2.24.0\"\n{ \\repeat  }\n", 1, 11);
    assert!(labels(&items).contains(&"volta"), "{:?}", labels(&items));
    assert!(labels(&items).contains(&"tremolo"), "{:?}", labels(&items));
}

#[test]
fn completion_after_accidental_style_offers_contexts_and_styles() {
    let items = complete_at("\\version \"2.24.0\"\n{ \\accidentalStyle  }\n", 1, 20);
    assert!(labels(&items).contains(&"Staff"), "{:?}", labels(&items));
    assert!(labels(&items).contains(&"modern"), "{:?}", labels(&items));
}

#[test]
fn completion_after_an_accidental_style_context_path_offers_styles_only() {
    let items = complete_at(
        "\\version \"2.24.0\"\n{ \\accidentalStyle Staff. }\n",
        1,
        25,
    );
    assert!(labels(&items).contains(&"modern"), "{:?}", labels(&items));
    assert!(
        !labels(&items).contains(&"Staff"),
        "a context name after a context path is not a legal continuation: {:?}",
        labels(&items),
    );
}

#[test]
fn completion_after_omit_offers_contexts_and_grobs() {
    let items = complete_at("\\version \"2.24.0\"\n{ \\omit  }\n", 1, 9);
    assert!(labels(&items).contains(&"Staff"), "{:?}", labels(&items));
    assert!(labels(&items).contains(&"NoteHead"), "{:?}", labels(&items));
}

#[test]
fn completion_after_language_offers_the_note_name_languages() {
    let items = complete_at("\\version \"2.24.0\"\n\\language \"eng\n", 1, 14);
    assert_eq!(labels(&items), vec!["english"], "{:?}", labels(&items));
}

#[test]
fn completion_after_musicglyph_offers_glyph_names() {
    let items = complete_at(
        "\\version \"2.24.0\"\n{ c4^\\markup { \\musicglyph #\"clefs.C }\n",
        1,
        36,
    );
    assert!(labels(&items).contains(&"clefs.C"), "{:?}", labels(&items));
}

/// The value of a string-valued property, inside a `\with` block — which is also the check that a
/// half-typed string shadows the block it is in, rather than being answered with the block's own
/// word list.
#[test]
fn completion_of_a_midi_instrument_value_offers_the_instrument_names() {
    let items = complete_at(
        "\\version \"2.24.0\"\n\\new Staff \\with {\n  midiInstrument = #\"acou\n} { c4 }\n",
        2,
        25,
    );
    assert!(
        labels(&items).contains(&"acoustic grand"),
        "{:?}",
        labels(&items),
    );
    assert!(
        !labels(&items).contains(&"midiInstrument"),
        "a value is not a property name: {:?}",
        labels(&items),
    );
}

/// After a `\`, completion promises "commands, music functions and markup functions, **and your own
/// variables**", and the user's own variables were the part that never arrived: a reference is
/// spelled `\name`, which the command situation recognises, so the fallback that offered them was
/// unreachable for the only spelling a reference has. Found by a test written for a different
/// situation entirely.
#[test]
fn completion_after_backslash_offers_the_documents_own_variables() {
    let items = complete_at(
        "\\version \"2.24.0\"\nmyVariable = { c4 }\n{ \\myVaria }\n",
        2,
        10,
    );
    let variable = items
        .iter()
        .find(|item| item.label == "\\myVariable")
        .unwrap_or_else(|| panic!("expected the document's own variable: {:?}", labels(&items)));
    assert_eq!(variable.kind, Some(lsp_types::CompletionItemKind::VARIABLE));
    assert_eq!(variable.insert_text.as_deref(), Some("myVariable"));
}

/// A string whose value space no vocabulary defines answers nothing, rather than answering a
/// question about a value with the enclosing block's list of names.
///
/// The document defines a variable on purpose: without one, an empty answer would also be what
/// the fallback produces, and the test would pass whether or not the situation was recognised.
#[test]
fn completion_of_a_string_value_with_no_vocabulary_offers_nothing() {
    let content = "\\version \"2.24.0\"\nmyVariable = { c4 }\n\\header {\n  title = \"My Piec\n}\n";
    let items = complete_at(content, 3, 18);
    assert!(items.is_empty(), "{:?}", labels(&items));

    // The same cursor with the string never opened does reach the fallback, which proves the
    // assertion above is about the situation and not about an empty document.
    let without_string =
        "\\version \"2.24.0\"\nmyVariable = { c4 }\n\\header {\n  \\myVariabl\n}\n";
    let fallback = complete_at(without_string, 3, 12);
    assert!(
        labels(&fallback).contains(&"\\myVariable"),
        "{:?}",
        labels(&fallback),
    );
}

#[test]
fn completion_inside_a_header_block_offers_the_header_fields() {
    let items = complete_at("\\version \"2.24.0\"\n\\header {\n  \n}\n", 2, 2);
    assert!(labels(&items).contains(&"composer"), "{:?}", labels(&items));
    assert!(labels(&items).contains(&"title"), "{:?}", labels(&items));
}

#[test]
fn completion_inside_a_paper_block_offers_its_variables_with_their_defaults() {
    let items = complete_at("\\version \"2.24.0\"\n\\paper {\n  inde\n}\n", 2, 6);
    assert!(labels(&items).contains(&"indent"), "{:?}", labels(&items));
    let indent = items
        .iter()
        .find(|item| item.label == "indent")
        .expect("found above");
    assert!(
        indent
            .detail
            .as_deref()
            .is_some_and(|detail| detail.contains("15.0")),
        "a \\paper variable carries the default this release gives it: {indent:?}",
    );
}

/// The one situation answered only in part, and deliberately — see `inside_block`'s own
/// documentation. A `\layout` block's own scope defines dimension constants and context
/// definitions, not variables a user assigns, and offering `\paper`'s 92 here would be a wrong list
/// rather than a useful one.
#[test]
fn completion_inside_a_layout_block_does_not_offer_the_paper_variables() {
    let items = complete_at("\\version \"2.24.0\"\n\\layout {\n  inde\n}\n", 2, 6);
    assert!(!labels(&items).contains(&"indent"), "{:?}", labels(&items));
}

#[test]
fn completion_inside_a_layout_block_still_offers_its_block_commands_first() {
    let items = complete_at("\\version \"2.24.0\"\n\\layout {\n  \\c\n}\n", 2, 4);
    let context = items
        .iter()
        .find(|item| item.label == "\\context")
        .unwrap_or_else(|| panic!("a \\layout block takes \\context: {:?}", labels(&items)));
    let other = items
        .iter()
        .find(|item| item.label != "\\context")
        .expect("the general command list is kept behind the block's own");
    assert!(
        context.sort_text < other.sort_text,
        "{context:?} must rank ahead of {other:?}",
    );
    assert!(
        context
            .detail
            .as_deref()
            .is_some_and(|detail| detail.starts_with("output definition")),
        "{context:?}",
    );
}

/// The vocabulary here is the workspace, not LilyPond: the project index `lilyproject` already
/// keeps current, spelled relative to the including file's own directory — the first entry of
/// LilyPond's include search path.
///
/// Against the real `parts` fixture on the real filesystem, because a project is what this
/// situation reads, and the in-memory server's `/score.ly` has the filesystem root for a parent,
/// which `analysis::ensure_project_for` refuses to adopt as a project for its own good reasons.
#[test]
fn completion_after_include_offers_workspace_relative_paths() {
    let Some(fixture) = PartsFixture::open() else {
        eprintln!("skipping: fixtures/projects/parts not available");
        return;
    };

    let mut server = os_server();
    let params = fake_initialize_params_with_root(&fixture.path(".").to_uri(), &[]);
    server.initialize(params).unwrap();
    server.initialized();

    let violin_path = fixture.path("parts/violin.ly");
    let violin_uri = uri_for(&violin_path);
    server.did_open(fake_did_open(
        violin_uri.as_str(),
        "\\version \"2.24.0\"\n\\include \"\n",
    ));

    let token = CancellationToken::new();
    let response = server
        .completion(
            lsp_types::CompletionParams {
                text_document_position: lsp_types::TextDocumentPositionParams {
                    text_document: lsp_types::TextDocumentIdentifier { uri: violin_uri },
                    position: lsp_types::Position {
                        line: 1,
                        character: 10,
                    },
                },
                work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
                partial_result_params: lsp_types::PartialResultParams::default(),
                context: None,
            },
            &token,
        )
        .expect("an open document always answers");
    let lsp_types::CompletionResponse::Array(items) = response else {
        panic!("expected a plain array response");
    };

    assert!(
        labels(&items).contains(&"viola.ly"),
        "a source in the same directory is spelled by its own name: {:?}",
        labels(&items),
    );
    assert!(
        labels(&items).contains(&"../lib/music.ily"),
        "a source elsewhere in the project is spelled relative to this file's directory, which is \
         the first directory LilyPond searches: {:?}",
        labels(&items),
    );
    assert!(
        !labels(&items).contains(&"violin.ly"),
        "a file cannot include itself: {:?}",
        labels(&items),
    );
}

#[test]
fn completion_inside_a_markup_override_offers_the_markup_interface_properties() {
    let items = complete_at(
        "\\version \"2.24.0\"\n{ c4^\\markup \\override #'(font-\n",
        1,
        29,
    );
    assert!(
        labels(&items).contains(&"font-size"),
        "{:?}",
        labels(&items)
    );
    assert!(
        labels(&items).contains(&"font-shape"),
        "{:?}",
        labels(&items)
    );
}

#[test]
fn completion_inside_a_scheme_expression_offers_scheme_words() {
    let items = complete_at("\\version \"2.24.0\"\n#(ly:make-\n", 1, 10);
    assert!(
        labels(&items).contains(&"ly:make-moment"),
        "{:?}",
        labels(&items)
    );
    let moment = items
        .iter()
        .find(|item| item.label == "ly:make-moment")
        .expect("found above");
    assert!(
        moment
            .detail
            .as_deref()
            .is_some_and(|detail| detail.contains("argument") && detail.contains("LilyPond 2.24.4")),
        "a Scheme procedure carries the arity LilyPond reports for it: {moment:?}",
    );
    assert!(
        !labels(&items).iter().any(|label| label.starts_with('\\')),
        "a LilyPond command is not a Scheme word: {:?}",
        labels(&items),
    );
}

/// The mode filter, in both directions: a music function is not legal inside a markup body, and a
/// markup command is not legal outside one.
#[test]
fn the_command_list_is_filtered_by_the_cursors_mode() {
    let in_markup = complete_at("\\version \"2.24.0\"\n{ c4^\\markup { \\rel }\n", 1, 19);
    assert!(
        !labels(&in_markup).contains(&"\\relative"),
        "a music function is not legal in markup mode: {:?}",
        labels(&in_markup),
    );

    let in_markup_bold = complete_at("\\version \"2.24.0\"\n{ c4^\\markup { \\bol }\n", 1, 19);
    assert!(
        labels(&in_markup_bold).contains(&"\\bold"),
        "a markup command is what markup mode offers: {:?}",
        labels(&in_markup_bold),
    );

    let in_music = complete_at("\\version \"2.24.0\"\n{ \\bol }\n", 1, 6);
    assert!(
        !labels(&in_music).contains(&"\\bold"),
        "a markup command is not legal in music mode: {:?}",
        labels(&in_music),
    );

    // An articulation's legal modes are recorded nowhere, so it stays offered in both — the
    // own rule for a command whose modes cannot be determined.
    let articulation_in_music = complete_at("\\version \"2.24.0\"\n{ c4\\acc }\n", 1, 8);
    assert!(
        labels(&articulation_in_music).contains(&"\\accent"),
        "{:?}",
        labels(&articulation_in_music),
    );
}

// The one row of the table still unanswered. It is `#[ignore]`d rather than
// absent so that the gap is visible in the suite a contributor runs, and so that shipping it is a
// matter of deleting an attribute.
//
// `font-name` takes a family the *platform* has, and this repository has no platform font layer.
// The two ways to get one are a system font-enumeration dependency, which `docs/DEPENDENCIES.md`
// requires justifying to the owner, or `lilypond -dshow-available-fonts`, which needs a full
// compile per toolchain and would be paid on every discovery — against a documented 150 ms
// budget. Recorded as an accepted gap rather than answered from a
// committed font list, which would be wrong on most machines.

#[test]
#[ignore = "completion: font-name needs a platform font layer this repository does not have"]
fn completion_of_a_font_name_value_offers_the_platforms_families() {
    let items = complete_at(
        "\\version \"2.24.0\"\n\\paper {\n  #(define fonts (make-pango-font-tree \"\n}\n",
        2,
        40,
    );
    assert!(!items.is_empty(), "{:?}", labels(&items));
}

// ---------------------------------------------------------------------------------------------
// Hover
// ---------------------------------------------------------------------------------------------

#[test]
fn hover_over_markup_reports_its_documentation() {
    let (mut server, path, _fs) = new_server();
    server.initialize(fake_initialize_params()).unwrap();
    server.initialized();
    let uri = uri_for(&path);
    let content = "\\version \"2.24.0\"\n{ c4^\\markup { \"hi\" } }\n";
    server.did_open(fake_did_open(uri.as_str(), content));

    let token = CancellationToken::new();
    let hover = server
        .hover(
            lsp_types::HoverParams {
                text_document_position_params: lsp_types::TextDocumentPositionParams {
                    text_document: lsp_types::TextDocumentIdentifier { uri },
                    position: lsp_types::Position {
                        line: 1,
                        character: 8,
                    },
                },
                work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
            },
            &token,
        )
        .expect("expected hover documentation for \\markup");
    let lsp_types::HoverContents::Markup(markup) = hover.contents else {
        panic!("expected markdown hover content");
    };
    assert!(
        markup.value.contains("markup"),
        "expected the hover text to describe \\markup: {}",
        markup.value
    );
    assert!(markup.value.contains("lilyforge-help://docs/symbol/markup"));
    assert!(markup.value.contains("LilyPond 2.24.4"));
}

#[test]
fn a_contextual_code_action_carries_the_same_local_help_target() {
    let (mut server, path, _fs) = new_server();
    server.initialize(fake_initialize_params()).unwrap();
    server.initialized();
    let uri = uri_for(&path);
    let content = "\\version \"2.24.0\"\n{ \\clef \"treble\" c4 }\n";
    server.did_open(fake_did_open(uri.as_str(), content));

    let token = CancellationToken::new();
    let actions = server
        .code_action(
            lsp_types::CodeActionParams {
                text_document: lsp_types::TextDocumentIdentifier { uri },
                range: lsp_types::Range {
                    start: lsp_types::Position {
                        line: 1,
                        character: 3,
                    },
                    end: lsp_types::Position {
                        line: 1,
                        character: 3,
                    },
                },
                context: lsp_types::CodeActionContext {
                    diagnostics: Vec::new(),
                    only: None,
                    trigger_kind: None,
                },
                work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
                partial_result_params: lsp_types::PartialResultParams::default(),
            },
            &token,
        )
        .expect("an open document answers code actions");
    let help = actions.into_iter().find_map(|action| match action {
        lsp_types::CodeActionOrCommand::CodeAction(action) => action
            .command
            .filter(|command| command.command == "lilyforge.openHelp"),
        lsp_types::CodeActionOrCommand::Command(_) => None,
    });
    let help = help.expect("a known command must expose contextual documentation");
    assert_eq!(
        help.arguments,
        Some(vec![
            serde_json::json!({ "kind": "docs-symbol", "symbol": "clef" })
        ])
    );
}

#[test]
fn hover_over_accent_reports_its_documentation() {
    let (mut server, path, _fs) = new_server();
    server.initialize(fake_initialize_params()).unwrap();
    server.initialized();
    let uri = uri_for(&path);
    let content = "\\version \"2.24.0\"\n{ c4\\accent }\n";
    server.did_open(fake_did_open(uri.as_str(), content));

    let token = CancellationToken::new();
    let hover = server
        .hover(
            lsp_types::HoverParams {
                text_document_position_params: lsp_types::TextDocumentPositionParams {
                    text_document: lsp_types::TextDocumentIdentifier { uri },
                    position: lsp_types::Position {
                        line: 1,
                        character: 7,
                    },
                },
                work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
            },
            &token,
        )
        .expect("expected hover documentation for \\accent");
    let lsp_types::HoverContents::Markup(markup) = hover.contents else {
        panic!("expected markdown hover content");
    };
    assert!(
        markup.value.contains("articulation"),
        "expected the hover text to describe \\accent as an articulation: {}",
        markup.value
    );
}

// ---------------------------------------------------------------------------------------------
// Semantic tokens, full and delta, differential check
// ---------------------------------------------------------------------------------------------

#[test]
fn semantic_tokens_delta_after_a_small_edit_matches_two_full_computations() {
    let (mut server, path, _fs) = new_server();
    server.initialize(fake_initialize_params()).unwrap();
    server.initialized();
    let uri = uri_for(&path);
    let original = "\\version \"2.24.0\"\n{ c4 d4 e4 f4 }\n";
    server.did_open(fake_did_open(uri.as_str(), original));

    let token = CancellationToken::new();
    let full_before = server
        .semantic_tokens_full(
            lsp_types::SemanticTokensParams {
                text_document: lsp_types::TextDocumentIdentifier { uri: uri.clone() },
                work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
                partial_result_params: lsp_types::PartialResultParams::default(),
            },
            &token,
        )
        .unwrap();
    let lsp_types::SemanticTokensResult::Tokens(full_before) = full_before else {
        panic!("expected a full token set");
    };
    let before_result_id = full_before.result_id.clone().unwrap();

    // Append a fifth note at the end of the same line — a small, late edit.
    let append_at = lsp_types::Position {
        line: 1,
        character: 15,
    };
    server.did_change(fake_did_change_range(
        uri.as_str(),
        2,
        lsp_types::Range {
            start: append_at,
            end: append_at,
        },
        " g4",
    ));

    let delta = server
        .semantic_tokens_delta(
            lsp_types::SemanticTokensDeltaParams {
                text_document: lsp_types::TextDocumentIdentifier { uri: uri.clone() },
                previous_result_id: before_result_id,
                work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
                partial_result_params: lsp_types::PartialResultParams::default(),
            },
            &token,
        )
        .unwrap();

    let full_after = server
        .semantic_tokens_full(
            lsp_types::SemanticTokensParams {
                text_document: lsp_types::TextDocumentIdentifier { uri },
                work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
                partial_result_params: lsp_types::PartialResultParams::default(),
            },
            &token,
        )
        .unwrap();
    let lsp_types::SemanticTokensResult::Tokens(full_after) = full_after else {
        panic!("expected a full token set");
    };

    let reconstructed = match delta {
        lsp_types::SemanticTokensFullDeltaResult::Tokens(tokens) => tokens.data,
        lsp_types::SemanticTokensFullDeltaResult::TokensDelta(delta) => {
            apply_delta(&full_before.data, &delta.edits)
        }
        lsp_types::SemanticTokensFullDeltaResult::PartialTokensDelta { .. } => {
            panic!("this server never returns a partial delta")
        }
    };

    assert_eq!(
        reconstructed, full_after.data,
        "applying the delta to the old full computation should reproduce the new one",
    );
}

fn apply_delta(
    original: &[lsp_types::SemanticToken],
    edits: &[lsp_types::SemanticTokensEdit],
) -> Vec<lsp_types::SemanticToken> {
    let mut flat: Vec<u32> = Vec::with_capacity(original.len() * 5);
    for token in original {
        flat.push(token.delta_line);
        flat.push(token.delta_start);
        flat.push(token.length);
        flat.push(token.token_type);
        flat.push(token.token_modifiers_bitset);
    }
    for edit in edits {
        let start = edit.start as usize;
        let delete_count = edit.delete_count as usize;
        let mut replacement_flat = Vec::new();
        if let Some(data) = &edit.data {
            for token in data {
                replacement_flat.push(token.delta_line);
                replacement_flat.push(token.delta_start);
                replacement_flat.push(token.length);
                replacement_flat.push(token.token_type);
                replacement_flat.push(token.token_modifiers_bitset);
            }
        }
        flat.splice(start..start + delete_count, replacement_flat);
    }
    flat.chunks_exact(5)
        .map(|chunk| lsp_types::SemanticToken {
            delta_line: chunk[0],
            delta_start: chunk[1],
            length: chunk[2],
            token_type: chunk[3],
            token_modifiers_bitset: chunk[4],
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Semantic tokens classify Scheme by role
// ---------------------------------------------------------------------------------------------

/// Every semantic token of `source`, as its text, its type's name and its modifiers' names, read
/// back through the legend the server advertised — so the test states classifications in the
/// legend's own words rather than in indices that move whenever the legend grows.
fn named_semantic_tokens(source: &str) -> Vec<(String, String, Vec<String>)> {
    let (mut server, path, _fs) = new_server();
    let init = server.initialize(fake_initialize_params()).unwrap();
    server.initialized();
    let Some(lsp_types::SemanticTokensServerCapabilities::SemanticTokensOptions(options)) =
        init.capabilities.semantic_tokens_provider
    else {
        panic!("expected semantic tokens options");
    };
    let uri = uri_for(&path);
    server.did_open(fake_did_open(uri.as_str(), source));
    let result = server
        .semantic_tokens_full(
            lsp_types::SemanticTokensParams {
                text_document: lsp_types::TextDocumentIdentifier { uri },
                work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
                partial_result_params: lsp_types::PartialResultParams::default(),
            },
            &CancellationToken::new(),
        )
        .unwrap();
    let lsp_types::SemanticTokensResult::Tokens(tokens) = result else {
        panic!("expected a full token set");
    };

    let lines: Vec<&str> = source.lines().collect();
    let (mut line, mut start) = (0usize, 0usize);
    tokens
        .data
        .iter()
        .map(|token| {
            if token.delta_line == 0 {
                start += token.delta_start as usize;
            } else {
                line += token.delta_line as usize;
                start = token.delta_start as usize;
            }
            // The source is ASCII, so a UTF-16 column is a byte offset.
            let text = lines[line][start..start + token.length as usize].to_owned();
            let kind = options.legend.token_types[token.token_type as usize]
                .as_str()
                .to_owned();
            let modifiers = options
                .legend
                .token_modifiers
                .iter()
                .enumerate()
                .filter(|(bit, _)| token.token_modifiers_bitset & (1 << bit) != 0)
                .map(|(_, modifier)| modifier.as_str().to_owned())
                .collect();
            (text, kind, modifiers)
        })
        .collect()
}

#[test]
fn semantic_tokens_classify_scheme_by_role() {
    let source = "\\version \"2.24.0\"\n\
                  #(define (half x) (/ x -0.5))\n\
                  { \\override Stem.color = #red c4 \\tweak X-offset #'sym d4 }\n\
                  #(begin #| two\n\
                  lines |# (1+ #t \"s\"))\n\
                  m = #(define-music-function (n) (ly:music?) #{ e4 #})\n";
    let tokens = named_semantic_tokens(source);
    let scheme = vec!["embeddedScheme".to_owned()];
    let expect = |text: &str, kind: &str, modifiers: &[String]| {
        assert!(
            tokens
                .iter()
                .any(|(t, k, m)| t == text && k == kind && m == modifiers),
            "expected `{text}` as {kind} {modifiers:?} among {tokens:#?}",
        );
    };

    expect("#(", "punctuation", &scheme);
    expect("define", "keyword", &scheme);
    expect("(", "punctuation", &scheme);
    expect("half", "variable", &scheme);
    expect("/", "variable", &scheme);
    expect("-0.5", "number", &scheme);
    expect(")", "punctuation", &scheme);

    expect("#", "operator", &scheme);
    expect("red", "variable", &scheme);
    expect("'", "operator", &scheme);
    expect("sym", "variable", &scheme);

    expect("begin", "keyword", &scheme);
    // A block comment across two lines is sent as one token per line.
    expect("#| two", "comment", &scheme);
    expect("lines |#", "comment", &scheme);
    // `1+` is a Guile procedure, not a number.
    expect("1+", "variable", &scheme);
    expect("#t", "constant", &scheme);
    expect("\"s\"", "string", &scheme);

    expect("define-music-function", "keyword", &scheme);
    expect("#{", "punctuation", &scheme);
    expect("#}", "punctuation", &scheme);

    // LilyPond carries no Scheme modifier, and neither does LilyPond nested inside Scheme.
    expect("\\override", "function", &[]);
    expect("\"2.24.0\"", "string", &[]);
    expect("c", "pitch", &[]);
    expect("4", "number", &[]);
    assert!(
        tokens.iter().any(|(t, _, m)| t == "e" && m.is_empty()),
        "expected the sandwich's `e` without the Scheme modifier among {tokens:#?}",
    );
}

/// Every spelling a musician uses a name in, answered across an `\include`.
#[test]
fn goto_definition_answers_scheme_names_and_every_command_position() {
    let directory = tempfile::tempdir().unwrap();
    let root = VfsPath::new(directory.path().to_str().unwrap()).unwrap();
    let defs = "base = \\layout { }\nbody = { c4 }\nsoft = \\p\n#(define part 'score)\n";
    let main = "\\include \"defs.ily\"\n\\score { { c4_\\soft \\keepWithTag #part c4 }\n  \
                \\layout { \\base } }\nv = #(if #t #{ \\body #} #f)\n";
    std::fs::write(directory.path().join("defs.ily"), defs).unwrap();
    std::fs::write(directory.path().join("main.ly"), main).unwrap();

    let mut server = os_server();
    server
        .initialize(fake_initialize_params_with_root(&root.to_uri(), &[]))
        .unwrap();
    server.initialized();
    let uri = uri_for(&root.join("main.ly").unwrap());
    server.did_open(fake_did_open(uri.as_str(), main));

    for (needle, defined_on) in [("\\soft", 2), ("#part", 3), ("\\base", 0), ("\\body", 1)] {
        let (line, text) = main
            .lines()
            .enumerate()
            .find(|(_, text)| text.contains(needle))
            .unwrap();
        let character = u32::try_from(text.find(needle).unwrap() + 1).unwrap();
        let response = server
            .goto_definition(
                lsp_types::GotoDefinitionParams {
                    text_document_position_params: lsp_types::TextDocumentPositionParams {
                        text_document: lsp_types::TextDocumentIdentifier { uri: uri.clone() },
                        position: lsp_types::Position {
                            line: u32::try_from(line).unwrap(),
                            character,
                        },
                    },
                    work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
                    partial_result_params: lsp_types::PartialResultParams::default(),
                },
                &CancellationToken::new(),
            )
            .unwrap_or_else(|| panic!("{needle} should have a definition"));
        let lsp_types::GotoDefinitionResponse::Scalar(location) = response else {
            panic!("expected a single location for {needle}");
        };
        assert!(location.uri.as_str().ends_with("defs.ily"), "{needle}");
        assert_eq!(location.range.start.line, defined_on, "{needle}");
    }
}
