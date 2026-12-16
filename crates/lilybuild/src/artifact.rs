// SPDX-License-Identifier: MIT OR Apache-2.0

//! Predicting and confirming the files a build wrote.
//!
//! The method: **predict from the argument vector, then confirm against the directory** — never
//! glob alone, because a stale file from a previous build is otherwise indistinguishable from a
//! fresh one. `predict` (private to this crate) computes the candidate paths a
//! [`crate::cmdline::CommandLine`] implies; `confirm` stats each one and accepts only what exists
//! **and** was written by this build — created or changed since the `OutputBaseline` taken before
//! it started, or modified no earlier than that start — which is what tells a leftover from last
//! time apart from this run's own output.

use std::collections::BTreeMap;
use std::fs::Metadata;
use std::time::SystemTime;

use lilycore::vfs::VfsPath;
use lilytool::BinaryFingerprint;

use crate::request::{BuildRequest, DOptionValue};

/// What kind of thing a predicted or confirmed path is.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(tag = "kind", rename_all = "kebab-case"))]
pub enum ArtifactKind {
    /// The main output, `{stem}.{format}`.
    Score,
    /// `-dcrop`'s output, `{stem}.cropped.{format}`.
    Cropped,
    /// `-dpreview`'s output, `{stem}.preview.{format}`.
    Preview,
    /// One page of a multi-page score. `N` is 1-based, as LilyPond names it — under either of the
    /// two file-naming conventions LilyPond itself uses for per-page output, `{stem}-page{N}.
    /// {format}` and `{stem}-{N}.{format}`; see `discover_pages` for which backend writes which.
    Page(u32),
    /// `-dseparate-log-files`'s per-build log file.
    Log,
    /// A MIDI file alongside the visual output.
    Midi,
    /// `groblens`'s grob manifest, written by the probe on an instrumented build. Predicted
    /// alongside every `include-settings` build (see `predict`) but never `required`: the probe's
    /// own survivability requirement (ADR-0006) means a failed or absent probe must not fail the
    /// build, so a missing manifest here is not a defect this crate can detect.
    Manifest,
    /// `grobtrace`'s filtered trace stream, written by the extended probe on a build that requested
    /// trace collection. Predicted under the same `include-settings` condition as
    /// [`ArtifactKind::Manifest`] and for the same reason never `required`: a plain instrumented
    /// build (manifest only, no trace filter supplied) predicts this candidate too, and simply
    /// never produces the file — `confirm`'s freshness check silently excludes it, the same
    /// "unrequested artifact missing is not a defect" path `Cropped`/`Preview` already use.
    /// `grobtrace::trace::collect` is the only caller that arranges for this file to actually be
    /// written, by setting the trace filter/output environment variables `groblens::inject` itself
    /// does not know about.
    Trace,
    /// `lilyplay`'s performance trace, `{stem}.performance`: every note LilyPond performed with its
    /// moment and source origin, written by the performer a playback-following build loads
    /// (ADR-0012). Predicted under the same `include-settings` condition as
    /// [`ArtifactKind::Manifest`], never `required`, and for the same reason: a build that loads
    /// the probe alone, or performs no note, writes none.
    Performance,
    /// Anything else this build's profile could plausibly produce.
    Other,
}

/// One file a build wrote — or was predicted to write and did not, which `confirm` never
/// returns, but which the caller can still learn about by comparing against `predict`'s output.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Artifact {
    /// Where it is, absolute.
    pub path: VfsPath,
    /// What it is.
    pub kind: ArtifactKind,
    /// Its format, e.g. `svg`.
    pub format: String,
    /// Its size in bytes.
    pub size: u64,
    /// When it was last modified, when the platform reports one.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub modified: Option<SystemTime>,
    /// The toolchain that produced it, so that a cached artifact from a since-upgraded LilyPond is
    /// detectable. This module records it; [`crate::cache`] uses it to invalidate a cache entry.
    pub toolchain_fingerprint: BinaryFingerprint,
}

/// Where a manifest for `req` would be written: `{output_dir}/{stem}.manifest`.
///
/// Public so that `groblens::inject::instrumented_request` can write the probe's manifest to
/// exactly the path `predict`/`confirm` already expect it at, rather than the two crates each
/// deriving the name independently and risking drift.
#[must_use]
pub fn manifest_candidate_path(req: &BuildRequest) -> Option<VfsPath> {
    let entry_path = req.entry_path()?;
    let stem = entry_path.as_utf8_path().file_stem().unwrap_or("score");
    req.output_dir.join(format!("{stem}.manifest")).ok()
}

