// SPDX-License-Identifier: MIT OR Apache-2.0

//! The compatibility gate: every schema under `schemas/v1/`, taken when protocol `1.0` was last
//! released or first frozen, must still be a backward-compatible prefix of what the current Rust
//! types generate. `docs/COMPATIBILITY.md` says when the archive is taken again.
//!
//! The rules themselves are exercised one by one in `crates/lilybridge/src/version.rs`, against
//! small inline schemas. This test runs the same `diff` against the real ones.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lilybridge::version::diff;

const ARCHIVE_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/schemas/v1");
const CURRENT_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/schemas");

#[test]
fn every_archived_v1_schema_is_still_backward_compatible_with_the_current_one() {
    let archived = std::fs::read_dir(ARCHIVE_DIR)
        .unwrap_or_else(|error| panic!("cannot read {ARCHIVE_DIR}: {error}"));

    let mut checked = 0usize;
    for entry in archived {
        let entry = entry.unwrap();
        let name = entry.file_name();
        let name = name.to_str().unwrap();
        if std::path::Path::new(name)
            .extension()
            .and_then(std::ffi::OsStr::to_str)
            != Some("json")
        {
            continue;
        }

        let old_path = entry.path();
        let new_path = std::path::Path::new(CURRENT_DIR).join(name);
        assert!(
            new_path.is_file(),
            "{name} is archived at v1 but has no current counterpart at {}; a domain must never \
             be removed within a major protocol version",
            new_path.display()
        );

        let old: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&old_path).unwrap()).unwrap();
        let new: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&new_path).unwrap()).unwrap();

        let violations = diff(&old, &new);
        assert!(
            violations.is_empty(),
            "{name} broke backward compatibility with its v1 archive:\n{}",
            violations
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n")
        );
        checked += 1;
    }

    assert!(
        checked > 0,
        "no archived schemas were found under {ARCHIVE_DIR}"
    );
}
