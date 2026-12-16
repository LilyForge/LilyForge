// SPDX-License-Identifier: MIT OR Apache-2.0

//! Hover.
//!
//! User definitions are resolved in the compilation unit before builtin documentation is
//! considered. Builtins are classified by syntactic namespace, so music references cannot be
//! mistaken for markup commands. Notes report semantic pitch and duration information.
//!
//! The note case reports the note's own resolved pitch and duration length, not its cumulative
//! position (`Moment`) within the piece — accumulating a true `Moment` requires walking every
//! preceding sibling in the enclosing music expression with full LilyPond duration-inheritance
//! rules, which hover does not do; see `crates/lilyls/CHANGELOG.md`.

use lilycore::cancel::CancellationToken;
use lilyparse::ast::{AstNode, Note};
use lilyparse::music::{resolve_pitch, LanguageTimeline, DEFAULT_LANGUAGE};
use lilyparse::syntax::{SyntaxNode, SyntaxToken};

use crate::cst::token_at_offset;
use crate::negotiate;
use crate::server::LanguageServer;

impl LanguageServer {
    /// `None` for a document that is not open, a position with nothing hoverable under it, or an
    /// already-cancelled `token`.
    #[must_use]
    #[allow(clippy::needless_pass_by_value)] // matches this module's API and the LSP dispatch idiom — see `server::initialize`'s own comment.
    pub fn hover(
        &self,
        params: lsp_types::HoverParams,
        token: &CancellationToken,
    ) -> Option<lsp_types::Hover> {
        let encoding = self.position_encoding()?;
        let tdp = &params.text_document_position_params;
        let path = negotiate::uri_to_vfs_path(&tdp.text_document.uri).ok()?;
        let file = self.workspace.vfs().existing_file_id(&path)?;
        if !self.documents.contains_key(&file) {
            return None;
        }
        token.check().ok()?;

        let text = self.workspace.vfs().contents(file).ok()?;
        let offset = negotiate::lsp_position_to_offset(&text, tdp.position, encoding)?;

        let snapshot = self.host.snapshot();
        let parse = snapshot.parse(file, token)?;
        let root = parse.syntax();
        let hovered = token_at_offset(&root, offset)?;
        let range = negotiate::text_range_to_lsp_range(&text, hovered.text_range(), encoding)?;
        let db = crate::server::builtin_db_for_text(&text);

        let root_file = crate::navigation::compilation_root_for(self, file, &path, token);
        let index = snapshot.index(root_file, token)?;
        if let Some(definition) = crate::help::user_definition_at(&index, file, &hovered, db) {
            let location = crate::navigation::span_to_location(self, definition, encoding)?;
            let description = format!(
                "### `{}`\n\n*user-defined variable*\n\nDefined at {}:{}",
                hovered.text(),
                location.uri.as_str(),
                location.range.start.line + 1,
            );
            return Some(markdown_hover(description, range));
        }

        if let Some((description, target)) = builtin_description(db, &hovered) {
            let label = if matches!(target, crate::help::HelpTarget::DocsSearch { .. }) {
                "Search full documentation"
            } else {
                "Open full documentation"
            };
            let link = target.markdown_link(label);
            let contextual = if link.is_empty() {
                format!("{description}\n\n_LilyPond {}_", db.version())
            } else {
                format!(
                    "{description}\n\n---\n\n{link} · _LilyPond {}_",
                    db.version()
                )
            };
            return Some(markdown_hover(contextual, range));
        }

        if let Some(note) = hovered.parent().and_then(Note::cast) {
            if let Some(description) = describe_note(&root, &note, &hovered, db) {
                return Some(markdown_hover(description, range));
            }
        }

        None
    }
}

fn markdown_hover(value: String, range: lsp_types::Range) -> lsp_types::Hover {
    lsp_types::Hover {
        contents: lsp_types::HoverContents::Markup(lsp_types::MarkupContent {
            kind: lsp_types::MarkupKind::Markdown,
            value,
        }),
        range: Some(range),
    }
}

