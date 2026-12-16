// SPDX-License-Identifier: MIT OR Apache-2.0

//! Resolving the LilyPond version a project needs, and `convert-ly` integration.
//!
//! # Why `resolve_version` also takes a `&ProjectIndex`
//!
//! `resolve_version` takes the [`ProjectIndex`] as well as the unit and the registry. A
//! [`CompilationUnit`] carries only [`lilyproject::model::ProjectFileId`]s (by design — see
//! `crate::request`'s own module documentation for the identical tension); the `\version`
//! statements it needs to read live on each [`lilyproject::model::ProjectFile::scan`], reachable
//! only through the [`ProjectIndex`] that owns the ids. This mirrors `crate::request::BuildRequest`
//! carrying `paths` alongside a bare `CompilationUnit` for the same reason.

use lilycore::vfs::VfsPath;
use lilyproject::include::CompilationUnit;
use lilyproject::index::ProjectIndex;
use lilytool::{LilyPondVersion, Toolchain, ToolchainRegistry, VersionRequirement};

use crate::error::{BuildError, Result};

/// The result of resolving the LilyPond version a compilation unit needs.
#[derive(Debug, Clone)]
pub enum VersionResolution {
    /// A toolchain satisfying `required` is available.
    Satisfied {
        /// The toolchain that will be used. Boxed: `Toolchain` carries a full `Capabilities`
        /// listing, and `clippy::large_enum_variant` is right that the much smaller
        /// `Unsatisfiable` variant should not pay for it in every `VersionResolution` value.
        toolchain: Box<Toolchain>,
        /// The version the unit requires: the highest `\version` across every file in it.
        required: LilyPondVersion,
    },
    /// No installed toolchain satisfies `required`.
    Unsatisfiable {
        /// The version the unit requires.
        required: LilyPondVersion,
        /// Every version that *is* available, so the caller can offer `convert-ly` or say
        /// precisely what to install.
        available: Vec<LilyPondVersion>,
    },
}

/// Resolve the LilyPond version `unit` needs: the **highest** `\version` declared across every file
/// in it (a project mixing versions across includes is unusual, and the higher one is the safer
/// assumption), resolved against `registry` with [`VersionRequirement::AtLeast`]. A file with no
/// `\version` statement at all contributes nothing; a unit where *no* file declares one resolves as
/// if `0.0.0` were required, which [`ToolchainRegistry::select`] satisfies with any installed
/// toolchain — the same "no requirement means no toolchain is too old" reading `docs/PROJECTS.md`
/// already gives manifest-less projects.
#[must_use]
pub fn resolve_version(
    unit: &CompilationUnit,
    index: &ProjectIndex,
    registry: &ToolchainRegistry,
) -> VersionResolution {
    let required = unit
        .files
        .iter()
        .filter_map(|&id| index.by_id(id))
        .filter_map(|file| file.scan.as_ref())
        .filter_map(|scan| scan.version.as_ref())
        .map(|(version, _span)| *version)
        .max()
        .unwrap_or_else(|| LilyPondVersion::new(0, 0, 0));

    match registry.select(&VersionRequirement::AtLeast(required)) {
        Some(toolchain) => VersionResolution::Satisfied {
            toolchain: Box::new(toolchain.clone()),
            required,
        },
        None => VersionResolution::Unsatisfiable {
            required,
            available: registry.all().iter().map(Toolchain::version).collect(),
        },
    }
}

/// A proposed upgrade of one file, computed but never applied.
#[derive(Debug, Clone)]
pub struct ConversionProposal {
    /// The version `file` currently declares (`0.0.0` if it declares none).
    pub from: LilyPondVersion,
    /// The version `convert-ly` would upgrade it to.
    pub to: LilyPondVersion,
    /// A line-oriented diff between the current content and what `convert-ly` would produce.
    pub diff: String,
}

/// What [`apply_conversion`] did.
#[derive(Debug, Clone)]
pub struct ConversionOutcome {
    /// Where the pre-conversion content was preserved: `convert-ly -e`'s own `.ly~` backup.
    pub backup: VfsPath,
    /// Whether any conversion rule actually applied — `false` means the file was already at (or
    /// above) `convert-ly`'s target version and is otherwise untouched; `convert-ly`'s exit code
    /// alone cannot distinguish the two cases.
    pub changed: bool,
}

