// SPDX-License-Identifier: MIT OR Apache-2.0

//! `cargo xtask check-ls-handlers` — enforce the thinness bound on the `ls` dispatcher domain: a handler is either a `register_thin!`/`register_thin_no_token!`
//! macro call (thin by construction — the macro defines the only shape it can produce, so nothing
//! further to measure) or one of the small, named, hand-written exceptions in
//! `ls_domain::lifecycle`/`ls_domain::sync`, each kept under a stated line bound — a line-count
//! heuristic per handler, with a reasonable, stated bound.

use std::collections::BTreeSet;

use anyhow::{bail, Context as _, Result};
use camino::{Utf8Path, Utf8PathBuf};

use crate::context::Context;
use crate::report;

const LS_DOMAIN_DIR: &str = "apps/lilyforge/src-tauri/src/ls_domain";
const SRC_DIR: &str = "apps/lilyforge/src-tauri/src";

/// A hand-written `dispatcher.register("ls/...")` call may span up to this many lines, from the
/// line naming the method to the matching closing `});` — comfortably above the longest one today
/// (`ls/initialize`, a dozen or so), tight enough that real growth gets noticed rather than
/// silently accepted.
const MAX_HAND_WRITTEN_HANDLER_LINES: usize = 24;

/// Arguments for `check-ls-handlers`. None yet — the path it checks is fixed, like `check-layers`'
/// policy file.
#[derive(Debug, Clone, Copy, clap::Args)]
pub(crate) struct Args {}

/// Scan the `ls` domain and report every violation.
///
/// # Errors
///
/// Fails if `apps/lilyforge/src-tauri/src/ls_domain/` cannot be read, or if any `ls/*` handler
/// violates the bound above.
pub(crate) fn run(context: &Context, _args: Args) -> Result<()> {
    let ls_domain_dir = context.path(LS_DOMAIN_DIR);
    anyhow::ensure!(
        ls_domain_dir.is_dir(),
        "expected {ls_domain_dir} to exist — has `ls_domain` moved?"
    );

    let mut violations = Vec::new();
    let mut methods = BTreeSet::new();

    for path in rust_files_in(&ls_domain_dir)? {
        let text = std::fs::read_to_string(&path).with_context(|| format!("reading {path}"))?;
        check_file(&path, &text, &mut violations, &mut methods);
    }

    // The rule is that the `ls` domain is where these handlers live — not scattered
    // through the rest of the application crate.
    for path in rust_files_in(&context.path(SRC_DIR))? {
        if path.as_str().starts_with(ls_domain_dir.as_str()) {
            continue;
        }
        let text = std::fs::read_to_string(&path).with_context(|| format!("reading {path}"))?;
        for (line_no, line) in text.lines().enumerate() {
            if line.contains("dispatcher.register(\"ls/") {
                violations.push(format!(
                    "{path}:{}: an `ls/*` handler is registered outside `ls_domain/`",
                    line_no + 1
                ));
            }
        }
    }

    if violations.is_empty() {
        report::info(&format!(
            "check-ls-handlers: {} `ls/*` method(s) registered, every one thin",
            methods.len()
        ));
        return Ok(());
    }

    for violation in &violations {
        report::failure(violation);
    }
    bail!(
        "{} `ls` handler violation(s). Every `ls/*` handler must be a `register_thin!`/\
         `register_thin_no_token!` call, or a hand-written registration of at most \
         {MAX_HAND_WRITTEN_HANDLER_LINES} lines in `ls_domain::lifecycle`/`ls_domain::sync` — see \
         `apps/lilyforge/src-tauri/src/ls_domain/mod.rs`'s own doc for why.",
        violations.len()
    );
}

fn rust_files_in(dir: &Utf8Path) -> Result<Vec<Utf8PathBuf>> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).with_context(|| format!("reading {dir}"))? {
        let entry = entry?;
        let path = Utf8PathBuf::try_from(entry.path())
            .with_context(|| format!("non-UTF-8 path under {dir}"))?;
        if entry.file_type()?.is_dir() {
            files.extend(rust_files_in(&path)?);
        } else if path.extension() == Some("rs") {
            files.push(path);
        }
    }
    Ok(files)
}

/// Every `ls/*` method name this file registers, one of two ways:
///
/// - `register_thin!(dispatcher, state, "ls/...", method, ParamsTy)` /
///   `register_thin_no_token!(...)` — thin by construction, nothing to measure.
/// - `dispatcher.register("ls/...", ...)` — hand-written; measured against
///   [`MAX_HAND_WRITTEN_HANDLER_LINES`] from this line to the matching closing `});` at the same
///   indentation (this file's own formatting, `cargo fmt`-stable).
fn check_file(
    path: &Utf8Path,
    text: &str,
    violations: &mut Vec<String>,
    methods: &mut BTreeSet<String>,
) {
    let lines: Vec<&str> = text.lines().collect();
    // `cargo fmt` breaks a `register_thin!(...)`/`register_thin_no_token!(...)` call across
    // several lines, so the `"ls/..."` literal is not necessarily on the same line as the macro
    // name — tracked here rather than assumed to be one line.
    let mut in_thin_macro = false;

    for (index, line) in lines.iter().enumerate() {
        if line.contains("register_thin!(") || line.contains("register_thin_no_token!(") {
            in_thin_macro = true;
        }

        // Only a genuine registration names a "handler" to count/dedupe — `sync.rs` also
        // publishes an `"ls/textDocument/publishDiagnostics"` *event* topic, which registers
        // nothing and is not a handler this check has any business counting.
        let is_hand_written = !in_thin_macro && line.contains("dispatcher.register(\"ls/");
        if in_thin_macro || is_hand_written {
            if let Some(method) = extract_ls_method(line) {
                if !methods.insert(method.clone()) {
                    violations.push(format!(
                        "{path}:{}: `{method}` is registered twice",
                        index + 1
                    ));
                }
                if is_hand_written {
                    measure_hand_written_handler(path, &lines, index, &method, violations);
                }
            }
        }

        if in_thin_macro && line.trim_end().ends_with(");") {
            in_thin_macro = false;
        }
    }
}

