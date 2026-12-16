// SPDX-License-Identifier: MIT OR Apache-2.0

//! `cargo xtask perf` — deterministic, generated input projects for the performance suite.
//!
//! The command deliberately generates inputs only. Timing must be performed by the same real
//! application, LSP server, or browser harness that a user runs; this prevents a synthetic
//! benchmark runner from becoming a second architecture with deceptively good numbers. Generated
//! files live below `target/perf/workloads/`, are never source-controlled, and are described by a
//! small checked-in manifest rather than opaque fixture blobs.

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::process::{Command as ProcessCommand, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result};
use camino::Utf8Path;
use clap::{Args as ClapArgs, Subcommand};
use serde::{Deserialize, Serialize};

use crate::context::Context;
use crate::report;

/// Arguments to `cargo xtask perf`.
#[derive(Debug, Clone, ClapArgs)]
pub(crate) struct Args {
    #[command(subcommand)]
    command: Command,
}

/// The supported performance-corpus operations.
#[derive(Debug, Clone, Subcommand)]
enum Command {
    /// Print every deterministic workload id and its purpose.
    List,
    /// Materialise all workloads, or a named subset, below `target/perf/workloads`.
    Generate {
        /// Generate only this scenario. May be repeated.
        #[arg(long = "scenario", value_name = "ID")]
        scenarios: Vec<String>,
        /// Replace already-generated files in the dedicated `target/perf/workloads` directory.
        #[arg(long)]
        force: bool,
    },
    /// Time a real repository command and append one versioned JSON result.
    Run {
        /// Stable scenario id recorded in the result.
        #[arg(long, value_name = "ID")]
        scenario: String,
        /// Executable to run from the workspace root.
        #[arg(long, value_name = "PROGRAM")]
        program: String,
        /// One literal argument passed to the executable. May be repeated.
        #[arg(long = "arg", value_name = "ARG", allow_hyphen_values = true)]
        arguments: Vec<String>,
        /// Untimed warm-up executions.
        #[arg(long, default_value_t = 1)]
        warmups: usize,
        /// Timed executions. Five permits a meaningful median and nearest-rank p95.
        #[arg(long, default_value_t = 5)]
        samples: usize,
    },
    /// Compare two result files and enforce an absolute and/or relative regression ceiling.
    Compare {
        /// Earlier result used as the baseline.
        #[arg(long, value_name = "JSON")]
        baseline: String,
        /// New result being evaluated.
        #[arg(long, value_name = "JSON")]
        candidate: String,
        /// Maximum permitted candidate median in milliseconds.
        #[arg(long)]
        max_median_ms: Option<f64>,
        /// Maximum permitted median regression relative to the baseline.
        #[arg(long, default_value_t = 10.0)]
        max_regression_percent: f64,
    },
}

/// A checked-in workload definition, deliberately separate from its generated source files.
#[derive(Debug, Clone, Copy)]
struct Scenario {
    id: &'static str,
    description: &'static str,
}

const SCENARIOS: &[Scenario] = &[
    Scenario {
        id: "single-file",
        description: "Small one-file score: editor open, diagnostics, completion, and a plain build.",
    },
    Scenario {
        id: "chamber-includes",
        description: "Four-part chamber score with several relative includes and one entry point.",
    },
    Scenario {
        id: "workspace-5000",
        description: "5,000 independent LilyPond source files for project indexing and search.",
    },
    Scenario {
        id: "preview-100-pages",
        description: "Deterministic 100-page-oriented source for SVG preview scrolling and zooming.",
    },
    Scenario {
        id: "orchestra-200-pages",
        description: "Large twelve-staff, 200-system source representing the 200-page design target.",
    },
    Scenario {
        id: "instrumented-grobs",
        description: "Dense repeated notation intended for an instrumented build, hit tests, and trace queries.",
    },
    Scenario {
        id: "multi-entry-rebuild",
        description: "Three entry points sharing material for repeated and queued build scheduling.",
    },
    Scenario {
        id: "unicode-deep-includes",
        description: "Unicode and space-bearing paths with a deterministic eight-level include chain.",
    },
];

/// The versioned, machine-readable description left next to generated inputs.
#[derive(Debug, Serialize)]
struct Manifest<'a> {
    schema_version: u8,
    generator: &'a str,
    scenarios: Vec<ManifestScenario<'a>>,
}

/// One generated scenario in the manifest.
#[derive(Debug, Serialize)]
struct ManifestScenario<'a> {
    id: &'a str,
    description: &'a str,
}

