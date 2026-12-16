// SPDX-License-Identifier: MIT OR Apache-2.0

//! `cargo xtask release` — one product version, and the plan a release is built from.
//!
//! `[workspace.package].version` is the single source of the product version. Crates inherit it,
//! and the desktop bundle reads it because `tauri.conf.json` deliberately has no `version` of its
//! own. What cannot inherit it — the internal dependency requirements and the npm manifests — is
//! written by `set-version` and verified by `check`, which also runs as a CI stage.
//!
//! Pre-releases are `0.9.0-beta.N` and `1.0.0-rc.N` on the `beta` channel; anything else on
//! that channel is refused, as is a pre-release on `stable`.

use std::collections::BTreeMap;
use std::process::Command;

use anyhow::{bail, ensure, Context as _, Result};
use camino::Utf8Path;
use cargo_metadata::semver::Version;
use serde::Serialize;
use sha2::{Digest as _, Sha256};

use crate::context::Context;
use crate::report;
use crate::sh::Cmd;

/// Every npm package whose version moves with the product.
const NPM_PACKAGES: [&str; 3] = ["apps/lilyforge", "packages/lilybridge-client", "e2e"];

/// The lockfiles a release is pinned to, hashed into its plan.
const LOCKFILES: [&str; 3] = [
    "Cargo.lock",
    "apps/lilyforge/package-lock.json",
    "packages/lilybridge-client/package-lock.json",
];

/// Where `plan` writes. Under `target/`, because a plan is a build product and is never edited.
const PLAN_PATH: &str = "target/lilyforge-release/release-plan.json";

/// Arguments for `release`.
#[derive(Debug, Clone, clap::Args)]
pub(crate) struct Args {
    #[command(subcommand)]
    action: Action,
}

#[derive(Debug, Clone, clap::Subcommand)]
enum Action {
    /// Verify that every place naming the product version agrees.
    Check,
    /// Write a new product version everywhere it is recorded.
    SetVersion {
        /// The new version.
        version: String,
    },
    /// Validate the tree and write the release plan.
    Plan {
        /// The version to release; must already be the current one.
        #[arg(long)]
        version: String,
        /// The update channel.
        #[arg(long, value_enum)]
        channel: Channel,
        /// Allow uncommitted changes, marking the plan as a test build that can never be released.
        #[arg(long)]
        test: bool,
    },
    /// Write the updater's `latest.json` from every platform's build.
    Manifest {
        /// A directory with one `release build` output per platform.
        #[arg(long)]
        input: camino::Utf8PathBuf,
        /// A file with the release notes.
        #[arg(long)]
        notes: Option<camino::Utf8PathBuf>,
        /// Where to write the manifest.
        #[arg(long)]
        output: camino::Utf8PathBuf,
        /// Accept test builds; the manifest is then for testing only.
        #[arg(long)]
        test: bool,
    },
    /// Build this platform's packages from the release plan.
    Build {
        /// Build only the command-line tool and the language server.
        #[arg(long)]
        skip_desktop: bool,
    },
}

/// An update channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
enum Channel {
    Beta,
    Stable,
}

/// Whether a plan may lead to a published release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum PlanStatus {
    Candidate,
    Test,
}

/// The document `plan` writes.
#[derive(Debug, Serialize)]
#[serde(rename_all = "kebab-case")]
struct ReleasePlan {
    schema: u32,
    product: &'static str,
    version: String,
    channel: Channel,
    status: PlanStatus,
    commit: String,
    dirty: bool,
    lockfiles: BTreeMap<String, String>,
}

/// Run one `release` action.
///
/// # Errors
///
/// Fails if a version is malformed or disagrees, if a file cannot be read or written, or if the
/// tree does not satisfy what the action requires.
pub(crate) fn run(context: &Context, args: Args) -> Result<()> {
    match args.action {
        Action::Check => check(context),
        Action::SetVersion { version } => set_version(context, &version),
        Action::Plan {
            version,
            channel,
            test,
        } => plan(context, &version, channel, test),
        Action::Manifest {
            input,
            notes,
            output,
            test,
        } => super::release_manifest::run(&input, notes.as_deref(), &output, test),
        Action::Build { skip_desktop } => {
            super::release_build::run(context, PLAN_PATH, skip_desktop)
        }
    }
}

