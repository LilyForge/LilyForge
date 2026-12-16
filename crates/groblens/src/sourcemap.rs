// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`GrobSourceMap`] — the bidirectional grob↔source map.
//!
//! # Two "source map" concepts, and how this one differs from `lilybuild`'s
//!
//! The ecosystem now has two things called a source map, and this module's own rustdoc is where
//! that is stated explicitly rather than left for a reader to discover by confusion:
//! `lilybuild::SourceMap` maps a source position to the *rendered output region* it produced,
//! before any grob identity existed. This module maps a source position to a **grob** — a strictly
//! richer relationship, possible only because the probe establishes [`GrobId`]. Both are
//! one-to-many in the reverse direction (`lilybuild::SourceMap`'s own shape, mirrored here): one
//! source position can anchor several grobs (a chord's several noteheads sharing one `textedit:`
//! anchor), so [`GrobSourceMap::grobs_at`] returns a `Vec`.
//!
//! # Built from `crate::svg::SvgIndex`'s own `textedit:` extraction
//!
//! Every correlated [`crate::svg::SvgElement`] with a `textedit:` anchor
//! (`lilybuild::pointclick::TexteditUri`) resolves to a [`Span`] via
//! [`TexteditUri::to_span`][to_span] — this module does not re-parse or re-resolve anything
//! [`crate::svg`]'s indexing and `lilybuild::pointclick` do not already provide. A `textedit:` URI
//! that fails to resolve (the source file is no longer readable, or names a position past the end
//! of the file's current content — both real possibilities for a build against source that has
//! since changed) is dropped for that one grob, never fails the whole map, matching this crate's "a
//! single bad record must not hide every record after it" discipline.
//!
//! [to_span]: lilybuild::pointclick::TexteditUri::to_span

use std::collections::BTreeMap;

use lilycore::span::Span;
use lilycore::vfs::Vfs;

use crate::manifest::{GrobId, Rational, UNATTACHED_CONTEXT};
use crate::model::{GrobNode, GrobTree};
use crate::svg::SvgIndex;

/// The bidirectional grob↔source map for one build.
#[derive(Debug, Clone, Default)]
pub struct GrobSourceMap {
    by_grob: BTreeMap<GrobId, Span>,
}

impl GrobSourceMap {
    /// Build the map from `index`'s correlated elements, resolving each `textedit:` anchor to a
    /// [`Span`] via `vfs` (reading the anchored file's current content, per
    /// [`TexteditUri::to_span`](lilybuild::pointclick::TexteditUri::to_span) — see the module
    /// documentation).
    #[must_use]
    pub fn build(index: &SvgIndex, vfs: &mut Vfs) -> Self {
        let mut by_grob = BTreeMap::new();
        let mut dropped = 0_u32;
        for element in index.elements() {
            let Some(textedit) = &element.textedit else {
                continue;
            };
            match textedit.to_span(vfs) {
                Ok(span) => {
                    by_grob.insert(element.id.clone(), span);
                }
                Err(error) => {
                    dropped += 1;
                    tracing::warn!(
                        grob_type = %element.id.grob_type,
                        %error,
                        "a textedit: anchor did not resolve to a span; this grob has no source \
                         span"
                    );
                }
            }
        }
        if dropped > 0 {
            tracing::debug!(dropped, "GrobSourceMap: unresolved textedit anchors");
        }
        Self { by_grob }
    }

    /// The source span `id` anchors to, if the SVG output attributed it to one at all
    /// (`lilybuild::pointclick`'s own finding: a grob with no direct cause is simply never wrapped
    /// in a `textedit:`-carrying element — no special case needed here either).
    #[must_use]
    pub fn span_of(&self, id: &GrobId) -> Option<Span> {
        self.by_grob.get(id).copied()
    }

    /// Where `id` comes from in the source, and the grob whose anchor says so.
    ///
    /// LilyPond anchors only what an event in the source caused. An accidental, a stem or a bar
    /// line has no anchor of its own, so for those the answer is borrowed, in this order:
    ///
    /// 1. `id`'s own anchor, or that of another broken piece of it;
    /// 2. a parent or grandparent's (an accidental hangs from its notehead);
    /// 3. the nearest note or rest in the same context, or in one inside it: the one at the same
    ///    moment, else the closest in time, a later one before an earlier one. The context is
    ///    widened one level at a time until something is found.
    ///
    /// The returned [`GrobId`] differs from `id` (beyond `piece`) exactly when the span is
    /// borrowed, so a caller can say so. `None` when `id` is not in `tree` or nothing around it is
    /// anchored.
    #[must_use]
    pub fn nearest_to(&self, tree: &GrobTree, id: &GrobId) -> Option<(Span, GrobId)> {
        if let Some(span) = self.span_of(id) {
            return Some((span, id.clone()));
        }
        let pieces = tree.pieces(id);
        let node = *pieces.first()?;
        pieces
            .iter()
            .find_map(|piece| self.anchored(&piece.id))
            .or_else(|| self.of_ancestor(tree, node))
            .or_else(|| self.of_neighbour(tree, node))
    }

