// SPDX-License-Identifier: MIT OR Apache-2.0

//! `lilyforge/grob/*`: **reserved, not implemented**.
//!
//! `docs/ARCHITECTURE.md` §3.7's committed dependency list fixes `lilyls` at exactly `lilycore`,
//! `lilyparse`, `lilybuild`, `lilyproject` — `groblens` and `grobtrace` are not in it. A real
//! grob-query handler needs data only those crates can produce; answering without them would mean
//! either fabricating data or adding a dependency the architecture does not permit. The namespace
//! is declared, and its shape sketched in `docs/LSP-EXTENSIONS.md`, as a forward declaration for
//! the day a real handler can be honest; this module's only job is to make calling it answer with a
//! real, typed "not yet available" — never silently, never with an unknown- method error, and never
//! with fabricated grob data.

use crate::server::LanguageServer;

/// `lilyforge/grob/query`'s request parameters, sketched to the shape `docs/LSP-EXTENSIONS.md`
/// reserves — a source position, the natural query a future grob inspector would take, mirroring
/// [`crate::extensions::point_and_click::PointAndClickParams::SourceToRegions`]'s own shape so a
/// future real implementation has the least new surface to add.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrobQueryParams {
    /// The document the position is in.
    pub text_document: lsp_types::TextDocumentIdentifier,
    /// The position to query a grob at.
    pub position: lsp_types::Position,
}

/// `lilyforge/grob/query`'s response: a real, typed enum with exactly one variant today — not an
/// `Option` or an error, since neither conveys "this will exist" as precisely as a named variant
/// does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum GrobQueryResult {
    /// The namespace is reserved; no `groblens`/`grobtrace` dependency exists yet to answer this
    /// honestly. Distinct from an unknown-method error: the method is real and recognised, it
    /// simply has nothing to say yet.
    ReservedNotYetAvailable,
}

impl LanguageServer {
    /// `lilyforge/grob/query`: always [`GrobQueryResult::ReservedNotYetAvailable`] — see this
    /// module's own documentation for why.
    #[must_use]
    #[allow(clippy::needless_pass_by_value, clippy::unused_self)]
    pub fn grob_query(&self, params: GrobQueryParams) -> GrobQueryResult {
        let _ = params;
        GrobQueryResult::ReservedNotYetAvailable
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::str::FromStr;

    use lilycore::vfs::Vfs;

    use super::*;
    use crate::server::ServerConfig;
    use crate::test_support;

    #[test]
    fn grob_query_always_answers_reserved_not_yet_available() {
        let (vfs, _fs) = Vfs::in_memory();
        let mut server = LanguageServer::new(vfs, ServerConfig::default());
        server
            .initialize(test_support::fake_initialize_params())
            .expect("first initialize succeeds");
        server.initialized();

        let result = server.grob_query(GrobQueryParams {
            text_document: lsp_types::TextDocumentIdentifier {
                uri: lsp_types::Uri::from_str("file:///anything.ly").expect("valid URI"),
            },
            position: lsp_types::Position {
                line: 0,
                character: 0,
            },
        });
        assert_eq!(result, GrobQueryResult::ReservedNotYetAvailable);
    }
}
