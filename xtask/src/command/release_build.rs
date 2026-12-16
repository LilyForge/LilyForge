// SPDX-License-Identifier: MIT OR Apache-2.0

//! `cargo xtask release build` — the packages of one release, for the machine it runs on.
//!
//! It refuses to run without a release plan for the current commit and version, builds with the
//! `dist` profile, and writes everything to `target/lilyforge-release/<version>/<target>/`:
//!
//! - the desktop bundles for this platform, with the updater archives and their signatures when
//!   `TAURI_SIGNING_PRIVATE_KEY` is set;
//! - one archive with the command-line tool and the language server;
//! - `THIRD_PARTY_NOTICES.md`, `sbom.cdx.json`, `build.json` and `SHA256SUMS`;
//! - under `private/`, the debug symbols, which are archived and never published.
//!
//! Local paths are remapped out of every binary and the result is checked: a binary that still
//! names the build machine's home directory fails the build. The commit, the tree state and
//! `SOURCE_DATE_EPOCH` (the commit's own timestamp) are passed to [`lilycore::build_info`].
//!
//! Platform signing is not done here. Without a signing identity the desktop bundles carry
//! only an ad-hoc or no platform signature, and `build.json` says so. On macOS the ad-hoc signature
//! covers the whole application (`signingIdentity: "-"` in `tauri.conf.json`), and the build fails
//! if it does not verify: without it, macOS calls the downloaded application damaged.

use std::fmt::Write as _;
use std::process::Command;

use anyhow::{bail, ensure, Context as _, Result};
use camino::{Utf8Path, Utf8PathBuf};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::release_notices::{self, hex};
use crate::context::Context;
use crate::report;

/// The plan `release plan` wrote.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct PlanOnDisk {
    version: String,
    channel: String,
    status: String,
    commit: String,
    dirty: bool,
}

/// What `build.json` records about the build.
#[derive(Debug, Serialize)]
#[serde(rename_all = "kebab-case")]
struct BuildRecord<'a> {
    version: &'a str,
    channel: &'a str,
    status: &'a str,
    commit: &'a str,
    dirty: bool,
    target: &'a str,
    source_date_epoch: u64,
    platform_signature: &'static str,
    updater_signed: bool,
    artifacts: Vec<String>,
}

/// Build the release for this machine's target.
///
/// # Errors
///
/// If there is no plan for this commit and version, if any build step fails, or if a shipped
/// binary still contains a local path.
pub(crate) fn run(context: &Context, plan_path: &str, skip_desktop: bool) -> Result<()> {
    let root = context.workspace_root().to_owned();
    let (plan, product_licence) = load_plan(context, plan_path)?;

    let target = host_target()?;
    let epoch: u64 = git(&root, &["log", "-1", "--format=%ct"])?
        .parse()
        .context("reading the commit's timestamp")?;
    let out = context.path(format!(
        "target/lilyforge-release/{}/{target}",
        plan.version
    ));
    if out.exists() {
        std::fs::remove_dir_all(&out).with_context(|| format!("clearing `{out}`"))?;
    }
    let private = out.join("private");
    std::fs::create_dir_all(&private).with_context(|| format!("creating `{private}`"))?;

    // Notices and SBOM first: they are also packaged into what follows.
    let notices = write_notices(context, &plan, &product_licence, &target, epoch, &out)?;

    let environment = build_environment(&root, &plan, epoch)?;

    run_command(
        Command::new("cargo")
            .args([
                "build",
                "--locked",
                "--profile",
                "dist",
                "-p",
                "lilyforge-cli",
                "-p",
                "lilyls-server",
            ])
            .current_dir(&root)
            .envs(environment.iter().map(|(key, value)| (key, value))),
        "building the command-line tool and the language server",
    )?;

    // An unset repository secret reaches a workflow as an empty string, which is not a key.
    let updater_signed =
        std::env::var_os("TAURI_SIGNING_PRIVATE_KEY").is_some_and(|key| !key.is_empty());
    let dist = context.path("target/dist");
    if !skip_desktop {
        build_desktop(context, &environment, &notices, updater_signed)?;
        collect_bundles(&dist.join("bundle"), &out)?;
        if cfg!(target_os = "macos") {
            check_macos_bundle(&dist.join("bundle"), &out, &target)?;
        }
    }

    let exe = std::env::consts::EXE_SUFFIX;
    let mut binaries = vec![
        dist.join(format!("lilyforge{exe}")),
        dist.join(format!("lilyls-server{exe}")),
    ];
    if !skip_desktop {
        binaries.push(dist.join(format!("lilyforge-desktop{exe}")));
    }
    for binary in &binaries {
        check_no_local_paths(binary)?;
    }

    package_tools(
        context,
        &plan.version,
        &target,
        &binaries[..2],
        &notices,
        &out,
    )?;
    package_symbols(&dist, &plan.version, &target, &private)?;

    let artifacts = write_checksums(&out)?;
    let record = BuildRecord {
        version: &plan.version,
        channel: &plan.channel,
        status: &plan.status,
        commit: &plan.commit,
        dirty: plan.dirty,
        target: &target,
        source_date_epoch: epoch,
        platform_signature: "unsigned",
        updater_signed,
        artifacts,
    };
    std::fs::write(
        out.join("build.json"),
        serde_json::to_string_pretty(&record)? + "\n",
    )?;
    report::info(&format!("release build: wrote `{out}`"));
    Ok(())
}

