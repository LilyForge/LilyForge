// SPDX-License-Identifier: MIT OR Apache-2.0

//! LilyForge's own manual, as a documentation corpus of its own.
//!
//! LilyForge's user and developer documentation is a separately labelled corpus, and **Open
//! LilyForge Manual** opens it. This module is both: the mdBook under `docs/book/src`, embedded at
//! compile time, rendered to HTML pages the documentation scheme serves, and cut into one
//! [`DocEntry`] per heading so that the same ranked search that answers over LilyPond's manuals
//! answers over this one — labelled [`MANUAL`], never mixed into a LilyPond manual's name.
//!
//! # Why embedded, and why rendered here rather than by `mdbook`
//!
//! LilyPond's manuals are found on disk because they belong to an installation. This manual belongs
//! to the binary: it describes exactly the LilyForge that is running, so it travels inside it and
//! is present on a machine with no LilyPond documentation at all — which, by
//! [`docs/DOCUMENTATION-SERVICE.md`][doc] §1.1, is most of them.
//!
//! `mdbook build` produces the same pages as a website, and a website is the wrong shape here. Its
//! navigation sidebar, theme and search are scripts, and the documentation scheme serves every page
//! under `default-src 'none'` — a policy that exists so that nothing framed inside the IDE runs
//! code. Relaxing that for one corpus would weaken it for the other. So the Markdown is rendered by
//! the parser `mdbook` itself is built on, into pages whose navigation is plain links.
//!
//! # What the rendering changes
//!
//! - A link to another chapter, `snippets.md#quick-insert`, becomes `snippets.html#quick-insert`,
//!   and heading anchors are generated the way `mdbook` generates them, so the anchors the book's
//!   authors already link to exist.
//! - A link that leaves the manual is **shown, not followed**: its text and its address are kept,
//!   but nothing navigates the IDE's documentation frame to a remote site.
//! - Raw HTML in the Markdown is rendered as the text it is.
//!
//! [doc]: https://github.com/LilyForge/LilyForge/blob/main/docs/DOCUMENTATION-SERVICE.md

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::OnceLock;

use pulldown_cmark::{CodeBlockKind, CowStr, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::docs::index::{rank, DocEntry, DocHit, DocQuery};
use crate::docs::texinfo::SectionLevel;

/// The manual name every entry and hit from this corpus carries.
pub const MANUAL: &str = "lilyforge";

/// The first path segment the documentation scheme serves this manual under, beside LilyPond's
/// `Documentation`.
pub const SERVED_DIRECTORY: &str = "LilyForge";

/// The manual's table of contents, relative to [`SERVED_DIRECTORY`].
pub const CONTENTS_PAGE: &str = "index.html";

/// The stylesheet every page links, relative to [`SERVED_DIRECTORY`].
const STYLESHEET_PAGE: &str = "manual.css";

/// The book's own table of contents, which decides reading order, parts and nesting.
const SUMMARY: &str = include_str!("../../../../docs/book/src/SUMMARY.md");

/// The stylesheet, which carries both a light and a dark palette and no script.
const STYLESHEET: &str = include_str!("manual.css");

/// One chapter's path within the book, and its Markdown.
macro_rules! chapter {
    ($path:literal) => {
        (
            $path,
            include_str!(concat!("../../../../docs/book/src/", $path)),
        )
    };
}

/// Every chapter `SUMMARY.md` links.
///
/// A list rather than a directory walk, because `include_str!` needs a literal. The test
/// `every_chapter_the_summary_links_is_embedded_and_nothing_else` fails when the book gains or loses
/// a chapter and this list does not follow.
const CHAPTERS: [(&str, &str); 46] = [
    chapter!("introduction.md"),
    chapter!("getting-started.md"),
    chapter!("user-guide/index.md"),
    chapter!("user-guide/editing.md"),
    chapter!("user-guide/building.md"),
    chapter!("user-guide/toolchains-and-targets.md"),
    chapter!("user-guide/inspection-tour.md"),
    chapter!("user-guide/artifacts.md"),
    chapter!("user-guide/navigating.md"),
    chapter!("user-guide/grob-inspector.md"),
    chapter!("user-guide/property-provenance.md"),
    chapter!("user-guide/override-generator.md"),
    chapter!("user-guide/debugger.md"),
    chapter!("user-guide/search-and-metadata.md"),
    chapter!("user-guide/documentation.md"),
    chapter!("user-guide/snippets.md"),
    chapter!("user-guide/transformations.md"),
    chapter!("user-guide/new-projects.md"),
    chapter!("user-guide/proofreading.md"),
    chapter!("user-guide/accessibility.md"),
    chapter!("user-guide/themes.md"),
    chapter!("user-guide/recovery-and-safe-mode.md"),
    chapter!("user-guide/command-line.md"),
    chapter!("user-guide/editors.md"),
    chapter!("developer-guide/index.md"),
    chapter!("developer-guide/building.md"),
    chapter!("developer-guide/workspace-layout.md"),
    chapter!("developer-guide/testing.md"),
    chapter!("developer-guide/performance.md"),
    chapter!("developer-guide/lilycore.md"),
    chapter!("developer-guide/toolchain-and-fixtures.md"),
    chapter!("developer-guide/lilyproject.md"),
    chapter!("developer-guide/lilybuild.md"),
    chapter!("developer-guide/lilyparse.md"),
    chapter!("developer-guide/lilyls.md"),
    chapter!("developer-guide/lilyls-server.md"),
    chapter!("developer-guide/lilybridge.md"),
    chapter!("developer-guide/point-and-click.md"),
    chapter!("developer-guide/groblens.md"),
    chapter!("developer-guide/grobtrace.md"),
    chapter!("developer-guide/click-to-provenance.md"),
    chapter!("developer-guide/lilyforge.md"),
    chapter!("developer-guide/lilyforge-cli.md"),
    chapter!("developer-guide/rfc-process.md"),
    chapter!("architecture.md"),
    chapter!("api-reference.md"),
];

/// One page of the manual, in reading order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualPage {
    /// Its path relative to [`SERVED_DIRECTORY`]: `user-guide/snippets.html`.
    pub path: String,
    /// Its title, as the book's table of contents gives it.
    pub title: String,
    /// The part of the book it belongs to — `User guide` — or `None` before the first part.
    pub part: Option<String>,
    /// How deep the table of contents nests it: `0` at the top.
    pub depth: usize,
}

