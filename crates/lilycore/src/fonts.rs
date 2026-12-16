// SPDX-License-Identifier: MIT OR Apache-2.0

//! The fonts installed on this computer, for choosing an editor font and for drawing a score.
//!
//! A webview cannot list the fonts it could render: `WebKit` implements no Local Font Access API, and
//! measuring text only confirms names already known. [`installed_families`] looks where each
//! platform keeps fonts and reads each font's own tables for the facts a code editor needs:
//!
//! - **name**: the typographic family (`name` ID 16) where the font has one, otherwise its legacy
//!   family (ID 1) — the name a CSS `font-family` resolves;
//! - **monospaced**: the `post` table's `isFixedPitch`, an `OS/2` PANOSE classification of Latin text
//!   with monospaced proportion, or — for the many older fonts that declare neither, Monaco and
//!   Courier among them — Latin letters, digits and punctuation that all advance by one width;
//! - **ligatures**: whether the `GSUB` table has a `liga` or `calt` feature, the features that turn
//!   `->` into an arrow in fonts such as Fira Code. It says the font *can* substitute, not which
//!   sequences it substitutes.
//!
//! # Fonts for a score
//!
//! `LilyPond`'s SVG output names its text fonts instead of carrying their outlines, and `LilyPond`'s
//! own text fonts are in its data tree, not installed, so a webview cannot find them by name.
//! [`score_faces`] finds the files, so the preview can load the very fonts the engraving was
//! measured with. A font installed on the computer needs no such help: the webview draws it by name.
//!
//! # Reading only what is needed
//!
//! Only the table directory and the three or four tables above are read from each file, by offset:
//! the system font folders of a Mac hold several hundred megabytes, most of it outlines and colour
//! bitmaps this module never needs. Memory-mapping would avoid the reads but needs `unsafe`, which
//! this crate forbids. The tables are parsed by `read-fonts`.
//!
//! Every file that cannot be read or parsed is skipped, so one broken font never hides the rest.
//! Enumeration still takes a noticeable fraction of a second on a machine with many fonts: call it
//! off any interactive thread and keep the result.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use read_fonts::tables::cmap::Cmap;
use read_fonts::tables::gsub::Gsub;
use read_fonts::tables::hhea::Hhea;
use read_fonts::tables::name::{Name, NameId};
use read_fonts::tables::os2::{Os2, SelectionFlags};
use read_fonts::tables::post::Post;
use read_fonts::types::Tag;
use read_fonts::{FontData, FontRead, TTCHeader, TableDirectory};

/// One installed font family, with every face of it summarised.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub struct FontFamily {
    /// The family name a CSS `font-family` resolves.
    pub name: String,
    /// Whether any face of the family declares fixed-pitch glyphs.
    pub monospaced: bool,
    /// Whether any monospaced face of the family has an OpenType `liga` or `calt` feature.
    pub ligatures: bool,
}

/// One font file that draws a family a score names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScoreFace {
    /// The family as the score names it — the string given to [`score_faces`], not the font's own
    /// spelling.
    pub family: String,
    /// The font file. Always a single font, never a collection.
    pub path: PathBuf,
    /// The `OS/2` weight class: 400 is regular, 700 bold.
    pub weight: u16,
    /// Whether the face is italic or oblique.
    pub italic: bool,
}

/// The faces a style can ask for in `LilyPond`'s SVG output: regular, bold and their italics.
const SCORE_STYLES: [(u16, bool); 4] = [(400, false), (700, false), (400, true), (700, true)];

