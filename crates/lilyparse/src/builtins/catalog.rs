// SPDX-License-Identifier: MIT OR Apache-2.0

//! A browsable, searchable view over [`BuiltinDb`].
//!
//! # Why this is here and not in the IDE
//!
//! The data is all in [`BuiltinDb`]: every grob, grob property, interface and context of a real
//! LilyPond installation, extracted from its own data tree rather than transcribed. This module is
//! its *query surface* — [`BuiltinDb`] answers "tell me about `NoteHead`" and "list every grob
//! name", which is what completion and diagnostics need, and alone answers nothing like "which
//! properties can I set on the thing I just selected?" or "what does `extra-offset` do and what
//! type is it?".
//!
//! Putting that in the frontend would mean shipping a second copy of the vocabulary to search, in
//! a layer that must not hold domain knowledge (ADR-0004), and it would leave the CLI without it.
//! Putting it in `lilybridge` would leave the CLI without it too. So it lives beside the data, and
//! the bridge and the CLI are both thin over it.
//!
//! # Version-awareness is not optional here
//!
//! Every answer this module gives is relative to one [`BuiltinDb`], which is one LilyPond release.
//! [`CatalogAnswer::version`] always states which, because "does this grob have this property?" has
//! a different answer in 2.24 and 2.26, and a catalogue that does not say which release it is
//! describing is a catalogue that will eventually be wrong without saying so.
//!
//! # Searching is ranked, not filtered
//!
//! A user typing `offset` wants `extra-offset` before `X-offset`'s neighbours and before every
//! property whose *description* happens to contain the word. [`search`] ranks exact matches first,
//! then prefix, then substring-in-name, then substring-in-description, and is stable within a rank
//! so two runs agree.

use std::collections::BTreeSet;

use super::db::BuiltinDb;
use super::schema::{BuiltinDbVersion, SchemeValue};

/// Which kind of thing a catalogue entry describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CatalogKind {
    /// A graphical object: `NoteHead`, `Slur`.
    Grob,
    /// A grob interface: `font-interface`.
    Interface,
    /// A context type: `Staff`, `Voice`.
    Context,
    /// A grob property: `extra-offset`, `thickness`.
    Property,
}

impl CatalogKind {
    /// Every kind, in the order a catalogue lists them.
    pub const ALL: [Self; 4] = [Self::Grob, Self::Interface, Self::Context, Self::Property];

    /// The stable name this kind has in `--json` and in a bridge DTO.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Grob => "grob",
            Self::Interface => "interface",
            Self::Context => "context",
            Self::Property => "property",
        }
    }

    /// Parse the stable name. `None` for anything else — a caller reports that rather than
    /// guessing which kind the user meant.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == text)
    }
}

impl std::fmt::Display for CatalogKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// One row of a search result: enough to render a list, not enough to render a detail view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogEntry {
    /// What it is.
    pub kind: CatalogKind,
    /// Its canonical name, exactly as LilyPond spells it.
    pub name: String,
    /// A one-line summary: the grob's class, the property's type predicate, the context's default
    /// child, or the first line of the documentation. Empty when the database carries none —
    /// never invented.
    pub summary: String,
}

/// Everything the database knows about one grob.
#[derive(Debug, Clone, PartialEq)]
pub struct GrobDetail {
    /// Its canonical name.
    pub name: String,
    /// `Item`, `Spanner`, or a specialisation.
    pub class: String,
    /// Its documentation, verbatim from the installation.
    pub description: String,
    /// Every interface it declares.
    pub interfaces: Vec<String>,
    /// Every property it has a default for, with that default.
    pub properties: Vec<PropertyDefault>,
}

/// One property's default on one grob.
#[derive(Debug, Clone, PartialEq)]
pub struct PropertyDefault {
    /// The property name.
    pub name: String,
    /// The default, rendered as text.
    pub value: String,
    /// Whether the default is computed at engrave time by a procedure rather than being a literal
    /// — the difference between "this is 0.2" and "this is whatever the callback decides", which
    /// is the difference between a property a user can reason about statically and one they
    /// cannot.
    pub is_callback: bool,
}

/// Everything the database knows about one grob property.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PropertyDetail {
    /// The property name.
    pub name: String,
    /// Its declared type predicate: `number?`, `boolean?`, `"unknown"` when the predicate carries
    /// no name.
    pub type_predicate: String,
    /// Its documentation, verbatim.
    pub description: String,
    /// Every interface that bundles it — its declaring interfaces.
    pub interfaces: Vec<String>,
    /// Every grob that carries a default for it, so a user can see where it applies.
    pub grobs: Vec<String>,
}

