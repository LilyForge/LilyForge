// SPDX-License-Identifier: MIT OR Apache-2.0

//! Installable colour themes: the portable file format, its validation, and the directory the
//! installed ones live in.
//!
//! # A theme is data, not code
//!
//! Every colour the workbench draws is one of a fixed set of CSS custom properties
//! (`apps/lilyforge/src/design-system/themes/*.css`), and Monaco's own theme is derived from those
//! same properties at runtime. So a theme needs to be nothing more than *values for those
//! properties*: a [`ThemeFile`] names one of the three built-in themes as each variant's `base`, and
//! sets whichever colours it wants to differ. A key a variant leaves out keeps its base's value, so a
//! theme that only changes the accent is a few lines long, and a theme written against this schema
//! keeps working when a later LilyForge adds a token — the new token takes the base's value.
//!
//! # Why every value is a hex literal
//!
//! Two reasons, either of which would be enough:
//!
//! - **Nothing but a colour can reach the document's style.** The values are applied as custom
//!   properties on the document root. A free-form CSS value could carry a `url(...)` that fetches
//!   from the network, or a `var()` that reads another property. A `#rrggbb` literal cannot.
//! - **Monaco accepts nothing else.** `defineTheme` throws on anything but six or eight hex digits
//!   (`apps/lilyforge/src/editor/monaco/theme.ts`), and some of these properties are handed to it
//!   with an alpha byte *appended* — which is why only the keys the built-in themes themselves make
//!   translucent ([`ColorKey::translucent`]) may carry an alpha byte of their own.
//!
//! # Where installed themes live
//!
//! `<config dir>/themes/<family id>.json`, one family per file, as the user supplied it. Installing
//! a family that is already installed replaces it: re-installing is how a theme being iterated on in
//! a theme builder is updated. A file that does not parse or validate is reported by name, never
//! silently skipped and never a reason to refuse the rest.

use std::collections::BTreeSet;

use lilycore::vfs::VfsPath;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The schema version this build reads and writes.
pub const THEME_SCHEMA_VERSION: u32 = 1;

/// The largest theme file accepted, in bytes. Every key of every variant, generously spaced, is a
/// few kilobytes; anything near this is not a theme.
pub const MAX_THEME_FILE_BYTES: u64 = 256 * 1024;

/// The most variants one family may hold.
pub const MAX_VARIANTS: usize = 16;

/// The longest id, in characters.
const MAX_ID_CHARS: usize = 64;

/// The longest name or author, in characters.
const MAX_NAME_CHARS: usize = 128;

/// The schema pattern for a colour that is always opaque.
const OPAQUE_HEX: &str = "^#[0-9a-fA-F]{6}$";

/// The schema pattern for a colour that may be translucent.
const TRANSLUCENT_HEX: &str = "^#[0-9a-fA-F]{6}([0-9a-fA-F]{2})?$";

/// One colour a theme may set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColorKey {
    /// The key in a theme file, e.g. `surface-content`.
    pub key: &'static str,
    /// The CSS custom property it sets, e.g. `--color-surface-content`.
    pub property: &'static str,
    /// Whether the value may carry an alpha byte (`#rrggbbaa`).
    pub translucent: bool,
}