/// Render the namespace chosen by the shared classifier, without a second lookup precedence.
fn builtin_description(
    db: &lilyparse::builtins::BuiltinDb,
    hovered: &SyntaxToken,
) -> Option<(String, crate::help::HelpTarget)> {
    use crate::help::BuiltinKind;

    let name = crate::help::builtin_name(hovered);
    let description = match crate::help::builtin_kind(db, hovered)? {
        BuiltinKind::Keyword => db.extra_command_description(name)?.to_owned(),
        BuiltinKind::MusicFunction => {
            let info = db.music_function(name)?;
            with_extracted_doc(
                command_heading(name.trim_start_matches('\\'), "music function", info.arity),
                &info.description,
            )
        }
        BuiltinKind::MarkupCommand => {
            let info = db.markup_command(name)?;
            with_extracted_doc(
                command_heading(name, "markup command", info.arity),
                &info.description,
            )
        }
        BuiltinKind::MusicEvent => {
            let info = db.predefined_music_event(name)?;
            let event = if info.event_name.is_empty() {
                String::new()
            } else {
                format!(" (`{}`)", info.event_name)
            };
            format!(
                "### `{}`\n\n*predefined music event{event}*",
                hovered.text()
            )
        }
        BuiltinKind::Grob => {
            let grob = db.grob(name)?;
            with_extracted_doc(
                format!("### `{name}`\n\n*grob · {}*", grob.class),
                &grob.description,
            )
        }
        BuiltinKind::GrobProperty => {
            let property = db.grob_property(name)?;
            with_extracted_doc(
                format!(
                    "### `{name}`\n\n*grob property · `{}`*",
                    property.type_predicate
                ),
                &property.description,
            )
        }
        BuiltinKind::ContextProperty => {
            let property = db.context_property(name)?;
            with_extracted_doc(
                format!(
                    "### `{name}`\n\n*context property · `{}`*",
                    property.type_predicate
                ),
                &property.description,
            )
        }
        BuiltinKind::Context => {
            let context = db.context(name)?;
            with_extracted_doc(format!("### `{name}`\n\n*context*"), &context.description)
        }
        BuiltinKind::Translator => {
            let translator = db.translator(name)?;
            let kind = match translator.kind {
                lilyparse::builtins::schema::TranslatorKind::Engraver => "engraver",
                lilyparse::builtins::schema::TranslatorKind::Performer => "performer",
                lilyparse::builtins::schema::TranslatorKind::Unknown => "translator",
            };
            with_extracted_doc(format!("### `{name}`\n\n*{kind}*"), &translator.description)
        }
        BuiltinKind::PaperVariable => {
            let default = db
                .output_def_variables("paper")
                .and_then(|variables| variables.get(name))
                .and_then(crate::completion::default_value_text)
                .map_or_else(String::new, |value| format!(" · default `{value}`"));
            let doc = db.paper_variable_doc(name);
            let predicate =
                doc.map_or_else(String::new, |doc| format!(" · `{}`", doc.type_predicate));
            with_extracted_doc(
                format!("### `{name}`\n\n*`\\paper` variable*{predicate}{default}"),
                doc.map_or("", |doc| &doc.description),
            )
        }
        BuiltinKind::HeaderField => format!("### `{name}`\n\n*`\\header` field*"),
    };
    Some((description, crate::help::target_for_token(db, hovered)?))
}

fn command_heading(name: &str, kind: &str, arity: usize) -> String {
    let arguments = if arity == 1 { "argument" } else { "arguments" };
    format!("### `\\{name}`\n\n*{kind} · {arity} {arguments}*")
}

/// The database retains LilyPond's original Texinfo; convert it only at the presentation boundary.
fn with_extracted_doc(summary: String, description: &str) -> String {
    if description.is_empty() {
        summary
    } else {
        format!("{summary}\n\n{}", crate::hover_docs::markdown(description))
    }
}

fn describe_note(
    root: &SyntaxNode,
    note: &Note,
    hovered: &SyntaxToken,
    db: &lilyparse::builtins::BuiltinDb,
) -> Option<String> {
    let pitch_token = note.pitch()?;
    if pitch_token.text_range() != hovered.text_range() {
        return None;
    }
    let timeline = LanguageTimeline::new(root);
    let language = timeline.active_at(pitch_token.text_range().start());
    let table = db
        .pitch_names(language)
        .or_else(|| db.pitch_names(DEFAULT_LANGUAGE))?;
    let pitch = resolve_pitch(pitch_token.text(), table)?;

    let duration = note.duration().map_or_else(
        || "(inherited)".to_owned(),
        |duration_node| format!("{:?}", duration_node.syntax().text()),
    );

    Some(format!(
        "**{}** — octave {}, alteration {}\n\nDuration: {duration}",
        pitch_token.text(),
        pitch.octave,
        pitch.alteration,
    ))
}
