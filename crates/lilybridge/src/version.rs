// SPDX-License-Identifier: MIT OR Apache-2.0

//! Version negotiation and the historical-compatibility suite.
//!
//! **Owns**: [`negotiate`], the handshake rule; and [`diff`], the JSON-Schema-level compatibility
//! check the archived-schema tests in `crates/lilybridge/tests/compatibility.rs` run against
//! `schemas/v1/` and the current `schemas/`.
//!
//! # The backward-compatibility rules, precisely
//!
//! Within one major [`crate::envelope::ProtocolVersion`]:
//!
//! 1. A field may be **added** if it is optional (not listed in the schema's `required` array).
//! 2. A field may **not** be removed, may not become required, and may not be narrowed (its `type`
//!    changing to a strict subset of what it accepted before, or a tighter bound).
//! 3. An enum variant may be **added**, but may **not** be removed.
//!
//! The rules hold at every depth: [`diff`] follows `$ref`s, array items, maps and the alternatives
//! of a union, and names the field by its path from the root of the message.
//!
//! One change is not reported, because a schema does not say who writes the message: a field that
//! was required and is now optional. It is harmless in a request and breaks a reader of a response,
//! so it is left to review.
//!
//! Anything else [`diff`] does not attempt to classify is reported as
//! [`CompatibilityViolation::Other`], loudly, rather than silently passed — an unrecognised change
//! is exactly the case this suite exists to catch a reviewer's attention on.

use std::collections::HashSet;

use serde_json::Value;

use crate::envelope::BridgeError;
use crate::envelope::ProtocolVersion;

/// One way a schema change broke backward compatibility within a major version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompatibilityViolation {
    /// A previously required-or-optional field is gone.
    FieldRemoved {
        /// The field's name.
        field: String,
    },
    /// A field's declared type is no longer a superset of what it used to accept.
    FieldNarrowed {
        /// The field's name.
        field: String,
        /// The old `type` value(s), rendered for a message.
        before: String,
        /// The new `type` value(s), rendered for a message.
        after: String,
    },
    /// A field the other side was free to leave out must now be there, whether it is new or not.
    FieldRequired {
        /// The field's name.
        field: String,
    },
    /// An enum variant (an entry of a schema's `enum` array, or one alternative of a union) is
    /// gone.
    EnumVariantRemoved {
        /// The variant's rendered value.
        variant: String,
    },
    /// Something changed that does not fit the three named rules above; reported rather than
    /// ignored, per this module's own documentation.
    Other {
        /// What was observed.
        description: String,
    },
}

impl std::fmt::Display for CompatibilityViolation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::FieldRemoved { field } => write!(f, "field `{field}` was removed"),
            Self::FieldNarrowed {
                field,
                before,
                after,
            } => write!(
                f,
                "field `{field}`'s type narrowed from `{before}` to `{after}`"
            ),
            Self::FieldRequired { field } => {
                write!(f, "field `{field}` is now required and was not before")
            }
            Self::EnumVariantRemoved { variant } => {
                write!(f, "enum variant `{variant}` was removed")
            }
            Self::Other { description } => f.write_str(description),
        }
    }
}

/// Compare `old` (an archived schema) against `new` (the current one), returning every rule
/// violated. An empty result means `new` is a backward-compatible evolution of `old`.
#[must_use]
pub fn diff(old: &Value, new: &Value) -> Vec<CompatibilityViolation> {
    let mut comparison = Comparison {
        old_root: old,
        new_root: new,
        visited: HashSet::new(),
        violations: Vec::new(),
    };
    comparison.schema(old, new, "");
    comparison.violations
}

/// The keywords that carry a lower bound, where a higher value accepts less.
const LOWER_BOUNDS: [&str; 4] = ["minimum", "exclusiveMinimum", "minItems", "minLength"];
/// The keywords that carry an upper bound, where a lower value accepts less.
const UPPER_BOUNDS: [&str; 4] = ["maximum", "exclusiveMaximum", "maxItems", "maxLength"];

