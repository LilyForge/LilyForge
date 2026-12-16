// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`PropertySnapshot`], [`Classified`], and [`DefaultGrobProperties`] — property classification
//! against `groblens`'s **own** generated defaults table, never `lilyparse::BuiltinDb`.
//!
//! # Why this crate generates its own defaults table
//!
//! `docs/ARCHITECTURE.md` §3.8 fixes `groblens`'s dependencies at `lilycore`, `lilytool`,
//! `lilybuild` — no `lilyparse`. Classifying a property as "default" needs to know what the default
//! *would have been*, and that data, in full, lives in `lilyparse::BuiltinDb`. Taking a dependency
//! on `lilyparse` to reach a narrow slice of one of its tables would widen this crate's dependency
//! footprint for a crate whose real purpose — parsing and semantic analysis of source text — has
//! nothing to do with what this module actually needs.
//!
//! The resolution, matching `lilyparse`'s `BuiltinDbVersion` and this crate's `ProbeMoment`: a
//! small, independent, generated table, sourced from a real LilyPond installation by the probe's
//! own generator (`cargo xtask gen-probe`, extended rather than duplicated — see
//! `xtask/src/command/gen_probe.rs`), versioned the same way the two committed probe files already
//! are. This is a deliberate, small, documented duplication of a narrow slice of what `lilyparse`'s
//! generator also extracts — worth it to keep a dependency edge from existing at all. **Do not
//! "simplify" this into a `lilyparse` dependency** — that dependency was avoided twice already — by
//! the builtin database and by the probe's moment — for the same structural reason, and this module
//! is the third time.

use std::collections::BTreeMap;

use crate::manifest::{GrobId, GrobRecord, PropertyValue};

/// How one property's observed value compares to its grob type's default.
#[derive(Debug, Clone, PartialEq)]
pub enum Classified {
    /// The observed value equals the type's own default — no override is in effect.
    Default,
    /// The observed value differs from the default — an explicit `\override` (or an equivalent
    /// mechanism) is in effect.
    Modified {
        /// The value actually observed.
        value: PropertyValue,
    },
    /// The observed value is [`PropertyValue::Callback`] — computed by a named procedure rather
    /// than held as a plain value; comparing a callback's *name* against a scalar default is
    /// meaningless, so this is its own classification rather than being folded into `Modified`.
    Computed {
        /// The callback's own name (`docs/GROBLENS-PROBE.md`'s naming convention: the procedure's
        /// name, or `"anonymous"` when Guile reports none).
        callback_name: String,
    },
}

/// One grob's property values, each classified against [`DefaultGrobProperties`].
#[derive(Debug, Clone, PartialEq)]
pub struct PropertySnapshot {
    /// Which grob this snapshot describes.
    pub grob: GrobId,
    /// `(property name, classification)`, in the order the manifest recorded them.
    pub values: Vec<(String, Classified)>,
}

/// Classify `record`'s own property snapshot against `defaults`.
///
/// `docs/GROBLENS-PROBE.md` §4.3 records that `GrobRecord::properties` is always empty in this
/// generation of the probe (a collection point dropped: iterating and reading back the full
/// property vocabulary perturbed real output), so `values` is always empty today — real, not
/// fabricated, classification, ready for whichever future probe generation populates `properties`
/// for real.
#[must_use]
pub fn classify(record: &GrobRecord, defaults: &DefaultGrobProperties) -> PropertySnapshot {
    let values = record
        .properties
        .iter()
        .map(|(name, value)| {
            let classified = match value {
                PropertyValue::Callback(callback_name) => Classified::Computed {
                    callback_name: callback_name.clone(),
                },
                other => match defaults.default_value(&record.id.grob_type, name) {
                    Some(default_value) if default_value == other => Classified::Default,
                    _ => Classified::Modified {
                        value: other.clone(),
                    },
                },
            };
            (name.clone(), classified)
        })
        .collect();
    PropertySnapshot {
        grob: record.id.clone(),
        values,
    }
}

/// `groblens`'s own generated default-property table: grob type name → (property name → default
/// value), one table per `(major, minor)` LilyPond version, exactly mirroring
/// `crate::inject::ProbeRegistry`'s own versioning granularity and reasoning.
#[derive(Debug, Clone, Default)]
pub struct DefaultGrobProperties {
    by_grob_type: BTreeMap<String, BTreeMap<String, PropertyValue>>,
}