/// Verify that every recorded version agrees with the workspace's.
///
/// # Errors
///
/// Fails listing every disagreement.
pub(crate) fn check(context: &Context) -> Result<()> {
    let manifest = read(context, "Cargo.toml")?;
    let (version, mut problems) = manifest_problems(&manifest)?;

    for package in NPM_PACKAGES {
        let path = format!("{package}/package.json");
        problems.extend(npm_problems(
            &path,
            &read(context, &path)?,
            &version,
            false,
        )?);
        let lock = format!("{package}/package-lock.json");
        if context.path(&lock).is_file() {
            problems.extend(npm_problems(&lock, &read(context, &lock)?, &version, true)?);
        }
    }

    let tauri = "apps/lilyforge/src-tauri/tauri.conf.json";
    let config: serde_json::Value = serde_json::from_str(&read(context, tauri)?)
        .with_context(|| format!("parsing `{tauri}`"))?;
    if config.get("version").is_some() {
        problems.push(format!(
            "`{tauri}` names a version; it must inherit the workspace's"
        ));
    }

    if !problems.is_empty() {
        for problem in &problems {
            report::failure(problem);
        }
        bail!(
            "{} place(s) disagree with version {version}",
            problems.len()
        );
    }
    report::info(&format!(
        "release check: every recorded version is {version}"
    ));
    Ok(())
}

fn set_version(context: &Context, new: &str) -> Result<()> {
    let parsed = Version::parse(new).with_context(|| format!("`{new}` is not a SemVer version"))?;
    ensure!(
        parsed.pre.is_empty() || channel_accepts(&parsed, Channel::Beta).is_ok(),
        "`{new}` is not a recognised pre-release; use `beta.N` or `rc.N`"
    );

    check(context).context("the recorded versions must agree before they can be changed")?;
    let manifest = read(context, "Cargo.toml")?;
    let (old, _) = manifest_problems(&manifest)?;

    write(context, "Cargo.toml", &bump_manifest(&manifest, &old, new)?)?;
    for package in NPM_PACKAGES {
        let path = format!("{package}/package.json");
        write(
            context,
            &path,
            &bump_json(&read(context, &path)?, &old, new, 1)?,
        )?;
        let lock = format!("{package}/package-lock.json");
        if context.path(&lock).is_file() {
            write(
                context,
                &lock,
                &bump_json(&read(context, &lock)?, &old, new, 2)?,
            )?;
        }
    }

    Cmd::new(context, "cargo")
        .args(["update", "--workspace"])
        .next_step("`Cargo.lock` still names the old version; fix the error above and re-run")
        .run()?;
    check(context)?;
    report::info(&format!("release set-version: {old} -> {new}"));
    Ok(())
}

fn plan(context: &Context, version: &str, channel: Channel, test: bool) -> Result<()> {
    let parsed =
        Version::parse(version).with_context(|| format!("`{version}` is not a SemVer version"))?;
    channel_accepts(&parsed, channel)?;
    check(context)?;

    let (current, _) = manifest_problems(&read(context, "Cargo.toml")?)?;
    ensure!(
        current == version,
        "the workspace is at {current}; run `cargo xtask release set-version {version}` first"
    );

    let commit = git(context.workspace_root(), &["rev-parse", "HEAD"])?;
    let dirty = !git(context.workspace_root(), &["status", "--porcelain"])?.is_empty();
    ensure!(
        test || !dirty,
        "the tree has uncommitted changes, so it cannot be released; commit them, or pass `--test`"
    );

    let mut lockfiles = BTreeMap::new();
    for lockfile in LOCKFILES {
        let bytes = std::fs::read(context.path(lockfile))
            .with_context(|| format!("reading `{lockfile}`"))?;
        lockfiles.insert(lockfile.to_owned(), hex(&Sha256::digest(&bytes)));
    }

    let plan = ReleasePlan {
        schema: 1,
        product: "LilyForge",
        version: version.to_owned(),
        channel,
        status: if test {
            PlanStatus::Test
        } else {
            PlanStatus::Candidate
        },
        commit,
        dirty,
        lockfiles,
    };

    let path = context.path(PLAN_PATH);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("creating `{parent}`"))?;
    }
    let rendered = serde_json::to_string_pretty(&plan).context("rendering the release plan")?;
    std::fs::write(&path, format!("{rendered}\n")).with_context(|| format!("writing `{path}`"))?;
    report::info(&format!(
        "release plan: wrote `{PLAN_PATH}` ({:?})",
        plan.status
    ));
    Ok(())
}

