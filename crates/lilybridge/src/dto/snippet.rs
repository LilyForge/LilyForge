// SPDX-License-Identifier: MIT OR Apache-2.0

//! The `snippets` domain: wire projections of [`lilyproject::snippet`].

use std::collections::{BTreeMap, BTreeSet};

use lilyproject::snippet as domain;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A snippet scope, in ascending precedence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum SnippetScopeDto {
    /// Shipped read-only definition.
    Builtin,
    /// User definition.
    User,
    /// Workspace definition.
    Workspace,
    /// Project definition.
    Project,
}

impl From<domain::SnippetScope> for SnippetScopeDto {
    fn from(value: domain::SnippetScope) -> Self {
        match value {
            domain::SnippetScope::Builtin => Self::Builtin,
            domain::SnippetScope::User => Self::User,
            domain::SnippetScope::Workspace => Self::Workspace,
            domain::SnippetScope::Project => Self::Project,
        }
    }
}

impl From<SnippetScopeDto> for domain::SnippetScope {
    fn from(value: SnippetScopeDto) -> Self {
        match value {
            SnippetScopeDto::Builtin => Self::Builtin,
            SnippetScopeDto::User => Self::User,
            SnippetScopeDto::Workspace => Self::Workspace,
            SnippetScopeDto::Project => Self::Project,
        }
    }
}

/// A snippet applicability mode.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum SnippetModeDto {
    /// Music expression.
    Music,
    /// Markup expression.
    Markup,
    /// Lyrics.
    Lyrics,
    /// Chord mode.
    Chordmode,
    /// Scheme.
    Scheme,
    /// File top level.
    TopLevel,
}

impl From<domain::SnippetMode> for SnippetModeDto {
    fn from(value: domain::SnippetMode) -> Self {
        match value {
            domain::SnippetMode::Music => Self::Music,
            domain::SnippetMode::Markup => Self::Markup,
            domain::SnippetMode::Lyrics => Self::Lyrics,
            domain::SnippetMode::Chordmode => Self::Chordmode,
            domain::SnippetMode::Scheme => Self::Scheme,
            domain::SnippetMode::TopLevel => Self::TopLevel,
        }
    }
}

impl From<SnippetModeDto> for domain::SnippetMode {
    fn from(value: SnippetModeDto) -> Self {
        match value {
            SnippetModeDto::Music => Self::Music,
            SnippetModeDto::Markup => Self::Markup,
            SnippetModeDto::Lyrics => Self::Lyrics,
            SnippetModeDto::Chordmode => Self::Chordmode,
            SnippetModeDto::Scheme => Self::Scheme,
            SnippetModeDto::TopLevel => Self::TopLevel,
        }
    }
}

/// A Quick Insert group.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum QuickInsertGroupDto {
    /// Articulations and dynamics.
    ArticulationsDynamics,
    /// Slurs, hairpins and other spanners.
    Spanners,
    /// Clefs, keys, time and tuplets.
    Structure,
    /// Lyrics, chords and markup.
    Text,
    /// Contexts and voices.
    ContextsVoices,
    /// Layout and overrides.
    LayoutOverrides,
}

impl From<domain::QuickInsertGroup> for QuickInsertGroupDto {
    fn from(value: domain::QuickInsertGroup) -> Self {
        match value {
            domain::QuickInsertGroup::ArticulationsDynamics => Self::ArticulationsDynamics,
            domain::QuickInsertGroup::Spanners => Self::Spanners,
            domain::QuickInsertGroup::Structure => Self::Structure,
            domain::QuickInsertGroup::Text => Self::Text,
            domain::QuickInsertGroup::ContextsVoices => Self::ContextsVoices,
            domain::QuickInsertGroup::LayoutOverrides => Self::LayoutOverrides,
        }
    }
}

