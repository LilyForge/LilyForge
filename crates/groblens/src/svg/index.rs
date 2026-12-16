// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`SvgIndex`] — element↔grob correlation, `textedit:` extraction, page/system grouping.

use std::collections::BTreeMap;

use lilybuild::pointclick::TexteditUri;
use lilycore::vfs::VfsPath;

use crate::manifest::GrobId;
use crate::svg::parse::{grob_id_from_attrs, parse_transform_attr, Affine2};
use crate::svg::slur_bounds::{slur_bounds, SvgBounds};

/// One `<g>` (or wrapping `<a>`) element the probe's `output-attributes` marked, with its fully
/// composed absolute transform and, when present, the `textedit:` anchor point-and-click carries.
#[derive(Debug, Clone, PartialEq)]
pub struct SvgElement {
    /// This element's grob identity, read back from its `data-grob-*` attributes.
    pub id: GrobId,
    /// Where this grob's own stencil was actually drawn — the composed transform from the SVG
    /// document's root down to the element that carries the real position, **not necessarily the
    /// `data-grob-*`-tagged element's own frame**. Confirmed directly against real instrumented
    /// output (not assumed): LilyPond's SVG backend consistently tags an *outer* `<g>` with no
    /// `transform` attribute of its own, one or more non-transformed wrapper levels (often an
    /// `<a xlink:href="textedit:...">`) above the actual positioned `<g transform="translate(...)
    /// ")>` the stencil is drawn in. `collect_elements` (this module's own recursive walk)
    /// therefore descends into the tagged element's own subtree to find that real transform
    /// (`find_first_positioned_descendant`), returning the leftmost positioned element at the
    /// shallowest level that has one — see that function's own doc for why "leftmost" beats "first
    /// in document order" for compound multi-glyph stencils — and never descending into *that*
    /// element's own children (a `<path transform="scale(...)">` immediately inside it is
    /// glyph-local font scaling, not position). A grob whose subtree has no positioned descendant
    /// at all keeps the tagged element's own composed transform unchanged, the same honest degrade
    /// as before this distinction existed. See [`crate::svg::parse::Affine2`] for the composition
    /// order.
    pub transform: Affine2,
    /// Rendered absolute bounds for `Slur` and `PhrasingSlur`, whose probe extents can still
    /// be unresolved. Includes every supported path in this grob's own subtree and its stroke.
    /// `None` for other grobs, missing paths, or unsupported path geometry.
    pub slur_bounds: Option<SvgBounds>,
    /// The `textedit:` URI point-and-click attributed this grob to, when LilyPond attributed it
    /// to a source position at all (`lilybuild::pointclick`'s own finding: a grob with no direct
    /// cause simply never carries one — no special case needed here either).
    ///
    /// Found on this element itself, on its nearest wrapping `<a>`, **or on the nearest `<a>`
    /// inside its own subtree** — the last of which is the shape real instrumented output
    /// actually has, and the one an earlier version of this module missed entirely: LilyPond
    /// tags the *outer* `<g>` with `data-grob-*` and emits point-and-click's `<a
    /// xlink:href="textedit:...">` as a **child** of it (the same nesting
    /// [`SvgElement::transform`]'s own doc describes for the positioned `<g>`), never as an
    /// ancestor. See `find_descendant_textedit`.
    pub textedit: Option<TexteditUri>,
    /// Which of [`SvgIndex::build`]'s input files this element came from, 1-based — LilyPond's own
    /// page numbering convention (`lilybuild`'s per-page SVG artefacts).
    pub page: u32,
    /// A 0-based system ordinal *within `page`*, top to bottom, clustered from this element's
    /// absolute Y coordinate — see [`SvgIndex::build`]'s documentation for the clustering rule and
    /// its known limitation. `None` for an element with no clear vertical position (page furniture
    /// such as a title, rather than anything belonging to a music system).
    pub system: Option<u32>,
}

/// Why building an [`SvgIndex`] failed.
#[derive(Debug, thiserror::Error)]
pub enum SvgError {
    /// One of the input files could not be read.
    #[error("could not read {path}: {detail}")]
    Io {
        /// The file that could not be read.
        path: String,
        /// The underlying I/O error, as text.
        detail: String,
    },
    /// One of the input files was not well-formed XML.
    #[error("{path} is not well-formed SVG: {detail}")]
    Malformed {
        /// The file that failed to parse.
        path: String,
        /// `roxmltree`'s own error, as text.
        detail: String,
    },
}

