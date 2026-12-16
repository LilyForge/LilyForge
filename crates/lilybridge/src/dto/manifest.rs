// SPDX-License-Identifier: MIT OR Apache-2.0

//! The `manifest` domain: `lilyforge.toml` as a structured, validated, **losslessly editable**
//! document.
//!
//! # The one rule this domain must not break
//!
//! The UI never regenerates the whole manifest from a reduced DTO and erases hand-written content.
//! So [`ManifestWriteParamsDto`] does not carry a document — it carries the fields the structured
//! editor understands, and [`lilyproject::manifest::Manifest::write`] merges them into the user's
//! existing text through `toml_edit`, preserving comments, key order and keys from a newer
//! LilyForge. A round-trip through this domain with nothing changed produces a byte-identical file
//! for everything but the values that genuinely differ.
//!
//! # Why the raw text comes back too
//!
//! The manifest stays editable in Monaco, and the structured form and the raw buffer share one
//! file. A client that has both open needs the exact text the structured view was built from in
//! order to detect a conflict rather than overwrite one.

use lilyproject::manifest::{Manifest, ManifestEntry, ManifestValue, ProfileSpec};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::dto::diagnostic::DiagnosticDto;

/// One `[[entry]]` table. Mirrors [`ManifestEntry`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ManifestEntryDto {
    /// Where the entry file is, relative to the project root.
    pub path: String,
    /// Its display name.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub name: Option<String>,
    /// Whether this is the project's default entry point.
    #[serde(default)]
    pub default: bool,
    /// What kind of output it produces. A **manifest version 2** key: writing one raises the file's
    /// declared version, and leaving it absent does not.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub role: Option<String>,
}

impl From<&ManifestEntry> for ManifestEntryDto {
    fn from(entry: &ManifestEntry) -> Self {
        Self {
            path: entry.path.to_string(),
            name: entry.name.clone(),
            default: entry.default,
            role: entry.role.as_ref().map(ToString::to_string),
        }
    }
}

impl From<&ManifestEntryDto> for ManifestEntry {
    fn from(entry: &ManifestEntryDto) -> Self {
        Self {
            path: camino::Utf8PathBuf::from(&entry.path),
            name: entry.name.clone(),
            default: entry.default,
            role: entry
                .role
                .as_deref()
                .map(lilyproject::manifest::TargetRole::parse),
        }
    }
}

/// One `[build.profiles.<name>]` table. Mirrors [`ProfileSpec`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ProfileSpecDto {
    /// The profile's name — the table key, carried inside the value so that a client can render a
    /// list without turning a map into pairs.
    pub name: String,
    /// Output formats requested, e.g. `["svg"]`.
    #[serde(default)]
    pub formats: Vec<String>,
    /// The backend, when the manifest names one.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub backend: Option<String>,
    /// `-d` options, as the TOML scalars the manifest wrote. Untyped JSON, because the set of
    /// options is whatever the installed LilyPond accepts and `lilyproject` deliberately does not
    /// validate them — `lilybuild::BuildProfile::from_spec` does, against a real toolchain.
    #[serde(default)]
    pub options: serde_json::Map<String, serde_json::Value>,
}

/// The whole manifest, structured.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ManifestDto {
    /// `project.name`.
    pub name: String,
    /// `project.title`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub title: Option<String>,
    /// `project.composer`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub composer: Option<String>,
    /// `project.description`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub description: Option<String>,
    /// `project.tags`.
    #[serde(default)]
    pub tags: Vec<String>,
    /// `lilypond.version`, as its own spelling (`newest`, `2.26.0`, `>=2.24`).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub lilypond_version: Option<String>,
    /// Every `[[entry]]`, in manifest order.
    #[serde(default)]
    pub entries: Vec<ManifestEntryDto>,
    /// `include.paths`.
    #[serde(default)]
    pub include_paths: Vec<String>,
    /// `build.output-dir`.
    pub output_dir: String,
    /// `build.default-profile`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub default_profile: Option<String>,
    /// Every `[build.profiles.<name>]`, in name order.
    #[serde(default)]
    pub profiles: Vec<ProfileSpecDto>,
    /// `files.exclude`.
    #[serde(default)]
    pub exclude: Vec<String>,
    /// `files.include-hidden`.
    #[serde(default)]
    pub include_hidden: bool,
}

impl From<&Manifest> for ManifestDto {
    fn from(manifest: &Manifest) -> Self {
        Self {
            name: manifest.name().to_owned(),
            title: manifest.title().map(str::to_owned),
            composer: manifest.composer().map(str::to_owned),
            description: manifest.description().map(str::to_owned),
            tags: manifest.tags().to_vec(),
            // The **declared** value, not the effective one. Reporting `Some("newest")` for a
            // manifest with no `[lilypond]` section made a round trip through the structured
            // editor materialise that section into the file — a key the user never wrote,
            // appearing because they opened a form.
            lilypond_version: manifest
                .declared_lilypond_requirement()
                .map(ToString::to_string),
            entries: manifest
                .entries()
                .iter()
                .map(ManifestEntryDto::from)
                .collect(),
            include_paths: manifest
                .include_paths()
                .iter()
                .map(ToString::to_string)
                .collect(),
            output_dir: manifest.output_dir().to_string(),
            default_profile: manifest.default_profile().map(str::to_owned),
            profiles: manifest
                .profiles()
                .iter()
                .map(|(name, spec)| ProfileSpecDto {
                    name: name.clone(),
                    formats: spec.formats.clone(),
                    backend: spec.backend.clone(),
                    options: spec
                        .options
                        .iter()
                        .map(|(key, value)| (key.clone(), manifest_value_to_json(value)))
                        .collect(),
                })
                .collect(),
            exclude: manifest.exclude_patterns().to_vec(),
            include_hidden: manifest.include_hidden(),
        }
    }
}