/// LilyForge's manual: its pages, rendered, and its sections, searchable.
#[derive(Debug)]
pub struct LilyForgeManual {
    pages: Vec<ManualPage>,
    /// The rendered body of each page, parallel to `pages`.
    bodies: Vec<String>,
    entries: Vec<DocEntry>,
    /// Always empty — the book writes no index terms — and kept so the search is the same function
    /// LilyPond's index uses rather than a second one.
    symbols: BTreeMap<String, Vec<usize>>,
}

impl LilyForgeManual {
    /// The manual, rendered on first use and held for the life of the process.
    ///
    /// Rendering is milliseconds; `manual::tests::the_whole_book_renders_quickly` holds that.
    pub fn get() -> &'static Self {
        static MANUAL_INSTANCE: OnceLock<LilyForgeManual> = OnceLock::new();
        MANUAL_INSTANCE.get_or_init(Self::render)
    }

    /// Every page, in the order the book's table of contents gives them.
    #[must_use]
    pub fn pages(&self) -> &[ManualPage] {
        &self.pages
    }

    /// Every section, in reading order.
    #[must_use]
    pub fn entries(&self) -> &[DocEntry] {
        &self.entries
    }

    /// One section.
    #[must_use]
    pub fn entry(&self, index: usize) -> Option<&DocEntry> {
        self.entries.get(index)
    }

    /// Search this manual, ranked as LilyPond's manuals are.
    ///
    /// A query restricted to another manual matches nothing here, which is what keeps the two
    /// corpora separately labelled rather than blended.
    #[must_use]
    pub fn search(&self, query: &DocQuery) -> Vec<DocHit> {
        rank(&self.entries, &self.symbols, query)
    }

    /// The section a link names, or the page's first section when the anchor names none.
    #[must_use]
    pub fn locate(&self, page: &str, anchor: &str) -> Option<usize> {
        self.entries
            .iter()
            .position(|entry| entry.page == page && entry.anchor == anchor && !anchor.is_empty())
            .or_else(|| self.entries.iter().position(|entry| entry.page == page))
    }

    /// The bytes and media type for one file of the manual, `path` relative to
    /// [`SERVED_DIRECTORY`]; `None` for anything the manual does not contain.
    ///
    /// Answered from memory: nothing about this corpus touches the filesystem, so there is no path
    /// to resolve and nothing a request could climb out of.
    #[must_use]
    pub fn serve(&self, path: &str) -> Option<(Vec<u8>, &'static str)> {
        let path = path.trim_start_matches('/');
        let html = crate::docs::serve::media_type("page.html")?;
        if path == STYLESHEET_PAGE {
            let css = crate::docs::serve::media_type(STYLESHEET_PAGE)?;
            return Some((STYLESHEET.as_bytes().to_vec(), css));
        }
        if path == CONTENTS_PAGE {
            return Some((self.document(None).into_bytes(), html));
        }
        let position = self.pages.iter().position(|page| page.path == path)?;
        Some((self.document(Some(position)).into_bytes(), html))
    }

    /// Read the summary and render every chapter.
    fn render() -> Self {
        let sources: BTreeMap<&str, &str> = CHAPTERS.iter().copied().collect();
        let mut manual = Self {
            pages: Vec::new(),
            bodies: Vec::new(),
            entries: Vec::new(),
            symbols: BTreeMap::new(),
        };
        for (page, source) in summary(SUMMARY) {
            let Some(markdown) = sources.get(source.as_str()) else {
                continue;
            };
            let rendered = render_chapter(markdown, &page);
            manual.entries.extend(rendered.sections);
            manual.bodies.push(rendered.html);
            manual.pages.push(page);
        }
        manual
    }

    /// A whole HTML document: one page, or the table of contents when `position` is `None`.
    fn document(&self, position: Option<usize>) -> String {
        let current = position.and_then(|position| self.pages.get(position));
        let depth = current.map_or(0, |page| page.path.matches('/').count());
        let up = "../".repeat(depth);
        let title = current.map_or("Contents", |page| page.title.as_str());

        let mut document = String::with_capacity(16 * 1024);
        let _ = write!(
            document,
            "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
             <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
             <title>{} (LilyForge Manual)</title>\n\
             <link rel=\"stylesheet\" href=\"{up}{STYLESHEET_PAGE}\">\n</head>\n<body>\n",
            escape(title)
        );
        document.push_str("<nav class=\"toc\" aria-label=\"LilyForge Manual\">\n");
        let _ = writeln!(
            document,
            "<p class=\"toc-title\"><a href=\"{up}{CONTENTS_PAGE}\">LilyForge Manual</a></p>"
        );
        self.write_contents(&mut document, &up, position);
        document.push_str("</nav>\n<main>\n");

        if let (Some(position), Some(body)) = (
            position,
            position.and_then(|position| self.bodies.get(position)),
        ) {
            document.push_str(body);
            self.write_pager(&mut document, &up, position);
        } else {
            document.push_str("<h1>LilyForge Manual</h1>\n");
            self.write_contents(&mut document, &up, None);
        }
        document.push_str("</main>\n</body>\n</html>\n");
        document
    }

    /// The table of contents as nested-by-class lists, one per part.
    fn write_contents(&self, document: &mut String, up: &str, current: Option<usize>) {
        let mut part: Option<Option<&str>> = None;
        for (position, page) in self.pages.iter().enumerate() {
            if part != Some(page.part.as_deref()) {
                if part.is_some() {
                    document.push_str("</ul>\n");
                }
                if let Some(name) = page.part.as_deref() {
                    let _ = writeln!(document, "<p class=\"toc-part\">{}</p>", escape(name));
                }
                document.push_str("<ul>\n");
                part = Some(page.part.as_deref());
            }
            let marker = if current == Some(position) {
                " aria-current=\"page\""
            } else {
                ""
            };
            let _ = writeln!(
                document,
                "<li class=\"depth-{}\"><a href=\"{up}{}\"{marker}>{}</a></li>",
                page.depth.min(2),
                page.path,
                escape(&page.title)
            );
        }
        if part.is_some() {
            document.push_str("</ul>\n");
        }
    }

    /// Links to the previous and next page in reading order.
    fn write_pager(&self, document: &mut String, up: &str, position: usize) {
        document.push_str("<nav class=\"pager\" aria-label=\"Pages\">\n");
        let neighbour = |offset: Option<usize>| offset.and_then(|at| self.pages.get(at));
        for (page, rel, label) in [
            (neighbour(position.checked_sub(1)), "prev", "Previous"),
            (neighbour(position.checked_add(1)), "next", "Next"),
        ] {
            match page {
                Some(page) => {
                    let _ = writeln!(
                        document,
                        "<a rel=\"{rel}\" href=\"{up}{}\">{label}: {}</a>",
                        page.path,
                        escape(&page.title)
                    );
                }
                None => document.push_str("<span></span>\n"),
            }
        }
        document.push_str("</nav>\n");
    }
}

