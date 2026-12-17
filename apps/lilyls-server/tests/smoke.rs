// SPDX-License-Identifier: GPL-3.0-or-later

//! The server's contract, against the real binary: the `initialize` handshake, real requests
//! answered correctly, a malformed request handled without a panic, and a clean shutdown — not the
//! fake-client harness `lilyls` itself uses (`crates/lilyls/tests/`), which only ever exercises the
//! library, never this transport.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use support::Client;

#[test]
fn initialize_advertises_the_editing_capabilities() {
    let mut client = Client::spawn();
    let result = client.initialize();
    let capabilities = &result["capabilities"];
    assert_eq!(capabilities["documentFormattingProvider"], true);
    assert!(capabilities["codeActionProvider"].is_object());
    assert!(capabilities["renameProvider"].is_object());
    assert_eq!(capabilities["foldingRangeProvider"], true);
    assert!(capabilities["signatureHelpProvider"].is_object());
    client.shutdown_and_wait();
}

#[test]
fn open_edit_and_query_a_document_over_the_real_transport() {
    let mut client = Client::spawn();
    client.initialize();

    let uri = "file:///smoke.ly";
    let content = "\\version \"2.26.0\"\n{ c4 d4 e4 f4 }\n";
    client.did_open(uri, content);

    let diagnostics = client.expect_notification("textDocument/publishDiagnostics");
    assert_eq!(diagnostics["diagnostics"].as_array().unwrap().len(), 0);

    let hover = client.request(
        "textDocument/hover",
        serde_json::json!({
            "textDocument": {"uri": uri},
            "position": {"line": 1, "character": 2},
        }),
    );
    assert!(hover["contents"]["value"].as_str().unwrap().contains('c'));

    let formatting = client.request(
        "textDocument/formatting",
        serde_json::json!({
            "textDocument": {"uri": uri},
            "options": {"tabSize": 2, "insertSpaces": true},
        }),
    );
    assert!(formatting.is_array());

    let status = client.shutdown_and_wait();
    assert!(status.success(), "expected a clean exit, got {status:?}");
}

#[test]
fn an_unknown_method_is_answered_with_an_error_not_a_crash() {
    use std::io::Write as _;

    let mut client = Client::spawn();
    client.initialize();

    // `request` panics on an error response by design (every other test relies on that), so this
    // one reaches into the raw protocol instead, to assert the shape of the error itself.
    let id = 999;
    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "totally/bogus",
        "params": {},
    });
    let bytes = serde_json::to_vec(&body).unwrap();
    let stdin = client.raw_stdin();
    write!(stdin, "Content-Length: {}\r\n\r\n", bytes.len()).unwrap();
    stdin.write_all(&bytes).unwrap();
    stdin.flush().unwrap();

    let response = client.raw_read();
    assert_eq!(response["id"], id);
    assert_eq!(response["error"]["code"], -32601);

    // The server must still be alive and answering correctly afterward.
    let folding = client.request(
        "textDocument/foldingRange",
        serde_json::json!({"textDocument": {"uri": "file:///still-alive.ly"}}),
    );
    assert!(folding.is_null());

    client.shutdown_and_wait();
}
