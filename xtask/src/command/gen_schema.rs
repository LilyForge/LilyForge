// SPDX-License-Identifier: MIT OR Apache-2.0

//! `cargo xtask gen-schema` — write `lilybridge`'s JSON Schema files.
//!
//! Thin by design: [`lilybridge::schema::all_schemas`] already knows which Rust type backs each
//! domain; this command's only job is choosing where the result lands and pretty-printing it
//! deterministically so `git diff` on a regenerated schema shows only real changes.

use anyhow::{Context as _, Result};
use camino::Utf8PathBuf;

use crate::context::Context;
use crate::report;

/// Arguments for `gen-schema`.
#[derive(Debug, Clone, clap::Args)]
pub(crate) struct Args {
    /// Where to write the schema files. Defaults to `crates/lilybridge/schemas/`.
    #[arg(long, value_name = "DIR")]
    pub(crate) out: Option<Utf8PathBuf>,
}

/// Regenerate every domain's JSON Schema file.
///
/// # Errors
///
/// Fails if the output directory cannot be created, or a schema cannot be written.
pub(crate) fn run(context: &Context, args: &Args) -> Result<()> {
    let out_dir = args
        .out
        .clone()
        .unwrap_or_else(|| context.path("crates/lilybridge/schemas"));
    std::fs::create_dir_all(&out_dir).with_context(|| format!("creating {out_dir}"))?;

    report::step(
        "gen-schema",
        &format!("writing JSON Schema files to {out_dir}"),
    );

    let mut written = 0usize;
    for entry in lilybridge::schema::all_schemas() {
        let path = out_dir.join(format!("{}.json", entry.name));
        let mut json = serde_json::to_string_pretty(&entry.schema)
            .with_context(|| format!("serialising the `{}` schema", entry.name))?;
        json.push('\n');
        std::fs::write(&path, &json).with_context(|| format!("writing {path}"))?;
        report::info(&format!("wrote {path}"));
        written += 1;
    }

    report::info(&format!("wrote {written} schema file(s)"));
    Ok(())
}