/// Declares [`ThemeColors`] and [`COLOR_KEYS`] from one list, so the struct the schema is generated
/// from and the table the workbench applies cannot disagree about which keys exist.
macro_rules! theme_colors {
    ($(
        $(#[doc = $doc:literal])+
        $field:ident: $key:literal => $property:literal, $translucent:literal;
    )+) => {
        /// The colours one theme variant sets. Every key is optional: one left out keeps the value
        /// the variant's `base` theme gives it.
        #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
        #[serde(deny_unknown_fields)]
        pub struct ThemeColors {
            $(
                $(#[doc = $doc])+
                #[serde(rename = $key, default, skip_serializing_if = "Option::is_none")]
                #[schemars(pattern(if $translucent { TRANSLUCENT_HEX } else { OPAQUE_HEX }))]
                pub $field: Option<String>,
            )+
        }

        /// Every colour a theme may set, in the order the design system declares them.
        pub const COLOR_KEYS: &[ColorKey] = &[
            $( ColorKey { key: $key, property: $property, translucent: $translucent }, )+
        ];

        impl ThemeColors {
            /// Every colour this variant sets, with its key, in [`COLOR_KEYS`] order.
            pub fn entries(&self) -> impl Iterator<Item = (&'static ColorKey, &str)> + '_ {
                COLOR_KEYS
                    .iter()
                    .zip([$( self.$field.as_deref(), )+])
                    .filter_map(|(key, value)| value.map(|value| (key, value)))
            }
        }
    };
}

theme_colors! {
    /// The editor's and the score's own ground: the surface the eye rests on longest.
    surface_content: "surface-content" => "--color-surface-content", false;
    /// Panels beside the content: the explorer, the problems list, the inspector.
    surface_panel: "surface-panel" => "--color-surface-panel", false;
    /// The window chrome: the activity rail, the tab strips, the status bar.
    surface_app: "surface-app" => "--color-surface-app", false;
    /// Floating surfaces: menus, popovers, dialogs, the editor's hover cards.
    surface_raised: "surface-raised" => "--color-surface-raised", false;
    /// A recessed well: an input's field, a code sample.
    surface_sunken: "surface-sunken" => "--color-surface-sunken", false;
    /// The scrim behind a modal dialog. Usually translucent.
    surface_overlay: "surface-overlay" => "--color-surface-overlay", true;
    /// A hovered row or button. Translucent, so one value suits every surface.
    element_hover: "element-hover" => "--color-element-hover", true;
    /// A pressed row or button.
    element_active: "element-active" => "--color-element-active", true;
    /// A selected row.
    element_selected: "element-selected" => "--color-element-selected", true;
    /// Body text.
    text_primary: "text-primary" => "--color-text-primary", false;
    /// Supporting text: descriptions, secondary columns.
    text_secondary: "text-secondary" => "--color-text-secondary", false;
    /// The quietest text still meant to be read: section headers, column heads.
    text_tertiary: "text-tertiary" => "--color-text-tertiary", false;
    /// Disabled text, and the editor's line numbers.
    text_disabled: "text-disabled" => "--color-text-disabled", false;
    /// Text drawn on the accent colour, such as a primary button's label.
    text_on_accent: "text-on-accent" => "--color-text-on-accent", false;
    /// The line between regions.
    border: "border" => "--color-border", false;
    /// The quieter line between rows of a dense table.
    border_variant: "border-variant" => "--color-border-variant", false;
    /// The outline of a control that is a UI element in its own right, such as a checkbox.
    border_strong: "border-strong" => "--color-border-strong", false;
    /// The accent: selection, primary actions, the editor's cursor.
    accent: "accent" => "--color-accent", false;
    /// The accent, hovered.
    accent_hover: "accent-hover" => "--color-accent-hover", false;
    /// The accent, pressed.
    accent_active: "accent-active" => "--color-accent-active", false;
    /// The keyboard focus ring.
    focus_ring: "focus-ring" => "--color-focus-ring", false;
    /// Errors: icons, the editor's squiggles.
    danger: "danger" => "--color-danger", false;
    /// Error text.
    danger_text: "danger-text" => "--color-danger-text", false;
    /// The ground behind an error message.
    danger_surface: "danger-surface" => "--color-danger-surface", false;
    /// Warnings: icons, the editor's squiggles, find matches.
    warning: "warning" => "--color-warning", false;
    /// Warning text.
    warning_text: "warning-text" => "--color-warning-text", false;
    /// The ground behind a warning.
    warning_surface: "warning-surface" => "--color-warning-surface", false;
    /// Success.
    success: "success" => "--color-success", false;
    /// Success text.
    success_text: "success-text" => "--color-success-text", false;
    /// The ground behind a success message.
    success_surface: "success-surface" => "--color-success-surface", false;
    /// The ground behind an informational message.
    accent_surface: "accent-surface" => "--color-accent-surface", false;
    /// Layout evidence LilyForge inferred.
    evidence_inferred: "evidence-inferred" => "--color-evidence-inferred", false;
    /// Inferred-evidence text.
    evidence_inferred_text: "evidence-inferred-text" => "--color-evidence-inferred-text", false;
    /// The ground behind inferred evidence.
    evidence_inferred_surface: "evidence-inferred-surface" => "--color-evidence-inferred-surface", false;
    /// Layout evidence LilyForge could not resolve.
    evidence_unresolved: "evidence-unresolved" => "--color-evidence-unresolved", false;
    /// Unresolved-evidence text.
    evidence_unresolved_text: "evidence-unresolved-text" => "--color-evidence-unresolved-text", false;
    /// The ground behind unresolved evidence.
    evidence_unresolved_surface: "evidence-unresolved-surface" => "--color-evidence-unresolved-surface", false;
    /// A proposed change.
    evidence_proposed: "evidence-proposed" => "--color-evidence-proposed", false;
    /// Proposed-change text.
    evidence_proposed_text: "evidence-proposed-text" => "--color-evidence-proposed-text", false;
    /// The ground behind a proposed change.
    evidence_proposed_surface: "evidence-proposed-surface" => "--color-evidence-proposed-surface", false;
    /// Comments in LilyPond source.
    syntax_comment: "syntax-comment" => "--color-syntax-comment", false;
    /// Strings.
    syntax_string: "syntax-string" => "--color-syntax-string", false;
    /// Numbers and durations.
    syntax_number: "syntax-number" => "--color-syntax-number", false;
    /// Commands such as `\relative`.
    syntax_keyword: "syntax-keyword" => "--color-syntax-keyword", false;
    /// Everything else in the source, including notes; also the editor's default text.
    syntax_variable: "syntax-variable" => "--color-syntax-variable", false;
    /// Braces, brackets and other delimiters.
    syntax_punctuation: "syntax-punctuation" => "--color-syntax-punctuation", false;
    /// A scrollbar's thumb.
    scrollbar_thumb: "scrollbar-thumb" => "--color-scrollbar-thumb", true;
    /// A scrollbar's thumb, hovered.
    scrollbar_thumb_hover: "scrollbar-thumb-hover" => "--color-scrollbar-thumb-hover", true;
    /// The colour of drop shadows under floating surfaces.
    shadow_color: "shadow-color" => "--shadow-color", true;
}

/// The built-in theme a variant is layered over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeBase {
    /// The light theme.
    Light,
    /// The dark theme.
    Dark,
    /// The high-contrast theme.
    HighContrast,
}

/// One theme in a family: what a user picks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct ThemeVariant {
    /// Unique within the family: lowercase letters, digits and single hyphens, such as `dark`.
    pub id: String,
    /// What the theme pickers show, such as `Nord Dark`.
    pub name: String,
    /// The built-in theme this variant starts from. Every colour it does not set is the base's,
    /// and so are the editor's built-in defaults and the operating system's form controls.
    pub base: ThemeBase,
    /// The colours this variant sets.
    #[serde(default)]
    pub colors: ThemeColors,
}

/// A portable LilyForge theme file: one family of one or more variants.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct ThemeFile {
    /// The JSON Schema this file was written against. Read by editors for completion; ignored by
    /// LilyForge, which checks `schema-version` instead.
    #[serde(rename = "$schema", default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    /// The format version. This build reads `1`.
    pub schema_version: u32,
    /// The family's id: lowercase letters, digits and single hyphens, such as `nord`. Installing a
    /// family whose id is already installed replaces it.
    pub id: String,
    /// The family's name.
    pub name: String,
    /// Who made it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// The variants, in the order the pickers show them.
    pub themes: Vec<ThemeVariant>,
}