/// The interpreter to run `script` under, if one sits in its own directory.
///
/// Deliberately only *beside* the script: the point is to use the interpreter LilyPond shipped its
/// own tools for, not whatever `python3` happens to be first on the user's `PATH` and may be a
/// different major version.
fn interpreter_beside(script: &VfsPath) -> Option<std::path::PathBuf> {
    let directory = script.parent()?;
    for name in [
        format!("python3{}", std::env::consts::EXE_SUFFIX),
        format!("python{}", std::env::consts::EXE_SUFFIX),
    ] {
        let Ok(candidate) = directory.join(name) else {
            continue;
        };
        if candidate.as_std_path().is_file() {
            return Some(candidate.as_std_path().to_owned());
        }
    }
    None
}

/// The command that runs `convert_ly`, through an interpreter when it needs one.
///
/// LilyPond's macOS and Linux packages ship `convert-ly` as an executable script with a shebang,
/// which the operating system runs directly. Its Windows package ships `bin/convert-ly.py` and no
/// `.exe` wrapper at all — checked against `lilypond-2.26.0-mingw-x86_64.zip`, whose `bin/`
/// contains `lilypond.exe` but only `.py` for every companion — and Windows cannot execute a `.py`
/// at all: spawning one fails with `ERROR_BAD_EXE_FORMAT`, os error 193, "not a valid Win32
/// application". That same package bundles `bin/python.exe` next to the scripts, which is the
/// interpreter they are meant to run under.
///
/// Keyed on the extension rather than on the platform, because that is the thing that actually
/// determines whether a path is spawnable: a `.py` companion needs an interpreter wherever it is
/// found, and the extensionless Unix spelling never takes this branch.
fn convert_ly_command(convert_ly: &VfsPath) -> std::process::Command {
    if std::path::Path::new(convert_ly.as_str())
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("py"))
    {
        if let Some(interpreter) = interpreter_beside(convert_ly) {
            let mut command = std::process::Command::new(interpreter);
            command.arg(convert_ly.as_std_path());
            return command;
        }
    }
    std::process::Command::new(convert_ly.as_std_path())
}

/// Run `convert-ly` **without** `-e` and diff its output against `file`'s current content.
///
/// Never writes anything: `convert-ly` with no flag prints the converted file to stdout and leaves
/// the input untouched. `to` is the target version to report in the proposal — the caller's own
/// toolchain, since that is what `convert_ly` (found beside it, via
/// [`lilytool::identify::Companions::convert_ly`]) actually converts to.
///
/// **Blocks**: spawns and waits for `convert-ly` synchronously (contract AC-5) — a fast,
/// non-interactive process, unlike a LilyPond build, so this crate does not route it through
/// [`crate::process::Builder`].
///
/// # Errors
///
/// [`BuildError::Spawn`] if `convert_ly` cannot be executed at all. [`BuildError::ConvertLyFailed`]
/// if it runs and exits non-zero — "the user's input is unrecognisable", in the exit-code policy of
/// the CLI's `convert` command, not a LilyForge defect.
pub fn suggest_conversion(
    file: &VfsPath,
    convert_ly: &VfsPath,
    to: LilyPondVersion,
) -> Result<Option<ConversionProposal>> {
    let original = std::fs::read_to_string(file.as_std_path()).map_err(BuildError::Io)?;
    let from = detect_version(&original).unwrap_or_else(|| LilyPondVersion::new(0, 0, 0));

    let output = convert_ly_command(convert_ly)
        .arg(file.as_std_path())
        .output()
        .map_err(|source| BuildError::Spawn {
            binary: convert_ly.clone(),
            source,
        })?;
    if !output.status.success() {
        return Err(BuildError::ConvertLyFailed {
            binary: convert_ly.clone(),
            exit_code: output.status.code(),
        });
    }

    let converted = String::from_utf8_lossy(&output.stdout).into_owned();
    if converted == original {
        return Ok(None);
    }

    Ok(Some(ConversionProposal {
        from,
        to,
        diff: unified_diff(&original, &converted),
    }))
}