/// Versioned, append-only output of one measured repository command.
#[derive(Debug, Deserialize, Serialize)]
struct PerfResult {
    schema_version: u8,
    run_id: String,
    commit: String,
    environment: Environment,
    scenario_id: String,
    command: Vec<String>,
    warmups: usize,
    samples_ms: Vec<f64>,
    median_ms: f64,
    p95_ms: f64,
    status: String,
}

/// Machine metadata required to decide whether two results are comparable.
#[derive(Debug, Deserialize, Serialize)]
struct Environment {
    os: String,
    arch: String,
    rustc: String,
    node: String,
    lilypond: String,
}

/// Run the requested performance-corpus operation.
pub(crate) fn run(context: &Context, args: &Args) -> Result<()> {
    match &args.command {
        Command::List => {
            for scenario in SCENARIOS {
                report::info(&format!("perf {}: {}", scenario.id, scenario.description));
            }
            Ok(())
        }
        Command::Generate { scenarios, force } => generate(context, scenarios, *force),
        Command::Run {
            scenario,
            program,
            arguments,
            warmups,
            samples,
        } => measure(context, scenario, program, arguments, *warmups, *samples),
        Command::Compare {
            baseline,
            candidate,
            max_median_ms,
            max_regression_percent,
        } => compare(
            context,
            baseline,
            candidate,
            *max_median_ms,
            *max_regression_percent,
        ),
    }
}

fn measure(
    context: &Context,
    scenario: &str,
    program: &str,
    arguments: &[String],
    warmups: usize,
    samples: usize,
) -> Result<()> {
    anyhow::ensure!(!scenario.trim().is_empty(), "scenario id must not be empty");
    anyhow::ensure!(!program.trim().is_empty(), "program must not be empty");
    anyhow::ensure!(samples > 0, "sample count must be at least one");

    for index in 0..warmups {
        run_once(context, program, arguments).with_context(|| {
            format!(
                "warm-up {} for performance scenario `{scenario}`",
                index + 1
            )
        })?;
    }

    let mut measured = Vec::with_capacity(samples);
    for index in 0..samples {
        let elapsed = run_once(context, program, arguments).with_context(|| {
            format!("sample {} for performance scenario `{scenario}`", index + 1)
        })?;
        measured.push(elapsed.as_secs_f64() * 1_000.0);
    }

    let run_id = run_id()?;
    let result = PerfResult {
        schema_version: 1,
        run_id: run_id.clone(),
        commit: command_output(context, "git", &["rev-parse", "HEAD"])
            .unwrap_or_else(|_| "unknown".to_owned()),
        environment: Environment {
            os: std::env::consts::OS.to_owned(),
            arch: std::env::consts::ARCH.to_owned(),
            rustc: command_output(context, "rustc", &["--version"])
                .unwrap_or_else(|_| "unavailable".to_owned()),
            node: command_output(context, "node", &["--version"])
                .unwrap_or_else(|_| "unavailable".to_owned()),
            lilypond: command_output(context, "lilypond", &["--version"]).map_or_else(
                |_| "unavailable".to_owned(),
                |value| value.lines().next().unwrap_or("unavailable").to_owned(),
            ),
        },
        scenario_id: scenario.to_owned(),
        command: redact_command(context, program, arguments),
        warmups,
        median_ms: percentile(&measured, 1, 2),
        p95_ms: percentile(&measured, 95, 100),
        samples_ms: measured,
        status: "measured".to_owned(),
    };

    let directory = context.path("target/perf/results");
    fs::create_dir_all(&directory).with_context(|| format!("creating {directory}"))?;
    let path = directory.join(format!("{run_id}-{}.json", safe_id(scenario)));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .with_context(|| format!("creating append-only result {path}"))?;
    serde_json::to_writer_pretty(&mut file, &result)
        .with_context(|| format!("serialising result {path}"))?;
    file.write_all(b"\n")
        .with_context(|| format!("finishing result {path}"))?;

    report::info(&format!(
        "perf {}: median {:.3} ms, p95 {:.3} ms ({samples} samples) -> {path}",
        scenario, result.median_ms, result.p95_ms
    ));
    Ok(())
}