/// Where `grobtrace`'s trace collection would write the trace artifact for `req`, the same
/// `{stem}.{extension}` convention [`manifest_candidate_path`] uses. `None` when `req` has no
/// resolvable entry.
#[must_use]
pub fn trace_candidate_path(req: &BuildRequest) -> Option<VfsPath> {
    let entry_path = req.entry_path()?;
    let stem = entry_path.as_utf8_path().file_stem().unwrap_or("score");
    req.output_dir.join(format!("{stem}.trace")).ok()
}

/// Where `lilyplay`'s performer writes the performance trace for `req`: `{output_dir}/{stem}.performance`
/// — LilyPond has changed into the `-o` directory by the time it performs a note, and the performer
/// names the file after `ly:parser-output-name`. `None` when `req` has no resolvable entry.
#[must_use]
pub fn performance_candidate_path(req: &BuildRequest) -> Option<VfsPath> {
    let entry_path = req.entry_path()?;
    let stem = entry_path.as_utf8_path().file_stem().unwrap_or("score");
    req.output_dir.join(format!("{stem}.performance")).ok()
}

/// One file `req`'s profile implies, before anything has run.
#[derive(Debug, Clone)]
pub(crate) struct Candidate {
    path: VfsPath,
    kind: ArtifactKind,
    format: String,
    /// Whether this candidate must exist for the build to be considered to have produced its main
    /// output — the base `Score` artifact for each requested format. Missing one of these is
    /// logged at `warn`; missing a `Cropped`/`Preview` when the corresponding option was not
    /// requested is not even predicted, so there is nothing to warn about.
    required: bool,
}

/// Predict every file `req`'s profile and entry point imply, before the build has run.
///
/// Multi-page output is not predicted here — the page count is not knowable without compiling —
/// and is instead discovered by [`confirm`] via [`discover_pages`], among files that pass the same
/// freshness check as everything else.
#[must_use]
pub(crate) fn predict(req: &BuildRequest) -> Vec<Candidate> {
    let Some(entry_path) = req.entry_path() else {
        return Vec::new();
    };
    let stem = entry_path
        .as_utf8_path()
        .file_stem()
        .unwrap_or("score")
        .to_owned();

    let wants = |name: &str| {
        matches!(
            req.profile.options.get(name),
            Some(DOptionValue::Bool(true))
        )
    };
    let separate_logs = wants("separate-log-files");
    let crop = wants("crop");
    let preview = wants("preview");

    let mut candidates = Vec::new();
    // `groblens::inject::instrumented_request` sets `include-settings` to point at
    // the probe and writes the manifest to exactly this path — `manifest_candidate_path` below is
    // the single place both crates derive it, so there is no chance of the two disagreeing.
    if req.profile.options.contains_key("include-settings") {
        if let Some(path) = manifest_candidate_path(req) {
            candidates.push(Candidate {
                path,
                kind: ArtifactKind::Manifest,
                format: "manifest".to_owned(),
                // Not required: the probe's own survivability contract (ADR-0006) says a build
                // must still succeed with no manifest at all, so a missing one here is never
                // itself evidence of a broken build — see `confirm`'s required-vs-not handling.
                required: false,
            });
        }
        // Predicted under the same condition as `Manifest`, for the same reason never required:
        // an ordinary instrumented build (no trace filter supplied) never asks the probe to open
        // the trace port at all, and this candidate is simply absent from `confirm`'s output —
        // see `ArtifactKind::Trace`'s own documentation.
        if let Some(path) = trace_candidate_path(req) {
            candidates.push(Candidate {
                path,
                kind: ArtifactKind::Trace,
                format: "trace".to_owned(),
                required: false,
            });
        }
        if let Some(path) = performance_candidate_path(req) {
            candidates.push(Candidate {
                path,
                kind: ArtifactKind::Performance,
                format: "performance".to_owned(),
                required: false,
            });
        }
    }
    for format in req.profile.formats() {
        let Ok(path) = req.output_dir.join(format!("{stem}.{format}")) else {
            continue;
        };
        candidates.push(Candidate {
            path,
            kind: ArtifactKind::Score,
            format: format.clone(),
            required: true,
        });
        if crop {
            if let Ok(path) = req.output_dir.join(format!("{stem}.cropped.{format}")) {
                candidates.push(Candidate {
                    path,
                    kind: ArtifactKind::Cropped,
                    format: format.clone(),
                    required: false,
                });
            }
        }
        if preview {
            if let Ok(path) = req.output_dir.join(format!("{stem}.preview.{format}")) {
                candidates.push(Candidate {
                    path,
                    kind: ArtifactKind::Preview,
                    format: format.clone(),
                    required: false,
                });
            }
        }
    }
    if separate_logs {
        if let Ok(path) = req.output_dir.join(format!("{stem}.log")) {
            candidates.push(Candidate {
                path,
                kind: ArtifactKind::Log,
                format: "log".to_owned(),
                required: false,
            });
        }
    }

    candidates
}

