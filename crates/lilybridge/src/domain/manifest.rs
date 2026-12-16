// SPDX-License-Identifier: MIT OR Apache-2.0

//! `manifest/*` — the schema-backed project and build-profile editor.
//!
//! # Lossless by construction, not by care
//!
//! `handle_write` never builds a manifest from scratch. It **re-reads** the file, applies each
//! field the structured editor understands through [`lilyproject::manifest::Manifest`]'s own
//! setters, and hands the result to `Manifest::write` with the existing text — so `toml_edit`
//! merges into the user's document and every comment, key order and forward-compatible key
//! survives. There is no code path here that could produce a document the user did not have.
//!
//! # Conflict, not clobber
//!
//! A write carries the text the client's structured view was built from. If the file on disk has
//! changed since, the write is refused and the caller re-reads. That is the same model an editor
//! buffer already uses for an external change, applied to the structured view so that having the
//! manifest open in Monaco and in the editor at once cannot silently lose one of them.

use std::sync::Arc;

use lilycore::cancel::CancellationToken;
use lilycore::config::write_atomic;
use lilycore::id::FileId;
use lilycore::text::Text;
use lilycore::vfs::{FileSystem, OsFileSystem, VfsPath};
use lilyproject::manifest::{Manifest, ManifestEntry, MANIFEST_FILE_NAME};
use serde_json::Value;

use crate::dispatch::{Dispatcher, HandlerResult};
use crate::dto::diagnostic::DiagnosticDto;
use crate::dto::manifest::{
    ManifestDto, ManifestReadResultDto, ManifestWriteParamsDto, ManifestWriteResultDto,
};
use crate::envelope::BridgeError;
use crate::handlers::{to_value, ShellState};

/// Register every `manifest/*` method.
pub fn register_manifest_handlers(dispatcher: &mut Dispatcher, state: &Arc<ShellState>) {
    macro_rules! route {
        ($method:literal, $handler:path) => {{
            let state = Arc::clone(state);
            dispatcher.register($method, move |params, token| {
                let state = Arc::clone(&state);
                async move { $handler(state, params, token).await }
            });
        }};
    }

    route!("manifest/read", handle_read);
    route!("manifest/write", handle_write);
}

/// `manifest/read`: the structured form, the raw text, and every defect parsing found.
async fn handle_read(
    state: Arc<ShellState>,
    _params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let path = manifest_path(&state).await?;
    to_value(&read(&path))
}

/// `manifest/write`: apply the structured form to the file, losslessly.
async fn handle_write(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: ManifestWriteParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;
    let path = manifest_path(&state).await?;

    let rendered = tokio::task::spawn_blocking({
        let path = path.clone();
        move || render(&path, &params)
    })
    .await
    .map_err(|error| BridgeError::internal(format!("manifest write panicked: {error}")))??;

    write_atomic(&path, &rendered)
        .map_err(|error| BridgeError::internal(format!("cannot write {path}: {error}")))?;

    to_value(&ManifestWriteResultDto {
        result: read(&path),
    })
}

/// Read and project one manifest file.
///
/// **Blocks** on a filesystem read. A missing file is not an error: the project has a synthesised
/// manifest, and the structured editor's job in that case is to offer to write the first one. Nor
/// is a *defective* one — a manifest with a bad key still parses, each affected field takes its
/// default, and the defects come back in `diagnostics`, which is `lilyproject`'s own contract.
fn read(path: &VfsPath) -> ManifestReadResultDto {
    let text = existing_text(path);
    let (manifest, diagnostics) = parse(path, text.as_deref());

    // Every diagnostic `Manifest::parse` produces is about the manifest and nothing else, so the
    // file table `DiagnosticDto::project` resolves spans through has exactly one entry.
    let mut files = std::collections::BTreeMap::new();
    files.insert(FileId::from_raw(0), path.clone());

    ManifestReadResultDto {
        manifest: ManifestDto::from(&manifest),
        text: text.unwrap_or_default(),
        synthetic: manifest.is_synthetic(),
        degraded: manifest.is_degraded(),
        version: manifest.manifest_version(),
        required_version: manifest.required_version(),
        path: path.to_string(),
        diagnostics: diagnostics
            .iter()
            .map(|diagnostic| DiagnosticDto::project(diagnostic, &files))
            .collect(),
    }
}

/// The document to write: the file as it is now, with each edited field applied.
///
/// **Blocks.**
fn render(path: &VfsPath, params: &ManifestWriteParamsDto) -> Result<String, BridgeError> {
    let current = existing_text(path);
    if let Some(base) = &params.base_text {
        let on_disk = current.clone().unwrap_or_default();
        if base != &on_disk {
            return Err(BridgeError::invalid_request(
                "`lilyforge.toml` changed on disk since this form was opened; reload it and \
                 reapply the change",
            ));
        }
    }

    let (mut manifest, _diagnostics) = parse(path, current.as_deref());
    apply(&mut manifest, &params.manifest)?;

    let existing = current
        .as_deref()
        .map(|text| Text::from_str(text).map_err(|error| BridgeError::internal(error.to_string())))
        .transpose()?;
    manifest
        .write(existing.as_ref())
        .map_err(|error| BridgeError::invalid_request(error.to_string()))
}