/// One walk over two schema documents in step.
struct Comparison<'a> {
    old_root: &'a Value,
    new_root: &'a Value,
    /// The pairs of schemas already compared, or being compared, by their address in the two
    /// documents: a recursive type ends here.
    visited: HashSet<(*const Value, *const Value)>,
    violations: Vec<CompatibilityViolation>,
}

impl<'a> Comparison<'a> {
    fn schema(&mut self, old: &'a Value, new: &'a Value, path: &str) {
        let old = resolve(self.old_root, old);
        let new = resolve(self.new_root, new);
        if !self
            .visited
            .insert((std::ptr::from_ref(old), std::ptr::from_ref(new)))
        {
            return;
        }

        let old_alternatives = alternatives(self.old_root, old);
        let new_alternatives = alternatives(self.new_root, new);
        if old_alternatives.len() > 1 || new_alternatives.len() > 1 {
            self.union(&old_alternatives, &new_alternatives, path);
            // A union may sit beside fields every alternative shares.
            self.properties(old, new, path);
            return;
        }

        self.types(old, new, path);
        self.literals(old, new);
        self.properties(old, new, path);
        self.bounds(old, new, path);
        self.nested(old, new, path);
    }

    /// Every alternative the old schema accepted must still have a counterpart.
    fn union(&mut self, old: &[&'a Value], new: &[&'a Value], path: &str) {
        for before in old {
            if let Some(after) = new.iter().find(|after| corresponds(before, after)) {
                self.schema(before, after, path);
                continue;
            }
            // Nothing names it. The one other unnamed alternative of the same type is what became of
            // it, and is compared in detail; otherwise any that accepts all it did will do.
            let unnamed = |schema: &&&'a Value| name(schema).is_none();
            let mut same_type = new
                .iter()
                .filter(unnamed)
                .filter(|after| name(before).is_none() && type_set(after) == type_set(before));
            if let (Some(after), None) = (same_type.next(), same_type.next()) {
                self.schema(before, after, path);
                continue;
            }
            let accepted = name(before).is_none()
                && new.iter().filter(unnamed).any(|after| {
                    let mut attempt = Comparison {
                        old_root: self.old_root,
                        new_root: self.new_root,
                        visited: self.visited.clone(),
                        violations: Vec::new(),
                    };
                    attempt.schema(before, after, path);
                    attempt.violations.is_empty()
                });
            if !accepted {
                self.violations
                    .push(CompatibilityViolation::EnumVariantRemoved {
                        variant: name(before).unwrap_or_else(|| {
                            format!(
                                "{} at {}",
                                render_types(&type_set(before)),
                                display_path(path)
                            )
                        }),
                    });
            }
        }
    }

    fn types(&mut self, old: &Value, new: &Value, path: &str) {
        let old_types = type_set(old);
        let new_types = type_set(new);
        if !old_types.is_empty() && !new_types.is_empty() && !old_types.is_subset(&new_types) {
            self.violations.push(CompatibilityViolation::FieldNarrowed {
                field: display_path(path),
                before: render_types(&old_types),
                after: render_types(&new_types),
            });
        }
    }

    fn literals(&mut self, old: &Value, new: &Value) {
        let Some(new_literals) = literals(new) else {
            return;
        };
        let Some(old_literals) = literals(old) else {
            if !type_set(old).is_empty() {
                self.violations.push(CompatibilityViolation::Other {
                    description: format!(
                        "a free value is now limited to {}",
                        new_literals.join(", ")
                    ),
                });
            }
            return;
        };
        for variant in old_literals {
            if !new_literals.contains(&variant) {
                self.violations
                    .push(CompatibilityViolation::EnumVariantRemoved { variant });
            }
        }
    }