/// The pages `SUMMARY.md` lists, in order, each with the Markdown path it is rendered from.
///
/// The subset of mdBook's summary format this book uses: a `# Part` heading, a prefix chapter
/// written as a bare link, and numbered chapters as `- [Title](path.md)` list items nested by two
/// spaces. The summary's own `# Summary` title precedes every link and names no part.
fn summary(text: &str) -> Vec<(ManualPage, String)> {
    let mut pages = Vec::new();
    let mut part: Option<String> = None;
    let mut seen_link = false;

    for line in text.lines() {
        let trimmed = line.trim_start();
        if let Some(heading) = trimmed.strip_prefix("# ") {
            if seen_link {
                part = Some(heading.trim().to_owned());
            }
            continue;
        }
        let indent = line.len() - trimmed.len();
        let (item, depth) = trimmed
            .strip_prefix("- ")
            .map_or((trimmed, 0), |item| (item, indent / 2));
        let Some(rest) = item.strip_prefix('[') else {
            continue;
        };
        let Some((title, rest)) = rest.split_once("](") else {
            continue;
        };
        let Some((source, _)) = rest.split_once(')') else {
            continue;
        };
        let Some(stem) = source.strip_suffix(".md") else {
            continue;
        };
        seen_link = true;
        pages.push((
            ManualPage {
                path: format!("{stem}.html"),
                // The summary writes code spans in titles — `` `lilycore`, the foundations `` — and
                // a title is shown as text: in the table of contents, a tab and a search result.
                title: title.replace('`', ""),
                part: part.clone(),
                depth,
            },
            source.to_owned(),
        ));
    }
    pages
}