impl DefaultGrobProperties {
    /// An empty table — every lookup misses. Used for a version this generation of the generator
    /// has not (yet) produced data for, and by tests that construct their own table rather than
    /// relying on the embedded generated one.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// Build a table directly from already-decoded entries — the shape
    /// [`crate::model::properties::parse_generated`] (or a test) produces.
    #[must_use]
    pub(crate) fn from_entries(
        entries: impl IntoIterator<Item = (String, String, PropertyValue)>,
    ) -> Self {
        let mut by_grob_type: BTreeMap<String, BTreeMap<String, PropertyValue>> = BTreeMap::new();
        for (grob_type, property, value) in entries {
            by_grob_type
                .entry(grob_type)
                .or_default()
                .insert(property, value);
        }
        Self { by_grob_type }
    }

    /// The default value of `property` on `grob_type`, if this table has an entry for it. A
    /// grob type absent from this table — a future LilyPond release's new grob type, if the
    /// embedded table has not been regenerated against it — degrades to `None`, never a fabricated
    /// default, per this crate's error-handling discipline.
    #[must_use]
    pub fn default_value(&self, grob_type: &str, property: &str) -> Option<&PropertyValue> {
        let value = self.by_grob_type.get(grob_type)?.get(property);
        if value.is_none() {
            tracing::warn!(
                grob_type,
                property,
                "no default recorded for this grob type/property — either it never carries this \
                 property, or the embedded table has not been regenerated for this LilyPond \
                 version"
            );
        }
        value
    }

    /// How many grob types this table has any data for — `0` for [`DefaultGrobProperties::empty`].
    #[must_use]
    pub fn grob_type_count(&self) -> usize {
        self.by_grob_type.len()
    }

    /// The table generated for `version`'s `(major, minor)`, if `cargo xtask gen-probe` has
    /// produced one — mirrors `crate::inject::ProbeRegistry::probe_source`'s own
    /// `(major, minor)`-keyed, "regenerate to extend" design exactly, for the same reason: the
    /// committed data is coupled to LilyPond's own internal Scheme API at minor-version
    /// granularity, not patch level.
    #[must_use]
    pub fn for_version(version: lilytool::LilyPondVersion) -> Option<&'static Self> {
        GENERATED.get(&(version.major, version.minor))
    }
}

/// One committed generated defaults file, embedded at compile time — see
/// `crates/groblens/generated/PROVENANCE.md` for which installation produced each and when, and
/// `xtask/src/command/gen_probe.rs`'s `gen-probe` command (extended, not duplicated, per this
/// module's own documentation) for how.
const GENERATED_2_26: &str = include_str!("../../generated/default-properties-2.26.txt");

static GENERATED: std::sync::LazyLock<BTreeMap<(u16, u16), DefaultGrobProperties>> =
    std::sync::LazyLock::new(|| {
        let mut map = BTreeMap::new();
        map.insert((2, 26), parse_generated(GENERATED_2_26));
        map
    });