fn compare(
    context: &Context,
    baseline: &str,
    candidate: &str,
    max_median_ms: Option<f64>,
    max_regression_percent: f64,
) -> Result<()> {
    anyhow::ensure!(
        max_regression_percent.is_finite() && max_regression_percent >= 0.0,
        "max regression percent must be finite and non-negative"
    );
    let baseline = read_result(context, baseline)?;
    let candidate = read_result(context, candidate)?;
    anyhow::ensure!(
        baseline.scenario_id == candidate.scenario_id,
        "cannot compare scenario `{}` with `{}`",
        baseline.scenario_id,
        candidate.scenario_id
    );
    anyhow::ensure!(baseline.median_ms > 0.0, "baseline median must be positive");

    let regression = ((candidate.median_ms / baseline.median_ms) - 1.0) * 100.0;
    anyhow::ensure!(
        regression <= max_regression_percent,
        "performance regression for `{}`: median {:.3} ms vs {:.3} ms ({regression:+.2}%), limit +{max_regression_percent:.2}%",
        candidate.scenario_id,
        candidate.median_ms,
        baseline.median_ms
    );
    if let Some(ceiling) = max_median_ms {
        anyhow::ensure!(
            ceiling.is_finite() && ceiling > 0.0,
            "max median must be finite and positive"
        );
        anyhow::ensure!(
            candidate.median_ms <= ceiling,
            "absolute budget for `{}` exceeded: median {:.3} ms, ceiling {:.3} ms",
            candidate.scenario_id,
            candidate.median_ms,
            ceiling
        );
    }
    report::info(&format!(
        "perf {}: {:.3} ms -> {:.3} ms ({regression:+.2}%), within budget",
        candidate.scenario_id, baseline.median_ms, candidate.median_ms
    ));
    Ok(())
}

fn run_once(context: &Context, program: &str, arguments: &[String]) -> Result<Duration> {
    let started = Instant::now();
    let status = ProcessCommand::new(program)
        .args(arguments)
        .current_dir(context.workspace_root())
        .stdin(Stdio::null())
        .status()
        .with_context(|| format!("starting `{program}`"))?;
    anyhow::ensure!(status.success(), "`{program}` exited with {status}");
    Ok(started.elapsed())
}

fn command_output(context: &Context, program: &str, arguments: &[&str]) -> Result<String> {
    let output = ProcessCommand::new(program)
        .args(arguments)
        .current_dir(context.workspace_root())
        .output()
        .with_context(|| format!("starting metadata command `{program}`"))?;
    anyhow::ensure!(
        output.status.success(),
        "metadata command `{program}` failed"
    );
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn read_result(context: &Context, path: &str) -> Result<PerfResult> {
    let path = Utf8Path::new(path);
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        context.path(path)
    };
    let bytes = fs::read(&path).with_context(|| format!("reading performance result {path}"))?;
    serde_json::from_slice(&bytes).with_context(|| format!("decoding performance result {path}"))
}

fn run_id() -> Result<String> {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("system clock precedes Unix epoch")?
        .as_millis();
    Ok(format!("{millis}-{}", std::process::id()))
}

fn safe_id(value: &str) -> String {
    let filtered: String = value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
                character
            } else {
                '-'
            }
        })
        .collect();
    if filtered.is_empty() {
        "scenario".to_owned()
    } else {
        filtered
    }
}

fn redact_command(context: &Context, program: &str, arguments: &[String]) -> Vec<String> {
    let workspace = context.workspace_root().as_str();
    let home = std::env::var("HOME").ok();
    std::iter::once(program)
        .chain(arguments.iter().map(String::as_str))
        .map(|value| {
            let redacted = value.replace(workspace, "<workspace>");
            home.as_ref()
                .map_or(redacted.clone(), |home| redacted.replace(home, "<home>"))
        })
        .collect()
}

fn percentile(samples: &[f64], numerator: usize, denominator: usize) -> f64 {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let rank = sorted
        .len()
        .saturating_mul(numerator)
        .div_ceil(denominator)
        .clamp(1, sorted.len());
    sorted[rank - 1]
}

fn generate(context: &Context, requested: &[String], force: bool) -> Result<()> {
    let selected = select(requested)?;
    let root = context.path("target/perf/workloads");
    fs::create_dir_all(&root).with_context(|| format!("creating {root}"))?;

    for scenario in &selected {
        let destination = root.join(scenario.id);
        if destination.exists() && !force {
            anyhow::bail!(
                "{destination} already exists; re-run with `cargo xtask perf generate --force` to replace generated files"
            );
        }
        if destination.exists() {
            fs::remove_dir_all(&destination)
                .with_context(|| format!("clearing generated workload {destination}"))?;
        }
        fs::create_dir_all(&destination).with_context(|| format!("creating {destination}"))?;
        write_scenario(&destination, scenario.id)?;
        report::info(&format!("generated {} at {destination}", scenario.id));
    }

    let manifest = Manifest {
        schema_version: 1,
        generator: "cargo xtask perf generate",
        scenarios: selected
            .iter()
            .map(|scenario| ManifestScenario {
                id: scenario.id,
                description: scenario.description,
            })
            .collect(),
    };
    let json = serde_json::to_string_pretty(&manifest).context("serialising workload manifest")?;
    write(&root.join("manifest.json"), &(json + "\n"))?;
    Ok(())
}