/// `LilyPond`'s three logical families, each with the fonts behind it in the order its own
/// `00-lilypond-fonts.conf` prefers them. Bare `serif`, `sans` and `monospace` are not these: in
/// SVG output they name the system's fonts, which `LilyPond` measured, and nothing here replaces them.
const LOGICAL_FAMILIES: [(&str, &[&str]); 3] = [
    (
        "lilypond serif",
        &[
            "C059",
            "Century SchoolBook URW",
            "Century Schoolbook L",
            "TeX Gyre Schola",
            "DejaVu Serif",
        ],
    ),
    (
        "lilypond sans serif",
        &[
            "Nimbus Sans",
            "Nimbus Sans L",
            "TeX Gyre Heros",
            "DejaVu Sans",
        ],
    ),
    (
        "lilypond monospace",
        &[
            "Nimbus Mono PS",
            "Nimbus Mono",
            "Nimbus Mono L",
            "TeX Gyre Cursor",
            "DejaVu Sans Mono",
        ],
    ),
];

/// The files that draw those of `families` a renderer cannot find by name: the fonts in
/// `own_directories` (a `LilyPond` installation's `fonts/otf`), and whatever stands behind a logical
/// family, which may also be where this platform keeps fonts.
///
/// A family is one `font-family` value as `LilyPond` writes it: a font's name, one of its logical
/// families (`LilyPond Serif`, `LilyPond Sans Serif`, `LilyPond Monospace`), or a comma-separated list of either, of which the first
/// that is found answers. A family nothing is found for has no faces, which leaves the choice to
/// the renderer; so does the name of an installed font. Font collections and variation fonts are passed over: a renderer loading bytes
/// takes one font from a file, and `LilyPond` itself refuses variation fonts.
#[must_use]
pub fn score_faces(families: &[String], own_directories: &[PathBuf]) -> Vec<ScoreFace> {
    score_faces_in(families, own_directories, &font_directories())
}

/// [`score_faces`] with `platform_directories` in place of this platform's font folders. Within
/// each list the earlier directory is preferred, and `own_directories` come before all of them.
#[must_use]
pub fn score_faces_in(
    families: &[String],
    own_directories: &[PathBuf],
    platform_directories: &[PathBuf],
) -> Vec<ScoreFace> {
    if families.is_empty() {
        return Vec::new();
    }
    let own = styled_faces(own_directories);
    let platform = styled_faces(platform_directories);

    let mut found = Vec::new();
    for family in families {
        let candidates = family
            .split(',')
            .map(|name| name.trim().trim_matches(['"', '\'']))
            .filter(|name| !name.is_empty())
            .flat_map(|name| match preferred_behind(name) {
                Some(preferred) => preferred.iter().map(|name| (*name, true)).collect(),
                None => vec![(name, false)],
            });
        for (candidate, stands_in) in candidates {
            let wanted = candidate.to_lowercase();
            let installed = if stands_in { platform.as_slice() } else { &[] };
            let members: Vec<_> = own
                .iter()
                .chain(installed)
                .filter(|(_, face)| face.names.contains(&wanted))
                .collect();
            if members.is_empty() {
                continue;
            }
            let start = found.len();
            for (weight, italic) in SCORE_STYLES {
                // `min_by_key` keeps the first of equals: the earlier directory wins.
                let Some((path, face)) = members
                    .iter()
                    .filter(|(_, face)| face.italic == italic)
                    .min_by_key(|(_, face)| face.weight.abs_diff(weight))
                else {
                    continue;
                };
                if found[start..]
                    .iter()
                    .all(|taken: &ScoreFace| taken.path != *path)
                {
                    found.push(ScoreFace {
                        family: family.clone(),
                        path: path.clone(),
                        weight: face.weight,
                        italic: face.italic,
                    });
                }
            }
            break;
        }
    }
    found
}

/// The fonts that may draw `name` when it is one of the logical families.
fn preferred_behind(name: &str) -> Option<&'static [&'static str]> {
    let lower = name.to_lowercase();
    LOGICAL_FAMILIES
        .iter()
        .find(|(logical, _)| *logical == lower)
        .map(|(_, preferred)| *preferred)
}

/// Every single-font file below `directories`, in their order and by path within each.
fn styled_faces(directories: &[PathBuf]) -> Vec<(PathBuf, StyledFace)> {
    let mut files = Vec::new();
    for directory in directories {
        let start = files.len();
        collect_font_files(directory, 0, &mut files);
        files[start..].sort();
    }
    files
        .into_iter()
        .filter_map(|path| styled_face(&path).map(|face| (path, face)))
        .collect()
}