/// Why a theme file was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ThemeError {
    /// The file could not be read or written.
    #[error("{0}")]
    Io(String),
    /// The file is larger than [`MAX_THEME_FILE_BYTES`].
    #[error("the file is {size} bytes; a theme file may be at most {MAX_THEME_FILE_BYTES}")]
    TooLarge {
        /// Its size.
        size: u64,
    },
    /// The file is not a theme document.
    #[error("not a LilyForge theme: {0}")]
    Malformed(String),
    /// The file parses but breaks a rule; `field` is a dotted path into it.
    #[error("{field}: {message}")]
    Invalid {
        /// Where, such as `themes[0].colors.accent`.
        field: String,
        /// What is wrong.
        message: String,
    },
}

impl ThemeFile {
    /// Parse and validate a theme document.
    ///
    /// # Errors
    ///
    /// [`ThemeError::Malformed`] for text that is not a theme document, [`ThemeError::Invalid`] for
    /// the first rule it breaks.
    pub fn parse(text: &str) -> Result<Self, ThemeError> {
        let file: Self =
            serde_json::from_str(text).map_err(|error| ThemeError::Malformed(error.to_string()))?;
        file.validate()?;
        Ok(file)
    }

    /// Check every rule the schema cannot express on its own.
    ///
    /// # Errors
    ///
    /// [`ThemeError::Invalid`] for the first rule broken.
    pub fn validate(&self) -> Result<(), ThemeError> {
        if self.schema_version != THEME_SCHEMA_VERSION {
            return Err(invalid(
                "schema-version",
                format!(
                    "is {}, and this LilyForge reads version {THEME_SCHEMA_VERSION}",
                    self.schema_version
                ),
            ));
        }
        check_id("id", &self.id)?;
        check_name("name", &self.name)?;
        if let Some(author) = &self.author {
            check_name("author", author)?;
        }
        if self.themes.is_empty() {
            return Err(invalid("themes", "must hold at least one theme"));
        }
        if self.themes.len() > MAX_VARIANTS {
            return Err(invalid(
                "themes",
                format!("may hold at most {MAX_VARIANTS} themes"),
            ));
        }
        let mut ids = BTreeSet::new();
        let mut names = BTreeSet::new();
        for (index, variant) in self.themes.iter().enumerate() {
            let at = |field: &str| format!("themes[{index}].{field}");
            check_id(&at("id"), &variant.id)?;
            check_name(&at("name"), &variant.name)?;
            if !ids.insert(variant.id.as_str()) {
                return Err(invalid(
                    at("id"),
                    format!("`{}` is used by another theme in this file", variant.id),
                ));
            }
            if !names.insert(variant.name.as_str()) {
                return Err(invalid(
                    at("name"),
                    format!("`{}` is used by another theme in this file", variant.name),
                ));
            }
            for (key, value) in variant.colors.entries() {
                check_color(&at(&format!("colors.{}", key.key)), key, value)?;
            }
        }
        Ok(())
    }
}

