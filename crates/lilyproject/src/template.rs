// SPDX-License-Identifier: MIT OR Apache-2.0

//! Project templates: six embedded, proved-to-compile starting points.
//!
//! Each template is a directory under `crates/lilyproject/templates/`, embedded into the binary
//! with `include_str!` at compile time — there is no filesystem lookup at runtime, so a template
//! is available even when the crate is used as a library with nothing but a
//! [`lilycore::vfs::MemoryFileSystem`] behind it. Every file carries a `template.toml` sidecar
//! (read by a human, and cross-checked against the constants below by this module's own tests, so
//! the two cannot silently drift) describing its id, name, description and the placeholders it
//! accepts.
//!
//! **Instantiation is literal substitution of `{{name}}` placeholders — not a template language.**
//! If a template starts to need a conditional, the template is wrong (`docs/PROJECTS.md`).
//!
//! Every template is proved to compile with a real LilyPond, with no warnings, by a gated test in
//! this module (`cargo test`, with a LilyPond installation present).

use camino::Utf8PathBuf;
use lilycore::vfs::VfsPath;

use crate::error::{ProjectError, Result};

/// One template's identity, for listing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Template {
    /// Its id, as passed to `--template`.
    pub id: &'static str,
    /// Its display name.
    pub name: &'static str,
    /// A one-line description.
    pub description: &'static str,
}

/// The substitution variables a template accepts. Every field is optional; an unset one
/// substitutes as an empty string, which is exactly what an empty `\header` field should be.
#[derive(Debug, Clone, Default)]
pub struct TemplateVars {
    /// `{{title}}`.
    pub title: Option<String>,
    /// `{{composer}}`.
    pub composer: Option<String>,
    /// `{{instrument}}` — only the `solo` template uses this one.
    pub instrument: Option<String>,
}

impl TemplateVars {
    fn apply(&self, content: &str) -> String {
        content
            .replace("{{title}}", self.title.as_deref().unwrap_or(""))
            .replace("{{composer}}", self.composer.as_deref().unwrap_or(""))
            .replace("{{instrument}}", self.instrument.as_deref().unwrap_or(""))
    }
}

struct TemplateFiles {
    id: &'static str,
    /// `(relative path, content)` pairs. Relative paths use `/` regardless of platform; they are
    /// joined through [`VfsPath::join`], which is platform-independent.
    files: &'static [(&'static str, &'static str)],
}

const TEMPLATES: &[Template] = &[
    Template {
        id: "solo",
        name: "Solo instrument",
        description: "One staff, one instrument, a \\header and a \\layout",
    },
    Template {
        id: "piano",
        name: "Piano",
        description: "PianoStaff, two staves, pedal marks",
    },
    Template {
        id: "quartet",
        name: "String quartet",
        description: "Four staves in a StaffGroup, plus separate part entry points",
    },
    Template {
        id: "satb",
        name: "SATB choir",
        description: "Four vocal staves with \\lyricmode and a piano reduction",
    },
    Template {
        id: "leadsheet",
        name: "Lead sheet",
        description: "Melody, \\chordmode, lyrics",
    },
    Template {
        id: "orchestral",
        name: "Orchestral",
        description:
            "A conductor score and generated part entry points, demonstrating include.paths",
    },
];

const TEMPLATE_FILES: &[TemplateFiles] = &[
    TemplateFiles {
        id: "solo",
        files: &[("score.ly", include_str!("../templates/solo/score.ly"))],
    },
    TemplateFiles {
        id: "piano",
        files: &[("score.ly", include_str!("../templates/piano/score.ly"))],
    },
    TemplateFiles {
        id: "quartet",
        files: &[
            ("score.ly", include_str!("../templates/quartet/score.ly")),
            (
                "lib/music.ily",
                include_str!("../templates/quartet/lib/music.ily"),
            ),
            (
                "parts/violin-1.ly",
                include_str!("../templates/quartet/parts/violin-1.ly"),
            ),
            (
                "parts/violin-2.ly",
                include_str!("../templates/quartet/parts/violin-2.ly"),
            ),
            (
                "parts/viola.ly",
                include_str!("../templates/quartet/parts/viola.ly"),
            ),
            (
                "parts/cello.ly",
                include_str!("../templates/quartet/parts/cello.ly"),
            ),
        ],
    },
    TemplateFiles {
        id: "satb",
        files: &[("score.ly", include_str!("../templates/satb/score.ly"))],
    },
    TemplateFiles {
        id: "leadsheet",
        files: &[("score.ly", include_str!("../templates/leadsheet/score.ly"))],
    },
    TemplateFiles {
        id: "orchestral",
        files: &[
            ("score.ly", include_str!("../templates/orchestral/score.ly")),
            (
                "lilyforge.toml",
                include_str!("../templates/orchestral/lilyforge.toml"),
            ),
            (
                "lib/flute.ily",
                include_str!("../templates/orchestral/lib/flute.ily"),
            ),
            (
                "lib/violin.ily",
                include_str!("../templates/orchestral/lib/violin.ily"),
            ),
            (
                "parts/flute.ly",
                include_str!("../templates/orchestral/parts/flute.ly"),
            ),
            (
                "parts/violin.ly",
                include_str!("../templates/orchestral/parts/violin.ly"),
            ),
        ],
    },
];