/// Whether `version` may ship on `channel`.
fn channel_accepts(version: &Version, channel: Channel) -> Result<()> {
    ensure!(
        version.build.is_empty(),
        "`{version}` carries build metadata, which a release version may not"
    );
    match channel {
        Channel::Stable => ensure!(
            version.pre.is_empty(),
            "`{version}` is a pre-release and cannot ship on the stable channel"
        ),
        Channel::Beta => {
            let accepted = version
                .pre
                .as_str()
                .split_once('.')
                .is_some_and(|(kind, number)| {
                    matches!(kind, "beta" | "rc") && number.parse::<u32>().is_ok()
                });
            ensure!(
                accepted,
                "`{version}` cannot ship on the beta channel; it needs `-beta.N` or `-rc.N`"
            );
        }
    }
    Ok(())
}

/// The workspace version, and every internal dependency that disagrees with it.
fn manifest_problems(manifest: &str) -> Result<(String, Vec<String>)> {
    let table: toml::Table = manifest.parse().context("parsing the workspace manifest")?;
    let workspace = table
        .get("workspace")
        .and_then(toml::Value::as_table)
        .context("the manifest has no `[workspace]`")?;
    let version = workspace
        .get("package")
        .and_then(|package| package.get("version"))
        .and_then(toml::Value::as_str)
        .context("the manifest has no `[workspace.package].version`")?
        .to_owned();

    let mut problems = Vec::new();
    if let Some(dependencies) = workspace
        .get("dependencies")
        .and_then(toml::Value::as_table)
    {
        for (name, dependency) in dependencies {
            if dependency.get("path").is_none() {
                continue;
            }
            let declared = dependency.get("version").and_then(toml::Value::as_str);
            if declared != Some(version.as_str()) {
                problems.push(format!(
                    "internal dependency `{name}` requires {declared:?}, not {version}"
                ));
            }
        }
    }
    Ok((version, problems))
}

/// Where an npm manifest or lockfile disagrees with `expected`.
fn npm_problems(path: &str, text: &str, expected: &str, lockfile: bool) -> Result<Vec<String>> {
    let value: serde_json::Value =
        serde_json::from_str(text).with_context(|| format!("parsing `{path}`"))?;
    let pointers: &[&str] = if lockfile {
        &["/version", "/packages//version"]
    } else {
        &["/version"]
    };
    Ok(pointers
        .iter()
        .filter_map(|pointer| {
            let found = value.pointer(pointer).and_then(serde_json::Value::as_str);
            (found != Some(expected))
                .then(|| format!("`{path}` {pointer} is {found:?}, not {expected}"))
        })
        .collect())
}

/// `manifest` with the workspace version and the internal dependency requirements replaced.
fn bump_manifest(manifest: &str, old: &str, new: &str) -> Result<String> {
    let old_field = format!("version = \"{old}\"");
    let new_field = format!("version = \"{new}\"");
    let mut section = "";
    let mut changed = 0;
    let mut output = String::with_capacity(manifest.len());
    for line in manifest.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            section = trimmed;
        }
        let is_site = match section {
            "[workspace.package]" => trimmed.starts_with("version ="),
            "[workspace.dependencies]" => trimmed.contains("path = \"crates/"),
            _ => false,
        };
        if is_site && line.contains(&old_field) {
            output.push_str(&line.replacen(&old_field, &new_field, 1));
            changed += 1;
        } else {
            output.push_str(line);
        }
    }
    ensure!(
        changed > 0,
        "found no `{old_field}` to replace in the workspace manifest"
    );
    Ok(output)
}

/// `text` with the first `count` occurrences of the version field replaced.
fn bump_json(text: &str, old: &str, new: &str, count: usize) -> Result<String> {
    let old_field = format!("\"version\": \"{old}\"");
    ensure!(
        text.matches(&old_field).count() >= count,
        "expected at least {count} occurrence(s) of `{old_field}`"
    );
    Ok(text.replacen(&old_field, &format!("\"version\": \"{new}\""), count))
}

