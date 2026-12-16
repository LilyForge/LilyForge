// SPDX-License-Identifier: MIT OR Apache-2.0

// Each `src/generated/*.ts` file is compiled from its own independent JSON Schema document
// (the design requires "one JSON Schema file per DTO module"), so a type shared across domains —
// `DiagnosticDto`, `Severity`, `LocationDto` — is duplicated, structurally identically, into every
// file that references it, rather than defined once and imported. A flat `export *` across all of
// them is therefore ambiguous (TypeScript's own `error TS2308`, correctly: `build.js` and
// `diagnostic.js` really do each declare their own `DiagnosticDto`). Namespacing by domain is the
// fix, and doubles as the DTO domain boundary being visible in the client's own public API.
export * as project from './generated/project.js';
export * as build from './generated/build.js';
export * as diagnostic from './generated/diagnostic.js';
export * as settings from './generated/settings.js';
export * as protocolErrors from './generated/envelope.js';
export * as recoveryStatus from './generated/recovery-status.js';
export * as recoveryRecord from './generated/recovery-record.js';
export * as recoveryEntry from './generated/recovery-entry.js';
export * as recoveryReadResult from './generated/recovery-read-result.js';
export * as recoveryExport from './generated/recovery-export.js';
export * as recoveryResetLocalStatePreview from './generated/recovery-reset-local-state-preview.js';
export * as recoveryResetLocalStateResult from './generated/recovery-reset-local-state-result.js';
// The two startup-time queries `apps/lilyforge` itself registers on the dispatcher
// (`crates/lilybridge/src/handlers.rs`, the shell) — separate
// schema roots from `project`/`build` above, per `crates/lilybridge/src/schema.rs`'s own comment,
// so namespaced separately here too rather than merged into either.
export * as projectSession from './generated/project-session.js';
export * as projectSaveSession from './generated/project-save-session.js';
export * as buildToolchain from './generated/build-toolchain.js';
// The Project Explorer's file tree — another separate
// schema root under the `project` domain, namespaced the same way as the two above.
export * as projectFileTree from './generated/project-file-tree.js';
// The `project/file-changed` event payload, and the four file-operation request shapes
// (`project/save-file`, `project/create-file`, `project/delete-file`,
// `project/rename-file`/`project/move-file`, the last two sharing `projectMoveFile`'s shape) —
// same reasoning, same namespacing convention.
// `project/include-graph`'s answer — the navigable include tree.
export * as projectIncludeGraph from './generated/project-include-graph.js';
export * as projectFileChanged from './generated/project-file-changed.js';
export * as projectSaveFile from './generated/project-save-file.js';
export * as projectCreateFile from './generated/project-create-file.js';
export * as projectDeleteFile from './generated/project-delete-file.js';
export * as projectMoveFile from './generated/project-move-file.js';
export * as projectReadFile from './generated/project-read-file.js';
export * as projectReadFileResult from './generated/project-read-file-result.js';
// The project-opening lifecycle: `project/open`'s params/result and `project/recent`'s result — same
// namespacing convention as every separate schema root above.
export * as projectOpen from './generated/project-open.js';
export * as projectOpenResult from './generated/project-open-result.js';
export * as projectRecent from './generated/project-recent.js';
// The new-project wizard.
export * as projectTemplatesResult from './generated/project-templates-result.js';
export * as projectCreateFromTemplate from './generated/project-create-from-template.js';
export * as projectCreateFromTemplateResult from './generated/project-create-from-template-result.js';
export * as projectMetadata from './generated/project-metadata.js';
export * as projectMetadataResult from './generated/project-metadata-result.js';
export * as projectReplaceInFiles from './generated/project-replace-in-files.js';
export * as projectReplaceInFilesResult from './generated/project-replace-in-files-result.js';
export * as projectUndoReplaceResult from './generated/project-undo-replace-result.js';