/// Everything the database knows about one interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterfaceDetail {
    /// The interface name.
    pub name: String,
    /// Its documentation, verbatim.
    pub description: String,
    /// The properties it bundles.
    pub properties: Vec<String>,
    /// Every grob that declares it.
    pub grobs: Vec<String>,
}

/// Everything the database knows about one context type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextDetail {
    /// The context name.
    pub name: String,
    /// Its documentation, verbatim.
    pub description: String,
    /// Other names it also accepts commands for.
    pub aliases: Vec<String>,
    /// The context types it can directly contain.
    pub accepts: Vec<String>,
    /// The context created implicitly when music appears without a `\new`, if any.
    pub default_child: Option<String>,
}

/// A catalogue answer, always stamped with the release it describes.
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogAnswer<T> {
    /// The LilyPond release this answer is true of.
    pub version: BuiltinDbVersion,
    /// The answer.
    pub value: T,
}

/// What to look for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CatalogQuery {
    /// The text to match, case-insensitively. Empty matches everything, which is how a catalogue
    /// panel renders its initial, unfiltered list.
    pub text: String,
    /// Restrict to one kind. `None` searches all four.
    pub kind: Option<CatalogKind>,
    /// Restrict to properties belonging to this grob — the "click from a selected grob to its
    /// supported property catalog" route.
    pub grob: Option<String>,
    /// At most this many results. `None` means every match, which is what a headless caller
    /// piping to a file wants and what a virtualised panel can also take.
    pub limit: Option<usize>,
}

/// How well one candidate matched, for ranking. Lower is better.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    Exact,
    Prefix,
    Substring,
    Description,
}

/// Search the catalogue.
///
/// Ranked, stable, and bounded by `query.limit`. Pure and allocation-light: a full unfiltered scan
/// of a real 2.26 database is a few thousand string comparisons.
#[must_use]
pub fn search(db: &BuiltinDb, query: &CatalogQuery) -> CatalogAnswer<Vec<CatalogEntry>> {
    let needle = query.text.to_lowercase();
    let mut ranked: Vec<(Rank, usize, CatalogEntry)> = Vec::new();

    for (position, entry) in candidates(db, query).into_iter().enumerate() {
        let Some(rank) = rank_of(&entry, &needle) else {
            continue;
        };
        ranked.push((rank, position, entry));
    }

    // By rank, then by the order `candidates` produced — which is the database's own (sorted) key
    // order — so two runs of the same query agree exactly.
    ranked.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));

    let mut results: Vec<CatalogEntry> = ranked.into_iter().map(|(_, _, entry)| entry).collect();
    if let Some(limit) = query.limit {
        results.truncate(limit);
    }
    CatalogAnswer {
        version: db.version(),
        value: results,
    }
}

/// Everything the query could match, before ranking.
fn candidates(db: &BuiltinDb, query: &CatalogQuery) -> Vec<CatalogEntry> {
    // A grob filter is a filter on *properties*: "what can I set on this?" — the interface
    // closure, not the grob's defaults. `color` has no default on any grob, and is still the
    // property a user most often sets.
    if let Some(grob) = &query.grob {
        let Some(answer) = properties_of(db, grob) else {
            return Vec::new();
        };
        return answer
            .value
            .iter()
            .map(|name| property_entry(db, name))
            .collect();
    }

    let mut entries = Vec::new();
    for kind in CatalogKind::ALL {
        if query.kind.is_some_and(|wanted| wanted != kind) {
            continue;
        }
        match kind {
            CatalogKind::Grob => entries.extend(db.grob_names().into_iter().map(|name| {
                CatalogEntry {
                    kind,
                    name: name.to_owned(),
                    summary: db
                        .grob(name)
                        .map(|grob| grob.class.clone())
                        .unwrap_or_default(),
                }
            })),
            CatalogKind::Interface => {
                entries.extend(db.interface_names().into_iter().map(|name| {
                    CatalogEntry {
                        kind,
                        name: name.to_owned(),
                        summary: db
                            .interface(name)
                            .map(|interface| first_line(&interface.description))
                            .unwrap_or_default(),
                    }
                }));
            }
            CatalogKind::Context => {
                entries.extend(db.context_names().into_iter().map(|name| {
                    CatalogEntry {
                        kind,
                        name: name.to_owned(),
                        summary: db
                            .context(name)
                            .map(|context| first_line(&context.description))
                            .unwrap_or_default(),
                    }
                }));
            }
            CatalogKind::Property => entries.extend(
                db.grob_property_names()
                    .into_iter()
                    .map(|name| property_entry(db, name)),
            ),
        }
    }
    entries
}

