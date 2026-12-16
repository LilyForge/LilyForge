// SPDX-License-Identifier: MIT OR Apache-2.0

//! Advanced project creation from an instrumentation specification (`docs/PROJECT-GENERATION.md`).
//!
//! The six embedded templates ([`crate::template`]) stay literal `{{name}}` substitution. This
//! module is the other way to start a project: a typed, versioned description of an ensemble —
//! [`EnsembleSpec`] — from which a readable multi-file project is **generated**:
//!
//! ```text
//! EnsembleSpec ──validate::resolve──> Resolved ──generate──> GeneratedProject ──create_project──> disk
//!   (TOML/JSON)      problems with                             files + targets,       staging, then
//!                    stable codes                              nothing written        one rename
//! ```
//!
//! Everything before [`create_project`] is pure, so the wizard can regenerate on every keystroke
//! and show the exact source a person will get, and the CLI's `--dry-run` shows the same thing.
//!
//! The model is LilyPond-shaped on purpose: an instrument is a transposition, a clef, a staff
//! kind and a MIDI name, not an orchestration ontology, and the specification is a small TOML
//! file rather than a score format. `docs/PROJECT-GENERATION.md` is the reference, and
//! `docs/instrumentation-spec.schema.json` its schema.
//!
//! ```
//! use lilyproject::instrumentation::{catalog_instrument, generate, EnsembleSpec, GenerateOptions};
//!
//! let mut spec = EnsembleSpec::default();
//! spec.project.title = "Sonata".to_owned();
//! spec.instruments.push(catalog_instrument("clarinet-bb").expect("in the catalogue"));
//! spec.instruments.push(catalog_instrument("piano").expect("in the catalogue"));
//!
//! let project = generate(&spec, &GenerateOptions::default()).expect("a valid specification");
//! let paths: Vec<&str> = project.files.iter().map(|file| file.path.as_str()).collect();
//! assert!(paths.contains(&"score.ly"));
//! assert!(paths.contains(&"parts/clarinet-bb.ly"));
//! assert!(paths.contains(&"music/clarinet-bb.ily"));
//! ```

mod catalog;
mod create;
mod generate;
pub mod names;
mod spec;
mod validate;

pub use catalog::{
    catalog, catalog_instrument, preset, presets, CatalogInstrument, Family, Preset, CLEFS,
    MIDI_INSTRUMENTS, PAPER_SIZES, TUNINGS,
};
pub use create::{check_destination, create_project, CreateError};
pub use generate::{
    generate, variables_of, GenerateOptions, GeneratedFile, GeneratedFileKind, GeneratedProject,
    GeneratedTarget, HOUSE_STYLE_PATH,
};
pub use spec::{
    Combine, EnsembleSpec, FileLayout, GroupKind, GroupSpec, HouseStyle, InstrumentSpec, KeyMode,
    MusicSettings, Orientation, Paper, PartsTarget, PitchEntry, ProjectInfo, Role, ScorePitch,
    ScoreTarget, SpecReadError, StaffSpec, TargetsSpec, ENSEMBLE_SPEC_VERSION,
    OLDEST_SUPPORTED_LILYPOND, SPEC_FILE_NAME,
};
pub use validate::{
    parse_pitch, resolve, validate, Player, Resolved, ResolvedInstrument, ScoreNode, Severity,
    SpecProblem, MAX_COUNT, MAX_GROUP_DEPTH, MAX_INSTRUMENTS, MAX_TEXT_LEN, MIDI_MELODIC_CHANNELS,
};

#[cfg(test)]
mod tests;
