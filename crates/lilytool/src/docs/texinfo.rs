// SPDX-License-Identifier: MIT OR Apache-2.0

//! Reading a page of LilyPond's HTML manuals.
//!
//! # This is not an HTML parser
//!
//! It is a reader of **one generator's output**. LilyPond's manuals are produced by `texi2any`,
//! and every structural fact this module needs is emitted by that generator in a fixed shape:
//! `<body lang="en" class="notation">`, `<div class="subsection" id="absolute-octave-entry">`,
//! `<span id="index-_005cfixed"></span>`, `<h4 class="subsection">1.1.1 Absolute octave entry</h4>`.
//! Given something else, [`read`] produces a page with no sections rather than a wrong one.
//!
//! A general HTML parser was considered and not taken. The reasoning is
//! [`docs/DEPENDENCIES.md`][deps] rule 6's — nothing is declared before something needs it — plus
//! the measurements in [`docs/DOCUMENTATION-SERVICE.md`][doc] §1: the whole English corpus uses
//! **eighteen** named entities and exactly one numeric one, and its sectioning vocabulary is ten
//! `div` classes. Those are closed sets, they are checked against the real corpus by
//! [`crate::docs::index`]'s gated test, and matching them costs one forward scan and no
//! dependency tree. What would be bought with `html5ever` is tolerance of malformed input that
//! this generator does not produce.
//!
//! # What it deliberately does not read
//!
//! Four regions are page furniture rather than content, and indexing them would make every page
//! match every query about its neighbours:
//!
//! - `<table class="nav_table">` and `<table class="menu">` — "Up: Pitches", "Next chapter", and
//!   the list of a section's own subsections;
//! - `<div id="tocframe">` — the **sidebar table of contents**, which carries the whole manual's
//!   heading list on every page of the manuals that have one (470 of the 875 pages of `learning`,
//!   `notation` and `usage`). Without this, a search for "polyphony" returns every Learning Manual
//!   page, each with the same table of contents as its excerpt. It was found exactly that way.
//! - `<div id="footer">` and `<div id="highlighting-settings">`.
//!
//! `<style>`, `<script>` and comments are skipped too. Those four ids are the complete set of
//! `<div id=…>` values the indexed manuals use, apart from `main`.
//!
//! [deps]: https://github.com/LilyForge/LilyForge/blob/main/docs/DEPENDENCIES.md
//! [doc]: https://github.com/LilyForge/LilyForge/blob/main/docs/DOCUMENTATION-SERVICE.md

use std::borrow::Cow;

/// The prefix `texi2any` gives every index-entry anchor.
const INDEX_ANCHOR_PREFIX: &str = "index-";

/// The marker that identifies a redirect stub, from the generator's own comment.
const REDIRECT_MARKER: &str = "This file redirects to the location of a node or anchor";

/// The directory a link into the Internals Reference names, relative to another manual's page.
const INTERNALS_LINK_PREFIX: &str = "../internals/";

/// The `<div>` ids that hold page furniture rather than content.
///
/// Measured: `main`, these three, and nothing else, across every English page of the indexed
/// manuals.
const FURNITURE_DIV_IDS: [&str; 3] = ["tocframe", "footer", "highlighting-settings"];

/// How deep in the document's structure a section sits.
///
/// Texinfo's own hierarchy. The numbered, `appendix` and `unnumbered` families all map here: they
/// differ in how they are *numbered*, not in how deep they are.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum SectionLevel {
    /// The manual's own top node.
    Top,
    /// `@part`.
    Part,
    /// `@chapter`, `@appendix`, `@unnumbered`.
    Chapter,
    /// `@section` and its families.
    Section,
    /// `@subsection` and its families.
    Subsection,
    /// `@subsubsection` and its families.
    Subsubsection,
}

impl SectionLevel {
    /// The level a `div`'s class names, or `None` if the class is not a sectioning one.
    ///
    /// The suffix tests are ordered longest first: `unnumberedsubsubsec` is a subsubsection, and a
    /// test for `subsec` would claim it first.
    #[must_use]
    pub fn from_class(class: &str) -> Option<Self> {
        match class {
            "top" => return Some(Self::Top),
            "part" => return Some(Self::Part),
            "chapter" | "appendix" | "unnumbered" => return Some(Self::Chapter),
            _ => {}
        }
        if class.ends_with("subsubsec") || class.ends_with("subsubsection") {
            Some(Self::Subsubsection)
        } else if class.ends_with("subsec") || class.ends_with("subsection") {
            Some(Self::Subsection)
        } else if class.ends_with("sec") || class.ends_with("section") {
            Some(Self::Section)
        } else {
            None
        }
    }
}

/// Where a redirect stub points.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redirect {
    /// The page it redirects to, relative to the stub's own directory.
    pub page: String,
    /// The anchor within that page, without the `#`.
    pub anchor: Option<String>,
}

/// One index entry the manual's author wrote, and where it points.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexEntry {
    /// The entry as written: `\fixed`, `octave changing mark`.
    ///
    /// Decoded from the anchor, and with `texi2any`'s duplicate-disambiguating `-1`, `-2` suffix
    /// removed — that suffix belongs to the anchor, not to the thing being indexed.
    pub term: String,
    /// The anchor verbatim, which is what a link has to use.
    pub anchor: String,
}