/// One chapter, rendered.
struct RenderedChapter {
    html: String,
    sections: Vec<DocEntry>,
}

/// Render one chapter to an HTML body and cut it into sections.
#[allow(clippy::too_many_lines)] // One pass over the event stream; splitting it would hide the state.
fn render_chapter(markdown: &'static str, page: &ManualPage) -> RenderedChapter {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_TASKLISTS;
    let events: Vec<Event<'static>> = Parser::new_ext(markdown, options).collect();
    let anchors = heading_anchors(&events);

    let mut output: Vec<Event<'static>> = Vec::with_capacity(events.len());
    let mut sections: Vec<DocEntry> = Vec::new();
    let mut headings = anchors.into_iter();
    // For each open link, the address it leaves the manual for, or `None` for a link between
    // chapters — so its end can close what its start opened.
    let mut links: Vec<Option<String>> = Vec::new();
    let mut in_heading = false;
    let mut example: Option<String> = None;

    for event in events {
        match event {
            Event::Start(Tag::Heading {
                level,
                classes,
                attrs,
                ..
            }) => {
                let (anchor, title) = headings.next().unwrap_or_default();
                sections.push(entry(page, anchor.clone(), title, section_level(level)));
                in_heading = true;
                output.push(Event::Start(Tag::Heading {
                    level,
                    id: Some(CowStr::from(anchor)),
                    classes,
                    attrs,
                }));
            }
            Event::End(TagEnd::Heading(level)) => {
                in_heading = false;
                output.push(Event::End(TagEnd::Heading(level)));
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                let lilypond = matches!(
                    &kind,
                    CodeBlockKind::Fenced(info)
                        if info.split([',', ' ']).next() == Some("lilypond")
                );
                example = lilypond.then(String::new);
                output.push(Event::Start(Tag::CodeBlock(kind)));
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some(source) = example.take() {
                    let source = source.trim_end();
                    if !source.is_empty() {
                        current_section(&mut sections, page)
                            .examples
                            .push(source.to_owned());
                    }
                }
                output.push(Event::End(TagEnd::CodeBlock));
            }
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            }) => {
                let address = if leaves_the_manual(&dest_url) {
                    Some(dest_url.to_string())
                } else {
                    repository_address(&page.path, &dest_url)
                };
                if let Some(address) = address {
                    output.push(Event::Html(CowStr::from(format!(
                        "<span class=\"external-link\" title=\"{}\">",
                        escape(&address)
                    ))));
                    links.push(Some(address));
                } else {
                    output.push(Event::Start(Tag::Link {
                        link_type,
                        dest_url: CowStr::from(chapter_link(&dest_url)),
                        title,
                        id,
                    }));
                    links.push(None);
                }
            }
            Event::End(TagEnd::Link) => match links.pop().flatten() {
                Some(address) => output.push(Event::Html(CowStr::from(format!(
                    "</span> <span class=\"external-address\">({})</span>",
                    escape(&address)
                )))),
                None => output.push(Event::End(TagEnd::Link)),
            },
            // Raw HTML is shown as the text it is: nothing in the book is meant to be markup, and
            // a page served under this policy must not be able to smuggle any in.
            Event::Html(raw) | Event::InlineHtml(raw) => {
                if !in_heading {
                    push_text(current_section(&mut sections, page), &raw);
                }
                output.push(Event::Text(raw));
            }
            Event::Text(text) => {
                note_text(&mut sections, page, in_heading, example.as_mut(), &text);
                output.push(Event::Text(text));
            }
            Event::Code(text) => {
                note_text(&mut sections, page, in_heading, example.as_mut(), &text);
                output.push(Event::Code(text));
            }
            Event::SoftBreak | Event::HardBreak => {
                if !in_heading {
                    push_text(current_section(&mut sections, page), " ");
                }
                output.push(event);
            }
            other => output.push(other),
        }
    }

    let mut html = String::with_capacity(markdown.len() * 2);
    pulldown_cmark::html::push_html(&mut html, output.into_iter());
    for section in &mut sections {
        section.text = section
            .text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
    }
    RenderedChapter { html, sections }
}