/// What the output directory held when a build was about to start, and when that was.
///
/// The wall clock alone cannot say whether a build wrote a file: it can step backwards while
/// LilyPond runs (observed in a virtual machine, by more than a second), which dates this run's output before
/// its own start. A file that is new, or whose modification time or size changed, was written
/// whatever the clock says.
#[derive(Debug)]
pub(crate) struct OutputBaseline {
    started: SystemTime,
    /// `None` when the directory could not be listed, leaving only the modification time to go by.
    files: Option<BTreeMap<String, (Option<SystemTime>, u64)>>,
}

impl OutputBaseline {
    /// Record `output_dir` as it is now, for a build starting at `started`.
    #[must_use]
    pub(crate) fn capture(output_dir: &VfsPath, started: SystemTime) -> Self {
        let files = std::fs::read_dir(output_dir.as_std_path())
            .ok()
            .map(|entries| {
                entries
                    .flatten()
                    .filter_map(|entry| {
                        let name = entry.file_name().into_string().ok()?;
                        let metadata = std::fs::metadata(entry.path()).ok()?;
                        Some((name, (metadata.modified().ok(), metadata.len())))
                    })
                    .collect()
            });
        Self { started, files }
    }

    /// Whether the file called `name`, now described by `metadata`, belongs to this build.
    fn wrote(&self, name: &str, metadata: &Metadata) -> bool {
        let modified = metadata.modified().ok();
        is_fresh(modified, self.started)
            || self
                .files
                .as_ref()
                .is_some_and(|files| files.get(name) != Some(&(modified, metadata.len())))
    }
}

/// Confirm which of `predict`'s candidates — plus any multi-page output alongside them — actually
/// exist, were written since `baseline` was taken, and belong to `fingerprint`'s toolchain.
///
/// A candidate that is missing, or exists but predates this build, is logged at `warn` when it
/// was [`Candidate::required`] and silently excluded otherwise — an unrequested `Cropped` artifact
/// missing is not a defect, but the main `Score` output missing is.
#[must_use]
pub(crate) fn confirm(
    req: &BuildRequest,
    baseline: &OutputBaseline,
    fingerprint: &BinaryFingerprint,
) -> Vec<Artifact> {
    let candidates = predict(req);
    let mut artifacts = Vec::new();

    // Discovered before the candidate loop below, not after it, because whether a missing
    // `{stem}.{format}` is a defect depends on it: the SVG backend writes *only* per-page files
    // once a score runs past one page (see `discover_pages`), so warning about the base `Score`
    // candidate there would report a healthy multi-page build as a broken one.
    let mut pages = Vec::new();
    let mut paged_formats: Vec<&str> = Vec::new();
    for format in req.profile.formats() {
        let found = discover_pages(req, format, baseline, fingerprint);
        if !found.is_empty() {
            paged_formats.push(format);
        }
        pages.extend(found);
    }

    for candidate in &candidates {
        match std::fs::metadata(candidate.path.as_std_path()) {
            Ok(metadata)
                if baseline.wrote(candidate.path.file_name().unwrap_or_default(), &metadata) =>
            {
                artifacts.push(Artifact {
                    path: candidate.path.clone(),
                    kind: candidate.kind.clone(),
                    format: candidate.format.clone(),
                    size: metadata.len(),
                    modified: metadata.modified().ok(),
                    toolchain_fingerprint: fingerprint.clone(),
                });
            }
            Ok(_) => {
                tracing::debug!(
                    path = %candidate.path,
                    "an artifact exists but predates this build; treating it as stale"
                );
            }
            Err(_) if candidate.required && !paged_formats.contains(&candidate.format.as_str()) => {
                tracing::warn!(path = %candidate.path, "a predicted artifact was not found");
            }
            Err(_) => {}
        }
    }

    artifacts.extend(pages);
    artifacts.extend(discover_midi(req, baseline, fingerprint));
    artifacts
}