// The build panels' Build Manager: additive `build` domain request/response and
// event-payload shapes, namespaced the same way as every other separate schema root above.
export * as buildRun from './generated/build-run.js';
export * as buildRunAccepted from './generated/build-run-accepted.js';
export * as buildCancel from './generated/build-cancel.js';
export * as buildQueue from './generated/build-queue.js';
export * as buildProgress from './generated/build-progress.js';
export * as buildLog from './generated/build-log.js';
export * as buildToolchainList from './generated/build-toolchain-list.js';
export * as buildSetAutoBuild from './generated/build-set-auto-build.js';
// The schema-generated Settings UI.
export * as settingsSchema from './generated/settings-schema.js';
export * as previewFonts from './generated/preview-fonts.js';
export * as previewFontsResult from './generated/preview-fonts-result.js';
export * as settingsFonts from './generated/settings-fonts.js';
export * as settingsFontsResult from './generated/settings-fonts-result.js';
export * as settingsSet from './generated/settings-set.js';

// `FetchArtifact` (grouped under `build`, matching
// `crates/lilybridge/src/schema.rs`'s own comment for why) and the `pointclick` domain's four
// separate roots — same namespacing convention as every domain above.
export * as buildFetchArtifact from './generated/build-fetch-artifact.js';
export * as buildArtifactBytes from './generated/build-artifact-bytes.js';
export * as pointclickAtSource from './generated/pointclick-at-source.js';
export * as pointclickAtSourceResult from './generated/pointclick-at-source-result.js';
export * as pointclickAtRegion from './generated/pointclick-at-region.js';
export * as pointclickAtRegionResult from './generated/pointclick-at-region-result.js';

// The `grob`, `geometry` and `trace` domains — same
// namespacing convention as every domain above, one export per separate schema root.
export * as grobHitTest from './generated/grob-hit-test.js';
export * as grobHitTestResult from './generated/grob-hit-test-result.js';
export * as grobInspect from './generated/grob-inspect.js';
export * as grobInspectResult from './generated/grob-inspect-result.js';
export * as grobQuery from './generated/grob-query.js';
export * as grobQueryResult from './generated/grob-query-result.js';
export * as grobSource from './generated/grob-source.js';
export * as grobSourceResult from './generated/grob-source-result.js';
export * as geometryScene from './generated/geometry-scene.js';
export * as geometrySceneResult from './generated/geometry-scene-result.js';
export * as traceProvenance from './generated/trace-provenance.js';
export * as traceProvenanceResult from './generated/trace-provenance-result.js';
export * as tracePropose from './generated/trace-propose.js';
export * as traceProposeResult from './generated/trace-propose-result.js';
export * as traceVerify from './generated/trace-verify.js';
export * as traceVerifyResult from './generated/trace-verify-result.js';

// The remaining `trace` domain — same namespacing
// convention as every domain above, one export per separate schema root.
export * as traceCollisions from './generated/trace-collisions.js';
export * as traceCollisionsResult from './generated/trace-collisions-result.js';
export * as traceSpacing from './generated/trace-spacing.js';
export * as traceSpacingResult from './generated/trace-spacing-result.js';
export * as traceBreakAnalysis from './generated/trace-break-analysis.js';
export * as traceBreakAnalysisResult from './generated/trace-break-analysis-result.js';
export * as traceDiff from './generated/trace-diff.js';
export * as traceDiffResult from './generated/trace-diff-result.js';
export * as traceExplain from './generated/trace-explain.js';
export * as traceExplainResult from './generated/trace-explain-result.js';
export * as traceEval from './generated/trace-eval.js';
export * as traceEvalResult from './generated/trace-eval-result.js';
export * as traceBreakpoints from './generated/trace-breakpoints.js';
export * as traceBreakpointsResult from './generated/trace-breakpoints-result.js';
export * as tracePlatformCapabilityResult from './generated/trace-platform-capability-result.js';