fn select(requested: &[String]) -> Result<Vec<Scenario>> {
    if requested.is_empty() {
        return Ok(SCENARIOS.to_vec());
    }

    let mut selected = Vec::new();
    for id in requested {
        let scenario = SCENARIOS
            .iter()
            .copied()
            .find(|scenario| scenario.id == id)
            .with_context(|| {
                format!("unknown performance scenario `{id}`; run `cargo xtask perf list`")
            })?;
        if !selected
            .iter()
            .any(|selected: &Scenario| selected.id == scenario.id)
        {
            selected.push(scenario);
        }
    }
    Ok(selected)
}

fn write_scenario(root: &Utf8Path, id: &str) -> Result<()> {
    match id {
        "single-file" => write(root.join("score.ly").as_ref(), &score("single-file", 8)),
        "chamber-includes" => chamber(root),
        "workspace-5000" => workspace_5000(root),
        "preview-100-pages" => write(
            root.join("score.ly").as_ref(),
            &page_score("preview", 100, 1),
        ),
        "orchestra-200-pages" => write(
            root.join("score.ly").as_ref(),
            &page_score("orchestra", 200, 12),
        ),
        "instrumented-grobs" => write(root.join("score.ly").as_ref(), &instrumented_score()),
        "multi-entry-rebuild" => multi_entry(root),
        "unicode-deep-includes" => unicode_deep_includes(root),
        _ => anyhow::bail!("unregistered performance scenario `{id}`"),
    }
}

fn chamber(root: &Utf8Path) -> Result<()> {
    write(
        &root.join("score.ly"),
        "\\version \"2.24.0\"\n\\include \"parts/violin-one.ily\"\n\\include \"parts/violin-two.ily\"\n\\include \"parts/viola.ily\"\n\\include \"parts/cello.ily\"\n\\score { \\new StaffGroup << \\new Staff \\violinOne \\new Staff \\violinTwo \\new Staff \\viola \\new Staff \\cello >> }\n",
    )?;
    for (name, variable, notes) in [
        ("violin-one", "violinOne", "c''4 d'' e'' f''"),
        ("violin-two", "violinTwo", "g'4 a' b' c''"),
        ("viola", "viola", "c'4 d' e' f'"),
        ("cello", "cello", "c4 d e f"),
    ] {
        write(
            &root.join("parts").join(format!("{name}.ily")),
            &format!("{variable} = {{ \\repeat unfold 128 {{ {notes} }} }}\n"),
        )?;
    }
    Ok(())
}

fn workspace_5000(root: &Utf8Path) -> Result<()> {
    write(&root.join("lilyforge.toml"), "manifest-version = 1\n")?;
    for index in 0..5_000_u32 {
        let directory = root.join(format!("files/{:02}", index / 100));
        write(
            &directory.join(format!("score-{index:04}.ly")),
            &format!("\\version \"2.24.0\"\n% workspace file {index}\n{{ c'4 d' e' f' }}\n"),
        )?;
    }
    Ok(())
}

fn multi_entry(root: &Utf8Path) -> Result<()> {
    write(
        &root.join("shared.ily"),
        "sharedMusic = { \\repeat unfold 64 { c'4 d' e' f' } }\n",
    )?;
    for name in ["full-score", "study-a", "study-b"] {
        write(
            &root.join(format!("{name}.ly")),
            "\\version \"2.24.0\"\n\\include \"shared.ily\"\n\\score { \\new Staff \\sharedMusic }\n",
        )?;
    }
    Ok(())
}

fn unicode_deep_includes(root: &Utf8Path) -> Result<()> {
    let names = [
        "00 origine.ly",
        "01 città.ily",
        "02 ñandú.ily",
        "03 音楽.ily",
        "04 espace profond.ily",
        "05 ångström.ily",
        "06 résumé.ily",
        "07 τέλος.ily",
        "08 finale.ily",
    ];
    for (index, name) in names.iter().enumerate() {
        let path = root.join("spazio profondo").join(name);
        let contents = if let Some(next) = names.get(index + 1) {
            format!("\\include \"{next}\"\n")
        } else {
            "deepMusic = { c'4 d' e' f' }\n".to_owned()
        };
        write(&path, &contents)?;
    }
    write(
        &root.join("score principale.ly"),
        "\\version \"2.24.0\"\n\\include \"spazio profondo/00 origine.ly\"\n\\score { \\new Staff \\deepMusic }\n",
    )
}