/// A hand-written `dispatcher.register("ls/...", ...)` call, starting at `lines[index]`: find the
/// matching close at the same indentation and measure the span against
/// [`MAX_HAND_WRITTEN_HANDLER_LINES`].
fn measure_hand_written_handler(
    path: &Utf8Path,
    lines: &[&str],
    index: usize,
    method: &str,
    violations: &mut Vec<String>,
) {
    let line = lines[index];
    let indent = line.len() - line.trim_start().len();
    let close = lines[index..]
        .iter()
        .position(|candidate| {
            candidate.trim() == "});" && candidate.len() - candidate.trim_start().len() == indent
        })
        .map(|offset| index + offset);
    let Some(close) = close else {
        violations.push(format!(
            "{path}:{}: `{method}` — could not find its matching closing `}});` to measure",
            index + 1
        ));
        return;
    };

    let span = close - index + 1;
    if span > MAX_HAND_WRITTEN_HANDLER_LINES {
        violations.push(format!(
            "{path}:{}: `{method}` spans {span} lines, over the {MAX_HAND_WRITTEN_HANDLER_LINES}-line \
             bound for a hand-written `ls` handler — either it has grown real logic (move it \
             behind `lilyls` instead) or it belongs in `register_thin`/`register_thin_no_token`",
            index + 1
        ));
    }
}

/// Pull the `"ls/..."` method name out of a `register_thin!(...)` / `register_thin_no_token!(...)`
/// / `dispatcher.register("ls/...", ...)` line, or `None` if this line names no `ls/*` method.
fn extract_ls_method(line: &str) -> Option<String> {
    let start = line.find("\"ls/")? + 1;
    let rest = &line[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_owned())
}

#[cfg(test)]
mod tests {
    use camino::Utf8Path;

    use super::*;

    fn check(text: &str) -> Vec<String> {
        let mut violations = Vec::new();
        let mut methods = BTreeSet::new();
        check_file(
            Utf8Path::new("fixture.rs"),
            text,
            &mut violations,
            &mut methods,
        );
        violations
    }

    #[test]
    fn a_thin_macro_call_split_across_lines_by_rustfmt_is_accepted() {
        let text = "\
fn register_ls_handlers() {
    register_thin!(
        dispatcher,
        state,
        \"ls/textDocument/hover\",
        hover,
        lsp_types::HoverParams
    );
}
";
        assert!(check(text).is_empty());
    }

    #[test]
    fn a_short_hand_written_registration_is_accepted() {
        let text = "\
fn register(dispatcher: &mut Dispatcher, state: &Arc<LsState>) {
    let for_x = Arc::clone(state);
    dispatcher.register(\"ls/initialized\", move |_params, _token| {
        let state = Arc::clone(&for_x);
        async move {
            state.server.lock().await.initialized();
            Ok(serde_json::json!({}))
        }
    });
}
";
        assert!(check(text).is_empty());
    }

    #[test]
    fn a_hand_written_registration_over_the_line_bound_is_a_violation() {
        let mut text = String::from(
            "fn register(dispatcher: &mut Dispatcher) {\n    \
             dispatcher.register(\"ls/tooLong\", move |_params, _token| {\n",
        );
        for _ in 0..MAX_HAND_WRITTEN_HANDLER_LINES {
            text.push_str("        do_something();\n");
        }
        text.push_str("    });\n}\n");

        let violations = check(&text);
        assert_eq!(violations.len(), 1);
        assert!(violations[0].contains("ls/tooLong"));
        assert!(violations[0].contains("over the"));
    }

    #[test]
    fn the_same_method_registered_twice_is_a_violation() {
        let text = "\
fn register(dispatcher: &mut Dispatcher) {
    dispatcher.register(\"ls/shutdown\", move |_params, _token| {
        async move { Ok(serde_json::json!({})) }
    });
    dispatcher.register(\"ls/shutdown\", move |_params, _token| {
        async move { Ok(serde_json::json!({})) }
    });
}
";
        let violations = check(text);
        assert_eq!(violations.len(), 1);
        assert!(violations[0].contains("registered twice"));
    }

    #[test]
    fn an_event_topic_string_is_not_mistaken_for_a_registered_handler() {
        let text = "\
fn publish(state: &LsState, uri: &lsp_types::Uri) {
    state.events.publish(
        \"ls/textDocument/publishDiagnostics\",
        lsp_types::PublishDiagnosticsParams { uri: uri.clone(), diagnostics: vec![], version: None },
    );
}
";
        assert!(check(text).is_empty());
    }
}