fn property_entry(db: &BuiltinDb, name: &str) -> CatalogEntry {
    CatalogEntry {
        kind: CatalogKind::Property,
        name: name.to_owned(),
        summary: db
            .grob_property(name)
            .map(|property| property.type_predicate.clone())
            .unwrap_or_default(),
    }
}

/// How well `entry` matches `needle`, or `None` if it does not.
fn rank_of(entry: &CatalogEntry, needle: &str) -> Option<Rank> {
    if needle.is_empty() {
        return Some(Rank::Exact);
    }
    let name = entry.name.to_lowercase();
    if name == needle {
        return Some(Rank::Exact);
    }
    if name.starts_with(needle) {
        return Some(Rank::Prefix);
    }
    if name.contains(needle) {
        return Some(Rank::Substring);
    }
    if entry.summary.to_lowercase().contains(needle) {
        return Some(Rank::Description);
    }
    None
}

/// Everything known about one grob.
#[must_use]
pub fn grob(db: &BuiltinDb, name: &str) -> Option<CatalogAnswer<GrobDetail>> {
    let description = db.grob(name)?;
    let mut properties: Vec<PropertyDefault> = description
        .properties
        .iter()
        .map(|(property, value)| PropertyDefault {
            name: property.clone(),
            value: render(value),
            is_callback: matches!(value, SchemeValue::Callback(_)),
        })
        .collect();
    properties.sort_by(|left, right| left.name.cmp(&right.name));

    Some(CatalogAnswer {
        version: db.version(),
        value: GrobDetail {
            name: name.to_owned(),
            class: description.class.clone(),
            description: description.description.clone(),
            interfaces: description.interfaces.clone(),
            properties,
        },
    })
}

/// Everything known about one grob property, including where it comes from and where it applies.
#[must_use]
pub fn property(db: &BuiltinDb, name: &str) -> Option<CatalogAnswer<PropertyDetail>> {
    let info = db.grob_property(name)?;

    let mut interfaces: Vec<String> = db
        .interface_names()
        .into_iter()
        .filter(|interface| {
            db.interface(interface)
                .is_some_and(|info| info.properties.iter().any(|property| property == name))
        })
        .map(str::to_owned)
        .collect();
    interfaces.sort();

    let mut grobs: Vec<String> = db
        .grob_names()
        .into_iter()
        .filter(|grob| {
            db.grob(grob)
                .is_some_and(|description| description.properties.contains_key(name))
        })
        .map(str::to_owned)
        .collect();
    grobs.sort();

    Some(CatalogAnswer {
        version: db.version(),
        value: PropertyDetail {
            name: name.to_owned(),
            type_predicate: info.type_predicate.clone(),
            description: info.description.clone(),
            interfaces,
            grobs,
        },
    })
}

/// Everything known about one interface.
#[must_use]
pub fn interface(db: &BuiltinDb, name: &str) -> Option<CatalogAnswer<InterfaceDetail>> {
    let info = db.interface(name)?;
    let mut grobs: Vec<String> = db
        .grob_names()
        .into_iter()
        .filter(|grob| {
            db.grob(grob)
                .is_some_and(|description| description.interfaces.iter().any(|own| own == name))
        })
        .map(str::to_owned)
        .collect();
    grobs.sort();

    Some(CatalogAnswer {
        version: db.version(),
        value: InterfaceDetail {
            name: name.to_owned(),
            description: info.description.clone(),
            properties: info.properties.clone(),
            grobs,
        },
    })
}

/// Everything known about one context type.
#[must_use]
pub fn context(db: &BuiltinDb, name: &str) -> Option<CatalogAnswer<ContextDetail>> {
    let definition = db.context(name)?;
    Some(CatalogAnswer {
        version: db.version(),
        value: ContextDetail {
            name: name.to_owned(),
            description: definition.description.clone(),
            aliases: definition.aliases.clone(),
            accepts: definition.accepts.clone(),
            default_child: definition.default_child.clone(),
        },
    })
}

/// The property names one grob supports, sorted — the completion source for the "Trace property by
/// name" and Override Generator fields when a grob is selected.
#[must_use]
pub fn properties_of(db: &BuiltinDb, grob_name: &str) -> Option<CatalogAnswer<Vec<String>>> {
    let description = db.grob(grob_name)?;
    let mut names: BTreeSet<String> = description.properties.keys().cloned().collect();
    // A grob supports every property its interfaces bundle, whether or not it happens to carry a
    // default for it — which is exactly the set `\override` accepts, and a completion list built
    // only from the defaults would be missing the ones a user most often wants to set.
    for interface in &description.interfaces {
        if let Some(info) = db.interface(interface) {
            names.extend(info.properties.iter().cloned());
        }
    }
    Some(CatalogAnswer {
        version: db.version(),
        value: names.into_iter().collect(),
    })
}

