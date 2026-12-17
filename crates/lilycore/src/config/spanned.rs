// SPDX-License-Identifier: MIT OR Apache-2.0

//! Flattening a TOML document into dotted-key leaves, each with the span of its value.
//!
//! # Why this exists
//!
//! Users edit configuration files by hand, so a problem with a setting has to be reportable **at that
//! setting**, in that file — which means the resolver needs a byte range for every value, not merely
//! the value. `toml` can attach a span to any node during deserialisation via
//! [`toml::Spanned`], but only while deserialising from the TOML *text*: spans do not survive a
//! detour through [`toml::Value`]. So the document is deserialised once, into a shape that keeps them.
//!
//! The alternative — deserialise into `toml::Table` and then locate each key by scanning the text —
//! is the sort of approximation that works on every file in the test suite and gets the span wrong
//! for the first user who indents a table or writes an inline one.

use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};

use crate::span::{TextRange, TextSize};

/// One leaf of a TOML document: a dotted key, its value, and where the value is written.
#[derive(Debug, Clone)]
pub(super) struct Leaf {
    /// The dotted key, as `log.level`.
    pub(super) key: String,
    /// The value.
    pub(super) value: toml::Value,
    /// The byte range of the value within the document.
    pub(super) span: TextRange,
}

/// A TOML parse failure, reduced to what a diagnostic needs.
#[derive(Debug, Clone)]
pub(super) struct ParseFailure {
    /// The parser's own message.
    pub(super) message: String,
    /// Where it gave up, if it said.
    pub(super) span: Option<std::ops::Range<usize>>,
}

/// Parse `text` and flatten it to leaves.
///
/// Tables are recursed into, so `[log]` with `level = "debug"` yields the single leaf `log.level`.
/// Everything else — scalars, arrays, inline tables' values, dates — is a leaf, because a configuration
/// setting is a value and merging *inside* an array is not a coherent operation: a later layer that
/// mentions an array means to replace it.
///
/// # Errors
///
/// [`ParseFailure`] if the text is not valid TOML.
pub(super) fn leaves_of(text: &str) -> Result<Vec<Leaf>, ParseFailure> {
    let root: SpannedNode = toml::from_str(text).map_err(|error| ParseFailure {
        message: error.message().to_owned(),
        span: error.span(),
    })?;

    let mut leaves = Vec::new();
    flatten(String::new(), &root, &mut leaves);
    Ok(leaves)
}

/// Append the leaves of `node`, prefixing their keys with `prefix`.
fn flatten(prefix: String, node: &SpannedNode, leaves: &mut Vec<Leaf>) {
    match &node.value {
        NodeValue::Table(entries) if !entries.is_empty() => {
            for (key, child) in entries {
                flatten(super::join_key(&prefix, key), child, leaves);
            }
        }
        // An empty table is itself a leaf: `[log]` with nothing under it says something — that the
        // user wrote the section — and dropping it would make `log = {}` and no `log` at all
        // indistinguishable to the resolver.
        NodeValue::Table(_) | NodeValue::Value(_) => {
            if prefix.is_empty() {
                // The document root is never a leaf: an empty file contributes nothing.
                return;
            }
            let value = match &node.value {
                NodeValue::Value(value) => value.clone(),
                NodeValue::Table(_) => toml::Value::Table(toml::Table::new()),
            };
            if let Some(span) = span_of(node) {
                leaves.push(Leaf {
                    key: prefix,
                    value,
                    span,
                });
            }
        }
    }
}

/// The node's span as a [`TextRange`], or `None` if the document is too large to address.
fn span_of(node: &SpannedNode) -> Option<TextRange> {
    TextRange::new(
        TextSize::from_usize(node.span.start)?,
        TextSize::from_usize(node.span.end)?,
    )
    .ok()
}

/// A TOML node together with the span of its text.
#[derive(Debug, Clone)]
struct SpannedNode {
    span: std::ops::Range<usize>,
    value: NodeValue,
}

/// What a node holds.
#[derive(Debug, Clone)]
enum NodeValue {
    /// A table, whose entries come out in whatever order `toml`'s deserialiser yields them — which
    /// is alphabetical, not document order. Nothing downstream depends on the order: leaves are
    /// merged into a map keyed by dotted key, and problems are reported per leaf.
    Table(Vec<(String, SpannedNode)>),
    /// Anything else, as a plain value.
    Value(toml::Value),
}

