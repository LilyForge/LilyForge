// SPDX-License-Identifier: MIT OR Apache-2.0

//! `cargo xtask release manifest` — the updater's `latest.json`, from the builds of every platform.
//!
//! The input is a directory holding one sub-directory per platform, each the output of
//! `release build` on that platform. The builds must agree on version, commit, channel and status,
//! and each must carry an updater package with its signature; anything else is refused, so a
//! manifest can never mix two commits or offer an unsigned update.

use std::collections::BTreeMap;

use anyhow::{bail, ensure, Context as _, Result};
use camino::{Utf8Path, Utf8PathBuf};
use serde::Deserialize;
use serde_json::json;

use super::release_notices::rfc3339;
use crate::report;

/// Where released files are downloaded from.
const DOWNLOAD_BASE: &str = "https://github.com/LilyForge/LilyForge/releases/download";

/// The part of `build.json` the manifest needs.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Build {
    version: String,
    channel: String,
    status: String,
    commit: String,
    target: String,
    source_date_epoch: u64,
    updater_signed: bool,
    artifacts: Vec<String>,
}

/// The updater's name for a target triple's platform.
fn updater_platform(target: &str) -> Option<&'static str> {
    match target {
        "aarch64-apple-darwin" => Some("darwin-aarch64"),
        "x86_64-apple-darwin" => Some("darwin-x86_64"),
        "x86_64-pc-windows-msvc" => Some("windows-x86_64"),
        "x86_64-unknown-linux-gnu" => Some("linux-x86_64"),
        _ => None,
    }
}

/// Write `output` from the builds under `input`.
///
/// # Errors
///
/// If no build is found, the builds disagree, a build is unsigned or has no update package, a test
/// build is given without `allow_test`, or a file cannot be read or written.
pub(crate) fn run(
    input: &Utf8Path,
    notes: Option<&Utf8Path>,
    output: &Utf8Path,
    allow_test: bool,
) -> Result<()> {
    let mut builds = Vec::new();
    for entry in input
        .read_dir_utf8()
        .with_context(|| format!("reading `{input}`"))?
    {
        let directory = entry?.path().to_owned();
        let record = directory.join("build.json");
        if record.is_file() {
            let build: Build = serde_json::from_str(&std::fs::read_to_string(&record)?)
                .with_context(|| format!("parsing `{record}`"))?;
            builds.push((directory, build));
        }
    }
    let notes = match notes {
        Some(path) => std::fs::read_to_string(path).with_context(|| format!("reading `{path}`"))?,
        None => String::new(),
    };
    let manifest = manifest(&builds, &notes, allow_test)?;
    std::fs::write(output, serde_json::to_string_pretty(&manifest)? + "\n")
        .with_context(|| format!("writing `{output}`"))?;
    report::info(&format!(
        "release manifest: wrote `{output}` for {} platform(s)",
        builds.len()
    ));
    Ok(())
}

fn manifest(
    builds: &[(Utf8PathBuf, Build)],
    notes: &str,
    allow_test: bool,
) -> Result<serde_json::Value> {
    let Some((_, first)) = builds.first() else {
        bail!("no `build.json` was found under the input directory");
    };
    for (directory, build) in builds {
        ensure!(
            build.version == first.version
                && build.commit == first.commit
                && build.channel == first.channel
                && build.status == first.status,
            "`{directory}` is {} {} at {} ({}), which differs from {} {} at {} ({})",
            build.version,
            build.channel,
            build.commit,
            build.status,
            first.version,
            first.channel,
            first.commit,
            first.status
        );
        ensure!(
            build.updater_signed,
            "`{directory}` was built without the updater signing key, so it cannot be offered as an update"
        );
    }
    ensure!(
        allow_test || first.status == "candidate",
        "these are test builds; pass `--test` to write a manifest that is never published"
    );

    let mut platforms = BTreeMap::new();
    for (directory, build) in builds {
        let platform = updater_platform(&build.target)
            .with_context(|| format!("no updater platform is known for `{}`", build.target))?;
        let package = build
            .artifacts
            .iter()
            .find(|name| build.artifacts.contains(&format!("{name}.sig")))
            .with_context(|| format!("`{directory}` has no signed update package"))?;
        let signature = std::fs::read_to_string(directory.join(format!("{package}.sig")))
            .with_context(|| format!("reading the signature of `{package}`"))?;
        let previous = platforms.insert(
            platform,
            json!({
                "signature": signature.trim(),
                "url": format!("{DOWNLOAD_BASE}/v{}/{package}", build.version),
            }),
        );
        ensure!(previous.is_none(), "two builds are for `{platform}`");
    }

    Ok(json!({
        "version": first.version,
        "notes": notes.trim(),
        "pub_date": rfc3339(first.source_date_epoch),
        "platforms": platforms,
    }))
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "a test should fail loudly on a bad fixture"
)]
mod tests {
    use super::*;

