// SPDX-License-Identifier: MIT OR Apache-2.0

//! The `catalog` domain: the version-matched grob, interface, context and property database, made
//! askable.
//!
//! A projection of [`lilyparse::builtins::catalog`], which owns the search and the detail views.
//! Every answer carries the LilyPond release it describes, because the same question has different
//! answers in 2.24 and 2.26 and a catalogue that does not say which it means will eventually be
//! wrong in silence.

use lilyparse::builtins::catalog::{
    CatalogEntry, CatalogKind, ContextDetail, GrobDetail, InterfaceDetail, PropertyDefault,
    PropertyDetail,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Which kind of thing an entry describes. Mirrors [`CatalogKind`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum CatalogKindDto {
    /// A graphical object.
    Grob,
    /// A grob interface.
    Interface,
    /// A context type.
    Context,
    /// A grob property.
    Property,
}

impl From<CatalogKind> for CatalogKindDto {
    fn from(kind: CatalogKind) -> Self {
        match kind {
            CatalogKind::Grob => Self::Grob,
            CatalogKind::Interface => Self::Interface,
            CatalogKind::Context => Self::Context,
            CatalogKind::Property => Self::Property,
        }
    }
}

impl From<CatalogKindDto> for CatalogKind {
    fn from(kind: CatalogKindDto) -> Self {
        match kind {
            CatalogKindDto::Grob => Self::Grob,
            CatalogKindDto::Interface => Self::Interface,
            CatalogKindDto::Context => Self::Context,
            CatalogKindDto::Property => Self::Property,
        }
    }
}

/// One search result row. Mirrors [`CatalogEntry`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct CatalogEntryDto {
    /// What it is.
    pub kind: CatalogKindDto,
    /// Its canonical name, exactly as LilyPond spells it.
    pub name: String,
    /// A one-line summary. Empty when the database carries none — never invented.
    pub summary: String,
}

impl From<&CatalogEntry> for CatalogEntryDto {
    fn from(entry: &CatalogEntry) -> Self {
        Self {
            kind: CatalogKindDto::from(entry.kind),
            name: entry.name.clone(),
            summary: entry.summary.clone(),
        }
    }
}

/// Parameters for `catalog/search`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct CatalogSearchParamsDto {
    /// What to look for, case-insensitively. Empty lists everything, which is a catalogue panel's
    /// initial state.
    #[serde(default)]
    pub text: String,
    /// Restrict to one kind.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub kind: Option<CatalogKindDto>,
    /// Restrict to the properties one grob accepts — the "click from a selected grob to its
    /// supported property catalog" route, and the completion source for the trace and override
    /// fields.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub grob: Option<String>,
    /// At most this many results.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub limit: Option<usize>,
    /// Which LilyPond release to answer for, as `major.minor.patch`. Absent uses the active
    /// toolchain's version, which is what makes the catalogue *version-aware* rather than merely
    /// version-stamped.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub version: Option<String>,
}

/// `catalog/search`'s response.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct CatalogSearchResultDto {
    /// The release this answer describes.
    pub version: String,
    /// Whether that is the version that was asked for. `false` means the nearest embedded database
    /// was used instead — an honest approximation, stated rather than hidden.
    pub exact_version: bool,
    /// The matches, ranked.
    pub entries: Vec<CatalogEntryDto>,
    /// How many matched before `limit` truncated the list, so a panel can say "showing 50 of 812".
    pub total: usize,
}

/// One property's default on one grob. Mirrors [`PropertyDefault`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PropertyDefaultDto {
    /// The property name.
    pub name: String,
    /// The default, rendered close to Scheme's own printed form — a user reading this is reading
    /// LilyPond, and `(-0.2 . 0.0)` is what they will type back.
    pub value: String,
    /// Whether the default is computed at engrave time by a procedure rather than being a literal.
    /// The difference between a property a user can reason about statically and one they cannot.
    pub is_callback: bool,
}

impl From<&PropertyDefault> for PropertyDefaultDto {
    fn from(default: &PropertyDefault) -> Self {
        Self {
            name: default.name.clone(),
            value: default.value.clone(),
            is_callback: default.is_callback,
        }
    }
}

/// Everything known about one grob. Mirrors [`GrobDetail`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct GrobDetailDto {
    /// Its canonical name.
    pub name: String,
    /// `Item`, `Spanner`, or a specialisation.
    pub class: String,
    /// Its documentation, verbatim from the installation.
    pub description: String,
    /// Every interface it declares.
    pub interfaces: Vec<String>,
    /// Every property it has a default for, with that default.
    pub properties: Vec<PropertyDefaultDto>,
    /// Every property it accepts — the interface closure, which is what `\override` takes and
    /// therefore what completion offers.
    pub accepts: Vec<String>,
}