impl From<QuickInsertGroupDto> for domain::QuickInsertGroup {
    fn from(value: QuickInsertGroupDto) -> Self {
        match value {
            QuickInsertGroupDto::ArticulationsDynamics => Self::ArticulationsDynamics,
            QuickInsertGroupDto::Spanners => Self::Spanners,
            QuickInsertGroupDto::Structure => Self::Structure,
            QuickInsertGroupDto::Text => Self::Text,
            QuickInsertGroupDto::ContextsVoices => Self::ContextsVoices,
            QuickInsertGroupDto::LayoutOverrides => Self::LayoutOverrides,
        }
    }
}

/// Optional IDE follow-up carried by snippet data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum SnippetFollowUpDto {
    /// Version-aware catalogue.
    Catalog,
    /// Verified Override Generator.
    OverrideGenerator,
}

impl From<domain::SnippetFollowUp> for SnippetFollowUpDto {
    fn from(value: domain::SnippetFollowUp) -> Self {
        match value {
            domain::SnippetFollowUp::Catalog => Self::Catalog,
            domain::SnippetFollowUp::OverrideGenerator => Self::OverrideGenerator,
        }
    }
}

impl From<SnippetFollowUpDto> for domain::SnippetFollowUp {
    fn from(value: SnippetFollowUpDto) -> Self {
        match value {
            SnippetFollowUpDto::Catalog => Self::Catalog,
            SnippetFollowUpDto::OverrideGenerator => Self::OverrideGenerator,
        }
    }
}

/// One inert snippet template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SnippetDto {
    /// Stable id.
    pub id: String,
    /// Display title.
    pub title: String,
    /// Purpose.
    pub description: String,
    /// Search tags.
    pub tags: Vec<String>,
    /// Monaco snippet body.
    pub body: String,
    /// Applicable modes.
    pub modes: Vec<SnippetModeDto>,
    /// Optional version requirement.
    pub lilypond_version: Option<String>,
    /// Whether insertion is enabled.
    pub enabled: bool,
    /// Quick Insert groups.
    pub quick_insert: Vec<QuickInsertGroupDto>,
    /// Optional authoring handoff.
    pub follow_up: Option<SnippetFollowUpDto>,
}

impl From<&domain::Snippet> for SnippetDto {
    fn from(value: &domain::Snippet) -> Self {
        Self {
            id: value.id.to_string(),
            title: value.title.clone(),
            description: value.description.clone(),
            tags: value.tags.iter().cloned().collect(),
            body: value.body.clone(),
            modes: value.modes.iter().copied().map(Into::into).collect(),
            lilypond_version: value.lilypond_version.clone(),
            enabled: value.enabled,
            quick_insert: value.quick_insert.iter().copied().map(Into::into).collect(),
            follow_up: value.follow_up.map(Into::into),
        }
    }
}

impl TryFrom<SnippetDto> for domain::Snippet {
    type Error = domain::SnippetError;

    fn try_from(value: SnippetDto) -> Result<Self, Self::Error> {
        Ok(Self {
            id: domain::SnippetId::new(value.id)?,
            title: value.title,
            description: value.description,
            tags: value.tags.into_iter().collect::<BTreeSet<_>>(),
            body: value.body,
            modes: value.modes.into_iter().map(Into::into).collect(),
            lilypond_version: value.lilypond_version,
            enabled: value.enabled,
            quick_insert: value.quick_insert.into_iter().map(Into::into).collect(),
            follow_up: value.follow_up.map(Into::into),
        })
    }
}

/// One definition and its precedence state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SnippetDefinitionDto {
    /// Definition.
    pub snippet: SnippetDto,
    /// Owning scope.
    pub scope: SnippetScopeDto,
    /// Whether it wins precedence.
    pub effective: bool,
    /// Higher scope that shadows it.
    pub shadowed_by: Option<SnippetScopeDto>,
}

/// Recovery information for one invalid scope file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SnippetRecoveryDto {
    /// Scope recovered.
    pub scope: SnippetScopeDto,
    /// Preserved invalid original.
    pub preserved: String,
    /// Exact failure.
    pub reason: String,
}