fn invalid(field: impl Into<String>, message: impl Into<String>) -> ThemeError {
    ThemeError::Invalid {
        field: field.into(),
        message: message.into(),
    }
}

/// Whether `id` is lowercase letters and digits in hyphen-separated runs: safe as a file name on
/// every platform and unambiguous inside a `family/variant` reference.
#[must_use]
pub fn is_theme_id(id: &str) -> bool {
    !id.is_empty()
        && id.chars().count() <= MAX_ID_CHARS
        && id.split('-').all(|run| {
            !run.is_empty()
                && run
                    .bytes()
                    .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9'))
        })
}

/// Whether `reference` names an installed theme as `family/variant`. Says nothing about whether
/// that theme is installed: that is the frontend's to find out, and a reference to one that is not
/// falls back to its last known base rather than failing.
#[must_use]
pub fn is_theme_reference(reference: &str) -> bool {
    reference
        .split_once('/')
        .is_some_and(|(family, variant)| is_theme_id(family) && is_theme_id(variant))
}

fn check_id(field: &str, id: &str) -> Result<(), ThemeError> {
    if is_theme_id(id) {
        Ok(())
    } else {
        Err(invalid(
            field,
            format!(
                "`{id}` must be lowercase letters and digits, optionally joined by single hyphens, \
                 at most {MAX_ID_CHARS} characters"
            ),
        ))
    }
}

