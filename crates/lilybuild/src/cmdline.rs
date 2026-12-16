// SPDX-License-Identifier: MIT OR Apache-2.0

//! Turning a validated [`BuildRequest`] into an argument vector, never a shell command line.
//!
//! # Why validation happens here and nowhere else
//!
//! The reason is blunt: LilyPond accepts an unsupported `-d` option, prints a warning, and exits
//! `0` anyway. Nothing downstream — not the exit code, not the diagnostics — will tell a caller
//! that its command line was quietly ignored. [`CommandLine::build`] is therefore the one gate: it
//! checks every option against the toolchain that will actually run, and refuses to construct a
//! value at all if anything is wrong. There is no way to obtain a [`CommandLine`] that has not
//! passed through it.

use std::ffi::OsStr;
use std::path::PathBuf;

use lilycore::obs::redact_path;
use lilycore::vfs::VfsPath;
use lilytool::{Capabilities, LilyPondVersion};

use crate::backend::KeepSvg;
use crate::error::ValidationError;
use crate::request::{BuildRequest, DOptionValue};

/// The prefix stripped from the child's inherited environment before anything LilyForge sets is
/// added. See [`CommandLine::environment`].
pub const STRIPPED_ENV_PREFIX: &str = "LILYFORGE_";

/// The locales tried, in order, when the platform's own default is not `C.UTF-8` itself.
///
/// `docs/TOOLCHAIN.md` §8.1 and `docs/POSITION-ENCODING.md` establish why one of these must be
/// used: plain `C` cannot open a file whose name contains a non-ASCII character, and anything but
/// an English locale defeats the diagnostic parser. `C.UTF-8` is tried first because it keeps both
/// properties and adds nothing else; the fallbacks are real locales likely to exist on a system
/// that lacks it.
pub const LOCALE_CANDIDATES: &[&str] = &["C.UTF-8", "C.utf8", "en_US.UTF-8", "en_US.utf8"];

/// Choose a locale for the child process, and say whether it was confirmed available.
///
/// **Blocks** briefly on `locale -a` (Unix only; a few milliseconds). On any platform where that
/// listing cannot be obtained — including every non-Unix target — the first candidate is used
/// unconfirmed: several platforms (this workspace's own macOS development machine among them)
/// special-case `C.UTF-8` without listing it, so an unconfirmed choice is not itself a problem, and
/// the caller records `confirmed` in the build's `Invocation` precisely so that a support report
/// can tell the two cases apart.
#[must_use]
pub fn resolve_locale() -> (String, bool) {
    let default = LOCALE_CANDIDATES[0].to_owned();

    #[cfg(unix)]
    {
        if let Ok(output) = std::process::Command::new("locale").arg("-a").output() {
            if output.status.success() {
                let listing = String::from_utf8_lossy(&output.stdout);
                let available: std::collections::BTreeSet<&str> =
                    listing.lines().map(str::trim).collect();
                for candidate in LOCALE_CANDIDATES {
                    if available.contains(candidate) {
                        return ((*candidate).to_owned(), true);
                    }
                }
                tracing::debug!(
                    "none of the preferred UTF-8 locales are listed by `locale -a`; using {default} \
                     unconfirmed"
                );
            }
        }
    }

    (default, false)
}

/// The result of building an argument vector: never executed itself, only inspected, displayed,
/// and handed to [`crate::process::Builder`].
#[derive(Debug, Clone)]
pub struct CommandLine {
    argv: Vec<String>,
    env: Vec<(String, String)>,
    working_dir: VfsPath,
    locale: String,
    locale_confirmed: bool,
    entry_display: String,
    fingerprint: u64,
    keep_svg: Option<KeepSvg>,
}