/// The score ordinal a MIDI file name carries: `0` for `{stem}.midi`, `N` for `{stem}-N.midi` —
/// LilyPond's naming for the MIDI of each `\score` that has a `\midi` block, in order. `.mid` is
/// accepted as well, for a `-dmidi-extension=mid` build.
#[must_use]
pub fn midi_ordinal(name: &str, stem: &str) -> Option<u32> {
    let rest = name.strip_prefix(stem)?;
    let rest = rest
        .strip_suffix(".midi")
        .or_else(|| rest.strip_suffix(".mid"))?;
    if rest.is_empty() {
        return Some(0);
    }
    rest.strip_prefix('-')?.parse::<u32>().ok()
}

/// Discover the MIDI files this build wrote, in score order.
///
/// Discovered rather than predicted because nothing in the argument vector says whether, or how
/// many, `\score` blocks request MIDI; confirmed by the same freshness rule as every other
/// artifact, so a MIDI file left by an earlier build of a score whose `\midi` block has since been
/// removed is not reported as this build's.
fn discover_midi(
    req: &BuildRequest,
    baseline: &OutputBaseline,
    fingerprint: &BinaryFingerprint,
) -> Vec<Artifact> {
    let Some(entry_path) = req.entry_path() else {
        return Vec::new();
    };
    let stem = entry_path.as_utf8_path().file_stem().unwrap_or("score");
    let Ok(entries) = std::fs::read_dir(req.output_dir.as_std_path()) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Some(ordinal) = midi_ordinal(&name, stem) else {
            continue;
        };
        let Ok(metadata) = std::fs::metadata(entry.path()) else {
            continue;
        };
        if !baseline.wrote(&name, &metadata) {
            continue;
        }
        let Ok(path) = req.output_dir.join(&name) else {
            continue;
        };
        // LilyPond writes the extension exactly as `-dmidi-extension` spells it, so the comparison
        // is deliberately case-sensitive, like `midi_ordinal`'s.
        let format = if std::path::Path::new(&name)
            .extension()
            .is_some_and(|extension| extension == "mid")
        {
            "mid"
        } else {
            "midi"
        };
        found.push((
            ordinal,
            Artifact {
                path,
                kind: ArtifactKind::Midi,
                format: format.to_owned(),
                size: metadata.len(),
                modified: metadata.modified().ok(),
                toolchain_fingerprint: fingerprint.clone(),
            },
        ));
    }
    found.sort_by_key(|(ordinal, _)| *ordinal);
    found.into_iter().map(|(_, artifact)| artifact).collect()
}

/// Whether a modification time is recent enough to belong to this build.
///
/// A one-second tolerance below `since`: some filesystems (notably older `HFS+`) record mtimes
/// with one-second granularity, and a file written in the same second the build started must not
/// be misclassified as a leftover from before it.
fn is_fresh(modified: Option<SystemTime>, since: SystemTime) -> bool {
    let Some(modified) = modified else {
        // The platform does not report modification times at all; accept rather than discard,
        // since there is no evidence either way and predicted-then-missing is the case worth
        // warning about, not predicted-then-unrateable.
        return true;
    };
    modified >= since - std::time::Duration::from_secs(1)
}