/// Read the plan and check it still describes this tree; returns it with the product's licence.
fn load_plan(context: &Context, plan_path: &str) -> Result<(PlanOnDisk, String)> {
    let root = context.workspace_root();
    let plan: PlanOnDisk = serde_json::from_str(
        &std::fs::read_to_string(context.path(plan_path)).with_context(|| {
            format!("no release plan at `{plan_path}`; run `cargo xtask release plan` first")
        })?,
    )
    .context("parsing the release plan")?;

    let head = git(root, &["rev-parse", "HEAD"])?;
    ensure!(
        plan.commit == head,
        "the plan is for {}, but HEAD is {head}",
        plan.commit
    );
    let desktop = cargo_metadata::MetadataCommand::new()
        .manifest_path(context.path("Cargo.toml"))
        .no_deps()
        .exec()
        .context("running `cargo metadata`")?
        .workspace_packages()
        .into_iter()
        .find(|package| package.name.as_str() == "lilyforge")
        .context("the desktop package is missing from the workspace")?
        .clone();
    ensure!(
        desktop.version.to_string() == plan.version,
        "the plan is for {}, but the workspace is at {}",
        plan.version,
        desktop.version
    );
    if plan.status == "candidate" {
        ensure!(
            git(root, &["status", "--porcelain"])?.is_empty(),
            "a candidate is built from a clean tree, and this one has changes"
        );
    }
    Ok((plan, desktop.license.unwrap_or_default()))
}

/// Write `THIRD_PARTY_NOTICES.md` and `sbom.cdx.json` into `out`; returns the notices' path.
fn write_notices(
    context: &Context,
    plan: &PlanOnDisk,
    product_licence: &str,
    target: &str,
    epoch: u64,
    out: &Utf8Path,
) -> Result<Utf8PathBuf> {
    let components = release_notices::components(context, target)?;
    let notices = out.join("THIRD_PARTY_NOTICES.md");
    std::fs::write(
        &notices,
        release_notices::notices(&plan.version, &components),
    )?;
    let sbom = release_notices::sbom(
        &plan.version,
        &plan.commit,
        epoch,
        product_licence,
        &components,
    );
    std::fs::write(
        out.join("sbom.cdx.json"),
        serde_json::to_string_pretty(&sbom)? + "\n",
    )?;
    report::info(&format!(
        "release build: {} third-party components attributed",
        components.len()
    ));
    Ok(notices)
}

