// SPDX-License-Identifier: MIT OR Apache-2.0

//! `lilyforge/workspaceSearch`: regex search across every file this workspace's own open projects
//! index — genuinely new logic, not a projection of anything `lilyparse`/`lilybuild` already
//! compute, since nothing below this crate has ever needed to search file *content*, only parse it.
//!
//! Matched one line at a time, never against a whole file as one contiguous string — a large
//! score's own content is never materialised as a single allocation just to run a pattern over
//! it, and a match therefore never spans a line break (the same limitation every mainstream
//! editor's own "find in files" has by default).

use std::collections::HashSet;

use lilycore::cancel::CancellationToken;
use lilycore::span::{TextRange, TextSize};

use crate::negotiate;
use crate::server::LanguageServer;

/// The largest number of matches one search returns. Past this, [`WorkspaceSearchResult::truncated`]
/// is set and the search stops rather than continuing to build a result no results list could
/// usefully render at once.
const MAX_MATCHES: usize = 1000;

/// `lilyforge/workspaceSearch`'s request parameters.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceSearchParams {
    /// The search query — a literal string unless `is_regex` is set.
    pub query: String,
    /// Whether `query` is a regular expression (`regex` crate syntax), or a literal string to
    /// search for verbatim (escaped internally via `regex::escape` either way, so a literal
    /// search can contain any character with no special meaning of its own).
    #[serde(default)]
    pub is_regex: bool,
    /// Whether matching is case-sensitive. Defaults to `false` — case-insensitive, matching every
    /// mainstream editor's own default for find-in-files.
    #[serde(default)]
    pub case_sensitive: bool,
}

/// One match.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceSearchMatch {
    /// The file the match is in.
    pub uri: lsp_types::Uri,
    /// The match's own range within it.
    pub range: lsp_types::Range,
    /// The full text of the line the match is on — a results list can show it without a second
    /// round trip back into the file to re-read context.
    pub line_text: String,
    /// Revision of the complete searched text, including unsaved overlays.
    pub revision: String,
}

/// `lilyforge/workspaceSearch`'s response.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceSearchResult {
    /// Every match found, in the order projects and files were visited — not sorted or ranked,
    /// since this crate has no basis to prefer one file's matches over another's.
    pub matches: Vec<WorkspaceSearchMatch>,
    /// `true` when the search stopped at `MAX_MATCHES` (this module's own, 1000) rather than
    /// exhausting every file.
    #[serde(default)]
    pub truncated: bool,
    /// `Some` when `params.query` did not compile as a regular expression (only possible with
    /// `is_regex: true`) — the compiler's own message, so a malformed pattern is reported
    /// honestly rather than silently returning zero matches indistinguishable from "no matches
    /// found."
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub error: Option<String>,
}

impl LanguageServer {
    /// `lilyforge/workspaceSearch`: `params.query` against every file every open project's own
    /// [`lilyproject::index::ProjectIndex::files`] lists — every file the project scan already
    /// found, whether or not any editor tab has it open ([`lilycore::vfs::Vfs::contents`] returns
    /// the live overlay when a tab does, and the on-disk content the scan itself already read
    /// into the `Vfs` otherwise). A file shared by more than one open project (a workspace with
    /// overlapping roots) is searched once, not once per project.
    ///
    /// `None` only when this session has not yet negotiated a position encoding (`initialize` has
    /// not run) — matching every other query method in this crate.
    #[must_use]
    pub fn workspace_search(
        &self,
        params: WorkspaceSearchParams,
        token: &CancellationToken,
    ) -> Option<WorkspaceSearchResult> {
        let encoding = self.position_encoding()?;
        let WorkspaceSearchParams {
            query,
            is_regex,
            case_sensitive,
        } = params;
        if query.is_empty() {
            return Some(WorkspaceSearchResult::default());
        }

        let pattern = if is_regex {
            query
        } else {
            regex::escape(&query)
        };
        let regex = match regex::RegexBuilder::new(&pattern)
            .case_insensitive(!case_sensitive)
            .build()
        {
            Ok(regex) => regex,
            Err(error) => {
                return Some(WorkspaceSearchResult {
                    error: Some(error.to_string()),
                    ..WorkspaceSearchResult::default()
                });
            }
        };

        let mut result = WorkspaceSearchResult::default();
        let mut visited = HashSet::new();

        'search: for project in self.workspace.projects() {
            for file in project.index().files() {
                if token.check().is_err() {
                    break 'search;
                }
                if !visited.insert(file.path.clone()) {
                    continue;
                }
                let Some(file_id) = self.workspace.vfs().existing_file_id(&file.path) else {
                    continue;
                };
                let Ok(text) = self.workspace.vfs().contents(file_id) else {
                    continue;
                };
                let Ok(uri) = negotiate::vfs_path_to_uri(&file.path) else {
                    continue;
                };

                let revision = lilyparse::transform::revision(&text.to_string());
                for line in 0..text.line_index().line_count() {
                    let Some(line_range) = text.line_index().line_range(line) else {
                        continue;
                    };
                    let Some(line_text) = text.slice(line_range) else {
                        continue;
                    };
                    for found in regex.find_iter(&line_text) {
                        if result.matches.len() >= MAX_MATCHES {
                            result.truncated = true;
                            break 'search;
                        }
                        let Some(match_range) = absolute_range(line_range, found) else {
                            continue;
                        };
                        let Some(range) =
                            negotiate::text_range_to_lsp_range(&text, match_range, encoding)
                        else {
                            continue;
                        };
                        result.matches.push(WorkspaceSearchMatch {
                            uri: uri.clone(),
                            revision: revision.clone(),
                            range,
                            line_text: line_text.clone(),
                        });
                    }
                }
            }
        }