    fn properties(&mut self, old: &'a Value, new: &'a Value, path: &str) {
        if let (Some(old_fields), Some(new_fields)) =
            (object(old, "properties"), object(new, "properties"))
        {
            for (field, old_field) in old_fields {
                let field_path = join(path, field);
                match new_fields.get(field) {
                    Some(new_field) => self.schema(old_field, new_field, &field_path),
                    None => self
                        .violations
                        .push(CompatibilityViolation::FieldRemoved { field: field_path }),
                }
            }
        } else if let Some(old_fields) = object(old, "properties") {
            for field in old_fields.keys() {
                self.violations.push(CompatibilityViolation::FieldRemoved {
                    field: join(path, field),
                });
            }
        }

        let old_required = required(old);
        for field in required(new) {
            if !old_required.contains(&field) {
                self.violations.push(CompatibilityViolation::FieldRequired {
                    field: join(path, field),
                });
            }
        }
    }

    /// Anything that accepts fewer values than it did without changing type.
    fn bounds(&mut self, old: &Value, new: &Value, path: &str) {
        let tightened = |keyword: &str, tighter: fn(f64, f64) -> bool| {
            let bound = |schema: &Value| schema.get(keyword).and_then(Value::as_f64);
            bound(new).is_some_and(|after| bound(old).is_none_or(|before| tighter(before, after)))
        };
        for keyword in LOWER_BOUNDS {
            if tightened(keyword, |before, after| after > before) {
                self.other(path, keyword, old, new);
            }
        }
        for keyword in UPPER_BOUNDS {
            if tightened(keyword, |before, after| after < before) {
                self.other(path, keyword, old, new);
            }
        }
        if new.get("pattern").is_some() && old.get("pattern") != new.get("pattern") {
            self.other(path, "pattern", old, new);
        }
        if old.get("format") != new.get("format") && !widens_integer(old, new) {
            self.other(path, "format", old, new);
        }
    }

    fn other(&mut self, path: &str, keyword: &str, old: &Value, new: &Value) {
        let render = |schema: &Value| {
            schema
                .get(keyword)
                .map_or_else(|| "none".to_owned(), Value::to_string)
        };
        self.violations.push(CompatibilityViolation::Other {
            description: format!(
                "`{keyword}` of `{}` changed from {} to {}",
                display_path(path),
                render(old),
                render(new)
            ),
        });
    }

    /// Array items and the values of a map.
    fn nested(&mut self, old: &'a Value, new: &'a Value, path: &str) {
        match (old.get("items"), new.get("items")) {
            (Some(before), Some(after)) => self.schema(before, after, &format!("{path}[]")),
            (None, Some(_)) if type_set(old).contains("array") => {
                self.violations.push(CompatibilityViolation::Other {
                    description: format!(
                        "the items of `{}` are now limited and were not before",
                        display_path(path)
                    ),
                });
            }
            _ => {}
        }
        match (
            old.get("additionalProperties"),
            new.get("additionalProperties"),
        ) {
            (Some(Value::Bool(false)), _) | (_, None | Some(Value::Bool(true))) => {}
            (Some(before @ Value::Object(_)), Some(after @ Value::Object(_))) => {
                self.schema(before, after, &join(path, "*"));
            }
            _ => self.violations.push(CompatibilityViolation::Other {
                description: format!(
                    "`{}` no longer accepts the fields it does not name",
                    display_path(path)
                ),
            }),
        }
        if let Some(old_patterns) = object(old, "patternProperties") {
            for (pattern, before) in old_patterns {
                match object(new, "patternProperties").and_then(|patterns| patterns.get(pattern)) {
                    Some(after) => self.schema(before, after, &join(path, "*")),
                    None => self.violations.push(CompatibilityViolation::Other {
                        description: format!(
                            "`{}` no longer has fields matching `{pattern}`",
                            display_path(path)
                        ),
                    }),
                }
            }
        }
    }
}