/// The variables every compilation of the release sees.
fn build_environment(
    root: &Utf8Path,
    plan: &PlanOnDisk,
    epoch: u64,
) -> Result<Vec<(String, String)>> {
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .context("neither HOME nor USERPROFILE is set")?;
    let cargo_home = std::env::var("CARGO_HOME").unwrap_or_else(|_| format!("{home}/.cargo"));
    let rustup_home = std::env::var("RUSTUP_HOME").unwrap_or_else(|_| format!("{home}/.rustup"));

    // The later a prefix appears, the more specific it is; rustc applies the last one that matches.
    let prefixes = [
        (home.as_str(), "/home"),
        (root.as_str(), "/lilyforge"),
        (cargo_home.as_str(), "/cargo"),
        (rustup_home.as_str(), "/rustup"),
    ];
    let mut rustflags = std::env::var("RUSTFLAGS").unwrap_or_default();
    let mut cflags = std::env::var("CFLAGS").unwrap_or_default();
    for (from, to) in prefixes {
        let _ = write!(rustflags, " --remap-path-prefix={from}={to}");
        if !cfg!(windows) {
            let _ = write!(cflags, " -ffile-prefix-map={from}={to}");
        }
    }

    let mut environment = vec![
        ("RUSTFLAGS".to_owned(), rustflags.trim().to_owned()),
        ("LILYFORGE_BUILD_COMMIT".to_owned(), plan.commit.clone()),
        ("LILYFORGE_BUILD_DIRTY".to_owned(), plan.dirty.to_string()),
        ("SOURCE_DATE_EPOCH".to_owned(), epoch.to_string()),
        ("CARGO_INCREMENTAL".to_owned(), "0".to_owned()),
    ];
    if !cflags.trim().is_empty() {
        environment.push(("CFLAGS".to_owned(), cflags.trim().to_owned()));
        environment.push(("CXXFLAGS".to_owned(), cflags.trim().to_owned()));
    }
    Ok(environment)
}

fn build_desktop(
    context: &Context,
    environment: &[(String, String)],
    notices: &Utf8Path,
    updater_signed: bool,
) -> Result<()> {
    let bundles = if cfg!(target_os = "macos") {
        "app,dmg"
    } else if cfg!(windows) {
        "nsis"
    } else {
        "appimage,deb"
    };

    let mut resources = serde_json::Map::new();
    resources.insert(notices.to_string(), "THIRD_PARTY_NOTICES.md".into());
    for licence in release_notices::own_licence_files(context)? {
        let name = licence.file_name().unwrap_or("LICENSE").to_owned();
        resources.insert(licence.to_string(), name.into());
    }
    let config = serde_json::json!({
        "bundle": { "createUpdaterArtifacts": updater_signed, "resources": resources },
    });

    let npm = if cfg!(windows) { "npm.cmd" } else { "npm" };
    let config_text = config.to_string();
    run_command(
        Command::new(npm)
            .args([
                "run",
                "tauri",
                "--",
                "build",
                "--bundles",
                bundles,
                "--config",
            ])
            .arg(&config_text)
            .args(["--", "--locked", "--profile", "dist"])
            .current_dir(context.path("apps/lilyforge"))
            .envs(environment.iter().map(|(key, value)| (key, value))),
        "building the desktop bundles",
    )
}

/// Copy every distributable file Tauri produced; `.app` directories travel inside the `.dmg`.
fn collect_bundles(bundle_root: &Utf8Path, out: &Utf8Path) -> Result<()> {
    let wanted = [
        ".dmg",
        ".tar.gz",
        ".sig",
        ".exe",
        ".AppImage",
        ".deb",
        ".msi",
    ];
    // The `.deb` bundler leaves the package's two members beside it; they are not distributables.
    let intermediate = ["control.tar.gz", "data.tar.gz"];
    let mut copied = 0;
    let mut pending = vec![bundle_root.to_owned()];
    while let Some(directory) = pending.pop() {
        for entry in directory
            .read_dir_utf8()
            .with_context(|| format!("reading `{directory}`"))?
        {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() {
                if path.extension() != Some("app") {
                    pending.push(path.to_owned());
                }
            } else if !intermediate.contains(&entry.file_name())
                && wanted
                    .iter()
                    .any(|suffix| entry.file_name().ends_with(suffix))
            {
                std::fs::copy(path, out.join(entry.file_name()))
                    .with_context(|| format!("copying `{path}`"))?;
                copied += 1;
            }
        }
    }
    ensure!(copied > 0, "Tauri produced no bundle under `{bundle_root}`");
    Ok(())
}