/// The correlated index over one build's SVG output: every probe-instrumented element, keyed by
/// [`GrobId`] and grouped by page and system.
#[derive(Debug, Clone, Default)]
pub struct SvgIndex {
    elements: Vec<SvgElement>,
    by_grob_id: BTreeMap<GrobId, usize>,
    /// `(page, elements)`, page-ordered; `by_system` and `by_page` both index into this rather
    /// than re-filtering `elements` on every call.
    pages: BTreeMap<u32, Vec<usize>>,
}

impl SvgIndex {
    /// Build an index over `svg_paths` — every page's SVG file from one build, in page order.
    ///
    /// **System grouping is a first-cut heuristic, not the geometry model**: elements on one page
    /// are clustered into systems by sorting their absolute Y-offset and splitting wherever
    /// consecutive elements are more than a fixed gap apart —
    /// `NonMusicalPaperColumn`/`StaffSymbol`-adjacent elements naturally sit in tight vertical
    /// bands per system with a real gap between systems, which is what makes this simple rule work
    /// for a first pass. [`crate::model`]'s skyline-aware model, built on this raw output,
    /// supersedes it; this index's job is correlation and a usable first grouping, not the final
    /// geometry engine.
    ///
    /// # Errors
    ///
    /// [`SvgError::Io`] if a file cannot be read; [`SvgError::Malformed`] if a file is not
    /// well-formed XML.
    pub fn build(svg_paths: &[VfsPath]) -> Result<Self, SvgError> {
        let mut elements = Vec::new();
        let mut by_grob_id = BTreeMap::new();

        for (index, path) in svg_paths.iter().enumerate() {
            let page = u32::try_from(index + 1).unwrap_or(u32::MAX);
            let text =
                std::fs::read_to_string(path.as_std_path()).map_err(|error| SvgError::Io {
                    path: path.to_string(),
                    detail: error.to_string(),
                })?;
            let document =
                roxmltree::Document::parse(&text).map_err(|error| SvgError::Malformed {
                    path: path.to_string(),
                    detail: error.to_string(),
                })?;
            collect_elements(
                document.root(),
                Affine2::identity(),
                None,
                page,
                &mut elements,
            );
        }

        for (index, element) in elements.iter().enumerate() {
            by_grob_id.insert(element.id.clone(), index);
        }

        let mut index = Self {
            elements,
            by_grob_id,
            pages: BTreeMap::new(),
        };
        index.assign_systems();
        Ok(index)
    }

    /// The element for `id`, if the build's SVG output carries one.
    #[must_use]
    pub fn grob(&self, id: &GrobId) -> Option<&SvgElement> {
        self.by_grob_id.get(id).map(|&i| &self.elements[i])
    }

    /// Every element on `page` (1-based), in the order encountered in the SVG document.
    #[must_use]
    pub fn by_page(&self, page: u32) -> Vec<&SvgElement> {
        self.pages
            .get(&page)
            .map(|indices| indices.iter().map(|&i| &self.elements[i]).collect())
            .unwrap_or_default()
    }

    /// Every element on `page` in system `system` (both as [`SvgElement`] itself carries them).
    #[must_use]
    pub fn by_system(&self, page: u32, system: u32) -> Vec<&SvgElement> {
        self.by_page(page)
            .into_iter()
            .filter(|element| element.system == Some(system))
            .collect()
    }

    /// Every correlated element across every page, in no particular order — for
    /// `crate::sourcemap::GrobSourceMap::build`, which needs every `textedit:`-carrying element
    /// regardless of page.
    pub fn elements(&self) -> impl Iterator<Item = &SvgElement> {
        self.elements.iter()
    }

    /// The total number of correlated elements — a probe-instrumented `<g>` was found for this
    /// many distinct [`GrobId`]s across every input file.
    #[must_use]
    pub fn len(&self) -> usize {
        self.elements.len()
    }

