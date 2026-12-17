// SPDX-License-Identifier: MIT OR Apache-2.0

//! Checks on the issue forms under `.github/ISSUE_TEMPLATE/`.
//!
//! GitHub drops a form it cannot read, and a label that does not exist, without telling anyone. These
//! tests read the forms as text, in the one layout they are written in, so no YAML parser is needed.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// The forms that report a defect: every one but the proposal.
fn defect_forms() -> BTreeMap<String, String> {
    std::fs::read_dir(repository().join(".github/ISSUE_TEMPLATE"))
        .unwrap()
        .map(|entry| entry.unwrap())
        .map(|entry| {
            (
                entry.file_name().into_string().unwrap(),
                std::fs::read_to_string(entry.path())
                    .unwrap()
                    .replace('\r', ""),
            )
        })
        .filter(|(name, _)| name != "config.yml" && !name.ends_with("proposal.yml"))
        .collect()
}

/// The fields of a form, by id, each with its own text.
fn fields(form: &str) -> BTreeMap<&str, &str> {
    form.split("\n  - type: ")
        .skip(1)
        .filter_map(|field| {
            let id = field
                .lines()
                .find_map(|line| line.strip_prefix("    id: "))?;
            Some((id, field))
        })
        .collect()
}

#[test]
fn every_defect_form_asks_for_what_a_diagnosis_needs() {
    let forms = defect_forms();
    assert!(forms.len() >= 8, "{:?}", forms.keys());
    for (name, form) in &forms {
        let fields = fields(form);
        for id in ["what", "version", "platform", "system", "consent"] {
            let field = fields
                .get(id)
                .unwrap_or_else(|| panic!("{name} has no `{id}` field"));
            assert!(
                field.contains("required: true"),
                "{name}: `{id}` is optional"
            );
        }
        // Whoever can attach source is told what not to send, and can send the report without it.
        assert!(
            fields
                .get("reproducer")
                .is_none_or(|field| field.contains("do not send your whole score")
                    && !field.contains("required: true")),
            "{name}"
        );
        assert!(fields.contains_key("report"), "{name}");
    }
}

#[test]
fn the_ids_of_a_form_are_unique() {
    for (name, form) in defect_forms() {
        let ids: Vec<&str> = form
            .lines()
            .filter_map(|line| line.strip_prefix("    id: "))
            .collect();
        let unique: BTreeSet<&str> = ids.iter().copied().collect();
        assert_eq!(ids.len(), unique.len(), "{name}: {ids:?}");
    }
}

#[test]
fn every_label_a_form_applies_is_explained_in_the_support_guide() {
    let guide = std::fs::read_to_string(repository().join("docs/SUPPORT.md")).unwrap();
    for (name, form) in defect_forms() {
        let labels = form
            .lines()
            .find_map(|line| line.strip_prefix("labels: [")?.strip_suffix(']'))
            .unwrap_or_else(|| panic!("{name} has no labels"));
        for label in labels.split(", ").map(|label| label.trim_matches('\'')) {
            assert!(
                guide.contains(&format!("`{label}`")),
                "{name} applies `{label}`, which docs/SUPPORT.md does not name"
            );
        }
    }
}
