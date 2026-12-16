// SPDX-License-Identifier: MIT OR Apache-2.0

//! The `settings` domain: [`SettingsDto`], a projection of
//! [`lilycore::config::Resolution<WorkbenchConfig>`][Resolution].
//!
//! A thin domain: [`crate::config::WorkbenchConfig`] already derives `JsonSchema`, so `SettingsDto`
//! carries it directly instead of re-declaring a mirror type. `ConfigLayer` derives `Serialize`
//! but not `Deserialize` — it is written to `--json` output, never parsed back from it, inside
//! `lilycore` itself — so [`ConfigLayerDto`] mirrors it rather than widening `lilycore`'s own
//! public API just for this crate's convenience. What genuinely needs projecting is *which layer
//! won each setting* — [`Resolution::origins`] already answers that; this module only reshapes it
//! into something with a stable, documented wire form.
//!
//! Three things make this domain a settings surface rather than a dump of configuration: the
//! projected type is the workbench's own rather than `lilycore::config::CoreConfig`, a write names
//! its scope, and the schema is accompanied by a statement of when each setting takes effect.

use lilycore::config::{ConfigLayer, Resolution};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::{AppliesWhen, SettingsScope, WorkbenchConfig};

/// Mirrors [`ConfigLayer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ConfigLayerDto {
    /// The values compiled in.
    Default,
    /// The user's own configuration.
    User,
    /// The workspace's, shared with collaborators.
    Workspace,
    /// The project's, within a workspace.
    Project,
    /// Supplied at run time.
    Runtime,
}

impl From<ConfigLayer> for ConfigLayerDto {
    fn from(layer: ConfigLayer) -> Self {
        match layer {
            ConfigLayer::Default => Self::Default,
            ConfigLayer::User => Self::User,
            ConfigLayer::Workspace => Self::Workspace,
            ConfigLayer::Project => Self::Project,
            ConfigLayer::Runtime => Self::Runtime,
        }
    }
}

/// One setting's winning layer, by its dotted key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SettingOriginDto {
    /// The dotted key, e.g. `log.level`.
    pub key: String,
    /// Which layer supplied the winning value.
    pub layer: ConfigLayerDto,
}

/// The resolved configuration, plus which layer supplied each setting anybody set.
///
/// `value` is a [`WorkbenchConfig`], not a `CoreConfig`: projecting `CoreConfig` would show only
/// `log`, `watcher` and `position_encoding`, because that is the whole of that type. See
/// [`crate::config`] for why the workbench's own type lives there rather than growing `lilycore`'s.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SettingsDto {
    /// The fully resolved value.
    pub value: WorkbenchConfig,
    /// Every setting anybody set, in key order. A key absent here was never overridden and is
    /// [`ConfigLayer::Default`], matching [`Resolution::origin`]'s own fallback.
    pub origins: Vec<SettingOriginDto>,
}

impl SettingsDto {
    /// Project a [`Resolution<WorkbenchConfig>`].
    #[must_use]
    pub fn project(resolution: &Resolution<WorkbenchConfig>) -> Self {
        Self {
            value: resolution.all().value.clone(),
            origins: resolution
                .origins()
                .map(|(key, layer)| SettingOriginDto {
                    key: key.to_owned(),
                    layer: ConfigLayerDto::from(layer),
                })
                .collect(),
        }
    }
}

/// When changing one setting takes effect.
///
/// Carried beside the schema rather than inside it as a custom keyword: a JSON Schema consumer
/// that does not know a vendor extension silently drops it, and this is a fact the form must
/// always be able to show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SettingAppliesDto {
    /// The dotted key.
    pub key: String,
    /// Its class.
    pub applies: AppliesWhen,
    /// Whether only the user can set it, because a project's own configuration may not.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub user_only: bool,
}

/// `settings/schema`'s response: the JSON Schema for [`WorkbenchConfig`] itself, generated the same
/// way `lilyforge config schema` does (`lilycore::config::json_schema_for`: the only source of the
/// settings UI's shape). A schema is already a `Value` with no further structure this crate should
/// impose, so this wraps it in exactly one named field rather than mirroring JSON Schema's own
/// vocabulary into a second Rust type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SettingsSchemaDto {
    /// The JSON Schema document.
    pub schema: serde_json::Value,
    /// When each setting takes effect. Every leaf key of `schema` appears exactly once; a test in
    /// [`crate::config`] fails the build if a setting is added without a class.
    pub applies: Vec<SettingAppliesDto>,
    /// The scopes this application can write to, in ascending precedence — what a "write at this
    /// scope" or "reset at this scope" control offers.
    pub scopes: Vec<String>,
}

/// Parameters for `settings/set`: one dotted key, one new value, at one scope.
///
/// # Why a write names its scope
///
/// `scope` is new. Before it, every write landed in the user layer whatever the settings UI
/// displayed as the origin, because the handler applied to `state.dirs.config_dir` with no layer
/// parameter at all — so "Reset at this scope" and any workspace-level setting were not merely
/// unimplemented but unexpressible. An absent `scope` still means [`SettingsScope::User`], so a
/// request written against the older shape means exactly what it used to.
///
/// `value` is untyped JSON because the settings UI is schema-driven and does not know at compile
/// time which of [`WorkbenchConfig`]'s fields it is setting. A **`null`** value removes the key at
/// that scope — TOML has no null to write, and "reset this setting here" is the operation a user
/// actually wants when they clear a field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SettingsSetParamsDto {
    /// The dotted key, e.g. `log.level`.
    pub key: String,
    /// The new value, or `null` to reset the key at this scope.
    pub value: serde_json::Value,
    /// Which layer to write. Absent means [`SettingsScope::User`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub scope: Option<SettingsScope>,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilycore::config::{resolve, ConfigSources};

    use super::*;

    #[test]
    fn a_default_resolution_has_no_origins() {
        let resolution = resolve::<WorkbenchConfig>(&ConfigSources::new());
        let dto = SettingsDto::project(&resolution);
        assert!(dto.origins.is_empty());
    }

    #[test]
    fn an_overridden_setting_reports_its_layer() {
        let sources = ConfigSources::new().with_override("log.level", "debug");
        let resolution = resolve::<WorkbenchConfig>(&sources);
        let dto = SettingsDto::project(&resolution);
        assert!(dto
            .origins
            .iter()
            .any(|origin| origin.key == "log.level" && origin.layer == ConfigLayerDto::Runtime));
    }
}

/// Parameters for `settings/fonts`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "kebab-case")]
pub struct SettingsFontsParamsDto {
    /// Scan the font folders again instead of answering from this session's first scan — after
    /// the user installs a font while LilyForge is open.
    pub refresh: bool,
}

/// `settings/fonts`: the font families installed on this computer, for the editor font setting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SettingsFontsDto {
    /// Every installed family, sorted by name without regard to case. Empty on a machine with no
    /// readable fonts, which is an answer, not an error.
    pub families: Vec<FontFamilyDto>,
}

/// One installed font family. Mirrors [`lilycore::fonts::FontFamily`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct FontFamilyDto {
    /// The family name, as `editor.font-family` names it.
    pub name: String,
    /// Whether the family declares, or measures as, fixed-pitch Latin text — what code needs to
    /// keep indentation aligned.
    pub monospaced: bool,
    /// Whether a monospaced face of the family has OpenType ligature features.
    pub ligatures: bool,
}

impl From<lilycore::fonts::FontFamily> for FontFamilyDto {
    fn from(family: lilycore::fonts::FontFamily) -> Self {
        Self {
            name: family.name,
            monospaced: family.monospaced,
            ligatures: family.ligatures,
        }
    }
}