    fn anchored(&self, id: &GrobId) -> Option<(Span, GrobId)> {
        self.span_of(id).map(|span| (span, id.clone()))
    }

    fn of_ancestor(&self, tree: &GrobTree, node: &GrobNode) -> Option<(Span, GrobId)> {
        let parents = |node: &GrobNode| {
            [node.y_parent.clone(), node.x_parent.clone()]
                .into_iter()
                .flatten()
        };
        let near: Vec<GrobId> = parents(node).collect();
        near.iter().find_map(|id| self.anchored(id)).or_else(|| {
            near.iter()
                .filter_map(|id| tree.get(id))
                .flat_map(parents)
                .find_map(|id| self.anchored(&id))
        })
    }

    fn of_neighbour(&self, tree: &GrobTree, node: &GrobNode) -> Option<(Span, GrobId)> {
        let mut path = node.id.context_path.as_slice();
        // Not a context to search in: everything attached nowhere is no neighbour of this grob.
        if path == [UNATTACHED_CONTEXT] {
            path = &[];
        }
        // Leaf first, so a context contains every path that ends with its own.
        (0..=path.len()).find_map(|dropped| {
            let context = &path[dropped..];
            let around: Vec<&GrobNode> = tree
                .nodes()
                .filter(|other| other.id.context_path.ends_with(context))
                .filter(|other| self.by_grob.contains_key(&other.id))
                .collect();
            let notes: Vec<&GrobNode> = around
                .iter()
                .copied()
                .filter(|other| {
                    matches!(
                        other.kind.as_str(),
                        "NoteHead" | "Rest" | "MultiMeasureRest"
                    )
                })
                .collect();
            let candidates = if notes.is_empty() { around } else { notes };
            candidates
                .into_iter()
                .min_by_key(|other| closeness(node, other))
                .and_then(|other| self.anchored(&other.id))
        })
    }

    /// Every grob whose own anchor span falls within `span` — the reverse direction, "a source
    /// position resolves to every grob whose textedit anchor covers it." Every anchor this map
    /// holds is a zero-width point (`Span::empty`, per
    /// [`TexteditUri::to_span`](lilybuild::pointclick::TexteditUri::to_span)'s own shape), so
    /// a query for a single point matches every grob anchored exactly there, and a query with a
    /// wider `span` matches every grob anchored anywhere inside it — both are the same
    /// `TextRange::contains_range` test.
    #[must_use]
    pub fn grobs_at(&self, span: Span) -> Vec<GrobId> {
        self.by_grob
            .iter()
            .filter(|(_, anchor)| {
                anchor.file == span.file && span.range.contains_range(anchor.range)
            })
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// How many grobs this map has a source span for.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_grob.len()
    }

    /// Whether no grob in this build resolved to a source span at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_grob.is_empty()
    }
}

/// How far `other` is from `node`, smallest first: in musical time, then later before earlier,
/// then same page before another, then on the page. The page tells apart staves that LilyPond left
/// unnamed and so share one context path.
fn closeness(node: &GrobNode, other: &GrobNode) -> (Rational, bool, Rational, bool, u64) {
    let (from, to) = (&node.id.moment, &other.id.moment);
    let delta = to.main - from.main;
    let distance = match (node.absolute_position, other.absolute_position) {
        (Some((x, y)), Some((other_x, other_y))) => (x.0 - other_x.0).hypot(y.0 - other_y.0),
        _ => f64::MAX,
    };
    let grace = to.grace - from.grace;
    (
        if delta < Rational::from_integer(0) {
            -delta
        } else {
            delta
        },
        delta < Rational::from_integer(0),
        if grace < Rational::from_integer(0) {
            -grace
        } else {
            grace
        },
        node.page != other.page,
        // A non-negative finite or infinite float orders the same as its bits.
        distance.to_bits(),
    )
}