fn score(label: &str, repeats: u32) -> String {
    format!(
        "\\version \"2.24.0\"\n% LilyForge performance workload: {label}\n\\score {{ \\new Staff {{ \\repeat unfold {repeats} {{ c'4 d' e' f' }} }} }}\n"
    )
}

fn page_score(label: &str, systems: u32, staves: u32) -> String {
    let staff = format!("\\new Staff {{ \\repeat unfold {systems} {{ c'1 \\pageBreak }} }}");
    let staves = std::iter::repeat_n(staff, staves as usize)
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "\\version \"2.24.0\"\n% LilyForge performance workload: {label}; system count is deterministic, final pagination depends on LilyPond.\n\\score {{ << {staves} >> }}\n"
    )
}

fn instrumented_score() -> String {
    let phrase = "c''16( d'' e'' f'' g'' a'' b'' c''' ) \\tuplet 3/2 { c'''16 d''' e''' } r8";
    format!(
        "\\version \"2.24.0\"\n% Dense source for a real groblens probe; instrumentation is selected by the build profile, not embedded here.\n\\score {{ \\new StaffGroup << \\new Staff {{ \\repeat unfold 512 {{ {phrase} }} }} \\new Staff {{ \\repeat unfold 512 {{ {phrase} }} }} >> }}\n"
    )
}

fn write(path: &Utf8Path, contents: &str) -> Result<()> {
    let parent = path
        .parent()
        .with_context(|| format!("generated file {path} has no parent"))?;
    fs::create_dir_all(parent).with_context(|| format!("creating {parent}"))?;
    fs::write(path, contents).with_context(|| format!("writing {path}"))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use camino::Utf8PathBuf;

    #[test]
    fn catalog_covers_every_required_workload_shape() {
        assert_eq!(SCENARIOS.len(), 8);
        assert!(SCENARIOS
            .iter()
            .any(|scenario| scenario.id == "workspace-5000"));
        assert!(SCENARIOS
            .iter()
            .any(|scenario| scenario.id == "unicode-deep-includes"));
    }

    #[test]
    fn generator_creates_the_declared_five_thousand_file_workspace() {
        let temp = tempfile::tempdir().unwrap();
        let root = Utf8PathBuf::from_path_buf(temp.path().join("workspace-5000")).unwrap();
        fs::create_dir_all(&root).unwrap();
        write_scenario(&root, "workspace-5000").unwrap();
        let files = walkdir_count(&root).unwrap();
        assert_eq!(files, 5_001);
    }

    #[test]
    fn duplicate_requested_scenarios_are_generated_once() {
        let selected = select(&["single-file".to_owned(), "single-file".to_owned()]).unwrap();
        assert_eq!(selected.len(), 1);
    }

    #[test]
    fn percentile_uses_nearest_rank_for_five_samples() {
        let samples = [5.0, 1.0, 3.0, 2.0, 4.0];
        assert!((percentile(&samples, 1, 2) - 3.0).abs() < f64::EPSILON);
        assert!((percentile(&samples, 95, 100) - 5.0).abs() < f64::EPSILON);
    }

    #[test]
    fn result_file_schema_round_trips() {
        let result = PerfResult {
            schema_version: 1,
            run_id: "1-2".to_owned(),
            commit: "deadbeef".to_owned(),
            environment: Environment {
                os: "test".to_owned(),
                arch: "test".to_owned(),
                rustc: "test".to_owned(),
                node: "test".to_owned(),
                lilypond: "test".to_owned(),
            },
            scenario_id: "single-file".to_owned(),
            command: vec!["true".to_owned()],
            warmups: 1,
            samples_ms: vec![1.0; 5],
            median_ms: 1.0,
            p95_ms: 1.0,
            status: "measured".to_owned(),
        };
        let encoded = serde_json::to_vec(&result).unwrap();
        let decoded: PerfResult = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(decoded.schema_version, 1);
        assert_eq!(decoded.scenario_id, "single-file");
        assert_eq!(decoded.samples_ms.len(), 5);
    }

    fn walkdir_count(root: &Utf8Path) -> Result<usize> {
        let mut total = 0;
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            let path = Utf8PathBuf::from_path_buf(entry.path())
                .map_err(|path| anyhow::anyhow!("non-UTF-8 test path: {}", path.display()))?;
            if path.is_dir() {
                total += walkdir_count(&path)?;
            } else {
                total += 1;
            }
        }
        Ok(total)
    }
}