/// How deep below a font folder the scan descends. Font folders nest by vendor and family, rarely
/// by more than three levels; the bound keeps a symbolic-link loop from running away.
const MAX_DEPTH: usize = 6;
/// At most this many font files are read, whatever the folders hold.
const MAX_FILES: usize = 20_000;
/// A table larger than this is not read: a `name` or `GSUB` table of a font meant for text is
/// kilobytes to a few megabytes.
const MAX_TABLE_BYTES: u32 = 16 * 1024 * 1024;
/// The characters whose advances decide whether a font that declares nothing is monospaced: the
/// narrowest and widest Latin letters, a digit, and punctuation.
const PROBE_CHARACTERS: &str = "imW0.{";
/// A collection naming more fonts than this is not a font collection.
const MAX_COLLECTION_FONTS: u32 = 1024;

/// Every font family installed on this computer, sorted by name without regard to case.
///
/// Families whose names begin with `.` are left out: macOS reserves those for its own interface
/// fonts, which applications are not meant to name.
#[must_use]
pub fn installed_families() -> Vec<FontFamily> {
    families_in(&font_directories())
}

/// Every family in the font files below `directories`, as [`installed_families`] reports them.
#[must_use]
pub fn families_in(directories: &[PathBuf]) -> Vec<FontFamily> {
    let mut files = Vec::new();
    for directory in directories {
        collect_font_files(directory, 0, &mut files);
    }
    files.sort();
    files.dedup();

    let mut families: BTreeMap<String, FontFamily> = BTreeMap::new();
    for path in files.iter().take(MAX_FILES) {
        for face in faces_in(path) {
            if face.name.is_empty() || face.name.starts_with('.') {
                continue;
            }
            let entry = families
                .entry(face.name.to_lowercase())
                .or_insert_with(|| FontFamily {
                    name: face.name.clone(),
                    monospaced: false,
                    ligatures: false,
                });
            entry.monospaced |= face.monospaced;
            entry.ligatures |= face.monospaced && face.ligatures;
        }
    }
    families.into_values().collect()
}

/// Where this platform keeps fonts, for the system and for the current user.
fn font_directories() -> Vec<PathBuf> {
    let home = directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf());
    let mut directories = Vec::new();
    if cfg!(target_os = "macos") {
        directories.extend(
            [
                "/System/Library/Fonts",
                "/Library/Fonts",
                "/Network/Library/Fonts",
            ]
            .into_iter()
            .map(PathBuf::from),
        );
        directories.extend(home.map(|home| home.join("Library/Fonts")));
    } else if cfg!(windows) {
        let windows = std::env::var_os("WINDIR")
            .or_else(|| std::env::var_os("SystemRoot"))
            .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
        directories.push(windows.join("Fonts"));
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            directories.push(PathBuf::from(local).join(r"Microsoft\Windows\Fonts"));
        }
    } else {
        // The XDG base directories fontconfig's default configuration reads, plus the two legacy
        // per-user folders it still honours.
        let data_home = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|home| home.join(".local/share")));
        directories.extend(data_home.map(|data| data.join("fonts")));
        let data_dirs = std::env::var("XDG_DATA_DIRS")
            .ok()
            .filter(|dirs| !dirs.is_empty())
            .unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
        directories.extend(
            data_dirs
                .split(':')
                .filter(|dir| !dir.is_empty())
                .map(|dir| Path::new(dir).join("fonts")),
        );
        directories.extend(home.map(|home| home.join(".fonts")));
    }
    directories
}

fn collect_font_files(directory: &Path, depth: usize, files: &mut Vec<PathBuf>) {
    if depth > MAX_DEPTH || files.len() >= MAX_FILES {
        return;
    }
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() || (kind.is_symlink() && path.is_dir()) {
            collect_font_files(&path, depth + 1, files);
        } else if is_font_file(&path) {
            files.push(path);
            if files.len() >= MAX_FILES {
                return;
            }
        }
    }
}