/// The 1-based page number `name` carries, if it is one of `stem`'s own per-page output files in
/// `format`.
///
/// **Two conventions, both LilyPond's own** — verified directly against LilyPond 2.26.0 on one
/// eight-page score:
///
/// - `{stem}-page{N}.{format}` — what the raster output writes (`--png`: `score-page1.png`, …);
/// - `{stem}-{N}.{format}` — what the SVG backend writes (`-dbackend=svg`: `score-1.svg`, …),
///   which in that case writes **no** `{stem}.{format}` at all.
///
/// Only the first was recognised before, which meant a multi-page SVG build — the IDE's own
/// default profile (`BuildProfile::default_svg`) — confirmed *zero* artifacts: neither the base
/// `Score` candidate (never written) nor any page (written under the other name). Every consumer
/// that selects SVG output by artifact then found nothing at all, the preview panel included, and
/// a perfectly successful build presented as one with no score output.
///
/// Matching the bare `-{N}` form cannot swallow LilyPond's identically-shaped per-`\score` MIDI
/// naming (`score-1.midi`): `BuildProfile::formats` only ever holds a backend's own visual output
/// format (`compatible_formats_for_backend`), never `midi`, so this function is never asked about
/// that extension.
fn page_number(name: &str, stem: &str, format: &str) -> Option<u32> {
    let rest = name
        .strip_prefix(stem)?
        .strip_suffix(&format!(".{format}"))?;
    rest.strip_prefix("-page")
        .or_else(|| rest.strip_prefix('-'))
        .and_then(|number| number.parse::<u32>().ok())
}