impl<'de> Deserialize<'de> for SpannedNode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // `Spanned` is what carries the position; it works because we are deserialising from the TOML
        // text rather than from an already-parsed value.
        let spanned: toml::Spanned<Node> = toml::Spanned::deserialize(deserializer)?;
        let span = spanned.span();
        Ok(Self {
            span,
            value: spanned.into_inner().0,
        })
    }
}

/// A node without its span, so that [`toml::Spanned`] has something to wrap.
#[derive(Debug, Clone)]
struct Node(NodeValue);

impl<'de> Deserialize<'de> for Node {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(NodeVisitor)
    }
}

/// The key `toml`'s deserialiser uses to smuggle a datetime through `deserialize_any`.
const TOML_DATETIME_KEY: &str = "$__toml_private_datetime";

struct NodeVisitor;

impl<'de> Visitor<'de> for NodeVisitor {
    type Value = Node;

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("any TOML value")
    }

    fn visit_bool<E: de::Error>(self, value: bool) -> Result<Node, E> {
        Ok(Node(NodeValue::Value(toml::Value::Boolean(value))))
    }

    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Node, E> {
        Ok(Node(NodeValue::Value(toml::Value::Integer(value))))
    }

    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Node, E> {
        // A TOML integer is an `i64`; a larger one cannot be represented and is kept as a string so
        // that the resolver rejects it with a span rather than this visitor failing the whole file.
        match i64::try_from(value) {
            Ok(value) => Ok(Node(NodeValue::Value(toml::Value::Integer(value)))),
            Err(_) => Ok(Node(NodeValue::Value(toml::Value::String(
                value.to_string(),
            )))),
        }
    }

    fn visit_f64<E: de::Error>(self, value: f64) -> Result<Node, E> {
        Ok(Node(NodeValue::Value(toml::Value::Float(value))))
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Node, E> {
        Ok(Node(NodeValue::Value(toml::Value::String(
            value.to_owned(),
        ))))
    }

    fn visit_string<E: de::Error>(self, value: String) -> Result<Node, E> {
        Ok(Node(NodeValue::Value(toml::Value::String(value))))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut access: A) -> Result<Node, A::Error> {
        // Array elements are not addressed individually: a layer that mentions an array replaces it.
        let mut items = Vec::new();
        while let Some(item) = access.next_element::<toml::Value>()? {
            items.push(item);
        }
        Ok(Node(NodeValue::Value(toml::Value::Array(items))))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<Node, A::Error> {
        let mut entries: Vec<(String, SpannedNode)> = Vec::new();

        while let Some(key) = access.next_key::<String>()? {
            if key == TOML_DATETIME_KEY {
                // A date, offered as a one-entry map. Round-trip it through its own text so that the
                // resolver sees a datetime and not a table with an implementation detail in it.
                let text = access.next_value::<String>()?;
                let value = text
                    .parse::<toml::value::Datetime>()
                    .map(toml::Value::Datetime)
                    .unwrap_or(toml::Value::String(text));
                return Ok(Node(NodeValue::Value(value)));
            }
            entries.push((key, access.next_value::<SpannedNode>()?));
        }

        Ok(Node(NodeValue::Table(entries)))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// The leaves of `text`, as `(key, rendered value, the text the span covers)`.
    fn leaves(text: &str) -> Vec<(String, String, String)> {
        leaves_of(text)
            .expect("the test input is valid TOML")
            .into_iter()
            .map(|leaf| {
                let covered = text
                    .get(leaf.span.start().to_usize()..leaf.span.end().to_usize())
                    .expect("the span must be within the document and on boundaries")
                    .to_owned();
                (leaf.key, leaf.value.to_string(), covered)
            })
            .collect()
    }

    #[test]
    fn an_empty_document_has_no_leaves() {
        assert!(leaves("").is_empty());
        assert!(leaves("# only a comment\n").is_empty());
    }

    #[test]
    fn a_table_becomes_dotted_keys_and_each_span_covers_its_value() {
        let text = "[log]\nlevel = \"debug\"\nformat = \"pretty\"\n";
        let mut found = leaves(text);
        found.sort();
        assert_eq!(
            found,
            vec![
                (
                    "log.format".to_owned(),
                    "\"pretty\"".to_owned(),
                    "\"pretty\"".to_owned()
                ),
                (
                    "log.level".to_owned(),
                    "\"debug\"".to_owned(),
                    "\"debug\"".to_owned()
                ),
            ]
        );
    }

    #[test]
    fn nested_tables_nest_their_keys() {
        let text = "[a.b]\nc = 1\n";
        assert_eq!(
            leaves(text),
            vec![("a.b.c".to_owned(), "1".to_owned(), "1".to_owned())]
        );
    }

    #[test]
    fn a_dotted_key_and_a_table_produce_the_same_leaf() {
        assert_eq!(leaves("log.level = \"debug\"\n")[0].0, "log.level");
        assert_eq!(leaves("[log]\nlevel = \"debug\"\n")[0].0, "log.level");
    }

    #[test]
    fn a_key_with_a_dot_of_its_own_stays_one_part() {
        for name in ["parts/violin 1.ly::draft", "a\\b", "a\"b.c", "", "plain"] {
            let mut table = toml::Table::new();
            table.insert(name.to_owned(), toml::Value::Boolean(true));
            let text = toml::to_string(&table).unwrap();
            let key = &leaves(&text)[0].0;
            assert_eq!(super::super::key_parts(key), [name], "{key}");
            assert_eq!(
                super::super::key_parts(&super::super::join_key("a.b", name)),
                ["a", "b", name]
            );
        }
        assert_eq!(super::super::join_key("log", "level"), "log.level");
    }

    #[test]
    fn an_inline_table_is_recursed_into() {
        let text = "log = { level = \"debug\", format = \"pretty\" }\n";
        let mut found = leaves(text);
        found.sort();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].0, "log.format");
        assert_eq!(found[0].2, "\"pretty\"");
        assert_eq!(found[1].0, "log.level");
        assert_eq!(found[1].2, "\"debug\"");
    }

    #[test]
    fn an_array_is_one_leaf() {
        let text = "paths = [\"/a\", \"/b\"]\n";
        let found = leaves(text);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, "paths");
        assert_eq!(found[0].2, "[\"/a\", \"/b\"]");
    }

    #[test]
    fn an_empty_table_is_a_leaf() {
        let found = leaves("[log]\n");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, "log");
    }

    #[test]
    fn every_scalar_kind_survives() {
        let text = "a = 1\nb = 1.5\nc = true\nd = \"s\"\ne = 1979-05-27T07:32:00Z\n";
        let mut found = leaves(text);
        found.sort();
        let rendered: Vec<_> = found
            .iter()
            .map(|(key, value, _)| (key.as_str(), value.as_str()))
            .collect();
        assert_eq!(
            rendered,
            vec![
                ("a", "1"),
                ("b", "1.5"),
                ("c", "true"),
                ("d", "\"s\""),
                ("e", "1979-05-27T07:32:00Z"),
            ]
        );
    }

    #[test]
    fn spans_are_exact_even_when_the_document_is_indented_or_commented() {
        let text =
            "# a comment\n\n  [log]  # another\n    level   =    \"debug\"   # and one more\n";
        let found = leaves(text);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, "log.level");
        assert_eq!(
            found[0].2, "\"debug\"",
            "the span must cover exactly the value"
        );
    }

    #[test]
    fn a_span_covers_a_non_ascii_value_exactly() {
        let text = "[log]\nfile = \"/Aufführung/log.txt\"\n";
        let found = leaves(text);
        assert_eq!(found[0].2, "\"/Aufführung/log.txt\"");
    }

    #[test]
    fn an_array_of_tables_yields_its_entries() {
        let text = "[[profile]]\nname = \"draft\"\n[[profile]]\nname = \"final\"\n";
        let found = leaves(text);
        // An array of tables is an array value, so it is one leaf: a later layer replaces the whole
        // list, which is the only coherent meaning for an ordered collection.
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].0, "profile");
    }

    #[test]
    fn a_parse_failure_carries_a_message_and_a_span() {
        let failure = leaves_of("[log]\nlevel = \"debug\"\nthis is not toml\n").unwrap_err();
        assert!(!failure.message.is_empty());
        let span = failure.span.expect("toml reports where it gave up");
        assert!(span.start >= "[log]\nlevel = \"debug\"\n".len(), "{span:?}");
    }

    #[test]
    fn an_unterminated_string_is_a_parse_failure_rather_than_a_panic() {
        assert!(leaves_of("a = \"unterminated\n").is_err());
        assert!(leaves_of("[[[\n").is_err());
        assert!(leaves_of("a = = 1\n").is_err());
    }
}
