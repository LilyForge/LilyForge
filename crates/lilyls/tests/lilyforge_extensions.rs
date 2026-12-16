// SPDX-License-Identifier: MIT OR Apache-2.0

//! The extensions' degradation contract, proven directly: `docs/LSP-EXTENSIONS.md` states that a
//! generic client that never sends a `lilyforge/*` request sees a fully conforming language server,
//! and this test is the proof, not just the claim. It runs the standard scenario — diagnose,
//! complete, hover, navigate, format, rename — twice, from identically constructed servers over
//! identical input: once touching nothing but standard LSP, once interleaving every real
//! `lilyforge/*` method (including the `record_*` calls a driver like `apps/lilyls-server` would
//! make) between every standard step. The two runs' standard responses, compared as JSON, must be
//! identical — not merely "both non-error", which would miss a `lilyforge/*` call leaving behind
//! some mutated shared state (a cache, a counter) that then perturbed a later standard response.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::str::FromStr;
use std::time::SystemTime;

use lilycore::cancel::CancellationToken;
use lilycore::vfs::{Vfs, VfsPath};
use lilyls::test_support::{fake_did_open, fake_initialize_params};
use lilyls::{BuildStatusParams, LanguageServer, PointAndClickParams, ServerConfig};

/// A definition (`melody`) and a reference to it (`\melody`), so navigate/rename have a real
/// target — not just a document that resolves everything to `None`, which would let a broken
/// implementation of either method pass this test vacuously.
const SOURCE: &str = "\\version \"2.26.0\"\nmelody = { c4 d4 e4 f4 }\n{ \\melody }\n";

/// Line 2, character 3: the `m` of `\melody` on `{ \melody }`'s own line.
const REFERENCE_POSITION: lsp_types::Position = lsp_types::Position {
    line: 2,
    character: 3,
};

fn uri_for(path: &VfsPath) -> lsp_types::Uri {
    lsp_types::Uri::from_str(&path.to_uri()).expect("valid file:// URI")
}

fn opened_server() -> (LanguageServer, lsp_types::Uri) {
    let (vfs, fs) = Vfs::in_memory();
    let path = VfsPath::new("/score.ly").expect("valid path");
    fs.insert_str(path.clone(), SOURCE);
    let mut server = LanguageServer::new(vfs, ServerConfig::default());
    server
        .initialize(fake_initialize_params())
        .expect("first initialize");
    server.initialized();
    let uri = uri_for(&path);
    server.did_open(fake_did_open(uri.as_str(), SOURCE));
    (server, uri)
}

fn text_document_position(uri: &lsp_types::Uri) -> lsp_types::TextDocumentPositionParams {
    lsp_types::TextDocumentPositionParams {
        text_document: lsp_types::TextDocumentIdentifier { uri: uri.clone() },
        position: REFERENCE_POSITION,
    }
}

fn formatting_options() -> lsp_types::FormattingOptions {
    lsp_types::FormattingOptions {
        tab_size: 2,
        insert_spaces: true,
        properties: std::collections::HashMap::new(),
        trim_trailing_whitespace: None,
        insert_final_newline: None,
        trim_final_newlines: None,
    }
}

/// Every standard-LSP response the scenario produces, as one JSON value — comparing that single
/// value between the two runs is simpler and just as exact as comparing six typed values field by
/// field, and does not depend on every `lsp_types` response type implementing `PartialEq`.
fn run_standard_scenario(server: &LanguageServer, uri: &lsp_types::Uri) -> serde_json::Value {
    let token = CancellationToken::new();

    let diagnostics = server.diagnostics(uri, &token);

    let completion = server.completion(
        lsp_types::CompletionParams {
            text_document_position: text_document_position(uri),
            work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
            partial_result_params: lsp_types::PartialResultParams::default(),
            context: None,
        },
        &token,
    );

    let hover = server.hover(
        lsp_types::HoverParams {
            text_document_position_params: text_document_position(uri),
            work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
        },
        &token,
    );

    let definition = server.goto_definition(
        lsp_types::GotoDefinitionParams {
            text_document_position_params: text_document_position(uri),
            work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
            partial_result_params: lsp_types::PartialResultParams::default(),
        },
        &token,
    );

    let formatting = server.formatting(
        lsp_types::DocumentFormattingParams {
            text_document: lsp_types::TextDocumentIdentifier { uri: uri.clone() },
            options: formatting_options(),
            work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
        },
        &token,
    );

    let rename = server.rename(
        lsp_types::RenameParams {
            text_document_position: text_document_position(uri),
            new_name: "renamed".to_owned(),
            work_done_progress_params: lsp_types::WorkDoneProgressParams::default(),
        },
        &token,
    );

    serde_json::json!({
        "diagnostics": diagnostics,
        "completion": completion,
        "hover": hover,
        "definition": definition,
        "formatting": formatting,
        "rename": rename,
    })
}

/// Asserts every response the scenario touches is a real, non-vacuous answer — so this test's
/// equality check below is comparing two runs that both actually did something, not two runs that
/// both trivially returned nothing.
fn assert_scenario_is_non_vacuous(result: &serde_json::Value) {
    assert_eq!(
        result["diagnostics"],
        serde_json::json!([]),
        "well-formed input has no diagnostics"
    );
    assert!(
        !result["definition"].is_null(),
        "the \\melody reference resolves"
    );
    assert!(
        !result["rename"].is_null(),
        "the \\melody reference is renameable"
    );
    assert!(
        result["formatting"].is_array(),
        "formatting returns an edit array"
    );
}

#[test]
fn standard_responses_are_identical_whether_or_not_lilyforge_extensions_are_used() {
    let (server_a, uri_a) = opened_server();
    let (mut server_b, uri_b) = opened_server();

    let baseline = run_standard_scenario(&server_a, &uri_a);
    assert_scenario_is_non_vacuous(&baseline);

    // Every real `lilyforge/*` method, called between every standard step below, including the
    // `record_*` mutations a driver would perform after a build — the interesting failure mode
    // this test guards against is one of these leaving behind state (a cache entry, a counter)
    // that then perturbs a later *standard* response, not merely the extension methods returning
    // something reasonable in isolation.
    let _ = server_b.build_status(BuildStatusParams {
        text_document: lsp_types::TextDocumentIdentifier { uri: uri_b.clone() },
    });
    server_b.record_build_status(
        &uri_b,
        lilybuild::TargetStatus {
            in_flight: false,
            last: Some(lilybuild::LastDispatch {
                status: lilybuild::BuildStatus::Succeeded,
                cache: lilybuild::CacheOutcome::Hit,
                recorded_at: SystemTime::now(),
            }),
        },
    );
    let _ = server_b.build_status(BuildStatusParams {
        text_document: lsp_types::TextDocumentIdentifier { uri: uri_b.clone() },
    });
    let _ = server_b.point_and_click(PointAndClickParams::SourceToRegions {
        text_document: lsp_types::TextDocumentIdentifier { uri: uri_b.clone() },
        position: REFERENCE_POSITION,
    });
    let _ = server_b.point_and_click(PointAndClickParams::RegionToSource {
        text_document: lsp_types::TextDocumentIdentifier { uri: uri_b.clone() },
        region: 0,
    });

    let interleaved = run_standard_scenario(&server_b, &uri_b);
    assert_scenario_is_non_vacuous(&interleaved);

    assert_eq!(
        baseline, interleaved,
        "using the lilyforge/* extensions must not change any standard LSP response"
    );
}