/// A link from a section into the Internals Reference: the grob, interface, context or engraver
/// the section names in its "See also".
///
/// Recorded so the browser can offer the version-matched catalogue entry for it. The name is the
/// link's own text, which is the name the Internals Reference gives the thing — `Accidental`,
/// `accidental-interface`, `Staff` — and deciding which of those the catalogue actually holds is
/// left to whoever owns the catalogue.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Reference {
    /// The link's text: `Accidental_engraver`.
    pub name: String,
    /// The page it links to, relative to the manuals directory: `internals/accidental_005fengraver.html`.
    pub page: String,
}

/// One section of a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    /// The `div`'s id, which is the anchor a link to this section uses.
    pub id: String,
    /// How deep it sits.
    pub level: SectionLevel,
    /// Its heading, as rendered: `1.1.1 Absolute octave entry`.
    pub heading: String,
    /// The index entries that appear inside it.
    pub index_entries: Vec<IndexEntry>,
    /// Its text, with tags removed, entities decoded and runs of whitespace collapsed.
    pub text: String,
    /// The source of every example it shows, exactly as the manual prints it.
    ///
    /// Only `<pre class="verbatim">`: that is what `lilypond-book` writes for a
    /// `@lilypond[verbatim]` example, which is source the documentation build itself compiled into
    /// the engraved image printed beneath it. A `<pre class="example">` is a fragment the manual
    /// discusses — a command line, half an expression — and is not offered as something to insert.
    pub examples: Vec<String>,
    /// Its links into the Internals Reference, once each, in the order they appear.
    pub references: Vec<Reference>,
}

impl Section {
    /// Append `text` to this section's own, with one separating space and never a leading one.
    fn push_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if !self.text.is_empty() {
            self.text.push(' ');
        }
        self.text.push_str(text);
    }
}

/// One page of a manual, read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Page {
    /// The `<title>`, with the trailing `(Manual Name)` removed.
    pub title: Option<String>,
    /// The manual named in the `<title>`'s parenthesis: `LilyPond Notation Reference`.
    pub manual_title: Option<String>,
    /// The `<body>`'s class, which `texi2any` sets to the manual's own short name: `notation`,
    /// `learning`, `music` for the glossary.
    pub manual_class: Option<String>,
    /// Where this page redirects, when it is a stub rather than a page.
    ///
    /// 405 of the Notation Reference's 624 English files are stubs; see
    /// [`docs/DOCUMENTATION-SERVICE.md`][doc] §1.3.
    ///
    /// [doc]: https://github.com/LilyForge/LilyForge/blob/main/docs/DOCUMENTATION-SERVICE.md
    pub redirect: Option<Redirect>,
    /// Its sections, in document order.
    pub sections: Vec<Section>,
}

impl Page {
    /// Whether this page is a redirect stub rather than content.
    #[must_use]
    pub const fn is_stub(&self) -> bool {
        self.redirect.is_some()
    }
}

