// SPDX-License-Identifier: MIT OR Apache-2.0

//! Keeping a point-and-click build on the SVG backend its profile asks for.
//!
//! A score can choose a backend itself — `#(ly:set-option 'backend 'cairo)` — and that choice wins
//! over `-dbackend=svg` on the command line. The Cairo backend still writes SVG pages, but without
//! a single `textedit:` anchor, whatever `-dpoint-and-click` says: the pages look right and no note
//! leads back to its source. So a build whose profile asks for SVG **and** point-and-click loads
//! one more settings file, which selects the SVG backend again as each book is about to be written,
//! after everything the score has set.
//!
//! Only the backend is restored. A score that turns point-and-click off itself
//! (`\pointAndClickOff`) still gets pages without anchors.
//!
//! # One settings file or several
//!
//! `LilyPond` 2.26 takes `-dinclude-settings` several times; 2.24 keeps only the last. Before 2.26,
//! a profile that already sets `include-settings` therefore gets one file that includes both.

use std::io;
use std::path::Path;

use lilytool::{Backend, LilyPondVersion};

use crate::request::{BuildProfile, BuildRequest, DOptionValue};

/// The settings file's name in a build's output directory.
const FILE_NAME: &str = "lilyforge-keep-svg.ly";

/// What the settings file says. Part of the cache key of every build that loads it.
pub(crate) const SOURCE: &str = r"% Written by LilyForge: point-and-click needs the SVG backend, whatever the score selects.
#(let ((previous toplevel-book-handler))
   (set! toplevel-book-handler
         (lambda (book)
           (ly:set-option 'backend 'svg)
           (previous book))))
";

/// Whether a build of `profile` loads the settings file.
pub(crate) fn applies(profile: &BuildProfile) -> bool {
    profile.backend() == Some(&Backend::Svg)
        && profile.option("point-and-click") == Some(&DOptionValue::Bool(true))
}

/// What one request adds to its command line to keep the SVG backend.
#[derive(Debug, Clone)]
pub(crate) struct KeepSvg {
    /// The path to give `-dinclude-settings`.
    pub(crate) path: String,
    /// Whether `path` stands for the profile's own `include-settings` option, which it includes,
    /// rather than beside it.
    pub(crate) replaces_option: bool,
    /// The files to write before the build runs.
    files: Vec<(String, String)>,
}

impl KeepSvg {
    /// `None` when `req`'s profile does not ask for SVG with point-and-click.
    pub(crate) fn plan(req: &BuildRequest) -> Option<Self> {
        if !applies(&req.profile) {
            return None;
        }
        let own = format!("{}/{FILE_NAME}", req.output_dir);
        let mut files = vec![(own.clone(), SOURCE.to_owned())];

        let single_slot = req.toolchain.version() < LilyPondVersion::new(2, 26, 0);
        let existing = match req.profile.option("include-settings") {
            Some(DOptionValue::String(existing)) if single_slot => existing,
            _ => {
                return Some(Self {
                    path: own,
                    replaces_option: false,
                    files,
                })
            }
        };

        // Named after the file it wraps, so builds that load different settings do not share one,
        // and so the command line still says which one it loads.
        let name = Path::new(existing)
            .file_name()
            .map(|name| name.to_string_lossy())
            .unwrap_or_default();
        let combined = format!("{}/with-keep-svg-{name}", req.output_dir);
        files.push((combined.clone(), including(&[&own, existing])));
        Some(Self {
            path: combined,
            replaces_option: true,
            files,
        })
    }

    /// Write the planned files. The output directory must exist.
    pub(crate) fn write(&self) -> io::Result<()> {
        for (path, contents) in &self.files {
            std::fs::write(path, contents)?;
        }
        Ok(())
    }
}

/// A settings file that `\include`s each of `paths`, quoted as `LilyPond` quotes a string.
fn including(paths: &[&str]) -> String {
    let mut text = String::from("% Written by LilyForge: loads this build's settings files.\n");
    for path in paths {
        let quoted = path.replace('\\', "\\\\").replace('"', "\\\"");
        text.push_str("\\include \"");
        text.push_str(&quoted);
        text.push_str("\"\n");
    }
    text
}