impl CommandLine {
    /// Build and validate a command line for `req` against `caps`.
    ///
    /// # Errors
    ///
    /// Every [`ValidationError`] found, all at once: an unsupported `-d` option or backend, a
    /// backend/format disagreement, or an output directory that is a filesystem root. The build
    /// does not run when this returns `Err`.
    pub fn build(req: &BuildRequest, caps: &Capabilities) -> Result<Self, Vec<ValidationError>> {
        let mut errors = Vec::new();

        if let Some(backend) = req.profile.backend() {
            if !caps.supports_backend(backend) {
                errors.push(ValidationError::UnsupportedBackend {
                    backend: backend.clone(),
                    available: caps.backends().to_vec(),
                });
            }
            let compatible = crate::request::compatible_formats_for_backend(backend);
            if req
                .profile
                .formats()
                .iter()
                .any(|format| !compatible.contains(format))
            {
                errors.push(ValidationError::BackendFormatMismatch {
                    backend: backend.clone(),
                    formats: req.profile.formats().to_vec(),
                });
            }
        }

        for name in req.profile.options.keys() {
            if !caps.supports_option(name) {
                errors.push(ValidationError::UnsupportedOption {
                    name: name.clone(),
                    version: req.toolchain.version(),
                    replacement: suggest_replacement(name, caps),
                });
            }
        }

        // Every `VfsPath` in `include_paths` is absolute by construction (`VfsPath::new` refuses a
        // relative one), which is what makes `ValidationError::RelativeIncludePath` unreachable
        // through this API rather than merely unlikely — the type system is the enforcement, per
        // the "make it impossible to build a `CommandLine` with a relative one".

        if req.output_dir.is_root() {
            errors.push(ValidationError::OutputOutsideProject {
                path: req.output_dir.clone(),
            });
        }

        let entry_path = req.entry_path();
        if entry_path.is_none() {
            errors.push(ValidationError::EntryPathUnresolved);
        }

        if !errors.is_empty() {
            return Err(errors);
        }
        // `errors` is empty, so the check above proves this is `Some`.
        let entry_path = entry_path.unwrap_or(&req.working_dir);

        let (locale, locale_confirmed) = resolve_locale();
        let keep_svg = KeepSvg::plan(req);
        let argv = build_argv(req, entry_path, keep_svg.as_ref());
        let mut env = build_env(&locale);
        env.extend(search_path(
            req.toolchain.binary(),
            std::env::var_os("PATH").as_deref(),
        ));
        let fingerprint = req.content_hash();

        Ok(Self {
            argv,
            env,
            working_dir: req.working_dir.clone(),
            locale,
            locale_confirmed,
            entry_display: entry_path.as_str().to_owned(),
            fingerprint,
            keep_svg,
        })
    }

    /// Write the settings files [`CommandLine::argv`] names that `LilyForge` itself provides, into
    /// the output directory, which must exist. [`crate::process::Builder`] does this; a caller
    /// that spawns the argument vector itself must too.
    ///
    /// # Errors
    ///
    /// A file cannot be written.
    pub fn write_settings_files(&self) -> std::io::Result<()> {
        self.keep_svg.as_ref().map_or(Ok(()), KeepSvg::write)
    }

    /// The argument vector, `lilypond` itself excluded — index `0` is the first real argument.
    #[must_use]
    pub fn argv(&self) -> &[String] {
        &self.argv
    }

    /// The environment variables LilyForge sets on the child, beyond what it inherits with
    /// [`STRIPPED_ENV_PREFIX`]-named variables removed.
    #[must_use]
    pub fn environment(&self) -> &[(String, String)] {
        &self.env
    }

    /// The working directory the child is spawned in.
    #[must_use]
    pub const fn working_dir(&self) -> &VfsPath {
        &self.working_dir
    }

    /// The locale that was chosen for `LC_ALL`/`LANG`.
    #[must_use]
    pub fn locale(&self) -> &str {
        &self.locale
    }

    /// Whether [`CommandLine::locale`] was confirmed present by `locale -a`, or chosen
    /// unconfirmed.
    #[must_use]
    pub const fn locale_confirmed(&self) -> bool {
        self.locale_confirmed
    }

    /// A copy-pasteable rendering of the command, for humans and for logs.
    ///
    /// **Never executed.** Quoting is per-platform display only: an argument containing a space or
    /// a double quote is wrapped in double quotes with the quote escaped, which is correct for a
    /// reader on any of the three platforms even though it is not actually run through any of their
    /// shells.
    #[must_use]
    pub fn display(&self) -> String {
        let mut rendered = String::from("lilypond");
        for arg in &self.argv {
            rendered.push(' ');
            if arg.chars().any(|c| c.is_whitespace() || c == '"') {
                rendered.push('"');
                rendered.push_str(&arg.replace('"', "\\\""));
                rendered.push('"');
            } else {
                rendered.push_str(arg);
            }
        }
        rendered
    }

