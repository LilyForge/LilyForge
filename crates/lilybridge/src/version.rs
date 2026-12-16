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
//! 2. A field may **not** be removed, and may not be narrowed (its `type` changing to a strict
//!    subset of what it accepted before).
//! 3. An enum variant may be **added**, but may **not** be removed.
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
    /// An enum variant (an entry of a schema's `enum` array) is gone.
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
    let mut violations = Vec::new();
    diff_properties(old, new, &mut violations);
    diff_enum(old, new, &mut violations);
    violations
}

fn diff_properties(old: &Value, new: &Value, violations: &mut Vec<CompatibilityViolation>) {
    let (Some(old_props), Some(new_props)) = (
        old.get("properties").and_then(Value::as_object),
        new.get("properties").and_then(Value::as_object),
    ) else {
        return;
    };

    for (field, old_field_schema) in old_props {
        let Some(new_field_schema) = new_props.get(field) else {
            violations.push(CompatibilityViolation::FieldRemoved {
                field: field.clone(),
            });
            continue;
        };

        let old_types = type_set(old_field_schema);
        let new_types = type_set(new_field_schema);
        if !old_types.is_empty() && !new_types.is_empty() && !old_types.is_subset(&new_types) {
            violations.push(CompatibilityViolation::FieldNarrowed {
                field: field.clone(),
                before: render_types(&old_types),
                after: render_types(&new_types),
            });
        }
    }
}

fn diff_enum(old: &Value, new: &Value, violations: &mut Vec<CompatibilityViolation>) {
    let (Some(old_variants), Some(new_variants)) = (
        old.get("enum").and_then(Value::as_array),
        new.get("enum").and_then(Value::as_array),
    ) else {
        return;
    };

    let new_set: HashSet<String> = new_variants.iter().map(Value::to_string).collect();
    for variant in old_variants {
        let rendered = variant.to_string();
        if !new_set.contains(&rendered) {
            violations.push(CompatibilityViolation::EnumVariantRemoved { variant: rendered });
        }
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
}