/// A map from already-resolved anchors — what a consumer's tests build instead of an SVG index.
impl FromIterator<(GrobId, Span)> for GrobSourceMap {
    fn from_iter<I: IntoIterator<Item = (GrobId, Span)>>(iter: I) -> Self {
        Self {
            by_grob: iter.into_iter().collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilycore::vfs::{CaseSensitivity, OsFileSystem, VfsPath};
    use std::sync::Arc;

    use super::*;
    use crate::geometry::StaffSize;
    use crate::manifest::{GrobRecord, ProbeMoment, RawGeometry};
    use crate::svg::parse::grob_id_from_attrs;
    use lilycore::id::FileId;

    fn svg_with(body: &str) -> String {
        format!("<svg xmlns=\"http://www.w3.org/2000/svg\">{body}</svg>")
    }

    fn write_file(dir: &std::path::Path, name: &str, content: &str) -> camino::Utf8PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, content).unwrap();
        camino::Utf8PathBuf::from_path_buf(path).unwrap()
    }

    fn write_svg(dir: &std::path::Path, name: &str, body: &str) -> VfsPath {
        let path = dir.join(name);
        std::fs::write(&path, svg_with(body)).unwrap();
        VfsPath::new(camino::Utf8Path::from_path(&path).unwrap()).unwrap()
    }

    fn grob_group(grob_type: &str, ordinal: u32, textedit_href: &str) -> String {
        format!(
            "<a href=\"{textedit_href}\"><g transform=\"translate(0,0)\" \
             data-grob-type=\"{grob_type}\" data-grob-ctx=\"Voice=one/Staff\" \
             data-grob-moment=\"0/1;0/1\" data-grob-ordinal=\"{ordinal}\" \
             data-grob-piece=\"-\"><path d=\"M0 0\"/></g></a>"
        )
    }

    fn record(
        grob_type: &str,
        context: &[&str],
        moment: i64,
        obj_id: u64,
        y_parent: Option<u64>,
    ) -> GrobRecord {
        GrobRecord {
            id: GrobId {
                grob_type: grob_type.to_owned(),
                context_path: context.iter().map(|&s| s.to_owned()).collect(),
                moment: ProbeMoment {
                    main: Rational::from_integer(moment),
                    grace: Rational::from_integer(0),
                },
                ordinal: 0,
                piece: None,
            },
            interfaces: Vec::new(),
            cause_context: None,
            page: 1,
            system: None,
            geometry: RawGeometry {
                x_extent: None,
                y_extent: None,
                x_offset: 0.0,
                y_offset: 0.0,
            },
            properties: Vec::new(),
            obj_id,
            x_parent_obj_id: None,
            y_parent_obj_id: y_parent,
        }
    }

    fn anchor(offset: u32) -> Span {
        Span::empty(FileId::from_raw(0), offset.into())
    }

    #[test]
    fn an_accidental_borrows_the_anchor_of_the_notehead_it_hangs_from() {
        let voice = ["Voice", "Staff", "Score"];
        let records = [
            record("NoteHead", &voice, 0, 1, None),
            record("NoteHead", &voice, 1, 2, None),
            record("Accidental", &voice, 1, 3, Some(1)),
        ];
        let tree = GrobTree::from_manifest(&records, StaffSize::from_header_value(None));
        let map: GrobSourceMap = [
            (records[0].id.clone(), anchor(2)),
            (records[1].id.clone(), anchor(6)),
        ]
        .into_iter()
        .collect();

        let (span, via) = map.nearest_to(&tree, &records[2].id).unwrap();
        assert_eq!(via, records[0].id, "the parent, not the note at its moment");
        assert_eq!(span, anchor(2));
    }

    #[test]
    fn a_bar_line_borrows_the_note_that_starts_at_it_in_its_own_staff() {
        let upper = ["Voice", "Staff=upper", "Score"];
        let lower = ["Voice", "Staff=lower", "Score"];
        let records = [
            record("NoteHead", &upper, 1, 1, None),
            record("NoteHead", &lower, 0, 2, None),
            record("NoteHead", &lower, 2, 3, None),
            record("BarLine", &["Staff=lower", "Score"], 1, 4, None),
        ];
        let tree = GrobTree::from_manifest(&records, StaffSize::from_header_value(None));
        let map: GrobSourceMap = records[..3]
            .iter()
            .map(|record| (record.id.clone(), anchor(2)))
            .collect();

        let (_, via) = map.nearest_to(&tree, &records[3].id).unwrap();
        assert_eq!(
            via, records[2].id,
            "its own staff, and a later note before an equally distant earlier one"
        );
    }