/// The definition `schema` points at, when it is nothing but a pointer.
fn reference(schema: &Value) -> Option<&str> {
    schema.get("$ref").and_then(Value::as_str)
}

/// `schema`, with any `$ref` followed into `root`. A pointer to nothing is left as it is.
fn resolve<'a>(root: &'a Value, mut schema: &'a Value) -> &'a Value {
    // Bounded, so that a definition that only points at itself cannot loop.
    for _ in 0..16 {
        let Some(target) = reference(schema)
            .and_then(|pointer| pointer.strip_prefix('#'))
            .and_then(|pointer| root.pointer(pointer))
        else {
            break;
        };
        schema = target;
    }
    schema
}

/// The alternatives of a union, unions inside it included; a schema that is not one is its own.
fn alternatives<'a>(root: &'a Value, schema: &'a Value) -> Vec<&'a Value> {
    let branches = ["oneOf", "anyOf"]
        .into_iter()
        .find_map(|keyword| schema.get(keyword).and_then(Value::as_array));
    match branches {
        Some(branches) => branches
            .iter()
            .flat_map(|branch| alternatives(root, resolve(root, branch)))
            .collect(),
        None => vec![schema],
    }
}

/// Whether two alternatives are the same one at two points in time: both the same literal, or both
/// objects whose tag, or whose only field, is the same.
fn corresponds(old: &Value, new: &Value) -> bool {
    let overlap = match (literals(old), literals(new)) {
        (Some(old), Some(new)) => old.iter().any(|literal| new.contains(literal)),
        _ => false,
    };
    overlap || name(old).is_some_and(|name_of_old| name(new) == Some(name_of_old))
}

/// What tells one alternative of a union from the others: its literals, its constant fields, or the
/// single field an externally tagged variant is written under.
fn name(schema: &Value) -> Option<String> {
    if let Some(literals) = literals(schema) {
        return Some(literals.join(" | "));
    }
    let fields = object(schema, "properties")?;
    let tags: Vec<String> = fields
        .iter()
        .filter_map(|(field, value)| Some(format!("{field}: {}", value.get("const")?)))
        .collect();
    if !tags.is_empty() {
        return Some(tags.join(", "));
    }
    match (fields.len(), required(schema).as_slice()) {
        (1, [field]) => Some(format!("{field}: …")),
        _ => None,
    }
}

/// The exact values a schema is limited to, rendered, if it is.
fn literals(schema: &Value) -> Option<Vec<String>> {
    if let Some(value) = schema.get("const") {
        return Some(vec![value.to_string()]);
    }
    schema
        .get("enum")
        .and_then(Value::as_array)
        .map(|values| values.iter().map(Value::to_string).collect())
}

fn object<'a>(schema: &'a Value, keyword: &str) -> Option<&'a serde_json::Map<String, Value>> {
    schema.get(keyword).and_then(Value::as_object)
}