/// Text read from the chapter: part of an example being collected, and — outside a heading, whose
/// text is already the section's title — part of the section's searchable prose.
fn note_text(
    sections: &mut Vec<DocEntry>,
    page: &ManualPage,
    in_heading: bool,
    example: Option<&mut String>,
    text: &str,
) {
    if let Some(source) = example {
        source.push_str(text);
    }
    if !in_heading {
        push_text(current_section(sections, page), text);
    }
}

/// The section prose belongs to, creating one for prose that precedes the chapter's first heading.
fn current_section<'sections>(
    sections: &'sections mut Vec<DocEntry>,
    page: &ManualPage,
) -> &'sections mut DocEntry {
    if sections.is_empty() {
        sections.push(entry(
            page,
            String::new(),
            page.title.clone(),
            SectionLevel::Chapter,
        ));
    }
    let last = sections.len() - 1;
    &mut sections[last]
}

/// Append prose to a section, separated from what is there.
fn push_text(section: &mut DocEntry, text: &str) {
    section.text.push(' ');
    section.text.push_str(text);
}

/// A new, empty section of `page`.
fn entry(page: &ManualPage, anchor: String, title: String, level: SectionLevel) -> DocEntry {
    DocEntry {
        manual: MANUAL.to_owned(),
        page: page.path.clone(),
        anchor,
        title,
        level,
        text: String::new(),
        terms: Vec::new(),
        examples: Vec::new(),
        references: Vec::new(),
    }
}

/// Every heading's anchor and plain-text title, in order, generated as `mdbook` generates them.
///
/// Lower-cased; letters, digits, `_` and `-` kept; whitespace a hyphen; everything else dropped;
/// and a repeated anchor numbered `-1`, `-2` — so a link the book's authors wrote against the
/// published book finds the same place here.
fn heading_anchors(events: &[Event<'_>]) -> Vec<(String, String)> {
    let mut anchors = Vec::new();
    let mut used: BTreeMap<String, usize> = BTreeMap::new();
    let mut title: Option<String> = None;

    for event in events {
        match event {
            Event::Start(Tag::Heading { .. }) => title = Some(String::new()),
            Event::Text(text) | Event::Code(text) => {
                if let Some(title) = title.as_mut() {
                    title.push_str(text);
                }
            }
            Event::End(TagEnd::Heading(_)) => {
                let title = title.take().unwrap_or_default();
                let base: String = title
                    .chars()
                    .filter_map(|character| {
                        if character.is_alphanumeric() || character == '_' || character == '-' {
                            Some(character.to_ascii_lowercase())
                        } else if character.is_whitespace() {
                            Some('-')
                        } else {
                            None
                        }
                    })
                    .collect();
                let count = used.entry(base.clone()).or_insert(0);
                let anchor = if *count == 0 {
                    base
                } else {
                    format!("{base}-{count}")
                };
                *count += 1;
                anchors.push((anchor, title.trim().to_owned()));
            }
            _ => {}
        }
    }
    anchors
}

/// The index level a Markdown heading level corresponds to.
const fn section_level(level: HeadingLevel) -> SectionLevel {
    match level {
        HeadingLevel::H1 => SectionLevel::Chapter,
        HeadingLevel::H2 => SectionLevel::Section,
        HeadingLevel::H3 => SectionLevel::Subsection,
        _ => SectionLevel::Subsubsection,
    }
}

/// Whether a link destination leaves the manual: it names a scheme (`https:`, `mailto:`).
fn leaves_the_manual(destination: &str) -> bool {
    destination
        .split_once(':')
        .is_some_and(|(scheme, _)| !scheme.is_empty() && !scheme.contains(['/', '#', '.']))
}

/// Where the book's sources live in the repository, for a link that climbs out of them.
const BOOK_SOURCE_DIRECTORY: [&str; 3] = ["docs", "book", "src"];

/// The repository a link out of the book's sources is shown as the address of.
const REPOSITORY_BLOB_URL: &str = "https://github.com/LilyForge/LilyForge/blob/main/";

/// For a relative link that climbs out of the book's own sources — `../../../SNIPPETS.md` from a
/// user-guide chapter names `docs/SNIPPETS.md` — the address of that file in the repository. Such a
/// link has no page here to open, and the published book has none either; it is shown with where
/// the file actually is.
///
/// The same holds for a link that stays inside the book but names something other than a chapter:
/// `../theme-builder/index.html` is a page with scripts of its own, which the manual does not
/// serve.
///
/// `None` for a link to a chapter, or to an anchor on the same page.
fn repository_address(page: &str, destination: &str) -> Option<String> {
    let (path, anchor) = destination
        .split_once('#')
        .map_or((destination, None), |(path, anchor)| (path, Some(anchor)));
    let mut parts: Vec<&str> = BOOK_SOURCE_DIRECTORY.to_vec();
    parts.extend(
        page.split('/')
            .rev()
            .skip(1)
            .collect::<Vec<_>>()
            .into_iter()
            .rev(),
    );
    for part in path.split('/') {
        match part {
            ".." => {
                parts.pop()?;
            }
            "." | "" => {}
            other => parts.push(other),
        }
    }
    let names_a_chapter = path.is_empty()
        || std::path::Path::new(path)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("md"));
    if parts.starts_with(&BOOK_SOURCE_DIRECTORY) && names_a_chapter {
        return None;
    }
    let mut address = format!("{REPOSITORY_BLOB_URL}{}", parts.join("/"));
    if let Some(anchor) = anchor {
        address.push('#');
        address.push_str(anchor);
    }
    Some(address)
}

