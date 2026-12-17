// SPDX-License-Identifier: MIT OR Apache-2.0

//! The registered installations, as already written by a release. The sample is never edited to suit
//! a change in the code: see `docs/COMPATIBILITY.md`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lilycore::vfs::VfsPath;
use lilytool::registration::RegistrationStore;

#[test]
fn registered_installations_load_and_are_written_back_the_same() {
    let sample = include_str!("formats/toolchains-1.json");
    let held = tempfile::tempdir().unwrap();
    let config = VfsPath::new(held.path().to_string_lossy().as_ref()).unwrap();
    let store = RegistrationStore::under(&config).unwrap();
    std::fs::write(store.path().as_std_path(), sample).unwrap();

    let registrations = store.load().unwrap();
    assert_eq!(registrations.entries[0].label.as_deref(), Some("Stable"));

    store.save(&registrations).unwrap();
    let written = std::fs::read_to_string(store.path().as_std_path()).unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&written).unwrap(),
        serde_json::from_str::<serde_json::Value>(sample).unwrap()
    );
}