fn required(schema: &Value) -> Vec<&str> {
    schema
        .get("required")
        .and_then(Value::as_array)
        .map(|fields| fields.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

/// Whether the new integer format holds every value of the old one.
fn widens_integer(old: &Value, new: &Value) -> bool {
    fn width(schema: &Value) -> Option<(&str, u32)> {
        let format = schema.get("format")?.as_str()?;
        let digits = format.find(|character: char| character.is_ascii_digit());
        match digits {
            Some(at) => Some((&format[..at], format[at..].parse().ok()?)),
            // `uint` and `int` are the platform's own width, which is 64 bits on every one supported.
            None => Some((format, 64)),
        }
    }
    match (width(old), width(new)) {
        (Some((old_kind, old_width)), Some((new_kind, new_width))) => {
            old_kind == new_kind && new_width >= old_width
        }
        // A format taken away accepts more, never less.
        (Some(_), None) => true,
        _ => false,
    }
}

fn join(path: &str, field: &str) -> String {
    if path.is_empty() {
        field.to_owned()
    } else {
        format!("{path}.{field}")
    }
}

fn display_path(path: &str) -> String {
    if path.is_empty() {
        "the message itself".to_owned()
    } else {
        path.to_owned()
    }
}

/// The set of JSON Schema `type` names a field's schema accepts — `"type"` may be a single string
/// or an array of strings (`schemars`' representation of an `Option<T>`, among other things).
fn type_set(schema: &Value) -> HashSet<String> {
    match schema.get("type") {
        Some(Value::String(name)) => HashSet::from([name.clone()]),
        Some(Value::Array(names)) => names
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        _ => HashSet::new(),
    }
}

fn render_types(types: &HashSet<String>) -> String {
    let mut sorted: Vec<&str> = types.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    sorted.join(" | ")
}

/// Negotiate a protocol version at handshake: the client states the inclusive range it supports,
/// and this returns the version the session will use, or a [`BridgeError`] with
/// [`crate::envelope::BridgeErrorCode::VersionMismatch`] naming what this server accepts.
///
/// Compatibility is **major-only** (per [`ProtocolVersion::is_compatible_with`]): if
/// [`ProtocolVersion::CURRENT`]'s major falls within `client_range`, this server can always speak
/// to that client, regardless of whether `CURRENT`'s own minor falls inside the client's stated
/// range too — a lower minor than the client expected means only that some optional, additive
/// fields will be absent, never that the two sides cannot talk at all (rule 1 of the
/// backward-compatibility rules this module documents). That case is logged at `warn`, matching
/// *Logging*'s stated rule for "a version negotiation that fell back to" something less than the
/// client's own stated preference — today the only such case, since this server supports exactly
/// one version.
///
/// # Errors
///
/// [`crate::envelope::BridgeErrorCode::VersionMismatch`] if `client_range`'s major never matches
/// [`ProtocolVersion::CURRENT`]'s; [`crate::envelope::BridgeErrorCode::InvalidRequest`] if
/// `client_range` is inverted (its low end sorts after its high end).
pub fn negotiate(
    client_range: (ProtocolVersion, ProtocolVersion),
) -> Result<ProtocolVersion, BridgeError> {
    let (low, high) = client_range;
    if (low.major, low.minor) > (high.major, high.minor) {
        return Err(BridgeError::invalid_request(format!(
            "the client's version range is inverted: {low} > {high}"
        )));
    }

    if low.major <= ProtocolVersion::CURRENT.major && ProtocolVersion::CURRENT.major <= high.major {
        if ProtocolVersion::CURRENT.major == low.major && ProtocolVersion::CURRENT.minor < low.minor
        {
            tracing::warn!(
                client_low = %low,
                client_high = %high,
                server = %ProtocolVersion::CURRENT,
                "version negotiation fell back to a minor version older than the client's stated \
                 preference"
            );
        }
        return Ok(ProtocolVersion::CURRENT);
    }

    Err(BridgeError::version_mismatch(format!(
        "this server supports protocol {}; the client requested {low}..={high}",
        ProtocolVersion::CURRENT
    )))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use serde_json::json;

    use super::*;

    #[test]
    fn negotiation_picks_current_when_it_is_in_range() {
        let version = negotiate((ProtocolVersion::new(1, 0), ProtocolVersion::new(1, 9))).unwrap();
        assert_eq!(version, ProtocolVersion::CURRENT);
    }

    #[test]
    fn negotiation_rejects_an_incompatible_major() {
        let error =
            negotiate((ProtocolVersion::new(2, 0), ProtocolVersion::new(2, 5))).unwrap_err();
        assert_eq!(
            error.code,
            crate::envelope::BridgeErrorCode::VersionMismatch
        );
    }

    #[test]
    fn negotiation_rejects_an_inverted_range() {
        let error =
            negotiate((ProtocolVersion::new(1, 9), ProtocolVersion::new(1, 0))).unwrap_err();
        assert_eq!(error.code, crate::envelope::BridgeErrorCode::InvalidRequest);
    }

    // --- The seeded compatibility-suite exercise: fixtures, not a real committed breaking change.

    #[test]
    fn an_added_optional_field_is_backward_compatible() {
        let old = json!({ "properties": { "name": { "type": "string" } } });
        let new = json!({ "properties": {
            "name": { "type": "string" },
            "nickname": { "type": "string" }
        } });
        assert!(diff(&old, &new).is_empty());
    }

    #[test]
    fn a_removed_field_is_a_violation() {
        let old =
            json!({ "properties": { "name": { "type": "string" }, "age": { "type": "integer" } } });
        let new = json!({ "properties": { "name": { "type": "string" } } });
        let violations = diff(&old, &new);
        assert_eq!(
            violations,
            vec![CompatibilityViolation::FieldRemoved {
                field: "age".to_owned()
            }]
        );
    }

    #[test]
    fn a_narrowed_field_is_a_violation() {
        let old = json!({ "properties": { "value": { "type": ["string", "null"] } } });
        let new = json!({ "properties": { "value": { "type": "string" } } });
        let violations = diff(&old, &new);
        assert!(matches!(
            violations.as_slice(),
            [CompatibilityViolation::FieldNarrowed { field, .. }] if field == "value"
        ));
    }

    #[test]
    fn a_widened_field_is_not_a_violation() {
        let old = json!({ "properties": { "value": { "type": "string" } } });
        let new = json!({ "properties": { "value": { "type": ["string", "null"] } } });
        assert!(diff(&old, &new).is_empty());
    }

    #[test]
    fn an_added_enum_variant_is_backward_compatible() {
        let old = json!({ "enum": ["a", "b"] });
        let new = json!({ "enum": ["a", "b", "c"] });
        assert!(diff(&old, &new).is_empty());
    }

    #[test]
    fn a_removed_enum_variant_is_a_violation() {
        let old = json!({ "enum": ["a", "b"] });
        let new = json!({ "enum": ["a"] });
        let violations = diff(&old, &new);
        assert_eq!(
            violations,
            vec![CompatibilityViolation::EnumVariantRemoved {
                variant: "\"b\"".to_owned()
            }]
        );
    }

    #[test]
    fn a_new_field_is_allowed_only_while_it_is_optional() {
        let old = json!({ "properties": { "name": { "type": "string" } }, "required": ["name"] });
        let mut new = json!({
            "properties": { "name": { "type": "string" }, "age": { "type": "integer" } },
            "required": ["name"]
        });
        assert!(diff(&old, &new).is_empty());

        new["required"] = json!(["name", "age"]);
        assert_eq!(
            diff(&old, &new),
            vec![CompatibilityViolation::FieldRequired {
                field: "age".to_owned()
            }]
        );
    }

    #[test]
    fn a_change_inside_a_referenced_definition_is_found_and_named_by_its_path() {
        let schema = |fields: Value| {
            json!({
                "properties": { "files": { "type": "array", "items": { "$ref": "#/$defs/File" } } },
                "$defs": { "File": { "type": "object", "properties": fields } }
            })
        };
        let old = schema(
            json!({ "path": { "type": "string" }, "size": { "type": ["integer", "null"] } }),
        );
        let new = schema(json!({ "size": { "type": "integer" } }));
        let rendered: Vec<String> = diff(&old, &new).iter().map(ToString::to_string).collect();
        assert_eq!(
            rendered,
            [
                "field `files[].path` was removed",
                "field `files[].size`'s type narrowed from `integer | null` to `integer`",
            ]
        );
    }

    #[test]
    fn a_documented_enum_is_compared_variant_by_variant() {
        // `schemars` writes an enum whose variants have documentation as a union of constants.
        let old = json!({ "oneOf": [
            { "type": "string", "const": "a" }, { "type": "string", "const": "b" }
        ] });
        let wider = json!({ "oneOf": [
            { "type": "string", "enum": ["b", "c"] }, { "type": "string", "const": "a" }
        ] });
        assert!(diff(&old, &wider).is_empty());

        let narrower = json!({ "type": "string", "const": "a" });
        assert_eq!(
            diff(&old, &narrower),
            vec![CompatibilityViolation::EnumVariantRemoved {
                variant: "\"b\"".to_owned()
            }]
        );
    }

    #[test]
    fn a_tagged_variant_is_matched_by_its_tag_and_compared_inside() {
        let variant = |tag: &str, fields: &[&str]| {
            let mut properties = serde_json::Map::new();
            properties.insert("kind".to_owned(), json!({ "type": "string", "const": tag }));
            for field in fields {
                properties.insert((*field).to_owned(), json!({ "type": "string" }));
            }
            json!({ "type": "object", "properties": properties, "required": ["kind"] })
        };
        let old = json!({ "oneOf": [variant("one", &["x"]), variant("two", &["y"])] });
        let reordered = json!({ "oneOf": [variant("three", &[]), variant("two", &["y", "z"]), variant("one", &["x"])] });
        assert!(diff(&old, &reordered).is_empty());

        let broken = json!({ "oneOf": [variant("two", &[]), variant("three", &[])] });
        let rendered: Vec<String> = diff(&old, &broken)
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(
            rendered,
            [
                "enum variant `kind: \"one\"` was removed",
                "field `y` was removed",
            ]
        );
    }

    #[test]
    fn an_optional_definition_may_not_lose_its_null() {
        let definitions = json!({ "Page": { "type": "object", "properties": {} } });
        let old = json!({
            "properties": { "page": { "anyOf": [{ "$ref": "#/$defs/Page" }, { "type": "null" }] } },
            "$defs": definitions
        });
        let new = json!({
            "properties": { "page": { "$ref": "#/$defs/Page" } }, "$defs": definitions
        });
        assert!(diff(&new, &old).is_empty());
        assert_eq!(diff(&old, &new).len(), 1);
    }

    #[test]
    fn a_tighter_bound_is_a_violation_and_a_looser_one_is_not() {
        let field = |schema: Value| json!({ "properties": { "n": schema } });
        let small =
            field(json!({ "type": "integer", "format": "uint8", "minimum": 0, "maximum": 255 }));
        let large = field(json!({ "type": "integer", "format": "uint32", "minimum": 0 }));
        assert!(diff(&small, &large).is_empty());
        assert_eq!(diff(&large, &small).len(), 2);
    }

    #[test]
    fn a_map_may_not_stop_accepting_the_values_it_did() {
        let map = |value: Value| json!({ "type": "object", "additionalProperties": value });
        assert!(diff(
            &map(json!({ "type": "string" })),
            &map(json!({ "type": ["string", "null"] }))
        )
        .is_empty());
        assert_eq!(
            diff(
                &map(json!({ "type": "string" })),
                &map(json!({ "type": "integer" }))
            )
            .len(),
            1
        );
        assert_eq!(
            diff(&json!({ "type": "object" }), &map(json!(false))).len(),
            1
        );
    }

    #[test]
    fn a_recursive_definition_ends() {
        let tree = json!({
            "$ref": "#/$defs/Node",
            "$defs": { "Node": { "type": "object", "properties": {
                "children": { "type": "array", "items": { "$ref": "#/$defs/Node" } }
            } } }
        });
        assert!(diff(&tree, &tree).is_empty());

        let optional = json!({
            "$ref": "#/$defs/Node",
            "$defs": { "Node": { "type": "object", "properties": {
                "parent": { "anyOf": [{ "$ref": "#/$defs/Node" }, { "type": "null" }] }
            } } }
        });
        assert!(diff(&optional, &optional).is_empty());
        assert!(diff(&optional, &optional.clone()).is_empty());
    }
}