    /// Whether no probe-instrumented element was found at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.elements.is_empty()
    }

    fn assign_systems(&mut self) {
        for (page_index, element) in self.elements.iter().enumerate() {
            self.pages.entry(element.page).or_default().push(page_index);
        }

        for indices in self.pages.values() {
            /// Elements whose absolute Y-offset differs by more than this many SVG units belong
            /// to different systems — a real gap between systems, empirically comfortably larger
            /// than the vertical spread within one system's own elements on the corpus this was
            /// checked against.
            const SYSTEM_GAP_THRESHOLD: f64 = 4.0;

            let mut ys: Vec<(usize, f64)> = indices
                .iter()
                .map(|&i| (i, self.elements[i].transform.apply(0.0, 0.0).1))
                .collect();
            ys.sort_by(|a, b| a.1.total_cmp(&b.1));

            let mut system = 0_u32;
            let mut previous_y: Option<f64> = None;
            let mut assignments: Vec<(usize, u32)> = Vec::with_capacity(ys.len());
            for (i, y) in ys {
                if let Some(prev) = previous_y {
                    if (y - prev).abs() > SYSTEM_GAP_THRESHOLD {
                        system += 1;
                    }
                }
                previous_y = Some(y);
                assignments.push((i, system));
            }
            for (i, system) in assignments {
                self.elements[i].system = Some(system);
            }
        }
    }
}

/// Recursively walk `node`, composing `parent_transform` with each element's own `transform`
/// attribute, and record one [`SvgElement`] for every node whose `data-grob-*` attributes decode
/// to a [`GrobId`] (`crate::svg::parse::grob_id_from_attrs`).
fn collect_elements(
    node: roxmltree::Node<'_, '_>,
    parent_transform: Affine2,
    enclosing_textedit: Option<&TexteditUri>,
    page: u32,
    out: &mut Vec<SvgElement>,
) {
    for child in node.children() {
        if !child.is_element() {
            continue;
        }
        let own_transform = child
            .attribute("transform")
            .map_or(Affine2::identity(), parse_transform_attr);
        let transform = parent_transform.compose(&own_transform);

        let textedit = textedit_of(child);
        let effective_textedit = textedit.as_ref().or(enclosing_textedit);

        if let Some(id) = grob_id_from_attrs(
            child.attribute("data-grob-type"),
            child.attribute("data-grob-ctx"),
            child.attribute("data-grob-moment"),
            child.attribute("data-grob-ordinal"),
            child.attribute("data-grob-piece"),
        ) {
            // See `SvgElement::transform`'s own doc: the tagged element `child` itself almost
            // never carries a `transform` (LilyPond's SVG backend tags an outer, untransformed
            // wrapper), so `transform` here is usually just `parent_transform` unchanged — not
            // this grob's real position. Descend into `child`'s own subtree for the first
            // descendant that does carry one.
            let stencil_transform = find_first_positioned_descendant(child)
                .map_or(transform, |descendant| transform.compose(&descendant));
            // The anchor is one level *down*, not up, in real output — see `SvgElement::textedit`.
            let anchor = effective_textedit
                .cloned()
                .or_else(|| find_descendant_textedit(child));
            out.push(SvgElement {
                slur_bounds: if matches!(id.grob_type.as_str(), "Slur" | "PhrasingSlur") {
                    slur_bounds(child, transform)
                } else {
                    None
                },
                id,
                transform: stencil_transform,
                textedit: anchor,
                page,
                system: None,
            });
        }

        collect_elements(child, transform, effective_textedit, page, out);
    }
}

/// The `textedit:` URI `node` itself carries, if any.
///
/// Matches the anchor attribute by **local name**, never by the literal string `"xlink:href"`:
/// real LilyPond output declares `xmlns:xlink` on the root `<svg>`, so `roxmltree` resolves the
/// attribute to `href` *in the xlink namespace* — a lookup for the un-namespaced name
/// `"xlink:href"` (or for a plain, un-namespaced `"href"`) matches neither it nor the
/// namespace-less `href` some hand-written and older output uses. Reading the local name accepts
/// both, which is what this crate needs: point-and-click's anchor is the same anchor either way.
fn textedit_of(node: roxmltree::Node<'_, '_>) -> Option<TexteditUri> {
    node.attributes()
        .find(|attribute| attribute.name() == "href")
        .and_then(|attribute| TexteditUri::parse(attribute.value()).ok())
}