/// Read one page.
///
/// Never fails: input this module does not recognise yields a [`Page`] with whatever it did
/// recognise and no sections, which is the honest answer and the one
/// [`crate::docs::index`] treats as "nothing to index here".
#[must_use]
#[allow(clippy::too_many_lines)] // One forward scan; splitting it would hide the state machine.
pub fn read(html: &str) -> Page {
    let mut page = Page {
        redirect: html.contains(REDIRECT_MARKER).then(|| Redirect {
            page: String::new(),
            anchor: None,
        }),
        ..Page::default()
    };

    let mut sections: Vec<Section> = Vec::new();
    let mut text = TextBuffer::default();
    let mut capture_title = false;
    let mut title = String::new();
    // How many `<table>`s deep inside a navigation table, and how many `<div>`s deep inside page
    // furniture, the scan currently is. Zero and zero means the text is real content.
    let mut suppressed_tables = 0_usize;
    let mut suppressed_divs = 0_usize;
    let mut heading_of: Option<usize> = None;
    // The verbatim example being read, whitespace and all, and the Internals Reference link being
    // read with the text gathered so far.
    let mut example: Option<String> = None;
    let mut link: Option<(String, String)> = None;

    let mut rest = html;
    while let Some(open) = rest.find('<') {
        let chunk = &rest[..open];
        if capture_title {
            title.push_str(&decode_entities(chunk));
        } else if suppressed_tables == 0 && suppressed_divs == 0 {
            let decoded = decode_entities(chunk);
            text.push(&decoded);
            if let Some(example) = example.as_mut() {
                example.push_str(&decoded);
            }
            if let Some((_, name)) = link.as_mut() {
                name.push_str(&decoded);
            }
        }
        rest = &rest[open..];

        if let Some(after) = rest.strip_prefix("<!--") {
            rest = after.find("-->").map_or("", |end| &after[end + 3..]);
            continue;
        }
        let Some(close) = rest.find('>') else {
            break;
        };
        let tag = &rest[1..close];
        rest = &rest[close + 1..];

        let (name, closing) = tag_name(tag);
        match (name, closing) {
            ("style" | "script", false) => {
                let end_tag = format!("</{name}>");
                rest = rest
                    .find(&end_tag)
                    .map_or("", |end| &rest[end + end_tag.len()..]);
            }
            ("title", false) => capture_title = true,
            ("title", true) => capture_title = false,
            ("body", false) => page.manual_class = attribute(tag, "class").map(str::to_owned),
            ("meta", false) => {
                if let Some(redirect) = &mut page.redirect {
                    if attribute(tag, "http-equiv")
                        .is_some_and(|value| value.eq_ignore_ascii_case("refresh"))
                    {
                        if let Some(target) = attribute(tag, "content").and_then(refresh_target) {
                            *redirect = target;
                        }
                    }
                }
            }
            ("table", false) => {
                let navigation = attribute(tag, "class")
                    .is_some_and(|class| class == "nav_table" || class == "menu");
                if navigation || suppressed_tables > 0 {
                    suppressed_tables += 1;
                }
            }
            ("table", true) => suppressed_tables = suppressed_tables.saturating_sub(1),
            ("div", false) => {
                let furniture =
                    attribute(tag, "id").is_some_and(|id| FURNITURE_DIV_IDS.contains(&id));
                if furniture || suppressed_divs > 0 {
                    suppressed_divs += 1;
                    continue;
                }
                let level = attribute(tag, "class").and_then(SectionLevel::from_class);
                if let (Some(level), Some(id)) = (level, attribute(tag, "id")) {
                    text.finish_into(sections.last_mut());
                    sections.push(Section {
                        id: id.to_owned(),
                        level,
                        heading: String::new(),
                        index_entries: Vec::new(),
                        text: String::new(),
                        examples: Vec::new(),
                        references: Vec::new(),
                    });
                }
            }
            ("span", false) => {
                if let Some(anchor) = attribute(tag, "id") {
                    if let Some(encoded) = anchor.strip_prefix(INDEX_ANCHOR_PREFIX) {
                        if let Some(section) = sections.last_mut() {
                            section.index_entries.push(IndexEntry {
                                term: decode_anchor(encoded),
                                anchor: anchor.to_owned(),
                            });
                        }
                    }
                }
            }
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", false) => {
                // Give the section what has accumulated *before* capturing the heading. A section
                // holds more than one heading — "See also", "Known issues and warnings" and
                // "Selected snippets" are `<h4 class="subheading">` inside the section they belong
                // to — so discarding the buffer here would discard the prose that precedes them,
                // which is the whole body of the section.
                text.finish_into(sections.last_mut());
                heading_of = sections.len().checked_sub(1);
            }
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", true) => {
                if let Some(index) = heading_of.take() {
                    let heading = text.take();
                    if let Some(section) = sections.get_mut(index) {
                        if section.heading.is_empty() {
                            section.heading = heading;
                        } else if !heading.is_empty() {
                            // A subheading is content: "See also" is worth finding.
                            section.push_text(&heading);
                        }
                    }
                }
            }
            ("div", true) => {
                suppressed_divs = suppressed_divs.saturating_sub(1);
                text.break_word();
            }
            ("pre", false) => {
                text.break_word();
                let verbatim = attribute(tag, "class") == Some("verbatim");
                if verbatim && suppressed_tables == 0 && suppressed_divs == 0 {
                    example = Some(String::new());
                }
            }
            ("pre", true) => {
                text.break_word();
                if let Some(source) = example.take() {
                    // The generator opens the element on the example's first line and closes it on
                    // a line of its own; the indentation inside is the example's and is kept.
                    let source = source.trim_start_matches(['\n', '\r']).trim_end();
                    if let (false, Some(section)) = (source.is_empty(), sections.last_mut()) {
                        section.examples.push(source.to_owned());
                    }
                }
            }
            ("a", false) => {
                if suppressed_tables == 0 && suppressed_divs == 0 {
                    link = attribute(tag, "href")
                        .and_then(internals_page)
                        .map(|page| (page, String::new()));
                }
            }
            ("a", true) => {
                if let Some((page, name)) = link.take() {
                    let name = collapse(&name);
                    if let (false, Some(section)) = (name.is_empty(), sections.last_mut()) {
                        if !section.references.iter().any(|known| known.page == page) {
                            section.references.push(Reference { name, page });
                        }
                    }
                }
            }
            ("p" | "br" | "li" | "td" | "tr" | "blockquote" | "hr", _) => {
                text.break_word();
            }
            _ => {}
        }
    }

    if capture_title {
        title.push_str(&decode_entities(rest));
    } else if suppressed_tables == 0 && suppressed_divs == 0 {
        text.push(&decode_entities(rest));
    }
    text.finish_into(sections.last_mut());

    let (stripped, manual) = split_title(collapse(&title).trim());
    page.title = (!stripped.is_empty()).then_some(stripped);
    page.manual_title = manual;
    page.sections = sections;
    page
}

/// Accumulates text, collapsing runs of whitespace as it goes.
#[derive(Debug, Default)]
struct TextBuffer {
    text: String,
}

impl TextBuffer {
    /// Append a chunk, collapsing its whitespace and the join with what is already there.
    fn push(&mut self, chunk: &str) {
        for part in chunk.split_whitespace() {
            if !self.text.is_empty() {
                self.text.push(' ');
            }
            self.text.push_str(part);
        }
    }

    /// End the current word, so that `</p>a<p>b` does not read as `ab`.
    fn break_word(&mut self) {
        if !self.text.ends_with(' ') && !self.text.is_empty() {
            self.text.push(' ');
        }
    }

    /// Take what has accumulated, leaving the buffer empty.
    fn take(&mut self) -> String {
        std::mem::take(&mut self.text).trim().to_owned()
    }