fn check_name(field: &str, name: &str) -> Result<(), ThemeError> {
    if name.trim().is_empty() {
        return Err(invalid(field, "must not be empty"));
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(invalid(
            field,
            format!("must be at most {MAX_NAME_CHARS} characters"),
        ));
    }
    if name.chars().any(char::is_control) {
        return Err(invalid(field, "must not contain control characters"));
    }
    Ok(())
}

fn check_color(field: &str, key: &ColorKey, value: &str) -> Result<(), ThemeError> {
    let digits = value.strip_prefix('#').unwrap_or("");
    let hex = digits.bytes().all(|byte| byte.is_ascii_hexdigit());
    match (hex, digits.len(), key.translucent) {
        (true, 6, _) | (true, 8, true) => Ok(()),
        (true, 8, false) => Err(invalid(
            field,
            format!("`{value}` has an alpha byte, and this colour must be opaque: write `#rrggbb`"),
        )),
        _ if key.translucent => Err(invalid(
            field,
            format!("`{value}` must be a colour written `#rrggbb` or `#rrggbbaa`"),
        )),
        _ => Err(invalid(
            field,
            format!("`{value}` must be a colour written `#rrggbb`"),
        )),
    }
}

/// One installed family, and the file it was read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledFamily {
    /// The file.
    pub file: VfsPath,
    /// Its contents.
    pub theme: ThemeFile,
}

/// A file in the themes directory that could not be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeFileProblem {
    /// The file.
    pub file: VfsPath,
    /// Why.
    pub message: String,
}

/// Everything in the themes directory.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InstalledThemes {
    /// The families that loaded, ordered by name.
    pub families: Vec<InstalledFamily>,
    /// The files that did not.
    pub problems: Vec<ThemeFileProblem>,
}

/// What [`install`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallOutcome {
    /// The family installed.
    pub family: ThemeFile,
    /// Whether a family with the same id was installed before, and is now replaced.
    pub replaced: bool,
}

/// The directory installed themes live in, under the application's configuration directory.
///
/// # Errors
///
/// [`ThemeError::Io`] if the path cannot be formed.
pub fn themes_dir(config_dir: &VfsPath) -> Result<VfsPath, ThemeError> {
    config_dir
        .join("themes")
        .map_err(|error| ThemeError::Io(error.to_string()))
}

/// Read and validate one theme file from disk.
///
/// # Errors
///
/// [`ThemeError::Io`] if it cannot be read, [`ThemeError::TooLarge`] past the size limit, and
/// otherwise whatever [`ThemeFile::parse`] refuses it for.
pub fn read_theme_file(path: &VfsPath) -> Result<ThemeFile, ThemeError> {
    let metadata = std::fs::metadata(path.as_std_path())
        .map_err(|error| ThemeError::Io(format!("cannot read {path}: {error}")))?;
    if metadata.len() > MAX_THEME_FILE_BYTES {
        return Err(ThemeError::TooLarge {
            size: metadata.len(),
        });
    }
    let text = std::fs::read_to_string(path.as_std_path())
        .map_err(|error| ThemeError::Io(format!("cannot read {path}: {error}")))?;
    ThemeFile::parse(&text)
}

/// Every `.json` file in `dir`, sorted by name. A missing directory has none.
fn theme_files(dir: &VfsPath) -> Result<Vec<VfsPath>, ThemeError> {
    let entries = match std::fs::read_dir(dir.as_std_path()) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(ThemeError::Io(format!("cannot list {dir}: {error}"))),
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| ThemeError::Io(format!("cannot list {dir}: {error}")))?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let json = std::path::Path::new(&name)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("json"));
        if !json || name.starts_with('.') {
            continue;
        }
        if entry.file_type().is_ok_and(|kind| kind.is_file()) {
            files.push(
                dir.join(&name)
                    .map_err(|error| ThemeError::Io(error.to_string()))?,
            );
        }
    }
    files.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    Ok(files)
}