/// The `textedit:` anchor point-and-click emitted **inside** `node`'s own subtree, if any.
///
/// Real instrumented output nests the anchor one level below the `data-grob-*`-tagged `<g>`
/// (`<g data-grob-…><a xlink:href="textedit:…"><g transform=…>`), so the ancestor-only lookup
/// `collect_elements` does on its own never sees it: before this function existed,
/// [`SvgElement::textedit`] was `None` for *every* element of *every* real build, which left
/// [`crate::sourcemap::GrobSourceMap`] empty and every jump-to-source query answering "this grob
/// has no known source attachment."
///
/// Walks level by level, like [`find_first_positioned_descendant`], and never descends into a
/// nested `data-grob-*`-tagged element: that subtree is another grob's own, and its anchor names
/// that grob's cause, not this one's. A grob whose subtree holds no anchor keeps `None` — the
/// same honest silence as a grob LilyPond never attributed at all.
fn find_descendant_textedit(node: roxmltree::Node<'_, '_>) -> Option<TexteditUri> {
    let mut level: Vec<roxmltree::Node<'_, '_>> = node
        .children()
        .filter(roxmltree::Node::is_element)
        .collect();
    while !level.is_empty() {
        if let Some(uri) = level.iter().copied().find_map(textedit_of) {
            return Some(uri);
        }
        level = level
            .iter()
            .filter(|child| child.attribute("data-grob-type").is_none())
            .flat_map(|child| child.children().filter(roxmltree::Node::is_element))
            .collect();
    }
    None
}