    /// Give what has accumulated to `section`, if there is one to give it to.
    fn finish_into(&mut self, section: Option<&mut Section>) {
        let text = self.take();
        if let Some(section) = section {
            section.push_text(&text);
        }
    }
}

/// A tag's name, and whether it is a closing tag.
fn tag_name(tag: &str) -> (&str, bool) {
    let (body, closing) = tag
        .strip_prefix('/')
        .map_or((tag, false), |rest| (rest, true));
    let name = body
        .split(|character: char| character.is_ascii_whitespace() || character == '/')
        .next()
        .unwrap_or("");
    (name, closing)
}

/// The value of a double-quoted attribute of `tag`.
///
/// `texi2any` quotes every attribute it writes, so the unquoted form HTML also permits is not
/// handled — and a tag written some other way simply has no attributes as far as this reader is
/// concerned, which is the failure mode this module documents.
fn attribute<'tag>(tag: &'tag str, name: &str) -> Option<&'tag str> {
    let mut rest = tag;
    loop {
        let at = rest.find(name)?;
        let before_is_boundary = at == 0
            || rest[..at]
                .chars()
                .next_back()
                .is_some_and(|character| character.is_ascii_whitespace());
        let after = &rest[at + name.len()..];
        if before_is_boundary {
            if let Some(value) = after.strip_prefix("=\"") {
                return value.find('"').map(|end| &value[..end]);
            }
        }
        rest = after;
    }
}

/// The page and anchor a `<meta http-equiv="Refresh">` content value names.
fn refresh_target(content: &str) -> Option<Redirect> {
    let url = content.split("url=").nth(1)?.trim();
    let (page, anchor) = url.split_once('#').map_or((url, None), |(page, anchor)| {
        (page, Some(anchor.to_owned()))
    });
    (!page.is_empty()).then(|| Redirect {
        page: page.to_owned(),
        anchor,
    })
}

/// The Internals Reference page an `href` names, relative to the manuals directory, or `None` when
/// it names anything else.
///
/// Only the form every other manual writes — `../internals/<page>.html`, optionally with an anchor,
/// which is dropped: the reference is to the page, and the catalogue entry is what is offered for
/// it. A path that climbs further or descends into a subdirectory is not one of those links.
fn internals_page(href: &str) -> Option<String> {
    let page = href.strip_prefix(INTERNALS_LINK_PREFIX)?;
    let page = page.split_once('#').map_or(page, |(page, _)| page);
    let is_page = std::path::Path::new(page)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("html"));
    (is_page && !page.contains('/')).then(|| format!("internals/{page}"))
}

/// `1.1 Writing pitches (LilyPond Notation Reference)` split into its two parts.
fn split_title(title: &str) -> (String, Option<String>) {
    if let Some(stripped) = title.strip_suffix(')') {
        if let Some((left, manual)) = stripped.rsplit_once(" (") {
            return (left.to_owned(), Some(manual.to_owned()));
        }
    }
    (title.to_owned(), None)
}

/// Collapse every run of whitespace to one space, and trim.
fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Decode a `texi2any` anchor body: `_005cfixed` is `\fixed`, `Arabic-semi_002dflat-symbol` is
/// `Arabic semi-flat symbol`.
///
/// Two rules, both confirmed against the real corpus rather than taken from the Texinfo manual:
///
/// - **A hyphen is a space.** `index-octave-changing-mark` is the entry "octave changing mark",
///   and the node anchor for "Note names in other languages" is `Note-names-in-other-languages`.
/// - **`_` followed by four lower-case hex digits is that code point**, which is how a character
///   that is not a letter or digit is written — including a literal hyphen, `_002d`, which is what
///   makes the first rule unambiguous: `index-Arabic-semi_002dflat-symbol` really does mean
///   "Arabic semi-flat symbol".
///
/// A trailing `-<digits>` is `texi2any`'s disambiguator for a term that occurs more than once, and
/// is removed before either rule applies: it identifies the *anchor*, not the term. A term that
/// genuinely ends in a space and digits is therefore recorded without them — accepted, because the
/// anchor is kept verbatim alongside it and a link never depends on this decoding.
#[must_use]
pub fn decode_anchor(encoded: &str) -> String {
    let trimmed = match encoded.rsplit_once('-') {
        Some((head, tail))
            if !head.is_empty()
                && !tail.is_empty()
                && tail.bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            head
        }
        _ => encoded,
    };

    let mut decoded = String::with_capacity(trimmed.len());
    let mut rest = trimmed;
    while let Some(next) = rest.find(['_', '-']) {
        decoded.push_str(&rest[..next]);
        if rest[next..].starts_with('-') {
            decoded.push(' ');
            rest = &rest[next + 1..];
            continue;
        }
        let after = &rest[next + 1..];
        if let Some(character) = after
            .get(..4)
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .and_then(char::from_u32)
        {
            decoded.push(character);
            rest = &after[4..];
        } else {
            decoded.push('_');
            rest = after;
        }
    }
    decoded.push_str(rest);
    decoded
}