    #[test]
    fn an_unattached_grob_looks_everywhere() {
        let records = [
            record("TimeSignature", &[UNATTACHED_CONTEXT], 1, 1, None),
            record("NoteHead", &["Voice", "Staff", "Score"], 1, 2, None),
            record("BarLine", &[UNATTACHED_CONTEXT], 1, 3, None),
        ];
        let tree = GrobTree::from_manifest(&records, StaffSize::from_header_value(None));
        let map: GrobSourceMap = records[..2]
            .iter()
            .map(|record| (record.id.clone(), anchor(2)))
            .collect();

        let (_, via) = map.nearest_to(&tree, &records[2].id).unwrap();
        assert_eq!(via, records[1].id);
    }

    #[test]
    fn nothing_anchored_anywhere_is_no_answer() {
        let records = [record("BarLine", &["Staff", "Score"], 1, 1, None)];
        let tree = GrobTree::from_manifest(&records, StaffSize::from_header_value(None));
        assert!(GrobSourceMap::default()
            .nearest_to(&tree, &records[0].id)
            .is_none());
    }

    #[test]
    fn span_of_resolves_a_real_textedit_anchor() {
        let dir = tempfile::tempdir().unwrap();
        let source_path = write_file(dir.path(), "score.ly", "{ c'4 d'4 }\n");
        let href = format!("textedit://{}:1:2:3", source_path.as_str());
        let svg_path = write_svg(dir.path(), "score.svg", &grob_group("NoteHead", 0, &href));

        let index = SvgIndex::build(&[svg_path]).unwrap();
        let id = grob_id_from_attrs(
            Some("NoteHead"),
            Some("Voice=one/Staff"),
            Some("0/1;0/1"),
            Some("0"),
            Some("-"),
        )
        .unwrap();

        let mut vfs = Vfs::new(
            Arc::new(OsFileSystem),
            CaseSensitivity::default_for_platform(),
        );
        let map = GrobSourceMap::build(&index, &mut vfs);
        assert_eq!(map.len(), 1);
        assert!(map.span_of(&id).is_some());
    }

    #[test]
    fn grobs_at_finds_the_grob_anchored_at_a_span_and_none_elsewhere() {
        let dir = tempfile::tempdir().unwrap();
        let source_path = write_file(dir.path(), "score.ly", "{ c'4 d'4 }\n");
        let href = format!("textedit://{}:1:2:3", source_path.as_str());
        let svg_path = write_svg(dir.path(), "score.svg", &grob_group("NoteHead", 0, &href));

        let index = SvgIndex::build(&[svg_path]).unwrap();
        let id = grob_id_from_attrs(
            Some("NoteHead"),
            Some("Voice=one/Staff"),
            Some("0/1;0/1"),
            Some("0"),
            Some("-"),
        )
        .unwrap();

        let mut vfs = Vfs::new(
            Arc::new(OsFileSystem),
            CaseSensitivity::default_for_platform(),
        );
        let map = GrobSourceMap::build(&index, &mut vfs);
        let span = map.span_of(&id).unwrap();

        assert_eq!(map.grobs_at(span), vec![id]);

        let elsewhere = Span::empty(
            span.file,
            lilycore::span::TextSize::from_usize(span.range.start().to_usize() + 100).unwrap(),
        );
        assert!(map.grobs_at(elsewhere).is_empty());
    }

    #[test]
    fn a_grob_with_no_textedit_anchor_is_absent_from_the_map() {
        let dir = tempfile::tempdir().unwrap();
        let body = "<g transform=\"translate(0,0)\" data-grob-type=\"StaffSymbol\" \
                     data-grob-ctx=\"(unattached)\" data-grob-moment=\"0/1;0/1\" \
                     data-grob-ordinal=\"0\" data-grob-piece=\"-\"><path d=\"M0 0\"/></g>";
        let svg_path = write_svg(dir.path(), "score.svg", body);
        let index = SvgIndex::build(&[svg_path]).unwrap();

        let mut vfs = Vfs::new(
            Arc::new(OsFileSystem),
            CaseSensitivity::default_for_platform(),
        );
        let map = GrobSourceMap::build(&index, &mut vfs);
        assert!(map.is_empty());
    }
}
