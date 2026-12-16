// SPDX-License-Identifier: MIT OR Apache-2.0

//! `cargo xtask capture-logs` — regenerate `lilybuild`'s golden log corpus against an installed
//! LilyPond.
//!
//! `xtask` may depend on nothing in the workspace (`layers.toml`), so this shells out to the
//! `lilypond` binary directly with a fixed argument vector — the same shape
//! `crates/lilybuild/src/cmdline.rs` builds, reproduced by hand here rather than imported, which is
//! the one acceptable duplication `layers.toml`'s exclusion of `xtask` implies.

use std::io::Write as _;
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result};
use camino::{Utf8Path, Utf8PathBuf};

use crate::context::Context;
use crate::report;

/// Arguments for `capture-logs`.
#[derive(Debug, Clone, clap::Args)]
pub(crate) struct Args {
    /// The LilyPond binary to capture from. Defaults to `lilypond` on `PATH`.
    #[arg(long, value_name = "PATH")]
    pub(crate) lilypond: Option<Utf8PathBuf>,
    /// Overwrite logs even if their provenance names a different version than the one found.
    #[arg(long)]
    pub(crate) force: bool,
}

/// One golden-corpus shape: a name, the files to materialise (entry first), and the environment
/// variation (if any) beyond the standard `LC_ALL=C.UTF-8`.
struct Shape {
    name: &'static str,
    description: &'static str,
    /// `(relative path, content)`, entry point first.
    files: &'static [(&'static str, &'static str)],
    locale: &'static str,
    extra_args: &'static [&'static str],
}

const SHAPES: &[Shape] = &[
    Shape {
        name: "clean",
        description: "a score with no diagnostics at all",
        files: &[("score.ly", "\\version \"2.24.0\"\n{ c4 d e f }\n")],
        locale: "C.UTF-8",
        extra_args: &[],
    },
    Shape {
        name: "warnings-only",
        description: "compiles, but with a warning (an unknown paper size)",
        files: &[(
            "score.ly",
            "\\version \"2.24.0\"\n\\paper { #(set-paper-size \"bogus-size\") }\n{ c4 }\n",
        )],
        locale: "C.UTF-8",
        extra_args: &[],
    },
    Shape {
        name: "syntax-error",
        description:
            "an unclosed `{`, the base located-diagnostic shape with its split source echo",
        files: &[("score.ly", "\\version \"2.24.0\"\n{ c4 d e f\n")],
        locale: "C.UTF-8",
        extra_args: &[],
    },
    Shape {
        name: "unresolved-include",
        description: "an `\\include` that does not resolve, with its parenthesised search path",
        files: &[(
            "score.ly",
            "\\version \"2.24.0\"\n\\include \"nope.ily\"\n{ c4 }\n",
        )],
        locale: "C.UTF-8",
        extra_args: &[],
    },
    Shape {
        name: "guile-error",
        description: "a Scheme error with its `In procedure ...:` trailer",
        files: &[("score.ly", "\\version \"2.24.0\"\n#(car (list))\n{ c4 }\n")],
        locale: "C.UTF-8",
        extra_args: &[],
    },
    Shape {
        name: "included-file-diagnostic",
        description: "a diagnostic inside an `\\include`d file, not the entry point",
        files: &[
            (
                "main.ly",
                "\\version \"2.24.0\"\n\\include \"part.ily\"\n{ c4 }\n",
            ),
            ("part.ily", "{ c4 \\bogus }\n"),
        ],
        locale: "C.UTF-8",
        extra_args: &[],
    },
    Shape {
        name: "astral-plane",
        description: "a diagnostic on a line containing an astral-plane character (U+1D11E)",
        files: &[(
            "score.ly",
            "\\version \"2.24.0\"\n{ c4^\\markup \"\u{1d11e}\u{e9}\" \\bogus d }\n",
        )],
        locale: "C.UTF-8",
        extra_args: &[],
    },
    Shape {
        name: "multi-page",
        description: "long enough to produce more than one page, for `-page-N` artifact naming",
        files: &[("score.ly", MULTI_PAGE_SCORE)],
        locale: "C.UTF-8",
        extra_args: &[],
    },
    Shape {
        name: "non-ascii-filename",
        description: "the input file name itself contains a non-ASCII character",
        files: &[("sinfon\u{ed}a.ly", "\\version \"2.24.0\"\n{ c4 d e f }\n")],
        locale: "C.UTF-8",
        extra_args: &[],
    },
    Shape {
        name: "localised-italian",
        description: "a clean build under an Italian locale — diagnostics must still be found or \
                       the locale-not-understood detection must fire",
        files: &[("score.ly", "\\version \"2.24.0\"\n{ c4 d e f }\n")],
        locale: "it_IT.UTF-8",
        extra_args: &[],
    },
];

// A `\repeat unfold` long enough to span several pages at the default paper size. Built with
// `const` string concatenation would be unwieldy; a plain literal is clearer here.
const MULTI_PAGE_SCORE: &str = "\\version \"2.24.0\"\n{ \\repeat unfold 400 { c4 d e f } }\n";