/// Fail unless the macOS application's signature verifies and every disk image names `target`'s
/// architecture.
///
/// An application whose only signature is the one the linker puts on the executable seals neither
/// `Info.plist` nor the resources; a downloaded copy is reported as damaged, with no way to open
/// it. A disk image named for the wrong architecture sends users to the wrong download.
fn check_macos_bundle(bundle_root: &Utf8Path, out: &Utf8Path, target: &str) -> Result<()> {
    let app = bundle_root.join("macos/LilyForge.app");
    run_command(
        Command::new("codesign")
            .args(["--verify", "--deep", "--strict", "--verbose=2"])
            .arg(&app),
        "verifying the signature of `LilyForge.app`",
    )?;

    let arch = dmg_arch(target).with_context(|| format!("no disk image name for `{target}`"))?;
    let suffix = format!("_{arch}.dmg");
    for entry in out
        .read_dir_utf8()
        .with_context(|| format!("reading `{out}`"))?
    {
        let entry = entry?;
        if entry.path().extension() != Some("dmg") {
            continue;
        }
        let name = entry.file_name();
        ensure!(
            name.ends_with(&suffix),
            "`{name}` is built for {target} but does not end in `{suffix}`; \
             is the Tauri CLI running under a different architecture?"
        );
    }
    Ok(())
}

/// The architecture Tauri writes into a disk image's name for `target`.
fn dmg_arch(target: &str) -> Option<&'static str> {
    match target.split('-').next()? {
        "aarch64" => Some("aarch64"),
        "x86_64" => Some("x64"),
        _ => None,
    }
}

/// Fail if `binary` still contains the build machine's home directory.
fn check_no_local_paths(binary: &Utf8Path) -> Result<()> {
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_default();
    if home.len() < 4 {
        return Ok(());
    }
    let bytes = std::fs::read(binary).with_context(|| format!("reading `{binary}`"))?;
    let occurrences = count(&bytes, home.as_bytes());
    ensure!(
        occurrences == 0,
        "`{binary}` contains the build machine's home directory {occurrences} time(s)"
    );
    Ok(())
}

fn count(haystack: &[u8], needle: &[u8]) -> usize {
    if needle.is_empty() {
        return 0;
    }
    haystack
        .windows(needle.len())
        .filter(|window| *window == needle)
        .count()
}

/// One archive with the command-line tool and the language server.
fn package_tools(
    context: &Context,
    version: &str,
    target: &str,
    binaries: &[Utf8PathBuf],
    notices: &Utf8Path,
    out: &Utf8Path,
) -> Result<()> {
    let name = format!("lilyforge-cli-{version}-{target}");
    let staging = out.join("private").join(&name);
    std::fs::create_dir_all(&staging)?;
    for file in binaries
        .iter()
        .cloned()
        .chain(release_notices::own_licence_files(context)?)
    {
        let file_name = file.file_name().context("a file without a name")?;
        std::fs::copy(&file, staging.join(file_name))
            .with_context(|| format!("copying `{file}`"))?;
    }
    std::fs::copy(notices, staging.join("THIRD_PARTY_NOTICES.md"))?;
    std::fs::write(
        staging.join("README.txt"),
        format!(
            "LilyForge {version} command-line tools for {target}\n\n\
             lilyforge       the command-line tool; run `lilyforge --help`\n\
             lilyls-server   the language server, for any editor that speaks LSP over stdio\n\n\
             Copy both onto your PATH. Nothing else is installed or changed.\n\
             GNU LilyPond is not included; install it separately.\n"
        ),
    )?;

    let archive = if cfg!(windows) {
        format!("{name}.zip")
    } else {
        format!("{name}.tar.gz")
    };
    let mut tar = Command::new("tar");
    if cfg!(windows) {
        tar.args(["-a", "-cf"]);
    } else {
        tar.arg("-czf");
    }
    run_command(
        tar.arg(out.join(&archive))
            .arg("-C")
            .arg(out.join("private"))
            .arg(&name),
        "archiving the command-line tools",
    )?;
    std::fs::remove_dir_all(&staging)?;
    Ok(())
}