/// Discover LilyPond's own per-page output for `format`, in ascending page order — see
/// [`page_number`] for the two file names this accepts.
fn discover_pages(
    req: &BuildRequest,
    format: &str,
    baseline: &OutputBaseline,
    fingerprint: &BinaryFingerprint,
) -> Vec<Artifact> {
    let Some(entry_path) = req.entry_path() else {
        return Vec::new();
    };
    let stem = entry_path.as_utf8_path().file_stem().unwrap_or("score");

    let Ok(entries) = std::fs::read_dir(req.output_dir.as_std_path()) else {
        return Vec::new();
    };

    let mut pages = Vec::new();
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Some(number) = page_number(&name, stem, format) else {
            continue;
        };
        let Ok(metadata) = std::fs::metadata(entry.path()) else {
            continue;
        };
        if !baseline.wrote(&name, &metadata) {
            continue;
        }
        let Ok(path) = req.output_dir.join(&name) else {
            continue;
        };
        pages.push(Artifact {
            path,
            kind: ArtifactKind::Page(number),
            format: format.to_owned(),
            size: metadata.len(),
            modified: metadata.modified().ok(),
            toolchain_fingerprint: fingerprint.clone(),
        });
    }
    pages.sort_by_key(|artifact| match artifact.kind {
        ArtifactKind::Page(number) => number,
        _ => 0,
    });
    pages
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::collections::BTreeMap;

    use lilyproject::include::CompilationUnit;
    use lilyproject::model::ProjectFileId;
    use lilytool::{DiscoverySource, LilyPondVersion, Toolchain};

    use super::*;
    use crate::request::BuildProfile;

    fn request(output_dir: &std::path::Path) -> BuildRequest {
        let entry = ProjectFileId::from_raw(0);
        let entry_path =
            VfsPath::new(camino::Utf8Path::from_path(&output_dir.join("score.ly")).unwrap())
                .unwrap();
        let mut paths = BTreeMap::new();
        paths.insert(entry, entry_path);
        let output_dir = VfsPath::new(camino::Utf8Path::from_path(output_dir).unwrap()).unwrap();

        BuildRequest {
            unit: CompilationUnit {
                entry,
                files: vec![entry],
                system_includes: Vec::new(),
                unresolved: Vec::new(),
            },
            paths,
            profile: BuildProfile::default_svg(),
            toolchain: Toolchain::from_parts(
                VfsPath::new("/opt/lily/bin/lilypond").unwrap(),
                LilyPondVersion::new(2, 26, 0),
                VfsPath::new("/opt/lily/share/lilypond").unwrap(),
                lilytool::Capabilities::from_option_help(
                    "Options supported by `ly:set-option':\n  crop (#f)  x\n",
                )
                .unwrap(),
                DiscoverySource::Path,
            ),
            working_dir: output_dir.clone(),
            output_dir,
            include_paths: Vec::new(),
            timeout: None,
            approval: crate::trust::Approval::for_level(crate::trust::TrustLevel::Trusted),
        }
    }

    fn fingerprint(dir: &std::path::Path) -> BinaryFingerprint {
        let filesystem = lilycore::vfs::MemoryFileSystem::new();
        let path = VfsPath::new(camino::Utf8Path::from_path(dir).unwrap()).unwrap();
        filesystem.insert_str(path.clone(), "binary");
        BinaryFingerprint::of(&filesystem, &path).unwrap()
    }

    fn baseline(req: &BuildRequest) -> OutputBaseline {
        OutputBaseline::capture(&req.output_dir, SystemTime::now())
    }

    #[test]
    fn a_predicted_artifact_that_exists_and_is_fresh_is_confirmed() {
        let dir = tempfile::tempdir().unwrap();
        let req = request(dir.path());
        let before = baseline(&req);
        std::fs::write(dir.path().join("score.svg"), b"svg content").unwrap();

        let artifacts = confirm(&req, &before, &fingerprint(dir.path()));
        assert_eq!(artifacts.len(), 1);
        assert_eq!(artifacts[0].kind, ArtifactKind::Score);
        assert_eq!(artifacts[0].format, "svg");
    }

    #[test]
    fn a_stale_leftover_is_not_confirmed() {
        let dir = tempfile::tempdir().unwrap();
        let req = request(dir.path());
        std::fs::write(dir.path().join("score.svg"), b"old").unwrap();
        // A build that started five seconds after this file was written, expressed directly rather
        // than by sleeping until it is true. The old shape slept 1 100 ms against `is_fresh`'s own
        // one-second tolerance — a hundred-millisecond margin, which is not a margin on a loaded
        // machine, and which duly failed on a loaded one. Nothing here needs real elapsed
        // time; it needs the start to be later than the file, and saying so is both exact and
        // instant.
        let before = OutputBaseline::capture(
            &req.output_dir,
            SystemTime::now() + std::time::Duration::from_secs(5),
        );

        let artifacts = confirm(&req, &before, &fingerprint(dir.path()));
        assert!(artifacts.is_empty());
    }

    #[test]
    fn output_dated_before_the_build_started_is_confirmed_when_the_build_wrote_it() {
        let dir = tempfile::tempdir().unwrap();
        let req = request(dir.path());
        std::fs::write(dir.path().join("score.svg"), b"old").unwrap();
        std::fs::write(dir.path().join("score.midi"), b"untouched").unwrap();
        // A wall clock that stepped back during the build, said directly: everything the build
        // writes is dated a minute before it started.
        let before = OutputBaseline::capture(
            &req.output_dir,
            SystemTime::now() + std::time::Duration::from_secs(60),
        );
        std::fs::write(dir.path().join("score.svg"), b"rewritten").unwrap();
        std::fs::write(dir.path().join("score-1.midi"), b"new").unwrap();

        let confirmed: Vec<String> = confirm(&req, &before, &fingerprint(dir.path()))
            .into_iter()
            .map(|artifact| artifact.path.file_name().unwrap().to_owned())
            .collect();
        assert_eq!(confirmed, vec!["score.svg", "score-1.midi"]);
    }

    #[test]
    fn multi_page_output_is_discovered_in_ascending_order() {
        let dir = tempfile::tempdir().unwrap();
        let req = request(dir.path());
        let before = baseline(&req);
        std::fs::write(dir.path().join("score.svg"), b"x").unwrap();
        std::fs::write(dir.path().join("score-page2.svg"), b"x").unwrap();
        std::fs::write(dir.path().join("score-page1.svg"), b"x").unwrap();

        let artifacts = confirm(&req, &before, &fingerprint(dir.path()));
        let pages: Vec<u32> = artifacts
            .iter()
            .filter_map(|artifact| match artifact.kind {
                ArtifactKind::Page(n) => Some(n),
                _ => None,
            })
            .collect();
        assert_eq!(pages, vec![1, 2]);
    }

    /// The real, live bug this convention pair exists for: LilyPond's SVG backend names its pages
    /// `{stem}-{N}.svg` and writes no `{stem}.svg` at all, so a multi-page score built with the
    /// IDE's own default profile used to confirm *nothing* — and the preview panel, which selects
    /// the most recent build with an SVG artifact, reported a successful build as having no score
    /// output. Reproduced from a real `out/` directory (`score-1.svg`, `score-2.svg`).
    #[test]
    fn svg_backend_page_naming_is_discovered_even_with_no_base_artifact() {
        let dir = tempfile::tempdir().unwrap();
        let req = request(dir.path());
        let before = baseline(&req);
        std::fs::write(dir.path().join("score-2.svg"), b"x").unwrap();
        std::fs::write(dir.path().join("score-1.svg"), b"x").unwrap();

        let artifacts = confirm(&req, &before, &fingerprint(dir.path()));
        assert_eq!(
            artifacts
                .iter()
                .map(|artifact| artifact.kind.clone())
                .collect::<Vec<_>>(),
            vec![ArtifactKind::Page(1), ArtifactKind::Page(2)],
        );
        assert!(artifacts.iter().all(|artifact| artifact.format == "svg"));
    }

    #[test]
    fn a_file_whose_suffix_is_not_a_page_number_is_not_mistaken_for_one() {
        let dir = tempfile::tempdir().unwrap();
        let req = request(dir.path());
        let before = baseline(&req);
        // Neither of these is per-page output: the first is `-dcrop`'s own artifact, the second an
        // unrelated file that merely starts with the same stem.
        std::fs::write(dir.path().join("score.cropped.svg"), b"x").unwrap();
        std::fs::write(dir.path().join("score-draft.svg"), b"x").unwrap();

        let artifacts = confirm(&req, &before, &fingerprint(dir.path()));
        assert!(artifacts.is_empty(), "{artifacts:?}");
    }

    #[test]
    fn a_missing_required_artifact_produces_no_entry_but_does_not_panic() {
        let dir = tempfile::tempdir().unwrap();
        let req = request(dir.path());
        let artifacts = confirm(&req, &baseline(&req), &fingerprint(dir.path()));
        assert!(artifacts.is_empty());
    }

    #[test]
    fn midi_file_names_carry_their_score_ordinal() {
        assert_eq!(midi_ordinal("score.midi", "score"), Some(0));
        assert_eq!(midi_ordinal("score-1.midi", "score"), Some(1));
        assert_eq!(midi_ordinal("score-12.mid", "score"), Some(12));
        assert_eq!(midi_ordinal("score-draft.midi", "score"), None);
        assert_eq!(midi_ordinal("score.svg", "score"), None);
        assert_eq!(midi_ordinal("other.midi", "score"), None);
    }

    #[test]
    fn fresh_midi_files_are_confirmed_in_score_order_and_stale_ones_are_not() {
        let dir = tempfile::tempdir().unwrap();
        let stale = dir.path().join("score-2.midi");
        std::fs::write(&stale, b"old").unwrap();
        // Left by a build a minute ago, said directly rather than by sleeping past `is_fresh`'s
        // one-second tolerance: a 1 100 ms sleep is a hundred-millisecond margin, which fails on
        // a loaded machine as `a_stale_leftover_is_not_confirmed` did.
        std::fs::File::options()
            .write(true)
            .open(&stale)
            .unwrap()
            .set_modified(SystemTime::now() - std::time::Duration::from_secs(60))
            .unwrap();
        let req = request(dir.path());
        let before = baseline(&req);
        std::fs::write(dir.path().join("score-1.midi"), b"x").unwrap();
        std::fs::write(dir.path().join("score.midi"), b"x").unwrap();
        std::fs::write(dir.path().join("score.svg"), b"x").unwrap();

        let midi: Vec<String> = confirm(&req, &before, &fingerprint(dir.path()))
            .into_iter()
            .filter(|artifact| artifact.kind == ArtifactKind::Midi)
            .map(|artifact| artifact.path.file_name().unwrap().to_owned())
            .collect();
        assert_eq!(midi, vec!["score.midi", "score-1.midi"]);
    }

    #[test]
    fn a_settings_include_predicts_the_performance_trace() {
        let dir = tempfile::tempdir().unwrap();
        let mut req = request(dir.path());
        assert!(!predict(&req)
            .iter()
            .any(|c| c.kind == ArtifactKind::Performance));
        req.profile = req.profile.clone().with_option(
            "include-settings",
            DOptionValue::String("/tmp/lilyforge-performance.ly".to_owned()),
        );
        let candidate = predict(&req)
            .into_iter()
            .find(|c| c.kind == ArtifactKind::Performance)
            .unwrap();
        assert!(candidate.path.as_str().ends_with("score.performance"));
        assert!(!candidate.required);
    }
}