/// Apply every field the structured editor understands.
///
/// One setter per field, never a wholesale replacement: see
/// [`lilyproject::manifest::Manifest::set_name`]'s own documentation for why that distinction is
/// load-bearing rather than stylistic.
fn apply(manifest: &mut Manifest, edit: &ManifestDto) -> Result<(), BridgeError> {
    manifest.set_name(edit.name.clone());
    manifest.set_title(edit.title.clone());
    manifest.set_composer(edit.composer.clone());
    manifest.set_description(edit.description.clone());
    manifest.set_tags(edit.tags.clone());

    let requirement = edit
        .lilypond_version
        .as_deref()
        .map(str::parse::<lilytool::VersionRequirement>)
        .transpose()
        .map_err(|error| BridgeError::invalid_request(error.to_string()))?;
    manifest.set_lilypond_requirement(requirement);

    manifest.set_entries(edit.entries.iter().map(ManifestEntry::from).collect());
    manifest.set_include_paths(
        edit.include_paths
            .iter()
            .map(camino::Utf8PathBuf::from)
            .collect(),
    );
    manifest.set_output_dir(camino::Utf8PathBuf::from(&edit.output_dir));
    manifest.set_default_profile(edit.default_profile.clone());

    let mut profiles = std::collections::BTreeMap::new();
    for spec in &edit.profiles {
        profiles.insert(
            spec.name.clone(),
            crate::dto::manifest::profile_spec(spec).map_err(BridgeError::invalid_request)?,
        );
    }
    manifest.set_profiles(profiles);

    manifest.set_exclude_patterns(edit.exclude.clone());
    manifest.set_include_hidden(edit.include_hidden);
    Ok(())
}

/// Parse `text` as a manifest, or synthesise one from the project directory's name when there is
/// no file — exactly what `Project::open` itself does.
fn parse(path: &VfsPath, text: Option<&str>) -> (Manifest, Vec<lilycore::diagnostic::Diagnostic>) {
    let directory = path
        .parent()
        .and_then(|parent| parent.as_utf8_path().file_name().map(str::to_owned))
        .unwrap_or_else(|| "project".to_owned());

    match text {
        None => (Manifest::synthesise(&directory), Vec::new()),
        Some(text) => {
            let Ok(text) = Text::from_str(text) else {
                return (Manifest::synthesise(&directory), Vec::new());
            };
            // `FileId::from_raw(0)`: the diagnostics this produces are reported against the
            // manifest and nothing else, and this parse has no `Vfs` of its own to intern into.
            // Matching `lilyproject::manifest`'s own tests, and harmless because every diagnostic
            // here is rendered with the path this function was given rather than resolved through
            // a file table.
            Manifest::parse(&text, FileId::from_raw(0))
        }
    }
}

/// The file's contents, or `None` when there is no file.
fn existing_text(path: &VfsPath) -> Option<String> {
    if !OsFileSystem.exists(path) {
        return None;
    }
    std::fs::read_to_string(path.as_std_path()).ok()
}