/// A [`ManifestValue`] as untyped JSON.
fn manifest_value_to_json(value: &ManifestValue) -> serde_json::Value {
    match value {
        ManifestValue::String(text) => serde_json::Value::String(text.clone()),
        ManifestValue::Integer(number) => serde_json::Value::from(*number),
        ManifestValue::Float(number) => serde_json::Value::from(*number),
        ManifestValue::Boolean(flag) => serde_json::Value::Bool(*flag),
    }
}

/// Untyped JSON as a [`ManifestValue`].
///
/// A value TOML cannot express — an array, a nested object, `null` — is refused rather than
/// flattened into something else: a `-d` option is a scalar, and silently coercing one would write
/// a manifest that says something the user did not.
///
/// # Errors
///
/// A message naming the key, for the caller to attach to its own refusal.
pub fn json_to_manifest_value(
    key: &str,
    value: &serde_json::Value,
) -> Result<ManifestValue, String> {
    match value {
        serde_json::Value::String(text) => Ok(ManifestValue::String(text.clone())),
        serde_json::Value::Bool(flag) => Ok(ManifestValue::Boolean(*flag)),
        serde_json::Value::Number(number) => number
            .as_i64()
            .map(ManifestValue::Integer)
            .or_else(|| number.as_f64().map(ManifestValue::Float))
            .ok_or_else(|| format!("`{key}` is out of range")),
        _ => Err(format!(
            "`{key}` must be a string, number or boolean; a `-d` option is a scalar"
        )),
    }
}

/// Turn a [`ProfileSpecDto`] back into the domain type.
///
/// # Errors
///
/// The first option value TOML cannot express, naming its key.
pub fn profile_spec(spec: &ProfileSpecDto) -> Result<ProfileSpec, String> {
    let mut options = std::collections::BTreeMap::new();
    for (key, value) in &spec.options {
        options.insert(
            key.clone(),
            json_to_manifest_value(&format!("{}.{key}", spec.name), value)?,
        );
    }
    Ok(ProfileSpec {
        formats: spec.formats.clone(),
        backend: spec.backend.clone(),
        options,
    })
}

/// `manifest/read`'s response.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ManifestReadResultDto {
    /// The structured form.
    pub manifest: ManifestDto,
    /// The exact text on disk, so a client holding both views can detect a conflict rather than
    /// overwrite one. Empty for a project with no `lilyforge.toml` yet.
    pub text: String,
    /// Whether the manifest was synthesised because there is no file.
    pub synthetic: bool,
    /// Whether the file declares a version newer than this build models, so known keys are honoured
    /// and unknown ones preserved verbatim.
    pub degraded: bool,
    /// The version the file declares.
    pub version: u32,
    /// The version writing the current content would produce — higher than `version` only when the
    /// structured editor has introduced a key that needs a newer format.
    pub required_version: u32,
    /// Where the file is (or would be).
    pub path: String,
    /// Every defect parsing found. A manifest with a defect still parses; each field takes its
    /// default and the defect is reported here.
    pub diagnostics: Vec<DiagnosticDto>,
}

/// Parameters for `manifest/write`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ManifestWriteParamsDto {
    /// The structured form to write.
    pub manifest: ManifestDto,
    /// The text the client's structured view was built from, for conflict detection. When it does
    /// not match what is on disk now, the write is refused and the caller re-reads — the same
    /// external-change model an editor buffer already uses. Absent skips the check, which is what
    /// a headless caller writing a fresh manifest does.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub base_text: Option<String>,
}

/// `manifest/write`'s response.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ManifestWriteResultDto {
    /// The manifest as it now stands on disk, re-read and re-validated — never the client's own
    /// input echoed back.
    pub result: ManifestReadResultDto,
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn an_entry_round_trips_through_its_dto_including_its_role() {
        let entry = ManifestEntry {
            path: camino::Utf8PathBuf::from("parts/violin.ly"),
            name: Some("Violin part".to_owned()),
            default: false,
            role: Some(lilyproject::manifest::TargetRole::Part),
        };
        let dto = ManifestEntryDto::from(&entry);
        assert_eq!(dto.role.as_deref(), Some("part"));
        assert_eq!(ManifestEntry::from(&dto), entry);
    }

    #[test]
    fn an_unrecognised_role_survives_the_round_trip_verbatim() {
        let dto = ManifestEntryDto {
            path: "reduction.ly".to_owned(),
            name: None,
            default: false,
            role: Some("klavierauszug".to_owned()),
        };
        let entry = ManifestEntry::from(&dto);
        assert_eq!(
            ManifestEntryDto::from(&entry).role.as_deref(),
            Some("klavierauszug")
        );
    }

    #[test]
    fn an_option_value_toml_cannot_express_is_refused_by_name() {
        let error = json_to_manifest_value("draft.point-and-click", &serde_json::json!([1, 2]))
            .unwrap_err();
        assert!(error.contains("draft.point-and-click"), "{error}");
        assert!(json_to_manifest_value("k", &serde_json::json!(null)).is_err());
        assert!(json_to_manifest_value("k", &serde_json::json!(true)).is_ok());
        assert!(json_to_manifest_value("k", &serde_json::json!(1.5)).is_ok());
        assert!(json_to_manifest_value("k", &serde_json::json!("x")).is_ok());
    }
}
