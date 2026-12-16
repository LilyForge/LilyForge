// SPDX-License-Identifier: MIT OR Apache-2.0

//! The `preview` domain: what drawing a score's pages needs beyond the pages themselves.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Parameters for `preview/fonts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PreviewFontsParamsDto {
    /// `font-family` values as they appear in a score's SVG output: font names, `LilyPond`'s
    /// logical families such as `LilyPond Serif`, or comma-separated lists of them.
    pub families: Vec<String>,
}

/// `preview/fonts`: the font files for those of the families a renderer cannot find by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PreviewFontsDto {
    /// Up to four faces per family. An installed font, drawn by name, has none, and neither has a
    /// family nothing was found for.
    pub faces: Vec<PreviewFontFaceDto>,
}

/// One face of one family, with the font file's own bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PreviewFontFaceDto {
    /// The family as it was asked for.
    pub family: String,
    /// The CSS weight: 400 is regular, 700 bold.
    pub weight: u16,
    /// Whether the face is italic or oblique.
    pub italic: bool,
    /// The OpenType or TrueType file, base64-encoded.
    pub bytes_base64: String,
}