fn is_font_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            ["ttf", "otf", "ttc", "otc"]
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

/// Where a table is in the file — its offset and length — by tag.
type TableSpan<'a> = dyn Fn(&[u8; 4]) -> Option<(u64, u32)> + 'a;

/// What one font in a file says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Face {
    name: String,
    monospaced: bool,
    ligatures: bool,
}

/// What choosing a face for a score needs to know about a single-font file.
struct StyledFace {
    /// The typographic and the legacy family name, lower case.
    names: Vec<String>,
    weight: u16,
    italic: bool,
}

/// The one font at `path`; `None` for a collection, a variation font or a file that is neither.
fn styled_face(path: &Path) -> Option<StyledFace> {
    let mut file = File::open(path).ok()?;
    let head = read_at(&mut file, 0, 12)?;
    if head.starts_with(b"ttcf") {
        return None;
    }
    let tables = u16::from_be_bytes([head[4], head[5]]);
    let bytes = read_at(&mut file, 0, 12 + 16 * u64::from(tables))?;
    let directory = TableDirectory::read(FontData::new(&bytes)).ok()?;
    let span = |tag: &[u8; 4]| -> Option<(u64, u32)> {
        let tag = Tag::new(tag);
        directory
            .table_records()
            .iter()
            .find(|record| record.tag() == tag)
            .map(|record| (u64::from(record.offset()), record.length()))
    };
    if span(b"fvar").is_some() {
        return None;
    }
    let table = |file: &mut File, tag: &[u8; 4]| -> Option<Vec<u8>> {
        let (offset, length) = span(tag)?;
        if length > MAX_TABLE_BYTES {
            return None;
        }
        read_at(file, offset, u64::from(length))
    };
    let name = table(&mut file, b"name")?;
    let mut names: Vec<String> = [NameId::TYPOGRAPHIC_FAMILY_NAME, NameId::FAMILY_NAME]
        .into_iter()
        .filter_map(|id| name_string(&name, id))
        .map(|name| name.to_lowercase())
        .collect();
    names.dedup();
    if names.is_empty() {
        return None;
    }
    let os2 = table(&mut file, b"OS/2");
    let os2 = os2
        .as_deref()
        .and_then(|bytes| Os2::read(FontData::new(bytes)).ok());
    let slanted = table(&mut file, b"post")
        .and_then(|bytes| {
            Post::read(FontData::new(&bytes))
                .ok()
                .map(|post| post.italic_angle().to_f64() != 0.0)
        })
        .unwrap_or(false);
    Some(StyledFace {
        names,
        weight: os2
            .as_ref()
            .map_or(400, |os2| os2.us_weight_class().clamp(1, 1000)),
        italic: slanted
            || os2.is_some_and(|os2| os2.fs_selection().contains(SelectionFlags::ITALIC)),
    })
}

/// Every face in the font or collection at `path`; none when the file is not one.
fn faces_in(path: &Path) -> Vec<Face> {
    let Ok(mut file) = File::open(path) else {
        return Vec::new();
    };
    let Some(header) = read_at(&mut file, 0, 12) else {
        return Vec::new();
    };
    if header.starts_with(b"ttcf") {
        let count = u32::from_be_bytes([header[8], header[9], header[10], header[11]])
            .min(MAX_COLLECTION_FONTS);
        let Some(bytes) = read_at(&mut file, 0, 12 + 4 * u64::from(count)) else {
            return Vec::new();
        };
        let Ok(collection) = TTCHeader::read(FontData::new(&bytes)) else {
            return Vec::new();
        };
        collection
            .table_directory_offsets()
            .iter()
            .filter_map(|offset| face_at(&mut file, u64::from(offset.get())))
            .collect()
    } else {
        face_at(&mut file, 0).into_iter().collect()
    }
}