/// Load every installed family from `dir`.
///
/// A file that fails is reported and the rest still load. Two files declaring the same family id
/// keep the first by file name and report the second: which of two same-named themes a reference
/// means must not depend on directory order.
///
/// # Errors
///
/// [`ThemeError::Io`] only if the directory itself exists and cannot be listed.
pub fn load_installed(dir: &VfsPath) -> Result<InstalledThemes, ThemeError> {
    let mut installed = InstalledThemes::default();
    for file in theme_files(dir)? {
        match read_theme_file(&file) {
            Ok(theme) => {
                if let Some(first) = installed
                    .families
                    .iter()
                    .find(|family| family.theme.id == theme.id)
                {
                    installed.problems.push(ThemeFileProblem {
                        message: format!(
                            "declares the family `{}`, which {} already installs",
                            theme.id, first.file
                        ),
                        file,
                    });
                } else {
                    installed.families.push(InstalledFamily { file, theme });
                }
            }
            Err(error) => installed.problems.push(ThemeFileProblem {
                file,
                message: error.to_string(),
            }),
        }
    }
    installed.families.sort_by(|a, b| {
        a.theme
            .name
            .to_lowercase()
            .cmp(&b.theme.name.to_lowercase())
    });
    Ok(installed)
}

/// Install the theme file at `source` into `dir`, replacing a family with the same id.
///
/// The file is validated before anything is written, and written atomically, so a refused or
/// interrupted install leaves the installed themes exactly as they were.
///
/// # Errors
///
/// Whatever [`read_theme_file`] refuses `source` for, or [`ThemeError::Io`] if it cannot be written.
pub fn install(dir: &VfsPath, source: &VfsPath) -> Result<InstallOutcome, ThemeError> {
    let family = read_theme_file(source)?;
    // Re-read rather than copied: what is installed is exactly what was validated, even if the
    // source changes between the two reads.
    let text = std::fs::read_to_string(source.as_std_path())
        .map_err(|error| ThemeError::Io(format!("cannot read {source}: {error}")))?;
    let reparsed = ThemeFile::parse(&text)?;
    if reparsed != family {
        return Err(ThemeError::Io(format!(
            "{source} changed while it was being installed; try again"
        )));
    }

    let target = dir
        .join(format!("{}.json", family.id))
        .map_err(|error| ThemeError::Io(error.to_string()))?;
    let previous = files_declaring(dir, &family.id)?;
    let replaced = !previous.is_empty();
    lilycore::config::write_atomic(&target, &text)
        .map_err(|error| ThemeError::Io(format!("cannot write {target}: {error}")))?;
    // The same family under another file name — copied in by hand — would otherwise shadow the one
    // just installed or be shadowed by it, depending on how the names sort.
    for stale in previous.into_iter().filter(|file| *file != target) {
        remove(&stale)?;
    }
    Ok(InstallOutcome { family, replaced })
}

/// Remove the family `id` from `dir`: its own `<id>.json`, whether or not that file is valid, and
/// any other file declaring the same id.
///
/// # Errors
///
/// [`ThemeError::Invalid`] for an `id` that is not a theme id, [`ThemeError::Io`] if a file cannot
/// be removed. Removing a family that is not installed is not an error; the result says whether
/// anything was.
pub fn uninstall(dir: &VfsPath, id: &str) -> Result<bool, ThemeError> {
    check_id("id", id)?;
    let own = dir
        .join(format!("{id}.json"))
        .map_err(|error| ThemeError::Io(error.to_string()))?;
    let mut files = files_declaring(dir, id)?;
    if own.as_std_path().is_file() && !files.contains(&own) {
        files.push(own);
    }
    for file in &files {
        remove(file)?;
    }
    Ok(!files.is_empty())
}

/// The files in `dir` that validly declare the family `id`.
fn files_declaring(dir: &VfsPath, id: &str) -> Result<Vec<VfsPath>, ThemeError> {
    Ok(theme_files(dir)?
        .into_iter()
        .filter(|file| read_theme_file(file).is_ok_and(|theme| theme.id == id))
        .collect())
}