        Some(result)
    }
}

/// `found`'s byte range, local to the line it was matched in, translated into `line_range`'s own
/// document-wide coordinate space.
fn absolute_range(line_range: TextRange, found: regex::Match<'_>) -> Option<TextRange> {
    let start = TextSize::from_usize(found.start())
        .and_then(|offset| line_range.start().checked_add(offset))?;
    let end = TextSize::from_usize(found.end())
        .and_then(|offset| line_range.start().checked_add(offset))?;
    TextRange::new(start, end).ok()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilycore::vfs::{Vfs, VfsPath};
    use lilyproject::model::OpenOptions;

    use super::*;
    use crate::server::ServerConfig;
    use crate::test_support;

    fn server_with_project(files: &[(&str, &str)]) -> LanguageServer {
        let (vfs, fs) = Vfs::in_memory();
        let root = VfsPath::new("/proj").unwrap();
        for (name, content) in files {
            fs.insert_str(VfsPath::new(format!("/proj/{name}")).unwrap(), content);
        }
        let mut server = LanguageServer::new(vfs, ServerConfig::default());
        server
            .initialize(test_support::fake_initialize_params())
            .unwrap();
        server.initialized();
        let token = CancellationToken::new();
        server
            .workspace
            .add_project_with_options(
                &root,
                &OpenOptions {
                    scan_content: true,
                    ..OpenOptions::default()
                },
                &token,
            )
            .unwrap();
        server
    }

    fn params(query: &str) -> WorkspaceSearchParams {
        WorkspaceSearchParams {
            query: query.to_owned(),
            is_regex: false,
            case_sensitive: false,
        }
    }

    #[test]
    fn finds_a_literal_match_across_every_indexed_file_not_only_open_ones() {
        let server = server_with_project(&[
            ("main.ly", "melody = { c4 d4 }\n"),
            ("part.ly", "harmony = { e4 f4 }\n"),
        ]);
        let token = CancellationToken::new();

        let result = server
            .workspace_search(params("melody"), &token)
            .expect("initialized");

        assert_eq!(result.matches.len(), 1, "{result:?}");
        assert!(result.matches[0].uri.as_str().ends_with("main.ly"));
        assert_eq!(result.matches[0].line_text, "melody = { c4 d4 }");
        assert!(!result.truncated);
        assert!(result.error.is_none());
    }

    #[test]
    fn is_case_insensitive_by_default_and_honours_case_sensitive() {
        let server = server_with_project(&[("main.ly", "Melody = { c4 }\n")]);
        let token = CancellationToken::new();

        let insensitive = server
            .workspace_search(params("melody"), &token)
            .expect("initialized");
        assert_eq!(insensitive.matches.len(), 1, "{insensitive:?}");

        let sensitive = server
            .workspace_search(
                WorkspaceSearchParams {
                    query: "melody".to_owned(),
                    is_regex: false,
                    case_sensitive: true,
                },
                &token,
            )
            .expect("initialized");
        assert!(sensitive.matches.is_empty(), "{sensitive:?}");
    }

    #[test]
    fn a_literal_query_is_escaped_rather_than_interpreted_as_a_pattern() {
        let server = server_with_project(&[("main.ly", "% a\\.b comment\n{ c4 }\n")]);
        let token = CancellationToken::new();

        let result = server
            .workspace_search(params("a\\.b"), &token)
            .expect("initialized");

        assert_eq!(result.matches.len(), 1, "{result:?}");
    }

    #[test]
    fn regex_syntax_is_honoured_when_is_regex_is_set() {
        let server = server_with_project(&[("main.ly", "melody = { c4 d4 e4 }\n")]);
        let token = CancellationToken::new();

        let result = server
            .workspace_search(
                WorkspaceSearchParams {
                    query: r"[a-g]4".to_owned(),
                    is_regex: true,
                    case_sensitive: false,
                },
                &token,
            )
            .expect("initialized");

        assert_eq!(result.matches.len(), 3, "{result:?}");
    }

    #[test]
    fn a_malformed_regex_is_reported_honestly_rather_than_returning_zero_matches_silently() {
        let server = server_with_project(&[("main.ly", "{ c4 }\n")]);
        let token = CancellationToken::new();

        let result = server
            .workspace_search(
                WorkspaceSearchParams {
                    query: "(unclosed".to_owned(),
                    is_regex: true,
                    case_sensitive: false,
                },
                &token,
            )
            .expect("initialized");

        assert!(result.matches.is_empty());
        assert!(result.error.is_some(), "{result:?}");
    }

    #[test]
    fn an_empty_query_returns_no_matches_and_no_error() {
        let server = server_with_project(&[("main.ly", "{ c4 }\n")]);
        let token = CancellationToken::new();

        let result = server
            .workspace_search(params(""), &token)
            .expect("initialized");

        assert!(result.matches.is_empty());
        assert!(result.error.is_none());
    }
}