/// Decode the HTML entities the corpus actually uses.
///
/// The complete list, measured over every English page of the 2.26.0 manuals: eighteen named
/// entities and one numeric one (`&#39;`, 4,969 occurrences). Numeric entities are decoded
/// generally anyway, since doing so costs nothing. An entity outside the list is left verbatim —
/// visible in a search result as the text it is, rather than silently deleted.
fn decode_entities(text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return Cow::Borrowed(text);
    }

    let mut decoded = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(ampersand) = rest.find('&') {
        decoded.push_str(&rest[..ampersand]);
        let after = &rest[ampersand..];
        if let Some((character, semicolon)) = after
            .find(';')
            .filter(|semicolon| *semicolon <= MAX_ENTITY_LENGTH)
            .and_then(|semicolon| {
                named_or_numeric(&after[1..semicolon]).map(|character| (character, semicolon))
            })
        {
            decoded.push_str(character);
            rest = &after[semicolon + 1..];
        } else {
            decoded.push('&');
            rest = &after[1..];
        }
    }
    decoded.push_str(rest);
    Cow::Owned(decoded)
}

/// The longest entity this module will look at, `&hellip;` and friends with room to spare.
const MAX_ENTITY_LENGTH: usize = 10;

/// One entity's replacement, named or numeric.
fn named_or_numeric(body: &str) -> Option<&'static str> {
    // Whitespace-like entities become a plain space: the text is being collapsed anyway, and a
    // non-breaking space in a search index is a word that cannot be typed.
    match body {
        "lt" => return Some("<"),
        "gt" => return Some(">"),
        "amp" => return Some("&"),
        "quot" => return Some("\""),
        "nbsp" => return Some(" "),
        "ndash" => return Some("–"),
        "mdash" => return Some("—"),
        "rsquo" => return Some("’"),
        "lsquo" => return Some("‘"),
        "rdquo" => return Some("”"),
        "ldquo" => return Some("“"),
        "hellip" => return Some("…"),
        "para" => return Some("¶"),
        "rArr" => return Some("⇒"),
        "rarr" => return Some("→"),
        "copy" => return Some("©"),
        "le" => return Some("≤"),
        "euro" => return Some("€"),
        _ => {}
    }

    let digits = body.strip_prefix('#')?;
    let code = digits.strip_prefix(['x', 'X']).map_or_else(
        || digits.parse::<u32>().ok(),
        |hex| u32::from_str_radix(hex, 16).ok(),
    )?;
    // Only the handful the corpus uses need a static string; anything else is rare enough that
    // leaving it verbatim is better than allocating a table.
    match char::from_u32(code)? {
        '\'' => Some("'"),
        '"' => Some("\""),
        '<' => Some("<"),
        '>' => Some(">"),
        '&' => Some("&"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code; the allowance is an
    // inner attribute on the `#[cfg(test)]` module and nowhere wider.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::collections::{BTreeMap, BTreeSet};
    use std::io::Write as _;

    use super::*;

    /// A content page, in the exact shape `texi2any` writes: navigation table, node anchor before
    /// the heading, index anchors, a menu table, then a subsection.
    const CONTENT: &str = r##"<!DOCTYPE html PUBLIC "-//W3C//DTD HTML 4.01 Transitional//EN">
<html>
<!-- Created by GNU Texinfo 6.8 -->
<head>
<title>1.1 Writing pitches (LilyPond Notation Reference)</title>
<style type="text/css">
<!--
a.summary-letter {text-decoration: none}
-->
</style>
</head>
<body lang="en" class="notation">
<div id="main">
<div class="section" id="writing-pitches">
<table class="nav_table">
<tr><td align="left">[<a href="pitches.html" title="Up section">  Up: Pitches </a>]</td></tr>
</table>
<span id="Writing-pitches"></span><h3 class="section">1.1 Writing pitches</h3>

<p>This section discusses how to input pitches.  There are two
different ways to place notes in octaves.
</p>

<table class="menu" border="0">
<tr><td align="left"><a href="#absolute-octave-entry">1.1.1 Absolute octave entry</a></td></tr>
</table>

<div class="subsection" id="absolute-octave-entry">
<span id="Absolute-octave-entry"></span><h4 class="subsection">1.1.1 Absolute octave entry</h4>
<span id="index-pitch-name"></span>
<span id="index-_005cfixed"></span>
<p>Pitches may be written with <code>&#39;</code> and <code>&lt;</code>&nbsp;marks.</p>
</div>
</div>
</div>
</body>
</html>
"##;

    /// A redirect stub, which 405 of the Notation Reference's 624 English files are.
    const STUB: &str = r#"<!DOCTYPE html PUBLIC "-//W3C//DTD HTML 4.01 Transitional//EN">
<html>
<!-- This file redirects to the location of a node or anchor -->
<head>
<title>Absolute octave entry (LilyPond Notation Reference)</title>
<meta http-equiv="Refresh" content="0; url=writing-pitches.html#absolute-octave-entry">
</head>
<body lang="en" class="notation">
<p>The node you are looking for is at <a href="writing-pitches.html#absolute-octave-entry">Absolute octave entry</a>.</p>
</body>
</html>
"#;

    #[test]
    fn a_content_page_yields_its_title_manual_and_sections() {
        let page = read(CONTENT);

        assert_eq!(page.title.as_deref(), Some("1.1 Writing pitches"));
        assert_eq!(
            page.manual_title.as_deref(),
            Some("LilyPond Notation Reference"),
            "the manual is the parenthesis, and it is not left in the title"
        );
        assert_eq!(page.manual_class.as_deref(), Some("notation"));
        assert!(!page.is_stub());

        let ids: Vec<_> = page
            .sections
            .iter()
            .map(|section| section.id.as_str())
            .collect();
        assert_eq!(ids, vec!["writing-pitches", "absolute-octave-entry"]);
        assert_eq!(page.sections[0].level, SectionLevel::Section);
        assert_eq!(page.sections[1].level, SectionLevel::Subsection);
        assert_eq!(page.sections[0].heading, "1.1 Writing pitches");
        assert_eq!(page.sections[1].heading, "1.1.1 Absolute octave entry");
    }

    #[test]
    fn navigation_and_menu_tables_are_not_text() {
        let page = read(CONTENT);

        let text = &page.sections[0].text;
        assert!(
            text.starts_with("This section discusses how to input pitches."),
            "the navigation table precedes the prose and must not be in it: {text:?}"
        );
        assert!(
            !text.contains("Up: Pitches"),
            "navigation furniture would make every page match a query about its neighbours"
        );
        assert!(
            !text.contains("1.1.1 Absolute octave entry"),
            "the menu table repeats the subsection titles: {text:?}"
        );
    }

    #[test]
    fn entities_are_decoded_and_whitespace_collapsed() {
        let page = read(CONTENT);

        assert_eq!(
            page.sections[1].text, "Pitches may be written with ' and < marks.",
            "&#39; and &lt; decoded, &nbsp; a plain space, the line break collapsed"
        );
        assert_eq!(
            page.sections[0].text,
            "This section discusses how to input pitches. There are two different ways to place \
             notes in octaves."
        );
    }

    #[test]
    fn index_anchors_become_terms_attributed_to_their_section() {
        let page = read(CONTENT);

        assert!(
            page.sections[0].index_entries.is_empty(),
            "both index anchors sit inside the subsection"
        );
        let entries = &page.sections[1].index_entries;
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.term.as_str())
                .collect::<Vec<_>>(),
            vec!["pitch name", "\\fixed"],
            "a hyphen is a space; the backslash is an escape"
        );
        assert_eq!(
            entries[1].anchor, "index-_005cfixed",
            "kept verbatim, for the link"
        );
    }

    #[test]
    fn a_stub_is_read_as_the_redirect_it_is() {
        let page = read(STUB);

        assert!(page.is_stub());
        assert_eq!(
            page.redirect,
            Some(Redirect {
                page: "writing-pitches.html".to_owned(),
                anchor: Some("absolute-octave-entry".to_owned()),
            })
        );
        assert_eq!(page.title.as_deref(), Some("Absolute octave entry"));
        assert!(
            page.sections.is_empty(),
            "a stub has no content to index; its value is where it points"
        );
    }

    #[test]
    fn the_sectioning_vocabulary_is_the_one_the_manuals_use() {
        // Every class observed in the real 2.26.0 corpus, plus the numbered families that the
        // observed ones imply.
        for (class, expected) in [
            ("top", SectionLevel::Top),
            ("part", SectionLevel::Part),
            ("chapter", SectionLevel::Chapter),
            ("appendix", SectionLevel::Chapter),
            ("unnumbered", SectionLevel::Chapter),
            ("section", SectionLevel::Section),
            ("appendixsec", SectionLevel::Section),
            ("unnumberedsec", SectionLevel::Section),
            ("subsection", SectionLevel::Subsection),
            ("appendixsubsec", SectionLevel::Subsection),
            ("unnumberedsubsec", SectionLevel::Subsection),
            ("subsubsection", SectionLevel::Subsubsection),
            ("unnumberedsubsubsec", SectionLevel::Subsubsection),
            ("appendixsubsubsec", SectionLevel::Subsubsection),
        ] {
            assert_eq!(
                SectionLevel::from_class(class),
                Some(expected),
                "{class} is a {expected:?}"
            );
        }

        for class in ["example", "float", "menu", "nav_table", ""] {
            assert_eq!(
                SectionLevel::from_class(class),
                None,
                "{class} is not a sectioning class"
            );
        }
    }

    #[test]
    fn an_anchors_duplicate_suffix_belongs_to_the_anchor_not_to_the_term() {
        assert_eq!(
            decode_anchor("_005cRemoveEmptyStaves"),
            "\\RemoveEmptyStaves"
        );
        assert_eq!(
            decode_anchor("_005cRemoveEmptyStaves-1"),
            "\\RemoveEmptyStaves",
            "the -1 disambiguates two anchors for one term"
        );
        assert_eq!(
            decode_anchor("octave-specification_002c-absolute"),
            "octave specification, absolute",
            "hyphens are spaces and the comma is an escape"
        );
        assert_eq!(
            decode_anchor("Arabic-semi_002dflat-symbol"),
            "Arabic semi-flat symbol",
            "a literal hyphen is _002d, which is what makes the space rule unambiguous"
        );
        assert_eq!(decode_anchor("_005c_0027"), "\\'");
        assert_eq!(
            decode_anchor("a_00"),
            "a_00",
            "a truncated escape is left alone rather than dropped"
        );
    }

    /// A section in the shape `lilypond-book` and `texi2any` write a verbatim example and its "See
    /// also" in: highlighted source, the engraved image linked to its `.ly` file, then links into
    /// the Internals Reference — one of them twice, one with an anchor.
    const EXAMPLE: &str = r#"<body lang="en" class="notation">