/// Run `convert-ly -e` on `file`, upgrading it in place and confirming the `.ly~` backup was
/// written before reporting success.
///
/// **Never applied automatically anywhere else in this crate** — this is the one, explicit,
/// separately-called path that writes to a user's source file. **Blocks**, for the same reason as
/// [`suggest_conversion`].
///
/// # Errors
///
/// [`BuildError::Spawn`], [`BuildError::ConvertLyFailed`] as [`suggest_conversion`], plus
/// [`BuildError::ConvertLyFailed`] if the process reported success but no `.ly~` backup exists —
/// which would otherwise silently mean "your original content is not actually preserved anywhere".
pub fn apply_conversion(file: &VfsPath, convert_ly: &VfsPath) -> Result<ConversionOutcome> {
    let before = std::fs::read_to_string(file.as_std_path()).map_err(BuildError::Io)?;
    let backup = VfsPath::new(format!("{}~", file.as_str())).map_err(BuildError::Core)?;

    let output = convert_ly_command(convert_ly)
        .arg("-e")
        .arg(file.as_std_path())
        .output()
        .map_err(|source| BuildError::Spawn {
            binary: convert_ly.clone(),
            source,
        })?;
    if !output.status.success() {
        return Err(BuildError::ConvertLyFailed {
            binary: convert_ly.clone(),
            exit_code: output.status.code(),
        });
    }
    if !backup.as_std_path().is_file() {
        return Err(BuildError::ConvertLyFailed {
            binary: convert_ly.clone(),
            exit_code: output.status.code(),
        });
    }

    let after = std::fs::read_to_string(file.as_std_path()).map_err(BuildError::Io)?;
    Ok(ConversionOutcome {
        backup,
        changed: after != before,
    })
}

/// Read the first `\version "X.Y.Z"` statement in `text`, LilyPond's own top-of-file convention.
/// Deliberately simple — a full scan (comments, string-escaping edge cases) is
/// `lilyproject::include::IncludeScanner`'s job, not warranted here for a value used only to label
/// a diff for a human to read.
fn detect_version(text: &str) -> Option<LilyPondVersion> {
    for line in text.lines() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("\\version") {
            let quoted = rest.trim_start();
            let inner = quoted.strip_prefix('"')?;
            let (version_str, _) = inner.split_once('"')?;
            return version_str.parse().ok();
        }
    }
    None
}