/// A link between chapters, with `.md` rewritten to the page it is rendered as.
fn chapter_link(destination: &str) -> String {
    let (path, anchor) = destination
        .split_once('#')
        .map_or((destination, None), |(path, anchor)| (path, Some(anchor)));
    let path = path
        .strip_suffix(".md")
        .map_or_else(|| path.to_owned(), |stem| format!("{stem}.html"));
    match anchor {
        Some(anchor) => format!("{path}#{anchor}"),
        None => path,
    }
}

/// Escape text for an HTML attribute or element.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            other => escaped.push(other),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code; the allowance is an
    // inner attribute on the `#[cfg(test)]` module and nowhere wider.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::collections::BTreeSet;
    use std::io::Write as _;

    use super::*;

    /// Every `id="…"` a rendered body declares.
    fn declared_anchors(html: &str) -> BTreeSet<&str> {
        html.split(" id=\"")
            .skip(1)
            .filter_map(|rest| rest.split('"').next())
            .collect()
    }

    /// Every `href="…"` a document carries.
    fn links(html: &str) -> Vec<&str> {
        html.split("href=\"")
            .skip(1)
            .filter_map(|rest| rest.split('"').next())
            .collect()
    }

    fn page(path: &str) -> ManualPage {
        ManualPage {
            path: path.to_owned(),
            title: "A chapter".to_owned(),
            part: None,
            depth: 0,
        }
    }

    #[test]
    fn every_chapter_the_summary_links_is_embedded_and_nothing_else() {
        let linked: BTreeSet<String> = summary(SUMMARY)
            .into_iter()
            .map(|(_, source)| source)
            .collect();
        let embedded: BTreeSet<String> = CHAPTERS
            .iter()
            .map(|(path, _)| (*path).to_owned())
            .collect();
        assert_eq!(
            linked, embedded,
            "`docs/book/src/SUMMARY.md` and `CHAPTERS` must name the same chapters"
        );
        assert_eq!(LilyForgeManual::get().pages().len(), CHAPTERS.len());
    }

    #[test]
    fn the_summary_decides_reading_order_parts_and_nesting() {
        let manual = LilyForgeManual::get();
        let find = |path: &str| {
            manual
                .pages()
                .iter()
                .find(|page| page.path == path)
                .unwrap_or_else(|| panic!("{path} is a page"))
        };

        assert_eq!(manual.pages()[0].path, "introduction.html");
        assert_eq!(
            find("introduction.html").part,
            None,
            "a prefix chapter precedes every part"
        );
        let editing = find("user-guide/editing.html");
        assert_eq!(editing.part.as_deref(), Some("User guide"));
        assert_eq!(editing.depth, 1, "nested under the user guide's overview");
        assert_eq!(editing.title, "Editing");
        let overview = find("developer-guide/index.html");
        assert_eq!(overview.part.as_deref(), Some("Developer guide"));
        assert_eq!(overview.depth, 0);
        assert_eq!(find("architecture.html").part.as_deref(), Some("Reference"));
        assert_eq!(
            find("developer-guide/lilycore.html").title,
            "lilycore, the foundations",
            "a code span in the summary is not shown as backticks"
        );
    }

    #[test]
    fn every_link_between_chapters_lands_on_a_page_and_an_anchor_that_exist() {
        let manual = LilyForgeManual::get();
        let anchors: BTreeMap<&str, BTreeSet<&str>> = manual
            .pages()
            .iter()
            .zip(&manual.bodies)
            .map(|(page, body)| (page.path.as_str(), declared_anchors(body)))
            .collect();

        let mut checked = 0;
        for page in manual.pages() {
            let (document, _) = manual.serve(&page.path).expect("a served page");
            let document = String::from_utf8(document).expect("UTF-8");
            let directory = page
                .path
                .rsplit_once('/')
                .map_or("", |(directory, _)| directory);
            for link in links(&document) {
                assert!(
                    !leaves_the_manual(link),
                    "{}: `{link}` would navigate the documentation frame off the manual",
                    page.path
                );
                if link == STYLESHEET_PAGE || link.ends_with(&format!("/{STYLESHEET_PAGE}")) {
                    continue;
                }
                let (target, anchor) = link.split_once('#').unwrap_or((link, ""));
                let target = if target.is_empty() {
                    page.path.clone()
                } else {
                    normalise(directory, target)
                };
                if target == CONTENTS_PAGE {
                    continue;
                }
                let declared = anchors
                    .get(target.as_str())
                    .unwrap_or_else(|| panic!("{}: `{link}` names no page", page.path));
                assert!(
                    anchor.is_empty() || declared.contains(anchor),
                    "{}: `{link}` names an anchor its page does not declare",
                    page.path
                );
                checked += 1;
            }
        }
        assert!(
            checked > 1000,
            "the navigation alone is 42 links a page: {checked}"
        );
    }

    /// `directory/target`, with `..` components resolved.
    fn normalise(directory: &str, target: &str) -> String {
        let mut parts: Vec<&str> = directory
            .split('/')
            .filter(|part| !part.is_empty())
            .collect();
        for part in target.split('/') {
            match part {
                ".." => {
                    parts.pop();
                }
                "." | "" => {}
                other => parts.push(other),
            }
        }
        parts.join("/")
    }

    #[test]
    fn anchors_are_generated_as_mdbook_generates_them() {
        let rendered = render_chapter(
            "# Snippets and `Quick Insert`\n\n## Quick Insert\n\ntext\n\n## Quick Insert\n\n### What it isn't: a *macro*!\n",
            &page("user-guide/snippets.html"),
        );
        let anchors: Vec<_> = rendered
            .sections
            .iter()
            .map(|section| section.anchor.as_str())
            .collect();
        assert_eq!(
            anchors,
            vec![
                "snippets-and-quick-insert",
                "quick-insert",
                "quick-insert-1",
                "what-it-isnt-a-macro"
            ]
        );
        assert_eq!(rendered.sections[0].title, "Snippets and Quick Insert");
        assert_eq!(rendered.sections[1].level, SectionLevel::Section);
        assert_eq!(rendered.sections[1].text, "text");
        assert!(rendered.html.contains("<h2 id=\"quick-insert-1\">"));
    }

    #[test]
    fn a_link_that_leaves_the_manual_is_shown_rather_than_followed() {
        let rendered = render_chapter(
            "# Links\n\nSee [the repository](https://github.com/LilyForge/LilyForge), \
             [snippets](snippets.md#quick-insert) and <https://lilypond.org>.\n",
            &page("user-guide/index.html"),
        );
        assert!(
            rendered
                .html
                .contains("href=\"snippets.html#quick-insert\""),
            "a chapter link is rewritten to the page it is rendered as: {}",
            rendered.html
        );
        assert!(
            !rendered.html.contains("href=\"https:"),
            "nothing navigates off the manual: {}",
            rendered.html
        );
        assert!(
            rendered
                .html
                .contains("(https://github.com/LilyForge/LilyForge)</span>"),
            "the address is kept, readable and copyable: {}",
            rendered.html
        );
        assert_eq!(chapter_link("../architecture.md"), "../architecture.html");
        assert_eq!(
            repository_address("user-guide/snippets.html", "../../../SNIPPETS.md#scopes")
                .as_deref(),
            Some("https://github.com/LilyForge/LilyForge/blob/main/docs/SNIPPETS.md#scopes"),
            "a link out of the book's sources is shown as the file it names"
        );
        assert_eq!(
            repository_address("user-guide/snippets.html", "../architecture.md"),
            None
        );
        assert_eq!(
            repository_address("user-guide/themes.html", "../theme-builder/index.html").as_deref(),
            Some("https://github.com/LilyForge/LilyForge/blob/main/docs/book/src/theme-builder/index.html"),
            "a link to something in the book that is not a chapter is shown as the file it names"
        );
        assert_eq!(repository_address("user-guide/themes.html", "#top"), None);
        assert!(leaves_the_manual("mailto:someone@example.org"));
        assert!(!leaves_the_manual("#local-anchor"));
        assert!(!leaves_the_manual("../developer-guide/lilyls.md#a:b"));
    }

    #[test]
    fn raw_html_in_the_markdown_is_text_not_markup() {
        let rendered = render_chapter(
            "# Raw\n\n<script>alert(1)</script>\n\nInline <b onclick=\"x\">bold</b>.\n",
            &page("raw.html"),
        );
        assert!(!rendered.html.contains("<script"), "{}", rendered.html);
        assert!(!rendered.html.contains("<b "), "{}", rendered.html);
        assert!(
            rendered.html.contains("&lt;script&gt;"),
            "{}",
            rendered.html
        );
    }

    #[test]
    fn a_lilypond_code_block_is_an_example_and_other_code_is_not() {
        let rendered = render_chapter(
            "# Examples\n\n```lilypond\n\\relative { c'4 d e f }\n```\n\n```bash\nlilyforge build\n```\n",
            &page("examples.html"),
        );
        assert_eq!(
            rendered.sections[0].examples,
            vec!["\\relative { c'4 d e f }".to_owned()]
        );
        assert!(rendered.sections[0].text.contains("lilyforge build"));
    }

    #[test]
    fn the_corpus_is_labelled_and_answers_only_for_itself() {
        let manual = LilyForgeManual::get();
        let hits = manual.search(&DocQuery {
            text: "quick insert".to_owned(),
            ..DocQuery::default()
        });
        assert!(!hits.is_empty(), "the user guide documents Quick Insert");
        assert!(hits
            .iter()
            .filter_map(|hit| manual.entry(hit.entry))
            .all(|entry| entry.manual == MANUAL));
        assert!(
            manual
                .search(&DocQuery {
                    text: "quick insert".to_owned(),
                    manual: Some("notation".to_owned()),
                    ..DocQuery::default()
                })
                .is_empty(),
            "a query for a LilyPond manual is not answered from this one"
        );
        let first = manual
            .locate("user-guide/snippets.html", "")
            .expect("a section");
        assert_eq!(
            manual.entry(first).map(|entry| entry.page.as_str()),
            Some("user-guide/snippets.html")
        );
    }

    #[test]
    fn serving_answers_for_the_manual_and_nothing_else() {
        let manual = LilyForgeManual::get();

        let (css, media) = manual.serve("manual.css").expect("the stylesheet");
        assert!(media.starts_with("text/css"));
        assert!(!css.is_empty());

        let (contents, media) = manual.serve("/index.html").expect("the contents");
        assert!(media.starts_with("text/html"));
        let contents = String::from_utf8(contents).expect("UTF-8");
        assert!(contents.contains("href=\"user-guide/snippets.html\""));

        let (page, _) = manual.serve("user-guide/snippets.html").expect("a chapter");
        let page = String::from_utf8(page).expect("UTF-8");
        assert!(
            page.contains("href=\"../manual.css\""),
            "a nested page reaches the stylesheet"
        );
        assert!(
            page.contains("aria-current=\"page\""),
            "and marks where the reader is"
        );
        assert!(!page.contains("<script"), "no page carries a script");

        for refused in [
            "user-guide/snippets.md",
            "../Documentation/notation/pitches.html",
            "user-guide/nothing.html",
            "",
        ] {
            assert!(
                manual.serve(refused).is_none(),
                "{refused:?} is not in the manual"
            );
        }
    }

    #[test]
    fn the_whole_book_renders_quickly() {
        let started = std::time::Instant::now();
        let manual = LilyForgeManual::render();
        let elapsed = started.elapsed();
        let mut stderr = std::io::stderr().lock();
        let _ = writeln!(
            stderr,
            "lilytool: manual — {} pages, {} sections, {} KiB of rendered HTML, rendered in \
             {elapsed:?}",
            manual.pages().len(),
            manual.entries().len(),
            manual.bodies.iter().map(String::len).sum::<usize>() / 1024
        );
        assert!(manual.entries().len() > 200, "{}", manual.entries().len());
        // Generous for an unoptimised test build on a loaded runner; the release figure is
        // recorded in `docs/DOCUMENTATION-SERVICE.md`.
        assert!(
            elapsed < std::time::Duration::from_secs(2),
            "rendering the manual took {elapsed:?}"
        );
    }
}
