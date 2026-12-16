// SPDX-License-Identifier: MIT OR Apache-2.0

//! JSON Schema generation for every DTO module.
//!
//! Reuses `lilycore::config::json_schema_for`'s exact mechanism — `schemars::schema_for!` — rather
//! than inventing a second one; this module's job is only to say *which* types belong to each of
//! the schema files `cargo xtask gen-schema` writes under `schemas/`.

use schemars::JsonSchema;
use serde_json::Value;

/// The JSON Schema for `T`, generated directly from its Rust definition.
///
/// # Examples
///
/// ```
/// let schema = lilybridge::schema::json_schema_for::<lilybridge::dto::settings::SettingsDto>();
/// assert!(schema["properties"]["value"].is_object());
/// ```
#[must_use]
pub fn json_schema_for<T: JsonSchema>() -> Value {
    schemars::schema_for!(T).to_value()
}

/// One named schema document: a file name (without its `.json` extension) and the type it
/// describes.
#[derive(Debug)]
pub struct SchemaEntry {
    /// The file this schema is written to under `schemas/`, e.g. `"project"`.
    pub name: &'static str,
    /// The schema itself.
    pub schema: Value,
}

/// Every schema this crate generates for the domains it canonicalises today.
///
/// `cargo xtask gen-schema` calls this and writes one file per entry. A new domain is new entries
/// here; nothing else in this function's shape changes.
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "a flat, mechanically uniform list of `SchemaEntry` literals, one per domain root — \
              see `apps/lilyforge/src-tauri/src/ls_domain/mod.rs::register_ls_handlers` for the \
              same reasoning applied to the same shape of function"
)]
pub fn all_schemas() -> Vec<SchemaEntry> {
    vec![
        SchemaEntry {
            name: "project",
            schema: json_schema_for::<crate::dto::project::ProjectSummaryDto>(),
        },
        SchemaEntry {
            name: "build",
            schema: json_schema_for::<crate::dto::build::BuildOutcomeDto>(),
        },
        SchemaEntry {
            name: "diagnostic",
            schema: json_schema_for::<crate::dto::diagnostic::DiagnosticDto>(),
        },
        SchemaEntry {
            name: "settings",
            schema: json_schema_for::<crate::dto::settings::SettingsDto>(),
        },
        SchemaEntry {
            name: "envelope",
            schema: json_schema_for::<crate::envelope::BridgeError>(),
        },
        SchemaEntry {
            name: "recovery-status",
            schema: json_schema_for::<crate::dto::recovery::RecoveryStatusDto>(),
        },
        SchemaEntry {
            name: "recovery-record",
            schema: json_schema_for::<crate::dto::recovery::RecoveryRecordParamsDto>(),
        },
        SchemaEntry {
            name: "recovery-entry",
            schema: json_schema_for::<crate::dto::recovery::RecoveryIdParamsDto>(),
        },
        SchemaEntry {
            name: "recovery-read-result",
            schema: json_schema_for::<crate::dto::recovery::RecoveryReadResultDto>(),
        },
        SchemaEntry {
            name: "recovery-export",
            schema: json_schema_for::<crate::dto::recovery::RecoveryExportParamsDto>(),
        },
        SchemaEntry {
            name: "recovery-reset-local-state-preview",
            schema: json_schema_for::<crate::dto::recovery::LocalStateResetPreviewDto>(),
        },
        SchemaEntry {
            name: "recovery-reset-local-state-result",
            schema: json_schema_for::<crate::dto::recovery::LocalStateResetResultDto>(),
        },
        // `apps/lilyforge`'s two startup-time queries, registered by `crate::handlers::register_shell_handlers`. Separate roots from
        // `project`/`build` above rather than folded into them, matching every other domain's
        // one-root-per-file shape.
        SchemaEntry {
            name: "project-session",
            schema: json_schema_for::<crate::dto::project::RestoreSessionDto>(),
        },
        SchemaEntry {
            name: "project-save-session",
            schema: json_schema_for::<crate::dto::project::SaveSessionParamsDto>(),
        },
        SchemaEntry {
            name: "build-toolchain",
            schema: json_schema_for::<crate::dto::build::ActiveToolchainDto>(),
        },
        // The Project Explorer's file tree. A separate
        // root from `project` above, same reasoning as `project-session`.
        SchemaEntry {
            name: "project-file-tree",
            schema: json_schema_for::<crate::dto::project::FileTreeDto>(),
        },
        // `project/include-graph`'s answer —
        // the navigable include tree, with cycles and unresolved includes in it.
        SchemaEntry {
            name: "project-include-graph",
            schema: json_schema_for::<crate::dto::project::IncludeGraphDto>(),
        },
        // The `project/file-changed` event payload — a schema root for the same reason every
        // request/response DTO above is one, even though this one is only ever published, never
        // requested.
        SchemaEntry {
            name: "project-file-changed",
            schema: json_schema_for::<crate::dto::project::FileChangeEventDto>(),
        },
        // The Project Explorer's file operations.
        SchemaEntry {
            name: "project-save-file",
            schema: json_schema_for::<crate::dto::project::SaveFileParamsDto>(),
        },
        SchemaEntry {
            name: "project-create-file",
            schema: json_schema_for::<crate::dto::project::CreateFileParamsDto>(),
        },
        SchemaEntry {
            name: "project-delete-file",
            schema: json_schema_for::<crate::dto::project::DeleteFileParamsDto>(),
        },
        SchemaEntry {
            name: "project-move-file",
            schema: json_schema_for::<crate::dto::project::MoveFileParamsDto>(),
        },
        SchemaEntry {
            name: "project-read-file",
            schema: json_schema_for::<crate::dto::project::ReadFileParamsDto>(),
        },
        SchemaEntry {
            name: "project-read-file-result",
            schema: json_schema_for::<crate::dto::project::ReadFileResultDto>(),
        },
        // The project-opening lifecycle: `project/open`'s params/result, and `project/
        // recent`'s result.
        SchemaEntry {
            name: "project-open",
            schema: json_schema_for::<crate::dto::project::OpenProjectParamsDto>(),
        },
        SchemaEntry {
            name: "project-open-result",
            schema: json_schema_for::<crate::dto::project::OpenProjectResultDto>(),
        },
        SchemaEntry {
            name: "project-recent",
            schema: json_schema_for::<crate::dto::project::RecentProjectsDto>(),
        },
        // The new-project wizard.
        SchemaEntry {
            name: "project-templates-result",
            schema: json_schema_for::<crate::dto::project::ListTemplatesResultDto>(),
        },
        SchemaEntry {
            name: "project-create-from-template",
            schema: json_schema_for::<crate::dto::project::CreateFromTemplateParamsDto>(),
        },
        SchemaEntry {
            name: "project-create-from-template-result",
            schema: json_schema_for::<crate::dto::project::CreateFromTemplateResultDto>(),
        },
        // The Metadata Explorer.
        SchemaEntry {
            name: "project-metadata",
            schema: json_schema_for::<crate::dto::metadata::ProjectMetadataParamsDto>(),
        },
        SchemaEntry {
            name: "project-metadata-result",
            schema: json_schema_for::<crate::dto::metadata::ProjectMetadataResultDto>(),
        },
        // Workspace search's atomic multi-file replace.
        // `project/undo-replace` takes no params, so it has only a `-result` root, matching
        // `project-templates`'s own precedent above.
        SchemaEntry {
            name: "project-replace-in-files",
            schema: json_schema_for::<crate::dto::project::ReplaceInFilesParamsDto>(),
        },
        SchemaEntry {
            name: "project-replace-in-files-result",
            schema: json_schema_for::<crate::dto::project::ReplaceInFilesResultDto>(),
        },
        SchemaEntry {
            name: "project-undo-replace-result",
            schema: json_schema_for::<crate::dto::project::UndoReplaceResultDto>(),
        },
        // The build panels' Build Manager: additive `build` domain methods and
        // event payloads, each a separate root for the same reason `project-file-changed` is one
        // above — a request/response/event payload gets its own root even when another root
        // (`build`, `BuildOutcomeDto`) already nests the same type as a field.
        SchemaEntry {
            name: "build-run",
            schema: json_schema_for::<crate::dto::build::BuildRunParamsDto>(),
        },
        SchemaEntry {
            name: "build-run-accepted",
            schema: json_schema_for::<crate::dto::build::BuildRunAcceptedDto>(),
        },
        SchemaEntry {
            name: "build-cancel",
            schema: json_schema_for::<crate::dto::build::BuildCancelParamsDto>(),
        },
        // `build/queue`'s response and `build/queue-changed`'s event payload share this one root.
        SchemaEntry {
            name: "build-queue",
            schema: json_schema_for::<crate::dto::build::BuildQueueSnapshotDto>(),
        },
        // `build/{id}/progress`'s event payload.
        SchemaEntry {
            name: "build-progress",
            schema: json_schema_for::<crate::dto::build::BuildPhaseEntryDto>(),
        },
        // `build/{id}/log`'s event payload.
        SchemaEntry {
            name: "build-log",
            schema: json_schema_for::<crate::dto::build::BuildLogDto>(),
        },
        SchemaEntry {
            name: "build-toolchain-list",
            schema: json_schema_for::<crate::dto::build::ToolchainListDto>(),
        },
        SchemaEntry {
            name: "build-set-auto-build",
            schema: json_schema_for::<crate::dto::build::SetAutoBuildParamsDto>(),
        },
        // The schema-generated Settings UI.
        SchemaEntry {
            name: "settings-schema",
            schema: json_schema_for::<crate::dto::settings::SettingsSchemaDto>(),
        },
        SchemaEntry {
            name: "settings-fonts",
            schema: json_schema_for::<crate::dto::settings::SettingsFontsParamsDto>(),
        },
        SchemaEntry {
            name: "settings-fonts-result",
            schema: json_schema_for::<crate::dto::settings::SettingsFontsDto>(),
        },
        SchemaEntry {
            name: "preview-fonts",
            schema: json_schema_for::<crate::dto::preview::PreviewFontsParamsDto>(),
        },
        SchemaEntry {
            name: "preview-fonts-result",
            schema: json_schema_for::<crate::dto::preview::PreviewFontsDto>(),
        },
        SchemaEntry {
            name: "settings-set",
            schema: json_schema_for::<crate::dto::settings::SettingsSetParamsDto>(),
        },
        // `build/fetch-artifact`'s request and response,
        // and the `pointclick` domain's four roots (two requests, two responses) — each a separate
        // schema root, matching every other domain's one-root-per-wire-shape convention above.
        SchemaEntry {
            name: "build-fetch-artifact",
            schema: json_schema_for::<crate::dto::build::FetchArtifactParamsDto>(),
        },
        SchemaEntry {
            name: "build-artifact-bytes",
            schema: json_schema_for::<crate::dto::build::ArtifactBytesDto>(),
        },
        SchemaEntry {
            name: "pointclick-at-source",
            schema: json_schema_for::<crate::dto::pointclick::AtSourceParamsDto>(),
        },
        SchemaEntry {
            name: "pointclick-at-source-result",
            schema: json_schema_for::<crate::dto::pointclick::AtSourceResultDto>(),
        },
        SchemaEntry {
            name: "pointclick-at-region",
            schema: json_schema_for::<crate::dto::pointclick::AtRegionParamsDto>(),
        },
        SchemaEntry {
            name: "pointclick-at-region-result",
            schema: json_schema_for::<crate::dto::pointclick::AtRegionResultDto>(),
        },
        // The `grob` domain.
        SchemaEntry {
            name: "grob-hit-test",
            schema: json_schema_for::<crate::dto::grob::HitTestParamsDto>(),
        },
        SchemaEntry {
            name: "grob-hit-test-result",
            schema: json_schema_for::<crate::dto::grob::HitTestResultDto>(),
        },
        SchemaEntry {
            name: "grob-inspect",
            schema: json_schema_for::<crate::dto::grob::GrobInspectParamsDto>(),
        },
        SchemaEntry {
            name: "grob-inspect-result",
            schema: json_schema_for::<crate::dto::grob::GrobInspectResultDto>(),
        },
        SchemaEntry {
            name: "grob-query",
            schema: json_schema_for::<crate::dto::grob::GrobQueryParamsDto>(),
        },
        SchemaEntry {
            name: "grob-query-result",
            schema: json_schema_for::<crate::dto::grob::GrobQueryResultDto>(),
        },
        SchemaEntry {
            name: "grob-source",
            schema: json_schema_for::<crate::dto::grob::GrobSourceParamsDto>(),
        },
        SchemaEntry {
            name: "grob-source-result",
            schema: json_schema_for::<crate::dto::grob::GrobSourceResultDto>(),
        },
        // The `geometry` domain.
        SchemaEntry {
            name: "geometry-scene",
            schema: json_schema_for::<crate::dto::geometry::GeometrySceneParamsDto>(),
        },
        SchemaEntry {
            name: "geometry-scene-result",
            schema: json_schema_for::<crate::dto::geometry::OverlaySceneDto>(),
        },
        // The `trace` domain.
        SchemaEntry {
            name: "trace-provenance",
            schema: json_schema_for::<crate::dto::trace::ProvenanceParamsDto>(),
        },
        SchemaEntry {
            name: "trace-provenance-result",
            schema: json_schema_for::<crate::dto::trace::ProvenanceResultDto>(),
        },
        SchemaEntry {
            name: "trace-propose",
            schema: json_schema_for::<crate::dto::trace::ProposeParamsDto>(),
        },
        SchemaEntry {
            name: "trace-propose-result",
            schema: json_schema_for::<crate::dto::trace::ProposeResultDto>(),
        },
        SchemaEntry {
            name: "trace-verify",
            schema: json_schema_for::<crate::dto::trace::VerifyParamsDto>(),
        },
        SchemaEntry {
            name: "trace-verify-result",
            schema: json_schema_for::<crate::dto::trace::VerifyResultDto>(),
        },
        // The remaining `trace` domain — collision,
        // spacing/break, Scheme evaluation/breakpoints, explanation and geometric diff.
        SchemaEntry {
            name: "trace-collisions",
            schema: json_schema_for::<crate::dto::trace::CollisionsParamsDto>(),
        },
        SchemaEntry {
            name: "trace-collisions-result",
            schema: json_schema_for::<crate::dto::trace::CollisionsResultDto>(),
        },
        SchemaEntry {
            name: "trace-spacing",
            schema: json_schema_for::<crate::dto::trace::SpacingParamsDto>(),
        },
        SchemaEntry {
            name: "trace-spacing-result",
            schema: json_schema_for::<crate::dto::trace::SpacingResultDto>(),
        },
        SchemaEntry {
            name: "trace-break-analysis",
            schema: json_schema_for::<crate::dto::trace::BreakAnalysisParamsDto>(),
        },
        SchemaEntry {
            name: "trace-break-analysis-result",
            schema: json_schema_for::<crate::dto::trace::BreakAnalysisResultDto>(),
        },
        SchemaEntry {
            name: "trace-eval",
            schema: json_schema_for::<crate::dto::trace::SchemeEvalParamsDto>(),
        },
        SchemaEntry {
            name: "trace-eval-result",
            schema: json_schema_for::<crate::dto::trace::SchemeEvalResultDto>(),
        },
        SchemaEntry {
            name: "trace-breakpoints",
            schema: json_schema_for::<crate::dto::trace::BreakpointsParamsDto>(),
        },
        SchemaEntry {
            name: "trace-breakpoints-result",
            schema: json_schema_for::<crate::dto::trace::BreakpointsResultDto>(),
        },
        SchemaEntry {
            name: "trace-platform-capability-result",
            schema: json_schema_for::<crate::dto::trace::PlatformCapabilityDto>(),
        },
        SchemaEntry {
            name: "trace-explain",
            schema: json_schema_for::<crate::dto::trace::ExplainParamsDto>(),
        },
        SchemaEntry {
            name: "trace-explain-result",
            schema: json_schema_for::<crate::dto::trace::ExplainResultDto>(),
        },
        SchemaEntry {
            name: "trace-diff",
            schema: json_schema_for::<crate::dto::trace::DiffParamsDto>(),
        },
        SchemaEntry {
            name: "trace-diff-result",
            schema: json_schema_for::<crate::dto::trace::DiffResultDto>(),
        },
        // The product-completion domains. Exactly
        // the shape every earlier work's additions took — new entries here, nothing else in this
        // function changed.
        SchemaEntry {
            name: "toolchain-inventory",
            schema: json_schema_for::<crate::dto::toolchain::ToolchainInventoryDto>(),
        },
        SchemaEntry {
            name: "toolchain-resolution",
            schema: json_schema_for::<crate::dto::toolchain::ToolchainResolutionDto>(),
        },
        SchemaEntry {
            name: "toolchain-resolve",
            schema: json_schema_for::<crate::dto::toolchain::ResolveToolchainParamsDto>(),
        },
        SchemaEntry {
            name: "toolchain-register",
            schema: json_schema_for::<crate::dto::toolchain::RegisterToolchainParamsDto>(),
        },
        SchemaEntry {
            name: "toolchain-binary",
            schema: json_schema_for::<crate::dto::toolchain::ToolchainBinaryParamsDto>(),
        },
        SchemaEntry {
            name: "toolchain-bind",
            schema: json_schema_for::<crate::dto::toolchain::BindToolchainParamsDto>(),
        },
        SchemaEntry {
            name: "toolchain-mutation-result",
            schema: json_schema_for::<crate::dto::toolchain::ToolchainMutationResultDto>(),
        },
        SchemaEntry {
            name: "target-list",
            schema: json_schema_for::<crate::dto::target::TargetListDto>(),
        },
        SchemaEntry {
            name: "target-resolve",
            schema: json_schema_for::<crate::dto::target::ResolveTargetParamsDto>(),
        },
        SchemaEntry {
            name: "target-resolve-result",
            schema: json_schema_for::<crate::dto::target::ResolveTargetResultDto>(),
        },
        SchemaEntry {
            name: "target-build-many",
            schema: json_schema_for::<crate::dto::target::BuildTargetsParamsDto>(),
        },
        SchemaEntry {
            name: "target-build-many-result",
            schema: json_schema_for::<crate::dto::target::BuildTargetsResultDto>(),
        },
        SchemaEntry {
            name: "catalog-search",
            schema: json_schema_for::<crate::dto::catalog::CatalogSearchParamsDto>(),
        },
        SchemaEntry {
            name: "catalog-search-result",
            schema: json_schema_for::<crate::dto::catalog::CatalogSearchResultDto>(),
        },
        SchemaEntry {
            name: "catalog-entry",
            schema: json_schema_for::<crate::dto::catalog::CatalogEntryParamsDto>(),
        },
        SchemaEntry {
            name: "catalog-entry-result",
            schema: json_schema_for::<crate::dto::catalog::CatalogEntryResultDto>(),
        },
        SchemaEntry {
            name: "docs-status-result",
            schema: json_schema_for::<crate::dto::docs::DocsStatusResultDto>(),
        },
        SchemaEntry {
            name: "docs-search",
            schema: json_schema_for::<crate::dto::docs::DocsSearchParamsDto>(),
        },
        SchemaEntry {
            name: "docs-search-result",
            schema: json_schema_for::<crate::dto::docs::DocsSearchResultDto>(),
        },
        SchemaEntry {
            name: "docs-symbol",
            schema: json_schema_for::<crate::dto::docs::DocsSymbolParamsDto>(),
        },
        SchemaEntry {
            name: "docs-section",
            schema: json_schema_for::<crate::dto::docs::DocsSectionParamsDto>(),
        },
        SchemaEntry {
            name: "docs-section-result",
            schema: json_schema_for::<crate::dto::docs::DocsSectionResultDto>(),
        },
        SchemaEntry {
            name: "docs-select-root",
            schema: json_schema_for::<crate::dto::docs::DocsSelectRootParamsDto>(),
        },
        SchemaEntry {
            name: "project-instrumentation-catalog-result",
            schema: json_schema_for::<crate::dto::generate::InstrumentationCatalogDto>(),
        },
        SchemaEntry {
            name: "project-generate",
            schema: json_schema_for::<crate::dto::generate::GenerateParamsDto>(),
        },
        SchemaEntry {
            name: "project-generate-preview-result",
            schema: json_schema_for::<crate::dto::generate::GeneratePreviewDto>(),
        },
        SchemaEntry {
            name: "project-generate-result",
            schema: json_schema_for::<crate::dto::generate::GenerateResultDto>(),
        },
        SchemaEntry {
            name: "project-generate-validate-result",
            schema: json_schema_for::<crate::dto::generate::GenerateValidationDto>(),
        },
        SchemaEntry {
            name: "playback-outputs-result",
            schema: json_schema_for::<crate::dto::playback::PlaybackOutputsDto>(),
        },
        SchemaEntry {
            name: "playback-open",
            schema: json_schema_for::<crate::dto::playback::PlaybackOpenParamsDto>(),
        },
        SchemaEntry {
            name: "playback-open-result",
            schema: json_schema_for::<crate::dto::playback::PlaybackOpenResultDto>(),
        },
        SchemaEntry {
            name: "playback-control",
            schema: json_schema_for::<crate::dto::playback::PlaybackControlParamsDto>(),
        },
        SchemaEntry {
            name: "playback-session",
            schema: json_schema_for::<crate::dto::playback::PlaybackSessionParamsDto>(),
        },
        SchemaEntry {
            name: "playback-state",
            schema: json_schema_for::<crate::dto::playback::PlaybackStateDto>(),
        },
        SchemaEntry {
            name: "playback-locate",
            schema: json_schema_for::<crate::dto::playback::PlaybackLocateParamsDto>(),
        },
        SchemaEntry {
            name: "playback-locate-result",
            schema: json_schema_for::<crate::dto::playback::PlaybackLocateResultDto>(),
        },
        SchemaEntry {
            name: "playback-source-edited",
            schema: json_schema_for::<crate::dto::playback::PlaybackSourceEditedParamsDto>(),
        },
        SchemaEntry {
            name: "playback-resume",
            schema: json_schema_for::<crate::dto::playback::PlaybackResumeParamsDto>(),
        },
        SchemaEntry {
            name: "playback-resume-result",
            schema: json_schema_for::<crate::dto::playback::PlaybackResumeResultDto>(),
        },
        SchemaEntry {
            name: "playback-output-refused",
            schema: json_schema_for::<crate::dto::playback::PlaybackOutputRefusedDto>(),
        },
        SchemaEntry {
            name: "snippet-list",
            schema: json_schema_for::<crate::dto::snippet::SnippetListParamsDto>(),
        },
        SchemaEntry {
            name: "snippet-list-result",
            schema: json_schema_for::<crate::dto::snippet::SnippetListResultDto>(),
        },
        SchemaEntry {
            name: "snippet-render",
            schema: json_schema_for::<crate::dto::snippet::SnippetRenderParamsDto>(),
        },
        SchemaEntry {
            name: "snippet-render-result",
            schema: json_schema_for::<crate::dto::snippet::SnippetRenderResultDto>(),
        },
        SchemaEntry {
            name: "snippet-validate",
            schema: json_schema_for::<crate::dto::snippet::SnippetValidateParamsDto>(),
        },
        SchemaEntry {
            name: "snippet-validate-result",
            schema: json_schema_for::<crate::dto::snippet::SnippetValidateResultDto>(),
        },
        SchemaEntry {
            name: "snippet-mutation",
            schema: json_schema_for::<crate::dto::snippet::SnippetMutationDto>(),
        },
        SchemaEntry {
            name: "snippet-mutation-result",
            schema: json_schema_for::<crate::dto::snippet::SnippetMutationResultDto>(),
        },
        SchemaEntry {
            name: "theme-list-result",
            schema: json_schema_for::<crate::dto::theme::ThemeListResultDto>(),
        },
        SchemaEntry {
            name: "theme-install",
            schema: json_schema_for::<crate::dto::theme::ThemeInstallParamsDto>(),
        },
        SchemaEntry {
            name: "theme-install-result",
            schema: json_schema_for::<crate::dto::theme::ThemeInstallResultDto>(),
        },
        SchemaEntry {
            name: "theme-uninstall",
            schema: json_schema_for::<crate::dto::theme::ThemeUninstallParamsDto>(),
        },
        SchemaEntry {
            name: "theme-uninstall-result",
            schema: json_schema_for::<crate::dto::theme::ThemeUninstallResultDto>(),
        },
        // Not a wire shape: the portable theme file itself (`docs/THEMES.md`). Generated here so
        // the schema a theme builder validates against is the Rust type LilyForge parses with, and
        // so the schema-drift check covers it like every other.
        SchemaEntry {
            name: "theme-file",
            schema: json_schema_for::<crate::theme::ThemeFile>(),
        },
        SchemaEntry {
            name: "transform-catalog",
            schema: json_schema_for::<crate::dto::transform::TransformCatalogParamsDto>(),
        },
        SchemaEntry {
            name: "transform-catalog-result",
            schema: json_schema_for::<crate::dto::transform::TransformCatalogDto>(),
        },
        SchemaEntry {
            name: "transform-plan",
            schema: json_schema_for::<crate::dto::transform::TransformPlanParamsDto>(),
        },
        SchemaEntry {
            name: "transform-plan-result",
            schema: json_schema_for::<crate::dto::transform::TransformPlanResultDto>(),
        },
        SchemaEntry {
            name: "transform-check",
            schema: json_schema_for::<crate::dto::transform::TransformCheckParamsDto>(),
        },
        SchemaEntry {
            name: "transform-check-result",
            schema: json_schema_for::<crate::dto::transform::TransformCheckResultDto>(),
        },
        SchemaEntry {
            name: "transform-write",
            schema: json_schema_for::<crate::dto::transform::TransformWriteParamsDto>(),
        },
        SchemaEntry {
            name: "transform-write-result",
            schema: json_schema_for::<crate::dto::transform::TransformWriteResultDto>(),
        },
        SchemaEntry {
            name: "transform-transaction",
            schema: json_schema_for::<crate::dto::transform::TransformTransactionParamsDto>(),
        },
        SchemaEntry {
            name: "transform-rollback-result",
            schema: json_schema_for::<crate::dto::transform::TransformRollbackResultDto>(),
        },
        SchemaEntry {
            name: "artifact-list",
            schema: json_schema_for::<crate::dto::artifact::ArtifactListParamsDto>(),
        },
        SchemaEntry {
            name: "artifact-list-result",
            schema: json_schema_for::<crate::dto::artifact::ArtifactListDto>(),
        },
        SchemaEntry {
            name: "artifact-clean",
            schema: json_schema_for::<crate::dto::artifact::ArtifactCleanParamsDto>(),
        },
        SchemaEntry {
            name: "artifact-clean-result",
            schema: json_schema_for::<crate::dto::artifact::ArtifactCleanResultDto>(),
        },
        SchemaEntry {
            name: "platform-capabilities",
            schema: json_schema_for::<crate::dto::platform::PlatformCapabilitiesDto>(),
        },
        SchemaEntry {
            name: "platform-target",
            schema: json_schema_for::<crate::dto::platform::PlatformTargetParamsDto>(),
        },
        SchemaEntry {
            name: "platform-resolved-path",
            schema: json_schema_for::<crate::dto::platform::ResolvedPathDto>(),
        },
        SchemaEntry {
            name: "platform-export-result",
            schema: json_schema_for::<crate::dto::platform::ExportResultDto>(),
        },
        SchemaEntry {
            name: "manifest-read-result",
            schema: json_schema_for::<crate::dto::manifest::ManifestReadResultDto>(),
        },
        SchemaEntry {
            name: "manifest-write",
            schema: json_schema_for::<crate::dto::manifest::ManifestWriteParamsDto>(),
        },
        SchemaEntry {
            name: "manifest-write-result",
            schema: json_schema_for::<crate::dto::manifest::ManifestWriteResultDto>(),
        },
    ]
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn every_domain_schema_is_an_object_with_properties() {
        for entry in all_schemas() {
            assert!(
                entry.schema.get("properties").is_some()
                    || entry.schema.get("$ref").is_some()
                    || entry.schema.get("oneOf").is_some(),
                "{} produced an unexpected schema shape: {}",
                entry.name,
                entry.schema
            );
        }
    }

    #[test]
    fn schema_names_are_unique() {
        let names: Vec<&str> = all_schemas().into_iter().map(|entry| entry.name).collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(names.len(), sorted.len());
    }
}