/// The debug symbols of the three binaries, kept privately for crash analysis.
fn package_symbols(dist: &Utf8Path, version: &str, target: &str, private: &Utf8Path) -> Result<()> {
    let mut found = Vec::new();
    for entry in dist
        .read_dir_utf8()
        .with_context(|| format!("reading `{dist}`"))?
    {
        let entry = entry?;
        let name = entry.file_name();
        let is_symbol = [".dSYM", ".pdb", ".dwp"]
            .iter()
            .any(|suffix| name.ends_with(suffix));
        let is_ours = [
            "lilyforge",
            "lilyls",
            "lilyforge_desktop",
            "lilyforge-desktop",
        ]
        .iter()
        .any(|prefix| name.starts_with(prefix));
        if is_symbol && is_ours {
            found.push(name.to_owned());
        }
    }
    if found.is_empty() {
        report::info("release build: no separate debug symbols were found to archive");
        return Ok(());
    }
    let archive = private.join(format!("lilyforge-{version}-{target}-debug-symbols.tar.gz"));
    // `-h`: the `.dSYM` names in `target/dist` are symbolic links into `deps/`.
    run_command(
        Command::new("tar")
            .arg("-czhf")
            .arg(&archive)
            .arg("-C")
            .arg(dist)
            .args(&found),
        "archiving the debug symbols",
    )
}

/// `SHA256SUMS` over every published file in `out`, sorted; returns their names.
fn write_checksums(out: &Utf8Path) -> Result<Vec<String>> {
    let mut names: Vec<String> = out
        .read_dir_utf8()?
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_file())
        .map(|entry| entry.file_name().to_owned())
        .filter(|name| name != "SHA256SUMS" && name != "build.json")
        .collect();
    names.sort();
    let mut sums = String::new();
    for name in &names {
        let digest = Sha256::digest(std::fs::read(out.join(name))?);
        let _ = writeln!(sums, "{}  {name}", hex(&digest));
    }
    std::fs::write(out.join("SHA256SUMS"), sums)?;
    Ok(names)
}

fn host_target() -> Result<String> {
    let output = Command::new("rustc")
        .arg("-vV")
        .output()
        .context("running `rustc -vV`")?;
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("host: ").map(str::to_owned))
        .context("`rustc -vV` names no host target")
}

fn git(root: &Utf8Path, args: &[&str]) -> Result<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .with_context(|| format!("running `git {}`", args.join(" ")))?;
    ensure!(output.status.success(), "`git {}` failed", args.join(" "));
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn run_command(command: &mut Command, what: &str) -> Result<()> {
    let status = command
        .status()
        .with_context(|| format!("{what}: could not start"))?;
    if !status.success() {
        bail!("{what} failed ({status})");
    }
    Ok(())
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "a test should fail loudly on a bad fixture"
)]
mod tests {
    use super::*;

    #[test]
    fn the_members_of_a_deb_are_not_collected_beside_it() {
        let root = tempfile::tempdir().unwrap();
        let root = Utf8Path::from_path(root.path()).unwrap();
        let staging = root.join("bundle/deb/LilyForge_1.0.0_amd64");
        std::fs::create_dir_all(&staging).unwrap();
        std::fs::write(staging.join("control.tar.gz"), "").unwrap();
        std::fs::write(staging.join("data.tar.gz"), "").unwrap();
        std::fs::write(root.join("bundle/deb/LilyForge_1.0.0_amd64.deb"), "").unwrap();
        let out = root.join("out");
        std::fs::create_dir(&out).unwrap();

        collect_bundles(&root.join("bundle"), &out).unwrap();

        let names: Vec<_> = out
            .read_dir_utf8()
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_owned())
            .collect();
        assert_eq!(names, ["LilyForge_1.0.0_amd64.deb"]);
    }

    #[test]
    fn a_path_is_counted_wherever_it_occurs() {
        assert_eq!(count(b"x/Users/me/a /Users/me/b", b"/Users/me"), 2);
        assert_eq!(count(b"nothing here", b"/Users/me"), 0);
        assert_eq!(count(b"anything", b""), 0);
    }

    #[test]
    fn a_disk_image_is_named_for_the_target_architecture() {
        assert_eq!(dmg_arch("aarch64-apple-darwin"), Some("aarch64"));
        assert_eq!(dmg_arch("x86_64-apple-darwin"), Some("x64"));
        assert_eq!(dmg_arch("riscv64gc-unknown-linux-gnu"), None);
    }
}