/// A minimal line-oriented unified diff, via a textbook LCS backtrack.
///
/// Not a general-purpose diff library: `convert-ly`'s changes are small, targeted rewrites of a
/// score whose size is bounded by what a musician edits by hand, so the `O(n·m)` LCS table this
/// builds is not a performance concern here the way it would be for arbitrary text. Adding a diff
/// crate for this one, display-only string was judged not worth `docs/DEPENDENCIES.md`'s
/// justification bar.
fn unified_diff(before: &str, after: &str) -> String {
    let old_lines: Vec<&str> = before.lines().collect();
    let new_lines: Vec<&str> = after.lines().collect();
    let (old_len, new_len) = (old_lines.len(), new_lines.len());

    let mut lcs = vec![vec![0u32; new_len + 1]; old_len + 1];
    for i in (0..old_len).rev() {
        for j in (0..new_len).rev() {
            lcs[i][j] = if old_lines[i] == new_lines[j] {
                lcs[i + 1][j + 1] + 1
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }

    let mut rendered = String::new();
    let (mut i, mut j) = (0usize, 0usize);
    while i < old_len && j < new_len {
        if old_lines[i] == new_lines[j] {
            rendered.push_str("  ");
            rendered.push_str(old_lines[i]);
            rendered.push('\n');
            i += 1;
            j += 1;
        } else if lcs[i + 1][j] >= lcs[i][j + 1] {
            rendered.push_str("- ");
            rendered.push_str(old_lines[i]);
            rendered.push('\n');
            i += 1;
        } else {
            rendered.push_str("+ ");
            rendered.push_str(new_lines[j]);
            rendered.push('\n');
            j += 1;
        }
    }
    for line in &old_lines[i..] {
        rendered.push_str("- ");
        rendered.push_str(line);
        rendered.push('\n');
    }
    for line in &new_lines[j..] {
        rendered.push_str("+ ");
        rendered.push_str(line);
        rendered.push('\n');
    }
    rendered
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilycore::cancel::CancellationToken;
    use lilycore::vfs::Vfs;
    use lilyproject::model::OpenOptions;

    use super::*;

    // Both helpers below are used only by the `cfg(unix)` tests, so on Windows they would be dead
    // code — and `-D warnings` makes dead code a CI failure rather than a warning nobody reads.
    #[cfg(unix)]
    fn write(dir: &std::path::Path, name: &str, content: &str) -> std::path::PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, content).unwrap();
        path
    }

    /// A fake `convert-ly`: a shell script (or `.bat` on Windows) that upgrades `\version "2.20.0"`
    /// to `\version "2.26.0"`, mirroring `convert-ly`'s measured behaviour — no flag prints to
    /// stdout, `-e` edits in place and leaves a `.ly~` backup — without needing a real
    /// installation.
    #[cfg(unix)]
    fn fake_convert_ly(dir: &std::path::Path) -> VfsPath {
        use std::os::unix::fs::PermissionsExt;

        let path = dir.join("convert-ly");
        let script = r#"#!/bin/sh
if [ "$1" = "-e" ]; then
  file="$2"
  cp "$file" "$file~"
  sed 's/2\.20\.0/2.26.0/' "$file~" > "$file"
else
  sed 's/2\.20\.0/2.26.0/' "$1"
fi
"#;
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        VfsPath::new(camino::Utf8Path::from_path(&path).unwrap()).unwrap()
    }

    // There is deliberately no non-Unix counterpart. The logic under test (diffing, backup
    // confirmation) is exercised by the Unix path in CI's Linux and macOS legs, and the code under
    // test has no `cfg(unix)` branches of its own. A stub that no test calls is not coverage; it
    // was one of the two Windows dead-code errors this comment replaces.

    /// A `.py` companion with an interpreter beside it is run *through* that interpreter.
    ///
    /// LilyPond's Windows package ships `convert-ly.py` and no executable wrapper, and Windows
    /// cannot spawn a `.py` at all — os error 193. `convert_ly_command` routes it through the
    /// `python.exe` that package bundles in the same directory. Exercised here on Unix with a
    /// stand-in interpreter, because what could be wrong is this crate's logic — spotting the
    /// extension, finding the neighbour, passing the script as the first argument — and not the
    /// operating system's refusal, which needs no test.
    #[test]
    #[cfg(unix)]
    fn a_python_companion_is_run_through_the_interpreter_beside_it() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();

        // Not executable, and not valid Python: it is never run, only passed along as an argument.
        let script = write(
            dir.path(),
            "convert-ly.py",
            "# a stand-in for the real thing\n",
        );
        let script = VfsPath::new(camino::Utf8Path::from_path(&script).unwrap()).unwrap();

        // The stand-in interpreter, which proves the argument order: `$1` is the script it was
        // asked to run, `$2` is the file `suggest_conversion` passed after it.
        let interpreter = dir.path().join("python3");
        std::fs::write(
            &interpreter,
            "#!/bin/sh\ncase \"$1\" in *convert-ly.py) ;; *) exit 3 ;; esac\nsed 's/2\\.20\\.0/2.26.0/' \"$2\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&interpreter, std::fs::Permissions::from_mode(0o755)).unwrap();

        let score = write(dir.path(), "score.ly", "\\version \"2.20.0\"\n{ c4 }\n");
        let score = VfsPath::new(camino::Utf8Path::from_path(&score).unwrap()).unwrap();

        let proposal = suggest_conversion(&score, &script, LilyPondVersion::new(2, 26, 0))
            .expect("the interpreter beside the script runs it")
            .expect("an outdated file proposes a conversion");
        assert_eq!(proposal.from, LilyPondVersion::new(2, 20, 0));
        assert!(proposal.diff.contains("2.26.0"), "{}", proposal.diff);
    }

    #[test]
    #[cfg(unix)]
    fn an_outdated_fixture_produces_a_non_empty_diff() {
        let dir = tempfile::tempdir().unwrap();
        let convert_ly = fake_convert_ly(dir.path());
        let score = write(dir.path(), "score.ly", "\\version \"2.20.0\"\n{ c4 }\n");
        let score = VfsPath::new(camino::Utf8Path::from_path(&score).unwrap()).unwrap();

        let proposal = suggest_conversion(&score, &convert_ly, LilyPondVersion::new(2, 26, 0))
            .unwrap()
            .expect("an outdated file proposes a conversion");
        assert_eq!(proposal.from, LilyPondVersion::new(2, 20, 0));
        assert_eq!(proposal.to, LilyPondVersion::new(2, 26, 0));
        assert!(proposal.diff.contains("2.26.0"));

        // The input itself is untouched.
        let unchanged = std::fs::read_to_string(score.as_std_path()).unwrap();
        assert!(unchanged.contains("2.20.0"));
    }

    #[test]
    #[cfg(unix)]
    fn an_up_to_date_fixture_proposes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let convert_ly = fake_convert_ly(dir.path());
        let score = write(dir.path(), "score.ly", "\\version \"2.26.0\"\n{ c4 }\n");
        let score = VfsPath::new(camino::Utf8Path::from_path(&score).unwrap()).unwrap();

        let proposal =
            suggest_conversion(&score, &convert_ly, LilyPondVersion::new(2, 26, 0)).unwrap();
        assert!(proposal.is_none());
    }

    #[test]
    #[cfg(unix)]
    fn applying_a_conversion_writes_a_working_backup() {
        let dir = tempfile::tempdir().unwrap();
        let convert_ly = fake_convert_ly(dir.path());
        let score = write(dir.path(), "score.ly", "\\version \"2.20.0\"\n{ c4 }\n");
        let score = VfsPath::new(camino::Utf8Path::from_path(&score).unwrap()).unwrap();

        let outcome = apply_conversion(&score, &convert_ly).unwrap();
        assert!(outcome.changed);
        assert!(outcome.backup.as_std_path().is_file());
        let backup_content = std::fs::read_to_string(outcome.backup.as_std_path()).unwrap();
        assert!(backup_content.contains("2.20.0"));
        let new_content = std::fs::read_to_string(score.as_std_path()).unwrap();
        assert!(new_content.contains("2.26.0"));
    }

    #[test]
    fn a_unit_with_mixed_versions_takes_the_highest() {
        let (mut vfs, fs) = Vfs::in_memory();
        let root = VfsPath::new("/proj").unwrap();
        fs.insert_str(
            root.join("main.ly").unwrap(),
            "\\version \"2.22.0\"\n\\include \"part.ily\"\n",
        );
        fs.insert_str(
            root.join("part.ily").unwrap(),
            "\\version \"2.24.0\"\n{ c4 }\n",
        );

        let (project, _diagnostics) = lilyproject::model::Project::open(
            &root,
            &mut vfs,
            &OpenOptions {
                scan_content: true,
                ..OpenOptions::default()
            },
            &CancellationToken::new(),
        )
        .unwrap();

        let entry = project
            .index()
            .files()
            .find(|file| file.path.as_str().ends_with("main.ly"))
            .unwrap()
            .id;
        let unit = project.compilation_unit(entry).unwrap();

        let registry_temp = tempfile::tempdir().unwrap();
        let registry_dir =
            VfsPath::new(camino::Utf8Path::from_path(registry_temp.path()).unwrap()).unwrap();
        let registry = ToolchainRegistry::new(registry_dir);
        let resolution = resolve_version(&unit, project.index(), &registry);
        let required = match resolution {
            VersionResolution::Unsatisfiable { required, .. }
            | VersionResolution::Satisfied { required, .. } => required,
        };
        assert_eq!(required, LilyPondVersion::new(2, 24, 0));
    }
}