/// The face whose table directory starts at `offset`.
fn face_at(file: &mut File, offset: u64) -> Option<Face> {
    let head = read_at(file, offset, 12)?;
    let tables = u16::from_be_bytes([head[4], head[5]]);
    let bytes = read_at(file, offset, 12 + 16 * u64::from(tables))?;
    let directory = TableDirectory::read(FontData::new(&bytes)).ok()?;
    let span = |tag: &[u8; 4]| -> Option<(u64, u32)> {
        let tag = Tag::new(tag);
        directory
            .table_records()
            .iter()
            .find(|record| record.tag() == tag)
            .map(|record| (u64::from(record.offset()), record.length()))
    };
    let table = |file: &mut File, tag: &[u8; 4]| -> Option<Vec<u8>> {
        let (offset, length) = span(tag)?;
        if length > MAX_TABLE_BYTES {
            return None;
        }
        read_at(file, offset, u64::from(length))
    };

    let name = family_name(&table(file, b"name")?)?;
    let fixed_pitch = table(file, b"post")
        .and_then(|bytes| {
            Post::read(FontData::new(&bytes))
                .ok()
                .map(|post| post.is_fixed_pitch() != 0)
        })
        .unwrap_or(false);
    let panose_monospaced = table(file, b"OS/2")
        .and_then(|bytes| {
            Os2::read(FontData::new(&bytes)).ok().map(|os2| {
                // PANOSE for Latin text (family kind 2) records proportion in its fourth digit;
                // 9 is "monospaced".
                let panose = os2.panose_10();
                panose.first() == Some(&2) && panose.get(3) == Some(&9)
            })
        })
        .unwrap_or(false);
    let monospaced = fixed_pitch || panose_monospaced || uniform_advances(file, &span);
    // Only a monospaced face is offered for code, so only its layout table is worth reading.
    let ligatures =
        monospaced && table(file, b"GSUB").is_some_and(|bytes| has_ligature_features(&bytes));
    Some(Face {
        name,
        monospaced,
        ligatures,
    })
}

/// Whether the font's Latin letters, digits and punctuation all advance by one width.
///
/// Measured on the characters code is made of rather than on every glyph: a CJK font's full-width
/// ideographs would otherwise pass for monospaced, and a colour emoji font maps no Latin letter at
/// all. Only the `cmap` table and the start of `hmtx` up to the highest glyph asked about are read.
fn uniform_advances(file: &mut File, span: &TableSpan<'_>) -> bool {
    let table = |file: &mut File, tag: &[u8; 4]| -> Option<Vec<u8>> {
        let (offset, length) = span(tag)?;
        if length > MAX_TABLE_BYTES {
            return None;
        }
        read_at(file, offset, u64::from(length))
    };
    let Some(cmap_bytes) = table(file, b"cmap") else {
        return false;
    };
    let Ok(cmap) = Cmap::read(FontData::new(&cmap_bytes)) else {
        return false;
    };
    let mut glyphs = Vec::with_capacity(PROBE_CHARACTERS.len());
    for character in PROBE_CHARACTERS.chars() {
        // Glyph 0 is `.notdef`: a font that maps a letter there does not have the letter.
        match cmap
            .map_codepoint(character)
            .map(read_fonts::types::GlyphId::to_u32)
        {
            Some(glyph) if glyph != 0 => glyphs.push(glyph),
            _ => return false,
        }
    }
    let Some(metrics) = table(file, b"hhea").and_then(|bytes| {
        Hhea::read(FontData::new(&bytes))
            .ok()
            .map(|hhea| u32::from(hhea.number_of_h_metrics()))
    }) else {
        return false;
    };
    if metrics == 0 {
        return false;
    }
    // Each long metric is an advance width and a left side bearing, two bytes each; a glyph past
    // the last long metric repeats its advance.
    let indices: Vec<u32> = glyphs
        .iter()
        .map(|glyph| (*glyph).min(metrics - 1))
        .collect();
    let highest = indices.iter().copied().max().unwrap_or(0);
    let Some((offset, length)) = span(b"hmtx") else {
        return false;
    };
    let needed = (u64::from(highest) + 1) * 4;
    if needed > u64::from(length) {
        return false;
    }
    let Some(bytes) = read_at(file, offset, needed) else {
        return false;
    };
    let advance = |index: u32| {
        let at = usize::try_from(index)
            .unwrap_or(usize::MAX)
            .saturating_mul(4);
        bytes
            .get(at..at + 2)
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
    };
    let mut widths = indices.iter().map(|index| advance(*index));
    let Some(Some(first)) = widths.next() else {
        return false;
    };
    first != 0 && widths.all(|width| width == Some(first))
}