/// `snippets/list` filters.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "kebab-case")]
pub struct SnippetListParamsDto {
    /// Text filter.
    pub text: Option<String>,
    /// Tag filter.
    pub tag: Option<String>,
    /// Mode filter.
    pub mode: Option<SnippetModeDto>,
    /// Scope filter.
    pub scope: Option<SnippetScopeDto>,
    /// Active LilyPond release.
    pub lilypond_version: Option<String>,
    /// Include disabled winners.
    pub include_disabled: bool,
    /// Include shadowed definitions.
    pub include_shadowed: bool,
}

/// `snippets/list` answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SnippetListResultDto {
    /// Matching definitions.
    pub snippets: Vec<SnippetDefinitionDto>,
    /// Invalid files preserved during loading.
    pub recoveries: Vec<SnippetRecoveryDto>,
}

/// `snippets/render` request.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "kebab-case")]
pub struct SnippetRenderParamsDto {
    /// Effective snippet id.
    pub id: String,
    /// Placeholder values keyed by index.
    pub values: BTreeMap<u32, String>,
}

/// One placeholder in preview order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SnippetTabstopDto {
    /// Index, with zero last.
    pub index: u32,
    /// Default or first choice.
    pub default: Option<String>,
    /// Occurrence count.
    pub occurrences: usize,
}

/// `snippets/render` answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SnippetRenderResultDto {
    /// Definition scope.
    pub scope: SnippetScopeDto,
    /// Exact rendered insertion text.
    pub text: String,
    /// Placeholder navigation order.
    pub tabstops: Vec<SnippetTabstopDto>,
}

/// `snippets/validate` request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SnippetValidateParamsDto {
    /// Candidate definition.
    pub snippet: SnippetDto,
}

/// One validation problem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SnippetProblemDto {
    /// Snippet id, when available.
    pub snippet_id: Option<String>,
    /// Invalid field.
    pub field: String,
    /// Byte offset inside that field.
    pub offset: Option<usize>,
    /// Actionable explanation.
    pub message: String,
}

/// `snippets/validate` answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SnippetValidateResultDto {
    /// Whether the candidate is valid.
    pub valid: bool,
    /// All problems.
    pub problems: Vec<SnippetProblemDto>,
    /// Exact rendered preview when valid.
    pub preview: Option<SnippetRenderResultDto>,
}

/// One mutation routed through `snippets/mutate`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "kebab-case")]
pub enum SnippetMutationDto {
    /// Create or update one definition.
    Save {
        /// Editable scope.
        scope: SnippetScopeDto,
        /// Existing id when editing; absent when creating.
        original_id: Option<String>,
        /// New value.
        snippet: SnippetDto,
    },
    /// Delete one definition.
    Delete {
        /// Editable scope.
        scope: SnippetScopeDto,
        /// Id to delete.
        id: String,
    },
    /// Duplicate or promote/copy one definition.
    Copy {
        /// Scope containing the source definition.
        from_scope: SnippetScopeDto,
        /// Source id.
        id: String,
        /// Editable destination scope.
        to_scope: SnippetScopeDto,
        /// New id; absent keeps the source id and intentionally overrides lower scope.
        new_id: Option<String>,
        /// New title; absent keeps the source title.
        title: Option<String>,
    },
    /// Import a portable JSON file selected by the user.
    Import {
        /// Source path.
        source: String,
        /// Editable destination scope.
        scope: SnippetScopeDto,
        /// Explicitly replace matching ids.
        replace: bool,
    },
    /// Export selected ids (or the whole scope) to a user-selected path.
    Export {
        /// Editable source scope.
        scope: SnippetScopeDto,
        /// Empty exports all.
        ids: Vec<String>,
        /// Destination path.
        destination: String,
    },
}

/// `snippets/mutate` answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SnippetMutationResultDto {
    /// Updated full definition list.
    pub list: SnippetListResultDto,
    /// Number imported/exported, when relevant.
    pub transferred: Option<usize>,
    /// Export destination, when relevant.
    pub destination: Option<String>,
}