    fn build(target: &str, commit: &str, signed: bool, package: &str) -> Build {
        Build {
            version: "0.9.0-beta.1".to_owned(),
            channel: "beta".to_owned(),
            status: "candidate".to_owned(),
            commit: commit.to_owned(),
            target: target.to_owned(),
            source_date_epoch: 0,
            updater_signed: signed,
            artifacts: vec![
                package.to_owned(),
                format!("{package}.sig"),
                "SHA256SUMS".to_owned(),
            ],
        }
    }

    fn on_disk(builds: Vec<Build>) -> (tempfile::TempDir, Vec<(Utf8PathBuf, Build)>) {
        let root = tempfile::tempdir().unwrap();
        let mut placed = Vec::new();
        for build in builds {
            let directory = Utf8PathBuf::from_path_buf(root.path().join(&build.target)).unwrap();
            std::fs::create_dir_all(&directory).unwrap();
            for name in build
                .artifacts
                .iter()
                .filter(|name| Utf8Path::new(name).extension() == Some("sig"))
            {
                std::fs::write(directory.join(name), format!("signature of {name}\n")).unwrap();
            }
            placed.push((directory, build));
        }
        (root, placed)
    }

    #[test]
    fn every_platform_gets_its_signed_package() {
        let (_root, builds) = on_disk(vec![
            build("aarch64-apple-darwin", "abc", true, "LilyForge.app.tar.gz"),
            build(
                "x86_64-pc-windows-msvc",
                "abc",
                true,
                "LilyForge_0.9.0-beta.1_x64-setup.exe",
            ),
        ]);
        let manifest = manifest(&builds, "Notes.\n", false).unwrap();
        assert_eq!(manifest["version"], "0.9.0-beta.1");
        assert_eq!(manifest["notes"], "Notes.");
        assert_eq!(manifest["pub_date"], "1970-01-01T00:00:00Z");
        assert_eq!(
            manifest["platforms"]["darwin-aarch64"]["url"],
            "https://github.com/LilyForge/LilyForge/releases/download/v0.9.0-beta.1/LilyForge.app.tar.gz"
        );
        assert_eq!(
            manifest["platforms"]["windows-x86_64"]["signature"],
            "signature of LilyForge_0.9.0-beta.1_x64-setup.exe.sig"
        );
    }

    #[test]
    fn builds_of_two_commits_are_refused() {
        let (_root, builds) = on_disk(vec![
            build("aarch64-apple-darwin", "abc", true, "a.tar.gz"),
            build("x86_64-unknown-linux-gnu", "def", true, "b.AppImage"),
        ]);
        assert!(manifest(&builds, "", false).is_err());
    }

    #[test]
    fn an_unsigned_build_is_refused() {
        let (_root, builds) = on_disk(vec![build(
            "aarch64-apple-darwin",
            "abc",
            false,
            "a.tar.gz",
        )]);
        assert!(manifest(&builds, "", false).is_err());
    }

    #[test]
    fn test_builds_need_explicit_permission() {
        let mut test = build("aarch64-apple-darwin", "abc", true, "a.tar.gz");
        test.status = "test".to_owned();
        let (_root, builds) = on_disk(vec![test]);
        assert!(manifest(&builds, "", false).is_err());
        assert!(manifest(&builds, "", true).is_ok());
    }

    #[test]
    fn unknown_targets_have_no_updater_platform() {
        assert_eq!(updater_platform("riscv64gc-unknown-linux-gnu"), None);
        assert_eq!(
            updater_platform("x86_64-unknown-linux-gnu"),
            Some("linux-x86_64")
        );
    }
}
