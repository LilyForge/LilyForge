// SPDX-License-Identifier: GPL-3.0-or-later

import { defineConfig } from 'i18next-cli';

// String extraction from the first component written, not retrofitted.
// `it` is populated for real as of the debugger — "every user-facing string extracted since
// the shell has a real translation in both [`it`/`en`]" — checked with `npm run i18n:status`
// (`i18next-cli status`, exit non-zero on any missing key against the primary `en` locale).
export default defineConfig({
  locales: ['en', 'it'],
  extract: {
    input: ['src/**/*.{ts,tsx}'],
    ignore: ['src/**/*.test.{ts,tsx}', 'src/test/**'],
    output: 'src/i18n/locales/{{language}}/{{namespace}}.json',
    defaultNS: 'translation',
    // `ErrorBoundary.tsx` builds its key as `` `bridgeError.code.${error.code}` `` — a bounded set
    // (every `BridgeErrorCode` the wire protocol defines), but not a call the static extractor
    // can resolve. Without this, `extract` treats the six `bridgeError.code.*` entries as unused
    // and deletes them on every run; `preservePatterns` is `i18next-cli`'s own documented escape
    // hatch for exactly this "key is real but assembled at runtime" shape.
    // `decorations.tsx` builds its key as `` `explorer.vcsStatus.${vcsStatus}` `` — a bounded set
    // (every non-`clean`/`ignored` `VcsFileStatusDto` variant), the same "real key, assembled at
    // runtime" shape as `bridgeError.code.*` above.
    // `OverrideDialog.tsx` builds its error key via `setErrorKey('overrideGenerator.proposeFailed'
    // | 'overrideGenerator.applyFailed')` then renders it later as `t(errorKey)` — the identical
    // "real key, assembled/stored at runtime" shape, discovered and fixed here:
    // without this entry, a fresh `extract` treated both keys as unused and deleted them on every
    // run, silently breaking `i18n:extract:check` in CI for a gap this config predates.
    // Its Verify step stores `'overrideGenerator.verifyFailed'` the same way via
    // `setVerifyErrorKey(...)` and renders `t(verifyErrorKey)`, so it needs the same entry.
    // `DocsPanel.tsx` builds its key as `` `docs.matched.${hit.matched}` `` — a bounded set (every
    // `DocsMatchDto` variant the bridge defines), the same "real key, assembled at runtime" shape
    // as the two above — and `` `docs.catalogKind.${target.kind}` `` from the catalogue's four
    // kinds, which the panel checks against that closed set before rendering.
    // The snippet surfaces build their scope/mode/group/follow-up labels from the corresponding
    // generated DTO enum values. They are bounded wire vocabularies, not free-form translation
    // keys, but the extractor cannot follow every array spread and template expression.
    preservePatterns: [
      // `ToolchainManagerDialog.tsx` labels each step of the "Why this LilyPond?" chain from the
      // DTO's closed `StepOutcomeDto` vocabulary.
      'toolchain.outcome.*',
      'docs.matched.*',
      'docs.catalogKind.*',
      'bridgeError.code.*',
      'explorer.vcsStatus.*',
      'overrideGenerator.proposeFailed',
      'overrideGenerator.applyFailed',
      'overrideGenerator.verifyFailed',
      'snippets.scopes.*',
      'snippets.modes.*',
      'snippets.groups.*',
      'snippets.followUp.*',
      // The provenance view labels each contribution's origin from the DTO's closed vocabulary
      // through a lookup table the extractor does not follow.
      'propertyViewer.origin.*',
      // The debugger panels label wire vocabularies (severity, contact, collision kind, spacing
      // mode, column kind, classification, remedy risk) through lookup tables.
      'debugger.collisions.severity.*',
      'debugger.collisions.contact.*',
      'debugger.collisions.kind.*',
      'debugger.spacing.modes.*',
      'debugger.spacing.columnKinds.*',
      'debugger.spacing.classes.*',
      'debugger.explanation.risk.*',
      // `commands/commandLabel.ts` builds each command's title key from its id;
      // `commandLabel.test.tsx` holds the two sets equal.
      'commandTitles.*',
      // The transformation dialog labels operations, parameters, choices, hints, problems,
      // refusals, verification states and apply refusals from the `transform` catalogue and DTO
      // vocabularies — bounded sets the extractor cannot follow through a template key.
      'transform.operations.*',
      'transform.targets.*',
      'transform.parameters.*',
      'transform.choices.*',
      'transform.hints.*',
      'transform.problem.*',
      'transform.refusals.*',
      'transform.verification.*',
      'transform.applyRefused.*',
      'transform.database.*',
      // The custom-instrumentation wizard labels families, group kinds, staff types, pitch entry,
      // layouts, targets, roles, problem severities and build states from the generation DTOs'
      // own closed vocabularies.
      'advancedWizard.family.*',
      'advancedWizard.groupKind.*',
      'advancedWizard.staffTypes.*',
      'advancedWizard.pitchEntries.*',
      'advancedWizard.layouts.*',
      'advancedWizard.target.*',
      'advancedWizard.role.*',
      'advancedWizard.severity.*',
      'advancedWizard.buildStatus.*',
      // `folderNameProblem` returns this key for the review step to translate.
      'advancedWizard.folderNameInvalid',
    ],
    // The design system's primitives and the shell's layout mechanics branch on presentation
    // state that never came from a bridge DTO (which tab is focused, which panel is open); the
    // lint command's accepted-attribute/tag defaults already cover the common `alt`/`title`/
    // `aria-label`/`placeholder` cases without narrowing them further here.
  },
});