/// The available templates, in a fixed, documented order.
#[must_use]
pub fn templates() -> &'static [Template] {
    TEMPLATES
}

/// Instantiate template `id` into `into`, substituting `vars`.
///
/// `into` must not already exist as a non-empty directory — this refuses to instantiate over a
/// user's existing files rather than merging into them.
///
/// # Errors
///
/// [`ProjectError::TemplateNotFound`] if `id` names no template; [`ProjectError::TargetNotEmpty`]
/// if `into` exists and is not empty; a [`lilycore::error::CoreError`] if a file cannot be
/// written.
pub fn instantiate(id: &str, into: &VfsPath, vars: &TemplateVars) -> Result<Vec<VfsPath>> {
    let spec = TEMPLATE_FILES
        .iter()
        .find(|spec| spec.id == id)
        .ok_or_else(|| ProjectError::TemplateNotFound { id: id.to_owned() })?;

    let target_dir = into.as_std_path();
    if target_dir.exists() {
        let mut entries = std::fs::read_dir(target_dir)
            .map_err(|_| ProjectError::TargetNotEmpty { path: into.clone() })?;
        if entries.next().is_some() {
            return Err(ProjectError::TargetNotEmpty { path: into.clone() });
        }
    }

    let mut written = Vec::new();
    for (relative, content) in spec.files {
        let path = into.join(Utf8PathBuf::from(*relative))?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent.as_std_path()).map_err(|source| {
                lilycore::error::CoreError::Io {
                    operation: lilycore::error::IoOperation::CreateDir,
                    path: parent.as_utf8_path().to_path_buf(),
                    source,
                }
            })?;
        }
        let substituted = vars.apply(content);
        std::fs::write(path.as_std_path(), substituted).map_err(|source| {
            lilycore::error::CoreError::Io {
                operation: lilycore::error::IoOperation::Write,
                path: path.as_utf8_path().to_path_buf(),
                source,
            }
        })?;
        written.push(path);
    }

    Ok(written)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn every_template_has_a_files_entry_and_vice_versa() {
        for template in TEMPLATES {
            assert!(
                TEMPLATE_FILES.iter().any(|spec| spec.id == template.id),
                "{} has no files",
                template.id
            );
        }
        for spec in TEMPLATE_FILES {
            assert!(
                TEMPLATES.iter().any(|template| template.id == spec.id),
                "{} has no listing",
                spec.id
            );
        }
    }

    #[test]
    fn every_template_toml_sidecar_agrees_with_the_rust_constant() {
        let sidecars: &[(&str, &str)] = &[
            ("solo", include_str!("../templates/solo/template.toml")),
            ("piano", include_str!("../templates/piano/template.toml")),
            (
                "quartet",
                include_str!("../templates/quartet/template.toml"),
            ),
            ("satb", include_str!("../templates/satb/template.toml")),
            (
                "leadsheet",
                include_str!("../templates/leadsheet/template.toml"),
            ),
            (
                "orchestral",
                include_str!("../templates/orchestral/template.toml"),
            ),
        ];
        for (id, raw) in sidecars {
            let parsed: toml_edit::DocumentMut = raw.parse().expect("valid toml");
            let template = TEMPLATES.iter().find(|t| t.id == *id).expect("listed");
            assert_eq!(parsed["id"].as_str(), Some(template.id));
            assert_eq!(parsed["name"].as_str(), Some(template.name));
            assert_eq!(parsed["description"].as_str(), Some(template.description));
        }
    }

    #[test]
    fn instantiate_refuses_a_non_empty_target() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("existing.txt"), b"x").expect("write");
        let path =
            VfsPath::new(camino::Utf8Path::from_path(dir.path()).expect("utf8")).expect("absolute");
        let error = instantiate("solo", &path, &TemplateVars::default()).unwrap_err();
        assert!(matches!(error, ProjectError::TargetNotEmpty { .. }));
    }

    #[test]
    fn instantiate_rejects_an_unknown_template() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path =
            VfsPath::new(camino::Utf8Path::from_path(dir.path()).expect("utf8")).expect("absolute");
        let error = instantiate("does-not-exist", &path, &TemplateVars::default()).unwrap_err();
        assert!(matches!(error, ProjectError::TemplateNotFound { .. }));
    }

    #[test]
    fn instantiate_substitutes_placeholders_and_writes_every_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path =
            VfsPath::new(camino::Utf8Path::from_path(dir.path()).expect("utf8")).expect("absolute");
        let vars = TemplateVars {
            title: Some("My Sonata".to_owned()),
            composer: Some("A. Composer".to_owned()),
            instrument: None,
        };
        let written = instantiate("quartet", &path, &vars).expect("instantiates");
        assert_eq!(written.len(), 6);
        let score = std::fs::read_to_string(dir.path().join("score.ly")).expect("read");
        assert!(score.contains("My Sonata"));
        assert!(!score.contains("{{title}}"));
    }

    /// Gated: every template, instantiated with real values, compiles with a real LilyPond and
    /// produces no warnings. Skipped with a clear message when no LilyPond is available.
    #[test]
    fn every_template_compiles_with_no_warnings() {
        let Some(toolchain) = lilyfixtures::require_lilypond() else {
            return;
        };

        for template in TEMPLATES {
            let dir = tempfile::tempdir().expect("tempdir");
            let path = VfsPath::new(camino::Utf8Path::from_path(dir.path()).expect("utf8"))
                .expect("absolute");
            let vars = TemplateVars {
                title: Some("Test Title".to_owned()),
                composer: Some("Test Composer".to_owned()),
                instrument: Some("Test Instrument".to_owned()),
            };
            let written = instantiate(template.id, &path, &vars).expect("instantiates");

            let entry = written
                .iter()
                .find(|p| {
                    p.as_str().ends_with("/score.ly") || p.as_str() == format!("{path}/score.ly")
                })
                .cloned()
                .unwrap_or_else(|| path.join("score.ly").expect("joins"));

            let include_dir = path.join("lib").ok();

            let mut command = std::process::Command::new(toolchain.binary().as_std_path());
            command
                .arg("-dcrop")
                .arg("--loglevel=WARNING")
                .current_dir(entry.parent().expect("has a parent").as_std_path());
            if let Some(include_dir) = &include_dir {
                if include_dir.as_std_path().exists() {
                    command.arg("-I").arg(include_dir.as_std_path());
                }
            }
            command.arg(entry.file_name().expect("has a name"));

            let output =
                lilyfixtures::run_lilypond(&mut command).expect("lilypond runs to its end");
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                output.status.success(),
                "template `{}` failed to compile:\n{stderr}",
                template.id
            );
            assert!(
                stderr.trim().is_empty(),
                "template `{}` produced warnings:\n{stderr}",
                template.id
            );

            for extra_entry in written
                .iter()
                .filter(|p| p.extension() == Some("ly") && !p.as_str().ends_with("/score.ly"))
            {
                let mut command = std::process::Command::new(toolchain.binary().as_std_path());
                command
                    .arg("-dcrop")
                    .arg("--loglevel=WARNING")
                    .current_dir(extra_entry.parent().expect("has a parent").as_std_path());
                if let Some(lib_dir) = path.join("lib").ok().filter(|p| p.as_std_path().exists()) {
                    command.arg("-I").arg(lib_dir.as_std_path());
                }
                command.arg(extra_entry.file_name().expect("has a name"));
                let output =
                    lilyfixtures::run_lilypond(&mut command).expect("lilypond runs to its end");
                let stderr = String::from_utf8_lossy(&output.stderr);
                assert!(
                    output.status.success(),
                    "part `{extra_entry}` failed to compile:\n{stderr}"
                );
                assert!(
                    stderr.trim().is_empty(),
                    "part `{extra_entry}` produced warnings:\n{stderr}"
                );
            }
        }
    }
}