/// Where the open project's manifest is, or would be.
async fn manifest_path(state: &Arc<ShellState>) -> Result<VfsPath, BridgeError> {
    let cache = state.cache.lock().await;
    let live = cache.live.as_ref().ok_or_else(|| {
        BridgeError::invalid_request("no project is open, so there is no manifest to edit")
    })?;
    live.project
        .root()
        .join(MANIFEST_FILE_NAME)
        .map_err(|error| BridgeError::internal(format!("cannot resolve the manifest: {error}")))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// A hand-written manifest with everything a round trip could damage: a leading comment, an
    /// inline comment, a deliberately unusual key order, a blank line between tables, and a key
    /// this build does not model at all.
    const HAND_WRITTEN: &str = "\
# The Cello Suites — my own notes at the top of the file.
[project]
composer = \"J. S. Bach\"
name = \"suites\"        # the short name, not the title
title = \"Six Suites\"

# A key no LilyForge release models. It must come back out untouched.
future-thing = { enabled = true, why = \"forward compatibility\" }

[build]
output-dir = \"out\"

[[entry]]
path = \"score.ly\"
name = \"Full score\"
default = true

[[entry]]
path = \"parts/cello.ly\"
";

    fn temp_manifest(text: &str) -> (tempfile::TempDir, VfsPath) {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = VfsPath::new(
            camino::Utf8PathBuf::from(dir.path().to_str().expect("utf8 tmp path"))
                .join(MANIFEST_FILE_NAME),
        )
        .expect("a valid path");
        std::fs::write(path.as_std_path(), text).expect("write the manifest");
        (dir, path)
    }

    /// The central requirement: the UI never regenerates the whole manifest from a reduced DTO and
    /// erases hand-written content. Exercised through the actual read → edit → write path the
    /// structured editor uses, not through `Manifest::write` directly.
    #[test]
    fn a_round_trip_through_read_and_write_preserves_comments_order_and_unknown_keys() {
        let (_dir, path) = temp_manifest(HAND_WRITTEN);

        let before = read(&path);
        assert_eq!(before.manifest.name, "suites");
        assert_eq!(before.manifest.entries.len(), 2);

        // Exactly what the dialog sends: the DTO it read, with one field changed.
        let mut edited = before.manifest.clone();
        edited.title = Some("Six Suites for Solo Cello".to_owned());
        let rendered = render(
            &path,
            &ManifestWriteParamsDto {
                manifest: edited,
                base_text: Some(before.text.clone()),
            },
        )
        .expect("the write renders");

        assert!(
            rendered.contains("# The Cello Suites — my own notes at the top of the file."),
            "the leading comment survives: {rendered}"
        );
        assert!(
            rendered.contains("# the short name, not the title"),
            "an inline comment survives: {rendered}"
        );
        assert!(
            rendered.contains("future-thing"),
            "a key this build does not model survives: {rendered}"
        );
        assert!(
            rendered.contains("forward compatibility"),
            "and so does its value: {rendered}"
        );
        // The unusual key order is the user's, and re-serialising from a struct would sort it.
        let composer_at = rendered.find("composer").expect("composer is present");
        let name_at = rendered.find("name = ").expect("name is present");
        assert!(
            composer_at < name_at,
            "key order is the file's own: {rendered}"
        );
        // And the edit actually landed.
        assert!(rendered.contains("Six Suites for Solo Cello"), "{rendered}");
    }

    /// The other half of the same guarantee: reading a file and writing it back **unchanged** must
    /// produce the same bytes. A round trip that reformats is a round trip that loses.
    #[test]
    fn writing_back_an_unedited_manifest_changes_nothing() {
        let (_dir, path) = temp_manifest(HAND_WRITTEN);
        let before = read(&path);
        let rendered = render(
            &path,
            &ManifestWriteParamsDto {
                manifest: before.manifest.clone(),
                base_text: Some(before.text.clone()),
            },
        )
        .expect("the write renders");
        assert_eq!(rendered, HAND_WRITTEN);
    }

    /// The conflict model: a write whose base no longer matches disk is refused, not applied.
    #[test]
    fn a_stale_base_text_is_refused_rather_than_clobbering_the_file() {
        let (_dir, path) = temp_manifest(HAND_WRITTEN);
        let before = read(&path);

        // Someone else edits the file while the form is open.
        std::fs::write(
            path.as_std_path(),
            "[project]\nname = \"renamed elsewhere\"\n",
        )
        .expect("the external edit");

        let error = render(
            &path,
            &ManifestWriteParamsDto {
                manifest: before.manifest.clone(),
                base_text: Some(before.text.clone()),
            },
        )
        .expect_err("a stale base is refused");
        assert!(
            error.message.contains("changed on disk"),
            "{}",
            error.message
        );
        // The external edit is still there: a refusal must not be a partial write.
        let on_disk = std::fs::read_to_string(path.as_std_path()).expect("read back");
        assert!(on_disk.contains("renamed elsewhere"));
    }

    /// A project with no `lilyforge.toml` reads as synthetic rather than as an error, which is what
    /// lets the editor offer to write the first one.
    #[test]
    fn a_missing_manifest_reads_as_synthetic() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = VfsPath::new(
            camino::Utf8PathBuf::from(dir.path().to_str().expect("utf8 tmp path"))
                .join(MANIFEST_FILE_NAME),
        )
        .expect("a valid path");

        let result = read(&path);
        assert!(result.synthetic);
        assert!(result.text.is_empty());
    }

    /// Setting an `[[entry]].role` is a manifest **version 2** key, and the editor states that
    /// before the save — which only works if `required-version` actually rises.
    #[test]
    fn setting_an_entry_role_raises_the_required_version() {
        let (_dir, path) = temp_manifest(HAND_WRITTEN);
        let before = read(&path);
        assert_eq!(before.required_version, before.version);

        let mut edited = before.manifest.clone();
        edited.entries[0].role = Some("part".to_owned());
        let rendered = render(
            &path,
            &ManifestWriteParamsDto {
                manifest: edited,
                base_text: Some(before.text.clone()),
            },
        )
        .expect("the write renders");
        std::fs::write(path.as_std_path(), &rendered).expect("apply");

        let after = read(&path);
        assert!(
            after.required_version > before.version,
            "a version-2 key raises the required version: {} vs {}",
            after.required_version,
            before.version
        );
        assert!(rendered.contains("role"), "{rendered}");
    }
}