// The product-completion domains — the Toolchain
// Manager, build targets, the builtin catalogue, artifacts, native platform actions and the
// structured manifest editor. Same namespacing convention as every domain above.
export * as toolchainInventory from './generated/toolchain-inventory.js';
export * as toolchainResolution from './generated/toolchain-resolution.js';
export * as toolchainResolve from './generated/toolchain-resolve.js';
export * as toolchainRegister from './generated/toolchain-register.js';
export * as toolchainBinary from './generated/toolchain-binary.js';
export * as toolchainBind from './generated/toolchain-bind.js';
export * as toolchainMutationResult from './generated/toolchain-mutation-result.js';
export * as targetList from './generated/target-list.js';
export * as targetResolve from './generated/target-resolve.js';
export * as targetResolveResult from './generated/target-resolve-result.js';
export * as targetBuildMany from './generated/target-build-many.js';
export * as targetBuildManyResult from './generated/target-build-many-result.js';
export * as catalogSearch from './generated/catalog-search.js';
export * as catalogSearchResult from './generated/catalog-search-result.js';
export * as catalogEntry from './generated/catalog-entry.js';
export * as catalogEntryResult from './generated/catalog-entry-result.js';
export * as artifactList from './generated/artifact-list.js';
export * as artifactListResult from './generated/artifact-list-result.js';
export * as artifactClean from './generated/artifact-clean.js';
export * as artifactCleanResult from './generated/artifact-clean-result.js';
export * as platformCapabilities from './generated/platform-capabilities.js';
export * as platformTarget from './generated/platform-target.js';
export * as platformResolvedPath from './generated/platform-resolved-path.js';
export * as platformExportResult from './generated/platform-export-result.js';
// The installed LilyPond manuals.
export * as docsStatusResult from './generated/docs-status-result.js';
export * as docsSearch from './generated/docs-search.js';
export * as docsSearchResult from './generated/docs-search-result.js';
export * as docsSymbol from './generated/docs-symbol.js';
export * as docsSection from './generated/docs-section.js';
export * as docsSectionResult from './generated/docs-section-result.js';
export * as docsSelectRoot from './generated/docs-select-root.js';
export * as projectInstrumentationCatalogResult from './generated/project-instrumentation-catalog-result.js';
export * as projectGenerate from './generated/project-generate.js';
export * as projectGeneratePreviewResult from './generated/project-generate-preview-result.js';
export * as projectGenerateResult from './generated/project-generate-result.js';
export * as projectGenerateValidateResult from './generated/project-generate-validate-result.js';
export * as snippetList from './generated/snippet-list.js';
export * as snippetListResult from './generated/snippet-list-result.js';
export * as snippetRender from './generated/snippet-render.js';
export * as snippetRenderResult from './generated/snippet-render-result.js';
export * as snippetValidate from './generated/snippet-validate.js';
export * as snippetValidateResult from './generated/snippet-validate-result.js';
export * as snippetMutation from './generated/snippet-mutation.js';
export * as snippetMutationResult from './generated/snippet-mutation-result.js';
export * as themeListResult from './generated/theme-list-result.js';
export * as themeInstall from './generated/theme-install.js';
export * as themeInstallResult from './generated/theme-install-result.js';
export * as themeUninstall from './generated/theme-uninstall.js';
export * as themeUninstallResult from './generated/theme-uninstall-result.js';
export * as themeFile from './generated/theme-file.js';
export * as transformCatalog from './generated/transform-catalog.js';
export * as transformCatalogResult from './generated/transform-catalog-result.js';
export * as transformPlan from './generated/transform-plan.js';
export * as transformPlanResult from './generated/transform-plan-result.js';
export * as transformCheck from './generated/transform-check.js';
export * as transformCheckResult from './generated/transform-check-result.js';
export * as transformWrite from './generated/transform-write.js';
export * as transformWriteResult from './generated/transform-write-result.js';
export * as transformTransaction from './generated/transform-transaction.js';
export * as transformRollbackResult from './generated/transform-rollback-result.js';

export * as manifestReadResult from './generated/manifest-read-result.js';
export * as manifestWrite from './generated/manifest-write.js';
export * as manifestWriteResult from './generated/manifest-write-result.js';

// Proofreading playback.
export * as playbackOutputsResult from './generated/playback-outputs-result.js';
export * as playbackOpen from './generated/playback-open.js';
export * as playbackOpenResult from './generated/playback-open-result.js';
export * as playbackControl from './generated/playback-control.js';
export * as playbackSession from './generated/playback-session.js';
export * as playbackState from './generated/playback-state.js';
export * as playbackLocate from './generated/playback-locate.js';
export * as playbackLocateResult from './generated/playback-locate-result.js';
export * as playbackSourceEdited from './generated/playback-source-edited.js';
export * as playbackResume from './generated/playback-resume.js';
export * as playbackOutputRefused from './generated/playback-output-refused.js';
export * as playbackResumeResult from './generated/playback-resume-result.js';

export * from './envelope.js';
export * from './client.js';
