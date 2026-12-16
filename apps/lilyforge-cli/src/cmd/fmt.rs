// SPDX-License-Identifier: GPL-3.0-or-later

//! `lilyforge fmt` — the canonical, CST-based LilyPond formatter, headlessly.
//!
//! With `lilyforge check`, the CLI surface of `lilyparse`: everything the parser, the semantic
//! analysis and the formatter can do is reachable from these two commands.

use std::io::Read as _;

use anyhow::{Context as _, Result};
use camino::Utf8PathBuf;
use clap::Args;
use lilycore::span::{TextRange, TextSize};
use lilycore::text::Text;
use lilyparse::fmt::{format, format_range, FormatOptions};
use lilyparse::parser::parse;

use crate::ctx::Context;
use crate::exit::Exit;
use crate::json::FmtResponse;

/// Arguments for `fmt`.
#[derive(Debug, Args)]
pub(crate) struct FmtArgs {
    /// The file to format. Reads standard input when omitted (`--write` then refuses: there is
    /// nothing on disk to write back to).
    #[arg(value_name = "PATH")]
    path: Option<Utf8PathBuf>,
    /// Format only this byte range, `START:END`, and print just the affected, re-extended region
    /// (`lilyparse::fmt::format_range`'s own "smallest enclosing renderable unit" rule). Not
    /// combined with `--check` or `--write`, both of which are whole-file questions.
    #[arg(long, value_name = "START:END", conflicts_with_all = ["check", "write"])]
    range: Option<String>,
    /// Exit `4` if the file is not already canonically formatted. Writes nothing, in either mode.
    #[arg(long, conflicts_with = "write")]
    check: bool,
    /// Format the file in place.
    #[arg(long)]
    write: bool,
}

/// Run `fmt`.
///
/// # Errors
///
/// If `--write` was given with no file, if `--range` is not `START:END`, or if the source cannot
/// be read or is not valid UTF-8.
pub(crate) fn run(context: &mut Context, args: &FmtArgs) -> Result<Exit> {
    if args.write && args.path.is_none() {
        anyhow::bail!("--write needs a file path; standard input cannot be written back to");
    }

    let (source, display_path) = read_source(args.path.as_deref())?;
    let text =
        Text::from_str(&source).with_context(|| format!("{display_path} is not valid UTF-8"))?;
    let parsed = parse(&text);
    let options = FormatOptions::default();

    if let Some(range_spec) = &args.range {
        let range = parse_range(range_spec)?;
        let edits = format_range(&parsed, range, &options);
        let rendered: String = edits.iter().map(|edit| edit.new_text.clone()).collect();
        let response = FmtResponse {
            path: display_path,
            already_formatted: edits.is_empty(),
            output: rendered.clone(),
        };
        context.output.json(&response)?;
        context.output.line(rendered.trim_end_matches('\n'));
        return Ok(Exit::Success);
    }

    let formatted = format(&parsed, &options);
    let already_formatted = formatted == source;

    if args.check {
        let response = FmtResponse {
            path: display_path.clone(),
            already_formatted,
            output: String::new(),
        };
        context.output.json(&response)?;
        if already_formatted {
            context
                .output
                .line(format!("{display_path}: already formatted"));
            return Ok(Exit::Success);
        }
        context
            .output
            .line(format!("{display_path}: not canonically formatted"));
        context
            .output
            .advice(Exit::UserInput, "run `lilyforge fmt --write` to fix it");
        return Ok(Exit::UserInput);
    }

    if args.write {
        // Checked above: `--write` implies `args.path` is `Some`.
        let path = args.path.as_deref().context("--write needs a file path")?;
        if !already_formatted {
            std::fs::write(path.as_std_path(), &formatted)
                .with_context(|| format!("cannot write {path}"))?;
        }
        let response = FmtResponse {
            path: display_path,
            already_formatted,
            output: String::new(),
        };
        context.output.json(&response)?;
        context.output.line(if already_formatted {
            format!("{path}: already formatted")
        } else {
            format!("Formatted {path}")
        });
        return Ok(Exit::Success);
    }

    let response = FmtResponse {
        path: display_path,
        already_formatted,
        output: formatted.clone(),
    };
    context.output.json(&response)?;
    context.output.line(formatted.trim_end_matches('\n'));
    Ok(Exit::Success)
}

/// `path`'s contents and a display name, or standard input and `"<stdin>"` when `path` is `None`.
fn read_source(path: Option<&camino::Utf8Path>) -> Result<(String, String)> {
    if let Some(path) = path {
        let bytes =
            std::fs::read(path.as_std_path()).with_context(|| format!("cannot read {path}"))?;
        let source =
            String::from_utf8(bytes).with_context(|| format!("{path} is not valid UTF-8"))?;
        return Ok((source, path.to_string()));
    }

    let mut buffer = String::new();
    std::io::stdin()
        .read_to_string(&mut buffer)
        .context("cannot read standard input")?;
    Ok((buffer, "<stdin>".to_owned()))
}

fn parse_range(spec: &str) -> Result<TextRange> {
    let (start, end) = spec
        .split_once(':')
        .ok_or_else(|| anyhow::anyhow!("--range must be START:END (byte offsets), got `{spec}`"))?;
    let start: u32 = start
        .parse()
        .with_context(|| format!("`{start}` is not a byte offset"))?;
    let end: u32 = end
        .parse()
        .with_context(|| format!("`{end}` is not a byte offset"))?;
    TextRange::new(TextSize::new(start), TextSize::new(end))
        .map_err(|error| anyhow::anyhow!("invalid --range: {error}"))
}