/// Everything known about one grob property. Mirrors [`PropertyDetail`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PropertyDetailDto {
    /// The property name.
    pub name: String,
    /// Its declared type predicate.
    pub type_predicate: String,
    /// Its documentation, verbatim.
    pub description: String,
    /// Every interface that bundles it.
    pub interfaces: Vec<String>,
    /// Every grob that carries a default for it.
    pub grobs: Vec<String>,
}

impl From<&PropertyDetail> for PropertyDetailDto {
    fn from(detail: &PropertyDetail) -> Self {
        Self {
            name: detail.name.clone(),
            type_predicate: detail.type_predicate.clone(),
            description: detail.description.clone(),
            interfaces: detail.interfaces.clone(),
            grobs: detail.grobs.clone(),
        }
    }
}

/// Everything known about one interface. Mirrors [`InterfaceDetail`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct InterfaceDetailDto {
    /// The interface name.
    pub name: String,
    /// Its documentation, verbatim.
    pub description: String,
    /// The properties it bundles.
    pub properties: Vec<String>,
    /// Every grob that declares it.
    pub grobs: Vec<String>,
}

impl From<&InterfaceDetail> for InterfaceDetailDto {
    fn from(detail: &InterfaceDetail) -> Self {
        Self {
            name: detail.name.clone(),
            description: detail.description.clone(),
            properties: detail.properties.clone(),
            grobs: detail.grobs.clone(),
        }
    }
}

/// Everything known about one context type. Mirrors [`ContextDetail`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ContextDetailDto {
    /// The context name.
    pub name: String,
    /// Its documentation, verbatim.
    pub description: String,
    /// Other names it also accepts commands for.
    pub aliases: Vec<String>,
    /// The context types it can directly contain.
    pub accepts: Vec<String>,
    /// The context created implicitly when music appears without a `\new`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub default_child: Option<String>,
}

impl From<&ContextDetail> for ContextDetailDto {
    fn from(detail: &ContextDetail) -> Self {
        Self {
            name: detail.name.clone(),
            description: detail.description.clone(),
            aliases: detail.aliases.clone(),
            accepts: detail.accepts.clone(),
            default_child: detail.default_child.clone(),
        }
    }
}

/// Parameters for `catalog/entry`: one name, one kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct CatalogEntryParamsDto {
    /// Which kind of thing to describe.
    pub kind: CatalogKindDto,
    /// Its canonical name.
    pub name: String,
    /// Which LilyPond release to answer for. Absent uses the active toolchain's version.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub version: Option<String>,
}

/// `catalog/entry`'s response: exactly one of the four detail shapes, or none.
///
/// Four optional fields rather than an untagged union, because a JSON Schema — and therefore the
/// generated TypeScript — describes a named object far better than a four-way `anyOf`, matching
/// this crate's own convention for every other domain root.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct CatalogEntryResultDto {
    /// The release this answer describes.
    pub version: String,
    /// Whether that is the version that was asked for.
    pub exact_version: bool,
    /// Set when `kind` was `grob` and the name is one.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub grob: Option<GrobDetailDto>,
    /// Set when `kind` was `property` and the name is one.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub property: Option<PropertyDetailDto>,
    /// Set when `kind` was `interface` and the name is one.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub interface: Option<InterfaceDetailDto>,
    /// Set when `kind` was `context` and the name is one.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub context: Option<ContextDetailDto>,
}

impl CatalogEntryResultDto {
    /// Whether the name was found at all.
    #[must_use]
    pub const fn is_known(&self) -> bool {
        self.grob.is_some()
            || self.property.is_some()
            || self.interface.is_some()
            || self.context.is_some()
    }
}

/// Project a [`GrobDetail`] together with the property names the grob accepts.
#[must_use]
pub fn grob_detail(detail: &GrobDetail, accepts: Vec<String>) -> GrobDetailDto {
    GrobDetailDto {
        name: detail.name.clone(),
        class: detail.class.clone(),
        description: detail.description.clone(),
        interfaces: detail.interfaces.clone(),
        properties: detail
            .properties
            .iter()
            .map(PropertyDefaultDto::from)
            .collect(),
        accepts,
    }
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn a_kind_round_trips_through_its_dto() {
        for kind in CatalogKind::ALL {
            assert_eq!(CatalogKind::from(CatalogKindDto::from(kind)), kind);
        }
    }

    #[test]
    fn an_empty_entry_result_reports_that_nothing_was_found() {
        assert!(!CatalogEntryResultDto::default().is_known());
    }
}