fn read(context: &Context, path: &str) -> Result<String> {
    std::fs::read_to_string(context.path(path)).with_context(|| format!("reading `{path}`"))
}

fn write(context: &Context, path: &str, text: &str) -> Result<()> {
    std::fs::write(context.path(path), text).with_context(|| format!("writing `{path}`"))
}

fn git(root: &Utf8Path, args: &[&str]) -> Result<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .with_context(|| format!("running `git {}`", args.join(" ")))?;
    ensure!(
        output.status.success(),
        "`git {}` failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8(output.stdout)
        .context("git printed something that is not UTF-8")?
        .trim()
        .to_owned())
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut output, byte| {
        let _ = write!(output, "{byte:02x}");
        output
    })
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "a test should fail loudly on a bad fixture"
)]
mod tests {
    use super::*;

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    const MANIFEST: &str = "[workspace.package]\nversion = \"0.0.0\"\n\n\
        [workspace.dependencies]\n\
        lilycore = { path = \"crates/lilycore\", version = \"0.0.0\" }\n\
        serde = { version = \"0.0.0\" }\n";

    #[test]
    fn the_beta_channel_takes_only_beta_and_rc_prereleases() {
        for good in ["0.9.0-beta.1", "1.0.0-rc.12"] {
            assert!(
                channel_accepts(&version(good), Channel::Beta).is_ok(),
                "{good}"
            );
        }
        for bad in ["1.0.0", "1.0.0-alpha.1", "1.0.0-beta", "1.0.0-beta.x"] {
            assert!(
                channel_accepts(&version(bad), Channel::Beta).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn the_stable_channel_refuses_a_prerelease() {
        assert!(channel_accepts(&version("1.0.0"), Channel::Stable).is_ok());
        assert!(channel_accepts(&version("1.0.0-rc.1"), Channel::Stable).is_err());
    }

    #[test]
    fn build_metadata_is_refused_on_every_channel() {
        assert!(channel_accepts(&version("1.0.0+abc"), Channel::Stable).is_err());
        assert!(channel_accepts(&version("1.0.0-rc.1+abc"), Channel::Beta).is_err());
    }

    #[test]
    fn bumping_the_manifest_leaves_external_dependencies_alone() {
        let bumped = bump_manifest(MANIFEST, "0.0.0", "0.9.0-beta.1").unwrap();
        assert!(bumped.contains("[workspace.package]\nversion = \"0.9.0-beta.1\""));
        assert!(bumped.contains("crates/lilycore\", version = \"0.9.0-beta.1\""));
        assert!(bumped.contains("serde = { version = \"0.0.0\" }"));
    }

    #[test]
    fn a_manifest_with_no_matching_version_is_an_error() {
        assert!(bump_manifest(MANIFEST, "9.9.9", "1.0.0").is_err());
    }

    #[test]
    fn an_internal_dependency_that_disagrees_is_reported() {
        let drifted = MANIFEST.replace(
            "crates/lilycore\", version = \"0.0.0\"",
            "crates/lilycore\", version = \"0.1.0\"",
        );
        let (found, problems) = manifest_problems(&drifted).unwrap();
        assert_eq!(found, "0.0.0");
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("lilycore"));
    }

    #[test]
    fn bumping_a_lockfile_replaces_only_its_two_root_entries() {
        let lock = "{ \"version\": \"0.0.0\", \"packages\": { \"\": { \"version\": \"0.0.0\" }, \
                    \"x\": { \"version\": \"0.0.0\" } } }";
        let bumped = bump_json(lock, "0.0.0", "1.0.0", 2).unwrap();
        assert_eq!(bumped.matches("\"version\": \"1.0.0\"").count(), 2);
        assert!(bumped.ends_with("\"x\": { \"version\": \"0.0.0\" } } }"));
    }

    #[test]
    fn a_lockfile_whose_root_package_drifted_is_reported() {
        let lock = r#"{ "version": "1.0.0", "packages": { "": { "version": "0.9.0" } } }"#;
        let problems = npm_problems("lock", lock, "1.0.0", true).unwrap();
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("/packages//version"));
    }

    #[test]
    fn hashes_render_as_lowercase_hex() {
        assert_eq!(hex(&[0x00, 0xab, 0xff]), "00abff");
    }
}