/// The typographic family name, falling back to the legacy family name.
fn family_name(bytes: &[u8]) -> Option<String> {
    name_string(bytes, NameId::TYPOGRAPHIC_FAMILY_NAME)
        .or_else(|| name_string(bytes, NameId::FAMILY_NAME))
}

/// One string of a `name` table; English where the font names more than one language.
fn name_string(bytes: &[u8], id: NameId) -> Option<String> {
    let name = Name::read(FontData::new(bytes)).ok()?;
    let mut best: Option<(u8, String)> = None;
    for record in name.name_record() {
        if record.name_id() != id {
            continue;
        }
        // Windows English (United States) first, then any Unicode or Windows record, then
        // Macintosh English, then anything decodable.
        let rank = match (record.platform_id(), record.language_id()) {
            (3, 0x0409) => 0,
            (0 | 3, _) => 1,
            (1, 0) => 2,
            _ => 3,
        };
        if best.as_ref().is_some_and(|(held, _)| *held <= rank) {
            continue;
        }
        let Ok(string) = record.string(name.string_data()) else {
            continue;
        };
        let text: String = string.chars().collect();
        let text = text.trim();
        if !text.is_empty() {
            best = Some((rank, text.to_owned()));
        }
    }
    best.map(|(_, text)| text)
}

/// Whether a `GSUB` table has a `liga` or `calt` feature.
fn has_ligature_features(bytes: &[u8]) -> bool {
    let Ok(gsub) = Gsub::read(FontData::new(bytes)) else {
        return false;
    };
    let Ok(features) = gsub.feature_list() else {
        return false;
    };
    let liga = Tag::new(b"liga");
    let calt = Tag::new(b"calt");
    features
        .feature_records()
        .iter()
        .any(|record| record.feature_tag() == liga || record.feature_tag() == calt)
}