/// Whether `property` is one `grob_name` accepts. The validation half of the same fields.
#[must_use]
pub fn grob_accepts(db: &BuiltinDb, grob_name: &str, property: &str) -> bool {
    properties_of(db, grob_name)
        .is_some_and(|answer| answer.value.iter().any(|name| name == property))
}

/// The first line of a documentation string, trimmed — a list summary, never the whole essay.
fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().trim().to_owned()
}

/// Render a [`SchemeValue`] as the text a user reads.
///
/// Deliberately close to Scheme's own printed form rather than a prose translation: a user reading
/// a grob's defaults is reading LilyPond, and `(-0.2 . 0.0)` is what they will type back.
fn render(value: &SchemeValue) -> String {
    match value {
        SchemeValue::Bool(true) => "#t".to_owned(),
        SchemeValue::Bool(false) => "#f".to_owned(),
        SchemeValue::Number(text) | SchemeValue::Symbol(text) | SchemeValue::Other(text) => {
            text.clone()
        }
        SchemeValue::Str(text) => format!("{text:?}"),
        SchemeValue::Pair(left, right) => format!("({} . {})", render(left), render(right)),
        SchemeValue::List(items) => {
            let rendered: Vec<String> = items.iter().map(render).collect();
            format!("({})", rendered.join(" "))
        }
        SchemeValue::Callback(name) => format!("#<procedure {name}>"),
    }
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn db() -> &'static BuiltinDb {
        BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).expect("2.26.0 is embedded")
    }

    #[test]
    fn an_empty_query_lists_the_whole_vocabulary_and_says_which_release() {
        let answer = search(db(), &CatalogQuery::default());
        assert_eq!(answer.version, BuiltinDbVersion::new(2, 26, 0));
        assert!(answer.value.len() > 500, "{} entries", answer.value.len());
        for kind in CatalogKind::ALL {
            assert!(
                answer.value.iter().any(|entry| entry.kind == kind),
                "no {kind} entries"
            );
        }
    }

    #[test]
    fn an_exact_name_ranks_before_every_partial_match() {
        let answer = search(
            db(),
            &CatalogQuery {
                text: "NoteHead".to_owned(),
                ..CatalogQuery::default()
            },
        );
        assert_eq!(answer.value[0].name, "NoteHead");
        assert_eq!(answer.value[0].kind, CatalogKind::Grob);
    }

    #[test]
    fn searching_is_case_insensitive_and_matches_substrings() {
        let answer = search(
            db(),
            &CatalogQuery {
                text: "notehead".to_owned(),
                kind: Some(CatalogKind::Grob),
                ..CatalogQuery::default()
            },
        );
        assert!(answer.value.iter().any(|entry| entry.name == "NoteHead"));
    }

    #[test]
    fn a_kind_filter_returns_only_that_kind() {
        let answer = search(
            db(),
            &CatalogQuery {
                text: String::new(),
                kind: Some(CatalogKind::Context),
                ..CatalogQuery::default()
            },
        );
        assert!(!answer.value.is_empty());
        assert!(answer
            .value
            .iter()
            .all(|entry| entry.kind == CatalogKind::Context));
        assert!(answer.value.iter().any(|entry| entry.name == "Staff"));
    }

    #[test]
    fn a_limit_bounds_the_result() {
        let answer = search(
            db(),
            &CatalogQuery {
                limit: Some(5),
                ..CatalogQuery::default()
            },
        );
        assert_eq!(answer.value.len(), 5);
    }

    #[test]
    fn a_search_is_stable_across_runs() {
        let query = CatalogQuery {
            text: "offset".to_owned(),
            ..CatalogQuery::default()
        };
        assert_eq!(search(db(), &query).value, search(db(), &query).value);
    }

    #[test]
    fn a_grob_detail_carries_its_class_interfaces_and_rendered_defaults() {
        let answer = grob(db(), "NoteHead").expect("NoteHead is a real grob");
        assert_eq!(answer.value.class, "Item");
        assert!(answer
            .value
            .interfaces
            .iter()
            .any(|interface| interface == "grob-interface"));
        assert!(!answer.value.properties.is_empty());
        // Defaults are sorted, so a rendered list is stable.
        let names: Vec<&str> = answer
            .value
            .properties
            .iter()
            .map(|property| property.name.as_str())
            .collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        assert_eq!(names, sorted);
    }

    #[test]
    fn a_callback_default_is_reported_as_a_callback_and_never_as_a_value() {
        let answer = grob(db(), "NoteHead").expect("NoteHead is a real grob");
        let callbacks: Vec<&PropertyDefault> = answer
            .value
            .properties
            .iter()
            .filter(|property| property.is_callback)
            .collect();
        assert!(!callbacks.is_empty(), "NoteHead has computed defaults");
        for callback in callbacks {
            assert!(callback.value.starts_with("#<procedure "), "{callback:?}");
        }
    }

    #[test]
    fn a_property_detail_names_the_interfaces_that_declare_it_and_the_grobs_that_use_it() {
        let answer = property(db(), "thickness").expect("thickness is a real property");
        assert!(!answer.value.type_predicate.is_empty());
        assert!(!answer.value.grobs.is_empty());
        assert!(!answer.value.interfaces.is_empty());
    }

    #[test]
    fn an_interface_detail_names_the_grobs_that_declare_it() {
        let answer = interface(db(), "font-interface").expect("font-interface is real");
        assert!(!answer.value.properties.is_empty());
        assert!(answer.value.grobs.iter().any(|grob| grob == "NoteHead"));
    }

    #[test]
    fn a_context_detail_carries_what_it_accepts() {
        let answer = context(db(), "Staff").expect("Staff is a real context");
        assert!(answer.value.accepts.iter().any(|child| child == "Voice"));
    }

    /// The completion source is the interface closure, not only the defaults, so a property a user
    /// actually overrides is offered even when the grob carries no default for it.
    #[test]
    fn a_grobs_property_list_includes_what_its_interfaces_bundle() {
        let answer = properties_of(db(), "NoteHead").expect("NoteHead is a real grob");
        let defaults = grob(db(), "NoteHead").expect("NoteHead is a real grob");
        assert!(answer.value.len() >= defaults.value.properties.len());
        assert!(grob_accepts(db(), "NoteHead", "font-size"));
        assert!(!grob_accepts(db(), "NoteHead", "not-a-real-property"));
    }

    #[test]
    fn an_unknown_name_answers_none_rather_than_panicking() {
        assert!(grob(db(), "NoSuchGrob").is_none());
        assert!(property(db(), "no-such-property").is_none());
        assert!(interface(db(), "no-such-interface").is_none());
        assert!(context(db(), "NoSuchContext").is_none());
        assert!(properties_of(db(), "NoSuchGrob").is_none());
        assert!(!grob_accepts(db(), "NoSuchGrob", "thickness"));
    }

    /// Version-awareness, observed rather than asserted: the two embedded releases genuinely
    /// differ, and every answer states which one it describes.
    #[test]
    fn two_releases_answer_for_themselves() {
        let older =
            BuiltinDb::for_version(BuiltinDbVersion::new(2, 24, 4)).expect("2.24.4 is embedded");
        let newer = db();
        assert_ne!(older.version(), newer.version());
        assert_eq!(
            search(older, &CatalogQuery::default()).version,
            BuiltinDbVersion::new(2, 24, 4)
        );
        assert_eq!(
            grob(newer, "NoteHead").expect("real").version,
            BuiltinDbVersion::new(2, 26, 0)
        );
    }

    #[test]
    fn a_grob_filter_answers_that_grobs_properties_only() {
        let answer = search(
            db(),
            &CatalogQuery {
                grob: Some("NoteHead".to_owned()),
                ..CatalogQuery::default()
            },
        );
        assert!(!answer.value.is_empty());
        assert!(answer
            .value
            .iter()
            .all(|entry| entry.kind == CatalogKind::Property));

        // The interface closure, not only the properties NoteHead carries a default for:
        // `color` comes from `grob-interface` and has no default.
        let color = search(
            db(),
            &CatalogQuery {
                text: "color".to_owned(),
                grob: Some("NoteHead".to_owned()),
                ..CatalogQuery::default()
            },
        );
        assert_eq!(color.value[0].name, "color");

        // An unknown grob answers nothing rather than everything.
        let none = search(
            db(),
            &CatalogQuery {
                grob: Some("NoSuchGrob".to_owned()),
                ..CatalogQuery::default()
            },
        );
        assert!(none.value.is_empty());
    }

    #[test]
    fn kind_names_round_trip() {
        for kind in CatalogKind::ALL {
            assert_eq!(CatalogKind::parse(kind.name()), Some(kind));
        }
        assert_eq!(CatalogKind::parse("nonsense"), None);
    }
}