/// Parse the generated wire format: one `GROB_TYPE\tPROPERTY\tTAG\tVALUE` entry per line, blank
/// lines and `#`-prefixed comment lines ignored. `TAG` is one of `number`, `symbol`, `bool`,
/// `string`, `callback`, `unrepresentable` — the same tag vocabulary
/// `crate::manifest::PropertyValue` uses, minus `pair` (a compound default is generated as
/// `unrepresentable` rather than attempting single-line nested escaping — see
/// `xtask/src/command/gen_default_properties.rs` for the generator side of this simplification).
/// A malformed line is skipped, never a panic: this data ships inside the compiled binary, so a
/// parse failure here is this crate's own bug, not a caller's input, but the discipline of never
/// panicking on malformed input is kept uniform throughout this crate regardless of source.
fn parse_generated(text: &str) -> DefaultGrobProperties {
    let entries = text.lines().filter_map(|line| {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            return None;
        }
        let mut parts = line.splitn(4, '\t');
        let grob_type = parts.next()?.to_owned();
        let property = parts.next()?.to_owned();
        let tag = parts.next()?;
        let raw_value = parts.next().unwrap_or("");
        let value = match tag {
            "number" => PropertyValue::Number(raw_value.parse().ok()?),
            "symbol" => PropertyValue::Symbol(raw_value.to_owned()),
            "bool" => PropertyValue::Bool(raw_value == "true"),
            "string" => PropertyValue::Str(raw_value.to_owned()),
            "callback" => PropertyValue::Callback(raw_value.to_owned()),
            _ => PropertyValue::Unrepresentable,
        };
        Some((grob_type, property, value))
    });
    DefaultGrobProperties::from_entries(entries)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::manifest::{ProbeMoment, RawGeometry};

    fn table() -> DefaultGrobProperties {
        DefaultGrobProperties::from_entries([
            (
                "NoteHead".to_owned(),
                "color".to_owned(),
                PropertyValue::Symbol("black".to_owned()),
            ),
            (
                "NoteHead".to_owned(),
                "thickness".to_owned(),
                PropertyValue::Number(0.1),
            ),
        ])
    }

    fn record(properties: Vec<(String, PropertyValue)>) -> GrobRecord {
        GrobRecord {
            id: GrobId {
                grob_type: "NoteHead".to_owned(),
                context_path: vec!["Voice=one".to_owned()],
                moment: ProbeMoment::zero(),
                ordinal: 0,
                piece: None,
            },
            interfaces: Vec::new(),
            cause_context: None,
            page: 0,
            system: None,
            geometry: RawGeometry {
                x_extent: None,
                y_extent: None,
                x_offset: 0.0,
                y_offset: 0.0,
            },
            properties,
            obj_id: 0,
            x_parent_obj_id: None,
            y_parent_obj_id: None,
        }
    }

    #[test]
    fn a_value_equal_to_the_default_classifies_as_default() {
        let record = record(vec![(
            "color".to_owned(),
            PropertyValue::Symbol("black".to_owned()),
        )]);
        let snapshot = classify(&record, &table());
        assert_eq!(
            snapshot.values,
            vec![("color".to_owned(), Classified::Default)]
        );
    }

    #[test]
    fn a_value_different_from_the_default_classifies_as_modified() {
        let record = record(vec![(
            "color".to_owned(),
            PropertyValue::Symbol("red".to_owned()),
        )]);
        let snapshot = classify(&record, &table());
        assert_eq!(
            snapshot.values,
            vec![(
                "color".to_owned(),
                Classified::Modified {
                    value: PropertyValue::Symbol("red".to_owned())
                }
            )]
        );
    }

    #[test]
    fn a_callback_value_classifies_as_computed_never_compared_to_a_scalar_default() {
        let record = record(vec![(
            "color".to_owned(),
            PropertyValue::Callback("my-color-proc".to_owned()),
        )]);
        let snapshot = classify(&record, &table());
        assert_eq!(
            snapshot.values,
            vec![(
                "color".to_owned(),
                Classified::Computed {
                    callback_name: "my-color-proc".to_owned()
                }
            )]
        );
    }

    #[test]
    fn a_property_with_no_recorded_default_classifies_as_modified_not_a_panic() {
        let record = record(vec![("unknown-prop".to_owned(), PropertyValue::Bool(true))]);
        let snapshot = classify(&record, &table());
        assert_eq!(
            snapshot.values,
            vec![(
                "unknown-prop".to_owned(),
                Classified::Modified {
                    value: PropertyValue::Bool(true)
                }
            )]
        );
    }

    #[test]
    fn an_empty_table_has_no_grob_types() {
        assert_eq!(DefaultGrobProperties::empty().grob_type_count(), 0);
    }

    #[test]
    fn the_committed_2_26_table_has_real_generated_data() {
        let table = DefaultGrobProperties::for_version(lilytool::LilyPondVersion::new(2, 26, 0))
            .expect("a table for 2.26 is committed");
        assert!(table.grob_type_count() > 100, "{}", table.grob_type_count());
        // `NoteHead.stencil`'s real default, extracted directly from `all-grob-descriptions`
        // (xtask/src/command/gen_probe.rs's DEFAULT_PROPERTIES_SCRIPT) rather than transcribed.
        assert_eq!(
            table.default_value("NoteHead", "stencil"),
            Some(&PropertyValue::Callback("ly:note-head::print".to_owned()))
        );
    }

    #[test]
    fn an_unregistered_version_returns_none_not_a_panic() {
        assert!(
            DefaultGrobProperties::for_version(lilytool::LilyPondVersion::new(9, 9, 9)).is_none()
        );
    }
}