/// Exactly `length` bytes at `offset`, or `None` when the file is shorter.
fn read_at(file: &mut File, offset: u64, length: u64) -> Option<Vec<u8>> {
    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut bytes = Vec::with_capacity(usize::try_from(length).ok()?);
    file.take(length).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 == length).then_some(bytes)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn a_folder_without_fonts_has_no_families() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join("readme.txt"), "not a font").unwrap();
        std::fs::write(directory.path().join("broken.ttf"), b"\0\x01\0\0garbage").unwrap();
        std::fs::write(
            directory.path().join("broken.ttc"),
            b"ttcf\0\x02\0\0\xff\xff\xff\xff",
        )
        .unwrap();
        assert!(families_in(&[directory.path().to_path_buf()]).is_empty());
        assert!(families_in(&[directory.path().join("missing")]).is_empty());
    }

    /// A font file with a `name` and an `OS/2` table and nothing else: what choosing a face reads.
    fn write_font(path: &Path, family: &str, weight: u16, italic: bool) {
        let string: Vec<u8> = family.encode_utf16().flat_map(u16::to_be_bytes).collect();
        let mut name = Vec::new();
        // Version, one record, strings after it; platform 3, encoding 1, US English, family name.
        for field in [
            0,
            1,
            18,
            3,
            1,
            0x0409,
            1,
            u16::try_from(string.len()).unwrap(),
            0,
        ] {
            name.extend_from_slice(&u16::to_be_bytes(field));
        }
        name.extend_from_slice(&string);
        // A version 0 `OS/2` table is 78 bytes: the weight at 4, `fsSelection` at 62.
        let mut os2 = vec![0_u8; 78];
        os2[4..6].copy_from_slice(&weight.to_be_bytes());
        os2[62..64].copy_from_slice(&u16::from(italic).to_be_bytes());

        let mut font = vec![0, 1, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0];
        let mut offset = 12 + 2 * 16;
        for (tag, table) in [(b"OS/2", &os2), (b"name", &name)] {
            font.extend_from_slice(tag);
            for field in [0, offset, table.len()] {
                font.extend_from_slice(&u32::try_from(field).unwrap().to_be_bytes());
            }
            offset += table.len();
        }
        font.extend_from_slice(&os2);
        font.extend_from_slice(&name);
        std::fs::write(path, font).unwrap();
    }

    #[test]
    fn a_score_family_is_answered_by_the_preferred_directory_and_style() {
        let own = tempfile::tempdir().unwrap();
        let installed = tempfile::tempdir().unwrap();
        for (file, weight, italic) in [
            ("roman.otf", 400, false),
            ("medium.otf", 500, false),
            ("bold.otf", 700, false),
            ("italic.otf", 400, true),
        ] {
            write_font(&own.path().join(file), "C059", weight, italic);
        }
        write_font(&installed.path().join("a.otf"), "C059", 400, false);
        write_font(&installed.path().join("ocr.otf"), "OCR-X", 400, false);
        write_font(
            &installed.path().join("mono.otf"),
            "Nimbus Mono PS",
            400,
            false,
        );
        write_font(
            &own.path().join("schola.otf"),
            "TeX Gyre Schola",
            400,
            false,
        );

        let families = [
            "LilyPond Serif",
            "LilyPond Monospace",
            "tex gyre schola",
            "Absent Font,TeX Gyre Schola",
            "OCR-X",
            "serif",
        ]
        .map(str::to_owned);
        let directories = |directory: &tempfile::TempDir| [directory.path().to_path_buf()];
        let found: Vec<(String, String)> =
            score_faces_in(&families, &directories(&own), &directories(&installed))
                .into_iter()
                .map(|face| {
                    let file = face
                        .path
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                        .into_owned();
                    (face.family, file)
                })
                .collect();
        let expected = [
            ("LilyPond Serif", "roman.otf"),
            ("LilyPond Serif", "bold.otf"),
            ("LilyPond Serif", "italic.otf"),
            // Installed fonts stand in for a logical family; by their own name they are left
            // to the renderer, as is a bare `serif`.
            ("LilyPond Monospace", "mono.otf"),
            ("tex gyre schola", "schola.otf"),
            ("Absent Font,TeX Gyre Schola", "schola.otf"),
        ]
        .map(|(family, file)| (family.to_owned(), file.to_owned()));
        assert_eq!(found, expected);
    }

    #[test]
    fn a_table_that_is_not_gsub_has_no_ligatures() {
        assert!(!has_ligature_features(b"not a table"));
        assert!(family_name(b"").is_none());
    }

    /// Against the real platform: the one test in this crate that reads the machine's own fonts. A
    /// desktop has at least one monospaced family; a bare container may have no fonts at all,
    /// which is an empty list, never an error.
    #[test]
    fn the_installed_families_are_sorted_unique_and_named() {
        let families = installed_families();
        for pair in families.windows(2) {
            assert!(
                pair[0].name.to_lowercase() < pair[1].name.to_lowercase(),
                "{pair:?}"
            );
        }
        assert!(families
            .iter()
            .all(|family| !family.name.is_empty() && !family.name.starts_with('.')));
        assert!(families
            .iter()
            .all(|family| family.monospaced || !family.ligatures));
        if cfg!(target_os = "macos") {
            let menlo = families.iter().find(|family| family.name == "Menlo");
            assert!(
                menlo.is_some_and(|family| family.monospaced),
                "macOS ships Menlo as a monospaced family: {menlo:?}"
            );
            let helvetica = families.iter().find(|family| family.name == "Helvetica");
            assert!(
                helvetica.is_none_or(|family| !family.monospaced),
                "{helvetica:?}"
            );
        }
    }
}