    /// A stable fingerprint of this command line, derived from the request's own
    /// [`BuildRequest::content_hash`]. [`crate::cache`] uses this as part of its cache key.
    #[must_use]
    pub const fn fingerprint(&self) -> u64 {
        self.fingerprint
    }

    /// The entry point's path, redacted against `root` for anything intended for a bug report.
    #[must_use]
    pub fn redacted_entry(&self, root: Option<&VfsPath>) -> String {
        VfsPath::new(&self.entry_display)
            .map_or_else(|_| "<unknown>".to_owned(), |path| redact_path(&path, root))
    }
}

/// Every `-I` LilyPond will search, then every `-d` option, then the backend, the format list, the
/// log level, and finally `-o` and the entry point.
fn build_argv(req: &BuildRequest, entry_path: &VfsPath, keep_svg: Option<&KeepSvg>) -> Vec<String> {
    let mut argv = Vec::new();

    for path in &req.include_paths {
        argv.push(format!("-I{path}"));
    }

    if let Some(backend) = req.profile.backend() {
        argv.push(format!("-dbackend={}", backend.name()));
    }
    for (name, value) in &req.profile.options {
        let replaced = name == "include-settings" && keep_svg.is_some_and(|k| k.replaces_option);
        if !replaced {
            argv.push(render_option(name, value, req.toolchain.version()));
        }
    }
    if !req.profile.formats().is_empty() {
        argv.push(format!("--formats={}", req.profile.formats().join(",")));
    }
    argv.push(format!("--loglevel={}", req.profile.loglevel.as_str()));
    for extra in &req.profile.extra_args {
        argv.push(extra.clone());
    }
    if let Some(keep) = keep_svg {
        argv.push(render_option(
            "include-settings",
            &DOptionValue::String(keep.path.clone()),
            req.toolchain.version(),
        ));
    }

    let stem = entry_path.as_utf8_path().file_stem().unwrap_or("score");
    argv.push("-o".to_owned());
    argv.push(format!("{}/{stem}", req.output_dir));

    argv.push(entry_path.as_str().to_owned());
    argv
}

/// Render one `-d` option as an argument. A boolean is `-dname`/`-dno-name`, per LilyPond's own
/// convention; everything else is `-dname=value`.
///
/// Before 2.25, `LilyPond` reads what follows the `=` as Scheme source, so a bare path with a space
/// or a parenthesis in it stops the run with `missing close paren` before the score is opened.
/// There the `include-settings` path goes as a string literal. Later releases take the value as
/// written, quotes included.
fn render_option(name: &str, value: &DOptionValue, version: LilyPondVersion) -> String {
    match value {
        DOptionValue::String(path)
            if name == "include-settings" && version < LilyPondVersion::new(2, 25, 0) =>
        {
            let literal = path.replace('\\', "\\\\").replace('"', "\\\"");
            format!("-d{name}=\"{literal}\"")
        }
        DOptionValue::Bool(true) => format!("-d{name}"),
        DOptionValue::Bool(false) => format!("-dno-{name}"),
        DOptionValue::String(value) => format!("-d{name}={value}"),
        DOptionValue::Integer(value) => format!("-d{name}={value}"),
        DOptionValue::Float(value) => format!("-d{name}={value}"),
    }
}

/// The environment LilyForge sets on every build's child process.
///
/// `LILYPOND_DATADIR` is deliberately absent: the toolchain that identified this LilyPond already
/// knows its own data tree (`Toolchain::datadir`), and setting the variable would let a stray one
/// in LilyForge's own environment silently redirect the build. Everything else LilyForge itself
/// reads (`STRIPPED_ENV_PREFIX`-named variables) is removed from what the child inherits by
/// [`crate::process`], which applies this list on top of the parent's environment rather than
/// replacing it wholesale — full replacement risks breaking dynamic-library and CRT lookups on
/// Windows that depend on variables neither this crate nor LilyPond has any business naming.
fn build_env(locale: &str) -> Vec<(String, String)> {
    vec![
        ("LC_ALL".to_owned(), locale.to_owned()),
        ("LANG".to_owned(), locale.to_owned()),
        // Emptied rather than unset: GNU `gettext` consults `LANGUAGE` ahead of `LC_ALL`, and an
        // unset variable is inherited from whatever the user's shell already exports.
        ("LANGUAGE".to_owned(), String::new()),
    ]
}