fn remove(file: &VfsPath) -> Result<(), ThemeError> {
    match std::fs::remove_file(file.as_std_path()) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(ThemeError::Io(format!("cannot remove {file}: {error}"))),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn document(colors: &str) -> String {
        format!(
            r#"{{
                "$schema": "https://example.invalid/theme.json",
                "schema-version": 1,
                "id": "nord",
                "name": "Nord",
                "author": "Someone",
                "themes": [
                    {{ "id": "dark", "name": "Nord Dark", "base": "dark", "colors": {{ {colors} }} }},
                    {{ "id": "light", "name": "Nord Light", "base": "light" }}
                ]
            }}"#
        )
    }

    fn temp_dir() -> (tempfile::TempDir, VfsPath) {
        let directory = tempfile::tempdir().unwrap();
        let root = VfsPath::new(
            camino::Utf8PathBuf::from_path_buf(directory.path().to_path_buf()).unwrap(),
        )
        .unwrap();
        (directory, root)
    }

    #[test]
    fn a_family_parses_and_lists_only_the_colours_it_sets() {
        let file = ThemeFile::parse(&document(
            r##""accent": "#88c0d0", "surface-overlay": "#00000099""##,
        ))
        .unwrap();
        assert_eq!(file.themes.len(), 2);
        assert_eq!(file.themes[0].base, ThemeBase::Dark);
        let entries: Vec<_> = file.themes[0]
            .colors
            .entries()
            .map(|(key, value)| (key.property, value))
            .collect();
        assert_eq!(
            entries,
            vec![
                ("--color-surface-overlay", "#00000099"),
                ("--color-accent", "#88c0d0"),
            ]
        );
        assert_eq!(file.themes[1].colors.entries().count(), 0);
    }

    #[test]
    fn colours_must_be_hex_and_only_translucent_keys_may_carry_alpha() {
        for (colors, field) in [
            (r#""accent": "red""#, "themes[0].colors.accent"),
            (r##""accent": "#fff""##, "themes[0].colors.accent"),
            (r##""accent": "#88c0d0ff""##, "themes[0].colors.accent"),
            (r#""accent": "url(https://x)""#, "themes[0].colors.accent"),
            (
                r##""element-hover": "#ffffff1""##,
                "themes[0].colors.element-hover",
            ),
        ] {
            match ThemeFile::parse(&document(colors)) {
                Err(ThemeError::Invalid { field: actual, .. }) => {
                    assert_eq!(actual, field, "{colors}");
                }
                other => panic!("{colors}: expected an invalid colour, got {other:?}"),
            }
        }
    }

    #[test]
    fn an_unknown_key_is_refused_rather_than_ignored() {
        let error = ThemeFile::parse(&document(r##""acent": "#88c0d0""##)).unwrap_err();
        assert!(
            matches!(error, ThemeError::Malformed(ref message) if message.contains("acent")),
            "{error}"
        );
    }

    #[test]
    fn ids_versions_and_duplicates_are_checked() {
        let base = document("");
        for (from, to, field) in [
            (r#""id": "nord""#, r#""id": "Nord""#, "id"),
            (r#""id": "nord""#, r#""id": "no--rd""#, "id"),
            (
                r#""schema-version": 1"#,
                r#""schema-version": 2"#,
                "schema-version",
            ),
            (r#""id": "light""#, r#""id": "dark""#, "themes[1].id"),
            (
                r#""name": "Nord Light""#,
                r#""name": "Nord Dark""#,
                "themes[1].name",
            ),
            (r#""name": "Nord""#, r#""name": "  ""#, "name"),
        ] {
            let text = base.replacen(from, to, 1);
            match ThemeFile::parse(&text) {
                Err(ThemeError::Invalid { field: actual, .. }) => assert_eq!(actual, field, "{to}"),
                other => panic!("{to}: expected {field} to be refused, got {other:?}"),
            }
        }
    }

    #[test]
    fn references_are_family_slash_variant() {
        assert!(is_theme_reference("nord/dark"));
        assert!(is_theme_reference("solarized-2/light-hc"));
        for bad in [
            "nord",
            "dark",
            "nord/",
            "/dark",
            "nord/dark/x",
            "Nord/dark",
            "nord/da rk",
        ] {
            assert!(!is_theme_reference(bad), "{bad}");
        }
    }

    #[test]
    fn install_replaces_the_same_family_and_uninstall_removes_it() {
        let (_directory, root) = temp_dir();
        let dir = root.join("themes").unwrap();
        let source = root.join("nord.theme.json").unwrap();
        std::fs::write(source.as_std_path(), document(r##""accent": "#88c0d0""##)).unwrap();

        let outcome = install(&dir, &source).unwrap();
        assert!(!outcome.replaced);
        assert_eq!(outcome.family.id, "nord");

        std::fs::write(source.as_std_path(), document(r##""accent": "#81a1c1""##)).unwrap();
        assert!(install(&dir, &source).unwrap().replaced);

        let installed = load_installed(&dir).unwrap();
        assert!(installed.problems.is_empty());
        assert_eq!(installed.families.len(), 1);
        assert_eq!(
            installed.families[0].theme.themes[0]
                .colors
                .accent
                .as_deref(),
            Some("#81a1c1")
        );

        assert!(uninstall(&dir, "nord").unwrap());
        assert!(!uninstall(&dir, "nord").unwrap());
        assert!(load_installed(&dir).unwrap().families.is_empty());
    }

    #[test]
    fn a_refused_install_leaves_the_installed_themes_untouched() {
        let (_directory, root) = temp_dir();
        let dir = root.join("themes").unwrap();
        let source = root.join("nord.json").unwrap();
        std::fs::write(source.as_std_path(), document("")).unwrap();
        install(&dir, &source).unwrap();

        std::fs::write(source.as_std_path(), document(r#""accent": "blue""#)).unwrap();
        assert!(install(&dir, &source).is_err());
        let installed = load_installed(&dir).unwrap();
        assert_eq!(installed.families.len(), 1);
        assert_eq!(installed.families[0].theme.themes[0].colors.accent, None);
    }

    #[test]
    fn a_broken_or_duplicate_file_is_reported_and_the_rest_still_load() {
        let (_directory, root) = temp_dir();
        let dir = root.join("themes").unwrap();
        std::fs::create_dir_all(dir.as_std_path()).unwrap();
        std::fs::write(dir.join("a-nord.json").unwrap().as_std_path(), document("")).unwrap();
        std::fs::write(dir.join("b-copy.json").unwrap().as_std_path(), document("")).unwrap();
        std::fs::write(dir.join("broken.json").unwrap().as_std_path(), "{ nope").unwrap();
        std::fs::write(dir.join("notes.txt").unwrap().as_std_path(), "ignored").unwrap();

        let installed = load_installed(&dir).unwrap();
        assert_eq!(installed.families.len(), 1);
        assert!(installed.families[0].file.as_str().ends_with("a-nord.json"));
        assert_eq!(installed.problems.len(), 2);
        assert!(installed.problems[0].file.as_str().ends_with("b-copy.json"));
        assert!(installed.problems[1].file.as_str().ends_with("broken.json"));

        // A broken file can still be removed by its name, so a user is never stuck with one.
        assert!(uninstall(&dir, "broken").unwrap());
        // And removing a family removes every file that declares it.
        assert!(uninstall(&dir, "nord").unwrap());
        let installed = load_installed(&dir).unwrap();
        assert!(installed.families.is_empty());
        assert!(installed.problems.is_empty());
    }

    #[test]
    fn a_missing_directory_is_simply_empty() {
        let (_directory, root) = temp_dir();
        let installed = load_installed(&root.join("themes").unwrap()).unwrap();
        assert_eq!(installed, InstalledThemes::default());
    }

    #[test]
    fn the_schema_lists_every_colour_key_with_its_pattern() {
        let schema = crate::schema::json_schema_for::<ThemeFile>();
        let colors = &schema["$defs"]["ThemeColors"]["properties"];
        for key in COLOR_KEYS {
            let pattern = colors[key.key]["pattern"].as_str().unwrap_or_else(|| {
                panic!(
                    "`{}` has no pattern in the schema: {}",
                    key.key, colors[key.key]
                )
            });
            assert_eq!(
                pattern,
                if key.translucent {
                    TRANSLUCENT_HEX
                } else {
                    OPAQUE_HEX
                }
            );
        }
        assert_eq!(colors.as_object().unwrap().len(), COLOR_KEYS.len());
    }
}