/// Walks descendants level by level and, at the shallowest level containing any
/// `transform`-bearing element, returns the **leftmost** one (smallest X translation) rather than
/// merely the first in document order.
///
/// A compound stencil (e.g. the piano pedal `"Ped."` mark) can emit several sibling
/// `<g transform=...>` sub-paths nested inside one wrapper (an `<a>` link element with no
/// transform of its own, one level above the siblings). Document order among those siblings is an
/// SVG-drawing-order artifact, not a positioning signal — picking "first found" can select a
/// decorative sub-glyph instead of the stencil's actual anchor, mispositioning the whole extent
/// box. The leftmost sibling is a stable, order-independent choice that matches the anchor glyph
/// in every real case this corpus exercises.
fn find_first_positioned_descendant(node: roxmltree::Node<'_, '_>) -> Option<Affine2> {
    let mut level: Vec<roxmltree::Node<'_, '_>> = node
        .children()
        .filter(roxmltree::Node::is_element)
        .collect();
    while !level.is_empty() {
        let found: Vec<Affine2> = level
            .iter()
            .filter_map(|child| child.attribute("transform"))
            .map(parse_transform_attr)
            .collect();
        if let Some(leftmost) = found.into_iter().min_by(|a, b| a.e.total_cmp(&b.e)) {
            return Some(leftmost);
        }
        level = level
            .iter()
            .flat_map(|c| c.children().filter(roxmltree::Node::is_element))
            .collect();
    }
    None
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn svg_with(body: &str) -> String {
        // Both namespace declarations real LilyPond output carries — `xmlns:xlink` in particular,
        // without which a test body's `xlink:href` is not even well-formed XML, and a
        // namespace-blind attribute lookup would pass here while failing on every real build.
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" \
             xmlns:xlink=\"http://www.w3.org/1999/xlink\">{body}</svg>"
        )
    }

    fn write_svg(dir: &std::path::Path, name: &str, body: &str) -> VfsPath {
        let path = dir.join(name);
        std::fs::write(&path, svg_with(body)).unwrap();
        VfsPath::new(camino::Utf8Path::from_path(&path).unwrap()).unwrap()
    }

    fn grob_group(x: f64, y: f64, grob_type: &str, ordinal: u32) -> String {
        format!(
            "<g transform=\"translate({x}, {y})\" data-grob-type=\"{grob_type}\" \
             data-grob-ctx=\"Voice=one/Staff\" data-grob-moment=\"0/1;0/1\" \
             data-grob-ordinal=\"{ordinal}\" data-grob-piece=\"-\"><path d=\"M0 0\"/></g>"
        )
    }

    #[test]
    fn a_probe_instrumented_element_is_found_by_its_grob_id() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_svg(
            dir.path(),
            "score.svg",
            &grob_group(10.0, 20.0, "NoteHead", 0),
        );
        let index = SvgIndex::build(&[path]).unwrap();
        assert_eq!(index.len(), 1);

        let id = grob_id_from_attrs(
            Some("NoteHead"),
            Some("Voice=one/Staff"),
            Some("0/1;0/1"),
            Some("0"),
            Some("-"),
        )
        .unwrap();
        let element = index.grob(&id).unwrap();
        assert_eq!(element.transform.apply(0.0, 0.0), (10.0, 20.0));
    }

    #[test]
    fn the_real_lilypond_wrapping_pattern_resolves_to_the_nested_positioned_group() {
        // The exact structure real, instrumented LilyPond SVG output uses — confirmed directly
        // against a real build, not assumed: the `data-grob-*`-tagged `<g>` itself carries no
        // `transform`; the real position is one level deeper, through a `textedit:`-carrying
        // `<a>` with no transform of its own either. A naive "use the tagged element's own
        // composed transform" reads this as `(0, 0)` for every single grob, which is the exact
        // regression this test guards against.
        let dir = tempfile::tempdir().unwrap();
        let body = "<g data-grob-type=\"NoteHead\" data-grob-ctx=\"Voice=one/Staff\" \
             data-grob-moment=\"0/1;0/1\" data-grob-ordinal=\"0\" data-grob-piece=\"-\">\
             <a href=\"textedit:///score.ly:1:0:1\">\
             <g transform=\"translate(25.6567, 18.1906)\">\
             <path transform=\"scale(0.0040, -0.0040)\" d=\"M0 0\"/>\
             </g></a></g>";
        let path = write_svg(dir.path(), "score.svg", body);
        let index = SvgIndex::build(&[path]).unwrap();

        let id = grob_id_from_attrs(
            Some("NoteHead"),
            Some("Voice=one/Staff"),
            Some("0/1;0/1"),
            Some("0"),
            Some("-"),
        )
        .unwrap();
        let element = index.grob(&id).unwrap();
        // The nested `<g transform>`'s own translate — not (0, 0), and not the glyph-local
        // `scale(...)` on the `<path>` one level further in.
        let (x, y) = element.transform.apply(0.0, 0.0);
        assert!((x - 25.6567).abs() < 1e-9, "x = {x}");
        assert!((y - 18.1906).abs() < 1e-9, "y = {y}");
    }

    #[test]
    fn the_real_lilypond_wrapping_pattern_finds_the_textedit_anchor_nested_inside_the_tag() {
        // The same real structure the test above uses, for the other fact it carries: the
        // `textedit:` anchor is a **child** of the `data-grob-*`-tagged `<g>`, never an ancestor
        // of it. Looking only at the element itself and its ancestors — all this module did
        // before `find_descendant_textedit` existed — left `textedit: None` for every element of
        // every real build, so `GrobSourceMap` was always empty and jump-to-source never had a
        // position to jump to.
        let dir = tempfile::tempdir().unwrap();
        let body = "<g data-grob-type=\"NoteHead\" data-grob-ctx=\"Voice=one/Staff\" \
             data-grob-moment=\"0/1;0/1\" data-grob-ordinal=\"0\" data-grob-piece=\"-\">\
             <a style=\"color:inherit;\" xlink:href=\"textedit:///score.ly:2:24:25\">\
             <g transform=\"translate(25.6567, 18.1906)\"><path d=\"M0 0\"/></g>\
             </a></g>";
        let path = write_svg(dir.path(), "score.svg", body);
        let index = SvgIndex::build(&[path]).unwrap();

        let id = grob_id_from_attrs(
            Some("NoteHead"),
            Some("Voice=one/Staff"),
            Some("0/1;0/1"),
            Some("0"),
            Some("-"),
        )
        .unwrap();
        let element = index.grob(&id).unwrap();
        let textedit = element
            .textedit
            .as_ref()
            .expect("the nested point-and-click anchor is this grob's own source attachment");
        assert!(
            textedit.file.as_str().ends_with("score.ly"),
            "got {:?}",
            textedit.file
        );
        assert_eq!(textedit.line, 2);
    }

    #[test]
    fn a_nested_tagged_element_keeps_its_own_anchor_out_of_its_parents() {
        // Should LilyPond ever nest one tagged grob inside another (this corpus's own output
        // keeps them flat, but nothing in the format promises that), the inner grob's anchor
        // names the inner grob's cause — the outer one stays honestly unattributed rather than
        // borrowing it.
        let dir = tempfile::tempdir().unwrap();
        let body = "<g data-grob-type=\"NoteColumn\" data-grob-ctx=\"Voice=one/Staff\" \
             data-grob-moment=\"0/1;0/1\" data-grob-ordinal=\"0\" data-grob-piece=\"-\">\
             <g data-grob-type=\"NoteHead\" data-grob-ctx=\"Voice=one/Staff\" \
             data-grob-moment=\"0/1;0/1\" data-grob-ordinal=\"0\" data-grob-piece=\"-\">\
             <a xlink:href=\"textedit:///score.ly:2:24:25\">\
             <g transform=\"translate(1, 2)\"><path d=\"M0 0\"/></g>\
             </a></g></g>";
        let path = write_svg(dir.path(), "score.svg", body);
        let index = SvgIndex::build(&[path]).unwrap();

        let outer = grob_id_from_attrs(
            Some("NoteColumn"),
            Some("Voice=one/Staff"),
            Some("0/1;0/1"),
            Some("0"),
            Some("-"),
        )
        .unwrap();
        let inner = grob_id_from_attrs(
            Some("NoteHead"),
            Some("Voice=one/Staff"),
            Some("0/1;0/1"),
            Some("0"),
            Some("-"),
        )
        .unwrap();
        assert!(index.grob(&outer).unwrap().textedit.is_none());
        assert!(index.grob(&inner).unwrap().textedit.is_some());
    }

    #[test]
    fn a_spanner_with_several_positioned_pieces_resolves_to_the_first_one_in_document_order() {
        // `LedgerLineSpanner`/`StaffSymbol`'s own real shape: several sibling `<g transform>`
        // children, one per piece, none of them individually tagged. The tagged wrapper's first
        // child, in document order, is the one this crate treats as the grob's own position.
        let dir = tempfile::tempdir().unwrap();
        let body = "<g data-grob-type=\"StaffSymbol\" data-grob-ctx=\"Staff\" \
             data-grob-moment=\"0/1;0/1\" data-grob-ordinal=\"0\" data-grob-piece=\"0\">\
             <g transform=\"translate(17.0717, 13.6906)\"><line x1=\"0\" y1=\"0\" x2=\"1\" y2=\"0\"/></g>\
             <g transform=\"translate(17.0717, 12.6906)\"><line x1=\"0\" y1=\"0\" x2=\"1\" y2=\"0\"/></g>\
             </g>";
        let path = write_svg(dir.path(), "score.svg", body);
        let index = SvgIndex::build(&[path]).unwrap();

        let id = grob_id_from_attrs(
            Some("StaffSymbol"),
            Some("Staff"),
            Some("0/1;0/1"),
            Some("0"),
            Some("0"),
        )
        .unwrap();
        let element = index.grob(&id).unwrap();
        let (x, y) = element.transform.apply(0.0, 0.0);
        assert!((x - 17.0717).abs() < 1e-9, "x = {x}");
        assert!((y - 13.6906).abs() < 1e-9, "y = {y}");
    }

    #[test]
    fn a_compound_stencil_with_sibling_glyphs_resolves_to_the_leftmost_one_not_the_first() {
        // The piano pedal `"Ped."` mark's own real shape, confirmed against a real instrumented
        // build: the tagged `<g>`'s only direct child is an untransformed `<a>` wrapper, one level
        // above two sibling `<g transform>` sub-glyphs of the compound stencil. Document order
        // there is a drawing-order artifact (the decorative dot glyph is emitted before the main
        // glyph body in this real corpus) — picking "first found" mispositions the whole extent
        // box onto the decorative sub-glyph. This is the exact regression that motivated preferring
        // "leftmost among siblings at the same level" over "first in document order."
        let dir = tempfile::tempdir().unwrap();
        let body = "<g data-grob-type=\"SustainPedal\" data-grob-ctx=\"Voice=one/Staff\" \
             data-grob-moment=\"0/1;0/1\" data-grob-ordinal=\"0\" data-grob-piece=\"-\">\
             <a href=\"textedit:///score.ly:1:0:1\">\
             <g transform=\"translate(27.2311, 34.1166)\"><path d=\"M0 0\"/></g>\
             <g transform=\"translate(24.0391, 34.1219)\"><path d=\"M0 0\"/></g>\
             </a></g>";
        let path = write_svg(dir.path(), "score.svg", body);
        let index = SvgIndex::build(&[path]).unwrap();

        let id = grob_id_from_attrs(
            Some("SustainPedal"),
            Some("Voice=one/Staff"),
            Some("0/1;0/1"),
            Some("0"),
            Some("-"),
        )
        .unwrap();
        let element = index.grob(&id).unwrap();
        let (x, y) = element.transform.apply(0.0, 0.0);
        assert!((x - 24.0391).abs() < 1e-9, "x = {x}");
        assert!((y - 34.1219).abs() < 1e-9, "y = {y}");
    }

    #[test]
    fn a_tagged_element_with_no_positioned_descendant_keeps_its_own_composed_frame() {
        // No descendant anywhere in the subtree carries a `transform` — the honest fallback (the
        // tagged element's own, usually-identity frame) applies, never a guess.
        let dir = tempfile::tempdir().unwrap();
        let body = "<g transform=\"translate(5, 6)\">\
             <g data-grob-type=\"NoteHead\" data-grob-ctx=\"Voice=one/Staff\" \
             data-grob-moment=\"0/1;0/1\" data-grob-ordinal=\"0\" data-grob-piece=\"-\">\
             <path d=\"M0 0\"/>\
             </g></g>";
        let path = write_svg(dir.path(), "score.svg", body);
        let index = SvgIndex::build(&[path]).unwrap();

        let id = grob_id_from_attrs(
            Some("NoteHead"),
            Some("Voice=one/Staff"),
            Some("0/1;0/1"),
            Some("0"),
            Some("-"),
        )
        .unwrap();
        let element = index.grob(&id).unwrap();
        assert_eq!(element.transform.apply(0.0, 0.0), (5.0, 6.0));
    }

    #[test]
    fn nested_transforms_compose_through_two_levels() {
        let dir = tempfile::tempdir().unwrap();
        let inner = grob_group(3.0, 4.0, "Stem", 0);
        let body = format!("<g transform=\"translate(100, 200)\">{inner}</g>");
        let path = write_svg(dir.path(), "score.svg", &body);
        let index = SvgIndex::build(&[path]).unwrap();

        let id = grob_id_from_attrs(
            Some("Stem"),
            Some("Voice=one/Staff"),
            Some("0/1;0/1"),
            Some("0"),
            Some("-"),
        )
        .unwrap();
        let element = index.grob(&id).unwrap();
        assert_eq!(element.transform.apply(0.0, 0.0), (103.0, 204.0));
    }

    #[test]
    fn two_pages_are_indexed_separately_and_1_based() {
        let dir = tempfile::tempdir().unwrap();
        let page1 = write_svg(
            dir.path(),
            "score-page1.svg",
            &grob_group(0.0, 0.0, "NoteHead", 0),
        );
        let page2 = write_svg(
            dir.path(),
            "score-page2.svg",
            &grob_group(0.0, 0.0, "NoteHead", 1),
        );
        let index = SvgIndex::build(&[page1, page2]).unwrap();
        assert_eq!(index.by_page(1).len(), 1);
        assert_eq!(index.by_page(2).len(), 1);
        assert_eq!(index.by_page(1)[0].id.ordinal, 0);
        assert_eq!(index.by_page(2)[0].id.ordinal, 1);
    }

    #[test]
    fn elements_far_apart_vertically_land_in_different_systems() {
        let dir = tempfile::tempdir().unwrap();
        let near_a = grob_group(0.0, 0.0, "NoteHead", 0);
        let near_b = grob_group(5.0, 1.0, "NoteHead", 1);
        let far = grob_group(0.0, 500.0, "NoteHead", 2);
        let body = format!("{near_a}{near_b}{far}");
        let path = write_svg(dir.path(), "score.svg", &body);
        let index = SvgIndex::build(&[path]).unwrap();

        let systems: std::collections::BTreeSet<Option<u32>> =
            index.by_page(1).iter().map(|e| e.system).collect();
        assert_eq!(systems.len(), 2, "{systems:?}");
    }

    #[test]
    fn ordinary_svg_structure_with_no_data_attributes_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_svg(dir.path(), "score.svg", "<g><path d=\"M0 0 L1 1\"/></g>");
        let index = SvgIndex::build(&[path]).unwrap();
        assert!(index.is_empty());
    }
}