/// The child's `PATH`: the inherited one with the directory of `binary` appended, or `None` to leave
/// it inherited as it is.
///
/// `LilyPond` runs Ghostscript by name to write a PDF, and a package manager puts the two side by
/// side (`/opt/homebrew/bin`). An application opened from the macOS Finder inherits a `PATH` without
/// that directory, so every PDF build failed there. Appended, so that whatever the inherited `PATH`
/// already finds still wins.
fn search_path(binary: &VfsPath, inherited: Option<&OsStr>) -> Option<(String, String)> {
    let directory = binary
        .as_utf8_path()
        .parent()
        .filter(|parent| !parent.as_str().is_empty())?
        .as_std_path();
    let mut entries: Vec<PathBuf> = inherited
        .map(|value| std::env::split_paths(value).collect())
        .unwrap_or_default();
    if entries.iter().any(|entry| entry == directory) {
        return None;
    }
    entries.push(directory.to_path_buf());
    let joined = std::env::join_paths(entries).ok()?.into_string().ok()?;
    Some(("PATH".to_owned(), joined))
}

/// The closest known option name to `name`, when one is close enough to be worth suggesting.
///
/// The same Levenshtein-distance heuristic `lilyproject::manifest` uses for an unknown manifest
/// key, applied here to a typo'd `-d` option name against the toolchain's own probed option list —
/// which is necessarily accurate for the exact binary that will run, unlike a hand-maintained
/// rename table that would drift the moment LilyPond renamed something this crate did not know
/// about.
fn suggest_replacement(name: &str, caps: &Capabilities) -> Option<String> {
    if name.chars().count() <= 2 {
        return None;
    }
    let mut best: Option<(&str, usize)> = None;
    for option in caps.options() {
        let distance = levenshtein(name, &option.name);
        if best.is_none_or(|(_, best_distance)| distance < best_distance) {
            best = Some((&option.name, distance));
        }
    }
    best.and_then(|(candidate, distance)| {
        (distance <= name.chars().count().div_ceil(2) && candidate != name)
            .then(|| candidate.to_owned())
    })
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    let mut current = vec![0usize; b.len() + 1];

    for (i, &ca) in a.iter().enumerate() {
        current[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            current[j + 1] = (previous[j] + cost)
                .min(previous[j + 1] + 1)
                .min(current[j] + 1);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[b.len()]
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::collections::BTreeMap;

    use lilycore::vfs::VfsPath;
    use lilyproject::include::CompilationUnit;
    use lilyproject::model::ProjectFileId;
    use lilytool::{DiscoverySource, Toolchain};

    use super::*;
    use crate::request::BuildProfile;

    fn caps(listing: &str) -> Capabilities {
        Capabilities::from_option_help(listing).expect("well-formed listing")
    }

    fn toolchain() -> Toolchain {
        Toolchain::from_parts(
            VfsPath::new("/opt/lily/bin/lilypond").unwrap(),
            LilyPondVersion::new(2, 26, 0),
            VfsPath::new("/opt/lily/share/lilypond").unwrap(),
            caps("Options supported by `ly:set-option':\n  crop (#f)  x\n"),
            DiscoverySource::Path,
        )
    }

    fn request(profile: BuildProfile) -> BuildRequest {
        let entry = ProjectFileId::from_raw(0);
        let entry_path = VfsPath::new("/proj/score.ly").unwrap();
        let mut paths = BTreeMap::new();
        paths.insert(entry, entry_path);

        BuildRequest {
            unit: CompilationUnit {
                entry,
                files: vec![entry],
                system_includes: Vec::new(),
                unresolved: Vec::new(),
            },
            paths,
            profile,
            toolchain: toolchain(),
            working_dir: VfsPath::new("/proj").unwrap(),
            output_dir: VfsPath::new("/proj/out").unwrap(),
            include_paths: Vec::new(),
            timeout: None,
            approval: crate::trust::Approval::for_level(crate::trust::TrustLevel::Trusted),
        }
    }

    #[test]
    fn no_shell_and_argv_survives_awkward_characters() {
        let entry = ProjectFileId::from_raw(0);
        let entry_path = VfsPath::new("/proj/a b\"c.ly").unwrap();
        let mut paths = BTreeMap::new();
        paths.insert(entry, entry_path);
        let req = BuildRequest {
            unit: CompilationUnit {
                entry,
                files: vec![entry],
                system_includes: Vec::new(),
                unresolved: Vec::new(),
            },
            paths,
            ..request(BuildProfile::default_svg())
        };
        let capabilities = caps(
            "Options supported by `ly:set-option':\n  point-and-click (#t)  x\n  backend ('ps)  \
             Possible values are 'ps, 'cairo, and 'svg.\n",
        );
        let cmdline = CommandLine::build(&req, &capabilities).unwrap();
        assert!(cmdline.argv().iter().any(|arg| arg == "/proj/a b\"c.ly"));
        // `display` quotes it; `argv` never does, because nothing runs it through a shell.
        assert!(cmdline.display().contains("\"/proj/a b\\\"c.ly\""));
    }

    #[test]
    fn the_settings_path_is_written_the_way_each_release_reads_it() {
        let path = r#"C:\My Scores (new)\a"b.ly"#;
        let value = DOptionValue::String(path.to_owned());
        let rendered = |minor| {
            let version = LilyPondVersion::new(2, minor, 0);
            render_option("include-settings", &value, version)
        };

        assert_eq!(
            rendered(24),
            r#"-dinclude-settings="C:\\My Scores (new)\\a\"b.ly""#
        );
        assert_eq!(rendered(26), format!("-dinclude-settings={path}"));
    }

    /// The `-dinclude-settings` arguments of a build of `profile` with `LilyPond` 2.`minor`.
    fn settings_arguments(profile: BuildProfile, minor: u16) -> Vec<String> {
        let mut req = request(profile);
        req.toolchain = Toolchain::from_parts(
            req.toolchain.binary().clone(),
            LilyPondVersion::new(2, minor, 0),
            VfsPath::new("/opt/lily/share/lilypond").unwrap(),
            caps("Options supported by `ly:set-option':\n  crop (#f)  x\n"),
            DiscoverySource::Path,
        );
        let entry = VfsPath::new("/proj/score.ly").unwrap();
        build_argv(&req, &entry, KeepSvg::plan(&req).as_ref())
            .into_iter()
            .filter(|arg| arg.starts_with("-dinclude-settings="))
            .collect()
    }

    #[test]
    fn a_point_and_click_svg_build_keeps_the_backend() {
        let keep = "-dinclude-settings=/proj/out/lilyforge-keep-svg.ly";
        assert_eq!(settings_arguments(BuildProfile::preview(), 26), [keep]);
        assert!(settings_arguments(BuildProfile::print(), 26).is_empty());
        assert!(settings_arguments(BuildProfile::check(), 26).is_empty());
        let silent =
            BuildProfile::default_svg().with_option("point-and-click", DOptionValue::Bool(false));
        assert!(settings_arguments(silent, 26).is_empty());
    }

    #[test]
    fn keeping_the_backend_does_not_displace_another_settings_file() {
        let probed = BuildProfile::preview().with_option(
            "include-settings",
            DOptionValue::String("/proj/out/probe.ly".to_owned()),
        );
        assert_eq!(
            settings_arguments(probed.clone(), 26),
            [
                "-dinclude-settings=/proj/out/probe.ly",
                "-dinclude-settings=/proj/out/lilyforge-keep-svg.ly",
            ]
        );
        // 2.24 keeps only the last such argument, so there must be just one, quoted.
        assert_eq!(
            settings_arguments(probed, 24),
            ["-dinclude-settings=\"/proj/out/with-keep-svg-probe.ly\""]
        );
    }

    #[test]
    fn an_unsupported_backend_is_refused_before_anything_runs() {
        let req = request(BuildProfile::default_svg());
        let capabilities = caps("Options supported by `ly:set-option':\n  crop (#f)  x\n");
        let errors = CommandLine::build(&req, &capabilities).unwrap_err();
        assert!(errors
            .iter()
            .any(|error| matches!(error, ValidationError::UnsupportedBackend { .. })));
    }

    #[test]
    fn an_unsupported_option_is_refused_and_suggests_the_closest_real_one() {
        let req = request(
            BuildProfile::default_svg().with_option("point-and-clic", DOptionValue::Bool(true)),
        );
        let capabilities = caps(
            "Options supported by `ly:set-option':\n  point-and-click (#t)  x\n  backend ('ps)  \
             Possible values are 'ps, 'cairo, and 'svg.\n",
        );
        let errors = CommandLine::build(&req, &capabilities).unwrap_err();
        let found = errors.iter().find_map(|error| match error {
            ValidationError::UnsupportedOption {
                name, replacement, ..
            } if name == "point-and-clic" => Some(replacement.clone()),
            _ => None,
        });
        assert_eq!(found, Some(Some("point-and-click".to_owned())));
    }

    #[test]
    fn an_output_directory_that_is_a_filesystem_root_is_refused() {
        let req = BuildRequest {
            output_dir: VfsPath::new("/").unwrap(),
            ..request(BuildProfile::check())
        };
        let capabilities = caps("Options supported by `ly:set-option':\n  crop (#f)  x\n");
        let errors = CommandLine::build(&req, &capabilities).unwrap_err();
        assert!(errors
            .iter()
            .any(|error| matches!(error, ValidationError::OutputOutsideProject { .. })));
    }

    #[test]
    fn every_validation_problem_is_reported_at_once() {
        let req = request(
            BuildProfile::default_svg().with_option("no-such-option", DOptionValue::Bool(true)),
        );
        let capabilities = caps("Options supported by `ly:set-option':\n  crop (#f)  x\n");
        let errors = CommandLine::build(&req, &capabilities).unwrap_err();
        // Both the backend and the option are wrong; both must be reported.
        assert!(errors.len() >= 2, "{errors:?}");
    }

    #[test]
    fn the_backend_and_the_format_list_can_be_asked_to_disagree() {
        let mut profile = BuildProfile::default_svg();
        profile.formats = vec!["pdf".to_owned()];
        let req = request(profile);
        let capabilities = caps(
            "Options supported by `ly:set-option':\n  point-and-click (#t)  x\n  backend ('ps)  \
             Possible values are 'ps, 'cairo, and 'svg.\n",
        );
        let errors = CommandLine::build(&req, &capabilities).unwrap_err();
        assert!(errors
            .iter()
            .any(|error| matches!(error, ValidationError::BackendFormatMismatch { .. })));
    }

    #[test]
    fn the_search_path_gains_the_binary_directory_last() {
        let binary = VfsPath::new("/opt/lily/bin/lilypond").unwrap();
        let joined = |entries: &[&str]| std::env::join_paths(entries).unwrap();
        let path =
            |entries: &[&str]| Some(("PATH".to_owned(), joined(entries).into_string().unwrap()));
        assert_eq!(
            search_path(&binary, Some(&joined(&["/usr/bin", "/bin"]))),
            path(&["/usr/bin", "/bin", "/opt/lily/bin"])
        );
        assert_eq!(search_path(&binary, None), path(&["/opt/lily/bin"]));
        // Already searched: the inherited value is left alone.
        let listed = joined(&["/opt/lily/bin", "/usr/bin"]);
        assert_eq!(search_path(&binary, Some(&listed)), None);
    }

    #[test]
    fn the_environment_never_sets_lilypond_datadir() {
        let req = request(BuildProfile::check());
        let capabilities = caps("Options supported by `ly:set-option':\n  print-pages (#t)  x\n");
        let cmdline = CommandLine::build(&req, &capabilities).unwrap();
        assert!(!cmdline
            .environment()
            .iter()
            .any(|(key, _)| key == "LILYPOND_DATADIR"));
    }
}