<div class="subsection" id="absolute-octave-entry">
<h4 class="subsection">1.1.1 Absolute octave entry</h4>
<blockquote>
<pre class="verbatim"><span class="p">{</span>
<span class="w">  </span><span class="nb nb-MusicFunction">\clef</span><span class="w"> </span><span class="nb nb-Clef">treble</span>
<span class="w">  </span><span class=" -Pitch">c&#39;</span><span class="m">4</span>
<span class="p">}</span>
</pre>

<a href="../f2/lily-eeff9f7b.ly">
  <img align="middle" border="0" src="../f2/lily-eeff9f7b.png" alt="[image of music]"></a>
</blockquote>
<pre class="example">lilypond --pdf file.ly
</pre>
<h4 class="subheading">See also</h4>
<p>Internals Reference:
<a href="../internals/relativeoctavemusic.html">RelativeOctaveMusic</a>,
<a href="../internals/accidental_002dinterface.html#accidental_002dinterface">accidental-interface</a>,
<a href="../internals/relativeoctavemusic.html"><code>RelativeOctaveMusic</code></a>,
<a href="pitches.html">Pitches</a>.
</p>
</div></body>"#;

    #[test]
    fn a_verbatim_example_is_kept_as_the_source_the_manual_prints() {
        let page = read(EXAMPLE);
        let section = &page.sections[0];

        assert_eq!(
            section.examples,
            vec!["{\n  \\clef treble\n  c'4\n}".to_owned()],
            "highlighting spans removed, the entity decoded, the indentation and the line breaks \
             kept — and the `example` block is not an example to insert"
        );
        assert!(
            section.text.contains("\\clef treble"),
            "the example is still searchable text as well: {:?}",
            section.text
        );
    }

    #[test]
    fn links_into_the_internals_reference_are_recorded_once_each() {
        let page = read(EXAMPLE);

        assert_eq!(
            page.sections[0].references,
            vec![
                Reference {
                    name: "RelativeOctaveMusic".to_owned(),
                    page: "internals/relativeoctavemusic.html".to_owned(),
                },
                Reference {
                    name: "accidental-interface".to_owned(),
                    page: "internals/accidental_002dinterface.html".to_owned(),
                },
            ],
            "the anchor dropped, the repeated link recorded once, and a link to another page of \
             the same manual is not a reference"
        );
        assert_eq!(internals_page("../internals/sub/page.html"), None);
        assert_eq!(internals_page("../../internals/page.html"), None);
        assert_eq!(internals_page("../internals/page.png"), None);
    }

    #[test]
    fn an_unknown_entity_is_left_verbatim_rather_than_deleted() {
        let page = read(
            r#"<body class="notation"><div class="section" id="s"><h3 class="section">H</h3>
               <p>&notanentity; and &amp; and &#x27;</p></div></body>"#,
        );
        assert_eq!(page.sections[0].text, "&notanentity; and & and '");
    }

    /// The environment variable naming a real unpacked documentation prefix, as
    /// [`super::super::tests`] uses it.
    const REAL_PREFIX_VARIABLE: &str = "LILYFORGE_TEST_DOCUMENTATION_PREFIX";

    /// The eight manuals the index covers.
    const INDEXED_MANUALS: [&str; 8] = [
        "learning",
        "notation",
        "usage",
        "essay",
        "extending",
        "music-glossary",
        "web",
        "changes",
    ];

    /// Whether `path` names an HTML file.
    fn is_html(path: &std::path::Path) -> bool {
        path.extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("html"))
    }

    /// What reading one manual established.
    #[derive(Default)]
    struct Tally {
        pages: usize,
        stubs: usize,
        titled: usize,
        sections: usize,
        text_bytes: usize,
        terms: BTreeSet<String>,
        examples: usize,
        example_bytes: usize,
        references: usize,
    }

    /// Read every English page of one manual, asserting what must hold of each.
    fn read_manual(directory: &std::path::Path, manual: &str) -> Tally {
        let mut tally = Tally::default();
        let entries = std::fs::read_dir(directory)
            .unwrap_or_else(|_| panic!("the corpus has no {manual} directory at {directory:?}"));

        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(std::ffi::OsStr::to_str) else {
                continue;
            };
            // English pages only: a translation is `<page>.<lang>.html`.
            if !is_html(&path) || name.matches('.').count() > 1 {
                continue;
            }

            let html = std::fs::read_to_string(&path).expect("a readable page");
            let page = read(&html);
            tally.pages += 1;
            tally.titled += usize::from(page.title.is_some());

            if page.is_stub() {
                tally.stubs += 1;
                let redirect = page.redirect.as_ref().expect("a stub redirects somewhere");
                assert!(
                    is_html(std::path::Path::new(&redirect.page)),
                    "{manual}/{name}: a stub points at a page, not at {:?}",
                    redirect.page
                );
            } else if !name.ends_with("_toc.html") && !name.ends_with("-big-page.html") {
                assert!(
                    page.title.is_some(),
                    "{manual}/{name}: every content page has a title"
                );
            }

            for section in &page.sections {
                tally.sections += 1;
                tally.text_bytes += section.text.len();
                // Markers that carry an attribute. A bare tag name is *not* usable as one: the
                // manuals legitimately discuss `<p>`, `</p>`, `<lilypond>` and `<musicxmlfile>`,
                // written escaped and correctly decoded — `usage/music-fragment-options.html`
                // says "`<p>` before and `</p>` after the snippet" and failed an earlier version
                // of this assertion for being right. No escaped tag anywhere in the corpus carries
                // an attribute, so these four can only be markup that leaked.
                for tag in ["<span id=", "<div class=", "<table class=", "<a href="] {
                    assert!(
                        !section.text.contains(tag),
                        "{manual}/{name} §{}: {tag} survived into the text",
                        section.id
                    );
                }
                tally
                    .terms
                    .extend(section.index_entries.iter().map(|entry| entry.term.clone()));
                tally.examples += section.examples.len();
                tally.example_bytes += section.examples.iter().map(String::len).sum::<usize>();
                tally.references += section.references.len();
                for example in &section.examples {
                    assert!(
                        !example.contains("<span") && !example.contains("</span>"),
                        "{manual}/{name} §{}: highlighting markup survived into an example",
                        section.id
                    );
                }
            }
        }
        tally
    }

    /// Read every English page of the indexed manuals, and hold the reader to what
    /// `docs/DOCUMENTATION-SERVICE.md` §1 measured.
    ///
    /// This is the test that makes a hand-written reader of one generator's output defensible: it
    /// is not checked against a fixture written to match it, it is checked against 1,390 real
    /// pages.
    #[test]
    fn the_reader_holds_against_the_whole_real_corpus() {
        let Some(prefix) = std::env::var_os(REAL_PREFIX_VARIABLE) else {
            let mut stderr = std::io::stderr().lock();
            let _ = writeln!(
                stderr,
                "lilytool: SKIPPING — {REAL_PREFIX_VARIABLE} is not set, so the whole-corpus \
                 reader test does nothing."
            );
            return;
        };
        let documentation = std::path::Path::new(&prefix)
            .join(super::super::HTML_SUBPATH)
            .join("Documentation");

        let mut total = Tally::default();
        let mut stubs: BTreeMap<&str, usize> = BTreeMap::new();
        for manual in INDEXED_MANUALS {
            let tally = read_manual(&documentation.join(manual), manual);
            stubs.insert(manual, tally.stubs);
            total.pages += tally.pages;
            total.titled += tally.titled;
            total.sections += tally.sections;
            total.text_bytes += tally.text_bytes;
            total.terms.extend(tally.terms);
            total.examples += tally.examples;
            total.example_bytes += tally.example_bytes;
            total.references += tally.references;
        }

        // The measurements `docs/DOCUMENTATION-SERVICE.md` §1 records, asserted rather than
        // restated: if a future documentation build changes the split, this says so.
        assert_eq!(
            total.pages, 1390,
            "the English corpus of the manuals the design names"
        );
        assert_eq!(total.titled, 1390, "every page has a title");
        assert_eq!(
            total.sections, 1349,
            "every sectioning div the corpus contains"
        );
        assert_eq!(
            stubs.get("notation").copied(),
            Some(405),
            "the Notation Reference groups subsections and stubs the rest"
        );
        assert_eq!(
            stubs.get("learning").copied(),
            Some(0),
            "the Learning Manual gives every node its own page"
        );
        assert_eq!(stubs.get("usage").copied(), Some(0));
        assert_eq!(
            total.terms.len(),
            3917,
            "the manuals carry their own symbol index"
        );
        assert_eq!(
            total.examples, 1682,
            "every `@lilypond[verbatim]` example the eight manuals print"
        );
        assert!(
            (300_000..600_000).contains(&total.example_bytes),
            "example source is {} bytes; far more means highlighting markup or page text is being \
             captured with it",
            total.example_bytes
        );
        assert_eq!(
            total.references, 516,
            "links into the Internals Reference, once per section"
        );

        // Two bounds rather than one number, because the exact byte count is a property of a
        // documentation build. Both edges are a real defect that happened:
        //
        // - too much means the sidebar table of contents is being indexed as section text again,
        //   which put the total at 7.2 MB and made every Learning Manual page match every query
        //   about any of its headings;
        // - too little means prose is being discarded at a subheading again, which put it at
        //   215 KB and left the sections that have a "See also" with no text at all.
        assert!(
            (2_000_000..4_000_000).contains(&total.text_bytes),
            "extracted text is {} bytes, outside the range that means prose and only prose",
            total.text_bytes
        );

        // And one section's text, exactly, because a range cannot say that the *right* text is
        // there. This section has a "See also" subheading after its single paragraph, which is
        // the shape that used to lose everything before it.
        let polyphony = read(
            &std::fs::read_to_string(
                documentation.join("learning/single_002dstaff-polyphony.html"),
            )
            .expect("a readable page"),
        );
        let section = polyphony.sections.first().expect("its one subsection");
        assert!(
            section.text.starts_with(
                "Polyphonic music in LilyPond, while not difficult, uses concepts that we have not \
                 discussed yet"
            ),
            "the section's own prose, not its manual's table of contents: {:?}",
            section.text.chars().take(120).collect::<String>()
        );
        assert!(
            section.text.contains("See also"),
            "and its subheading is content, not a second title"
        );
    }

    #[test]
    fn something_that_is_not_a_manual_page_yields_no_sections_rather_than_a_wrong_one() {
        let page = read("<html><body><p>hello</p></body></html>");
        assert!(page.sections.is_empty());
        assert_eq!(page.title, None);
        assert!(!page.is_stub());
    }
}
