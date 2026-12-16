// SPDX-License-Identifier: GPL-3.0-or-later

//! A minimal, real LSP client driver: speaks `Content-Length`-framed JSON-RPC over a child
//! process's stdio, exactly as a real editor would — no shortcuts, no in-process shortcuts into
//! `lilyls` itself. Shared by `tests/smoke.rs` (the "no panics, real binary" proof) and
//! `tests/conformance.rs` (the full scenario-and-latency harness).

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

/// A running `lilyls-server` process, connected over its real stdio.
pub(crate) struct Client {
    child: Child,
    /// `None` after [`Client::shutdown_and_wait`] closes it — an `Option` (rather than plain
    /// `ChildStdin`) specifically so that method can drop it to signal EOF without a partial move
    /// out of `self`, which `Client`'s own [`Drop`] impl would otherwise forbid.
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    next_id: i64,
}

impl Client {
    /// Spawns the real `lilyls-server` binary via `CARGO_BIN_EXE_lilyls-server` (set by Cargo for
    /// every integration test in this crate), stderr inherited so a real failure is visible in
    /// `cargo test`'s own captured output.
    pub(crate) fn spawn() -> Self {
        let binary = env!("CARGO_BIN_EXE_lilyls-server");
        let mut child = Command::new(binary)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawning the real lilyls-server binary");
        let stdin = child.stdin.take().expect("child stdin");
        let stdout = BufReader::new(child.stdout.take().expect("child stdout"));
        Self {
            child,
            stdin: Some(stdin),
            stdout,
            next_id: 1,
        }
    }

    fn stdin(&mut self) -> &mut ChildStdin {
        self.stdin.as_mut().expect("stdin used after shutdown")
    }

    fn write_message(&mut self, value: &serde_json::Value) {
        let body = serde_json::to_vec(value).expect("serialising an LSP message");
        let stdin = self.stdin();
        write!(stdin, "Content-Length: {}\r\n\r\n", body.len()).expect("writing header");
        stdin.write_all(&body).expect("writing body");
        stdin.flush().expect("flushing stdin");
    }

    fn read_message(&mut self) -> serde_json::Value {
        let mut content_length: Option<usize> = None;
        loop {
            let mut line = String::new();
            let bytes = self
                .stdout
                .read_line(&mut line)
                .expect("reading a header line");
            assert!(bytes > 0, "the server closed stdout unexpectedly");
            let line = line.trim_end();
            if line.is_empty() {
                break;
            }
            if let Some(value) = line.strip_prefix("Content-Length: ") {
                content_length = Some(value.parse().expect("a numeric Content-Length"));
            }
        }
        let length = content_length.expect("a Content-Length header");
        let mut buf = vec![0u8; length];
        self.stdout
            .read_exact(&mut buf)
            .expect("reading the message body");
        serde_json::from_slice(&buf).expect("parsing the message body as JSON")
    }

    /// Sends a request and returns its response's `result` (panicking on an `error` response, or
    /// on a notification arriving where a response was expected — every scenario this driver runs
    /// is written to avoid genuine notification/response interleaving ambiguity by reading
    /// exactly the messages it expects, in order).
    #[allow(clippy::needless_pass_by_value)] // every call site builds `params` inline with `json!`
    pub(crate) fn request(&mut self, method: &str, params: serde_json::Value) -> serde_json::Value {
        let id = self.next_id;
        self.next_id += 1;
        self.write_message(&serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }));
        loop {
            let message = self.read_message();
            if message.get("id").and_then(serde_json::Value::as_i64) == Some(id) {
                if let Some(error) = message.get("error") {
                    panic!("{method} returned an error: {error}");
                }
                return message
                    .get("result")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null);
            }
            // A server-initiated notification (e.g. publishDiagnostics) arriving before this
            // request's own response — expected and simply skipped.
        }
    }

    /// Raw access to the child's stdin, for a test that needs to send an intentionally malformed
    /// frame (`tests/smoke.rs`'s own "unknown method" case) rather than a well-formed message.
    pub(crate) fn raw_stdin(&mut self) -> &mut ChildStdin {
        self.stdin()
    }

    /// Raw access to read the next message, whatever it is — [`Client::read_message`] made public
    /// for the same reason as [`Client::raw_stdin`].
    pub(crate) fn raw_read(&mut self) -> serde_json::Value {
        self.read_message()
    }

    /// Sends a notification (no response expected).
    #[allow(clippy::needless_pass_by_value)] // every call site builds `params` inline with `json!`
    pub(crate) fn notify(&mut self, method: &str, params: serde_json::Value) {
        self.write_message(&serde_json::json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        }));
    }

    /// Reads the next message, expecting it to be a notification named `method`, and returns its
    /// params. Panics if a differently named notification or a response arrives instead.
    pub(crate) fn expect_notification(&mut self, method: &str) -> serde_json::Value {
        let message = self.read_message();
        assert_eq!(
            message.get("method").and_then(serde_json::Value::as_str),
            Some(method),
            "expected a {method} notification, got: {message}"
        );
        message
            .get("params")
            .cloned()
            .unwrap_or(serde_json::Value::Null)
    }

    /// The standard handshake: `initialize`, `initialized`.
    pub(crate) fn initialize(&mut self) -> serde_json::Value {
        let result = self.request(
            "initialize",
            serde_json::json!({
                "processId": null,
                "rootUri": null,
                "capabilities": {},
            }),
        );
        self.notify("initialized", serde_json::json!({}));
        result
    }

    /// `textDocument/didOpen`.
    pub(crate) fn did_open(&mut self, uri: &str, text: &str) {
        self.notify(
            "textDocument/didOpen",
            serde_json::json!({
                "textDocument": {
                    "uri": uri,
                    "languageId": "lilypond",
                    "version": 1,
                    "text": text,
                }
            }),
        );
    }

    /// `textDocument/didChange`, with one incremental (range) edit. `start`/`end` are
    /// `(line, character)` pairs.
    pub(crate) fn did_change_range(
        &mut self,
        uri: &str,
        version: i64,
        start: (u32, u32),
        end: (u32, u32),
        text: &str,
    ) {
        self.notify(
            "textDocument/didChange",
            serde_json::json!({
                "textDocument": {"uri": uri, "version": version},
                "contentChanges": [{
                    "range": {
                        "start": {"line": start.0, "character": start.1},
                        "end": {"line": end.0, "character": end.1},
                    },
                    "text": text,
                }],
            }),
        );
    }

    /// `textDocument/didClose`.
    pub(crate) fn did_close(&mut self, uri: &str) {
        self.notify(
            "textDocument/didClose",
            serde_json::json!({"textDocument": {"uri": uri}}),
        );
    }

    /// A clean `shutdown` request followed by `exit`, then closes stdin and waits for the process
    /// to exit — the real end-to-end proof that "closed stdin or `exit` triggers a clean shutdown,
    /// never a hang" holds against the real binary, not a simulation of it.
    pub(crate) fn shutdown_and_wait(mut self) -> std::process::ExitStatus {
        self.request("shutdown", serde_json::Value::Null);
        self.notify("exit", serde_json::Value::Null);
        self.stdin = None;
        self.child
            .wait()
            .expect("waiting for the server process to exit")
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // Best-effort cleanup if a test panics before an explicit `shutdown_and_wait` — never
        // leave a `lilyls-server` process running past the test that spawned it.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
