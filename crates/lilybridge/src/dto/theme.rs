// SPDX-License-Identifier: MIT OR Apache-2.0

//! The `themes` domain: installed colour themes, projected from [`crate::theme`].

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::theme::ThemeBase;

/// One installed theme: a single variant of an installed family, which is what a picker offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct InstalledThemeDto {
    /// `family/variant`: what the `appearance.theme` setting names this theme by.
    pub id: String,
    /// The family's id.
    pub family: String,
    /// The family's name.
    pub family_name: String,
    /// This variant's name.
    pub name: String,
    /// Who made the family.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// The built-in theme it is layered over.
    pub base: ThemeBase,
    /// The CSS custom properties it sets, by property name (`--color-accent`), each a lowercase
    /// `#rrggbb` or `#rrggbbaa`. Only the ones the theme sets; the rest are its base's.
    pub properties: BTreeMap<String, String>,
}

/// A file in the themes directory that could not be used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ThemeProblemDto {
    /// The file.
    pub file: String,
    /// The file's name without `.json`, when that is a theme id: what `themes/uninstall` accepts to
    /// remove it. A file named otherwise has to be removed by hand from the themes directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Why it could not be used.
    pub message: String,
}

/// `themes/list` answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ThemeListResultDto {
    /// Every installed theme, families ordered by name and variants in their file's order.
    pub themes: Vec<InstalledThemeDto>,
    /// The files that could not be used.
    pub problems: Vec<ThemeProblemDto>,
    /// The directory installed themes are kept in.
    pub directory: String,
}

/// `themes/install` request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ThemeInstallParamsDto {
    /// The absolute path of the theme file to install.
    pub source: String,
}

/// `themes/install` answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ThemeInstallResultDto {
    /// The installed themes, after the install.
    pub list: ThemeListResultDto,
    /// The installed family's name.
    pub family_name: String,
    /// The ids of the themes it installed, in its file's order.
    pub installed: Vec<String>,
    /// Whether it replaced a family with the same id.
    pub replaced: bool,
}

/// `themes/uninstall` request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ThemeUninstallParamsDto {
    /// The family's id, or a problem file's [`ThemeProblemDto::id`].
    pub id: String,
}

/// `themes/uninstall` answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ThemeUninstallResultDto {
    /// The installed themes, after the removal.
    pub list: ThemeListResultDto,
    /// Whether anything was removed.
    pub removed: bool,
}