/// Capture the whole corpus.
///
/// # Errors
///
/// Fails if the LilyPond binary cannot be found or run, or if a capture's provenance would
/// disagree with an existing one for the same version without `--force`.
pub(crate) fn run(context: &Context, args: &Args) -> Result<()> {
    let binary = args
        .lilypond
        .clone()
        .unwrap_or_else(|| Utf8PathBuf::from("lilypond"));

    let version = lilypond_version(&binary)
        .with_context(|| format!("cannot determine the version of {binary}"))?;

    report::step(
        "capture-logs",
        &format!("capturing {} shapes from LilyPond {version}", SHAPES.len()),
    );

    let output_root = context.path("crates/lilybuild/tests/logs").join(&version);
    let scratch_root = Utf8PathBuf::from_path_buf(
        tempfile::tempdir()
            .context("cannot create a scratch directory")?
            .keep(),
    )
    .map_err(|path| anyhow::anyhow!("{} is not valid UTF-8", path.display()))?;
    std::fs::create_dir_all(&output_root)
        .with_context(|| format!("cannot create {output_root}"))?;

    for shape in SHAPES {
        capture_one(
            &binary,
            &version,
            shape,
            &scratch_root,
            &output_root,
            args.force,
        )
        .with_context(|| format!("capturing shape `{}`", shape.name))?;
    }

    let _ = std::fs::remove_dir_all(&scratch_root);
    report::info(&format!("wrote {} log(s) to {output_root}", SHAPES.len()));
    Ok(())
}

/// `lilypond --version`'s first `LilyPond X.Y.Z` token. Reimplemented here, deliberately, rather
/// than imported from `lilytool` — `xtask` may depend on nothing in the workspace.
fn lilypond_version(binary: &Utf8Path) -> Result<String> {
    let output = Command::new(binary)
        .arg("--version")
        .env("LC_ALL", "C")
        .output()
        .with_context(|| format!("cannot execute {binary}"))?;
    let text = String::from_utf8_lossy(&output.stdout);
    let mut tokens = text.split_whitespace();
    while let Some(token) = tokens.next() {
        if token == "LilyPond" {
            if let Some(version) = tokens.next() {
                return Ok(version.to_owned());
            }
        }
    }
    anyhow::bail!("could not find a `LilyPond X.Y.Z` token in --version output")
}

fn capture_one(
    binary: &Utf8Path,
    version: &str,
    shape: &Shape,
    scratch_root: &Utf8Path,
    output_root: &Utf8Path,
    force: bool,
) -> Result<()> {
    let log_path = output_root.join(format!("{}.log", shape.name));
    let provenance_path = output_root.join(format!("{}.provenance.toml", shape.name));

    if !force {
        if let Ok(existing) = std::fs::read_to_string(&provenance_path) {
            if let Some(recorded) = existing
                .lines()
                .find_map(|line| line.strip_prefix("version = \""))
                .and_then(|rest| rest.strip_suffix('"'))
            {
                anyhow::ensure!(
                    recorded == version,
                    "{provenance_path} was captured from LilyPond {recorded}, not {version}; \
                     pass --force to overwrite it"
                );
            }
        }
    }

    let case_dir = scratch_root.join(shape.name);
    std::fs::create_dir_all(&case_dir)?;
    for (name, content) in shape.files {
        let path = case_dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, content)?;
    }
    let entry = case_dir.join(shape.files[0].0);
    let output_dir = case_dir.join("out");
    std::fs::create_dir_all(&output_dir)?;

    let mut command = Command::new(binary);
    command
        .arg("--loglevel=INFO")
        .args(shape.extra_args)
        .arg("-o")
        .arg(output_dir.join("score"))
        .arg(&entry)
        .current_dir(&case_dir)
        .env("LC_ALL", shape.locale)
        .env("LANG", shape.locale)
        .env("LANGUAGE", "")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let result = command
        .output()
        .with_context(|| format!("cannot execute {binary}"))?;

    // LilyPond's progress and diagnostics are both observed on standard error (verified across
    // both captured versions); standard output is included too, in case a future release moves
    // some of it, with a marker line separating the two so a reader is never confused about which
    // is which.
    let mut combined = String::new();
    combined.push_str("# --- stdout ---\n");
    combined.push_str(&String::from_utf8_lossy(&result.stdout));
    combined.push_str("# --- stderr ---\n");
    combined.push_str(&String::from_utf8_lossy(&result.stderr));

    std::fs::write(&log_path, &combined).with_context(|| format!("cannot write {log_path}"))?;

    let command_line = format!("lilypond --loglevel=INFO -o out/score {}", shape.files[0].0);
    let exit_code = result
        .status
        .code()
        .map_or_else(|| "null".to_owned(), |code| code.to_string());
    let captured = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let provenance = format!(
        "# Captured by `cargo xtask capture-logs`. Do not hand-edit.\n\
         version = \"{version}\"\n\
         platform = \"{platform}\"\n\
         command = \"{command_line}\"\n\
         exit_code = {exit_code}\n\
         captured_unix_s = {captured}\n\
         description = \"{description}\"\n",
        platform = std::env::consts::OS,
        description = shape.description,
    );
    let mut file = std::fs::File::create(&provenance_path)
        .with_context(|| format!("cannot write {provenance_path}"))?;
    file.write_all(provenance.as_bytes())?;

    report::info(&format!("{} -> {log_path}", shape.name));
    Ok(())
}
