// SPDX-License-Identifier: MIT OR Apache-2.0

//! The settings and the theme files, as already written by a release. The samples name every key and
//! are never edited to suit a change in the code: see `docs/COMPATIBILITY.md`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lilybridge::config::{WorkbenchConfig, APPLIES_WHEN};
use lilybridge::theme::ThemeFile;
use lilycore::config::{resolve, ConfigFile, ConfigLayer, ConfigSources};
use lilycore::id::FileId;
use lilycore::vfs::VfsPath;

#[test]
fn every_setting_keeps_its_name_and_its_values() {
    let sample = include_str!("formats/config.toml");
    let resolution = resolve::<WorkbenchConfig>(&ConfigSources::new().with_file(ConfigFile {
        layer: ConfigLayer::User,
        id: FileId::from_raw(0),
        path: VfsPath::new("/config/config.toml").unwrap(),
        text: sample.to_owned(),
    }));
    assert!(
        resolution.problems().is_empty(),
        "{:?}",
        resolution.problems()
    );

    let written = toml::Value::try_from(resolution.all().value).unwrap();
    let expected: toml::Value = toml::from_str(sample).unwrap();
    assert_eq!(written, expected);

    // A setting added later belongs in the sample too, so that it is frozen from its first release.
    for (key, _) in APPLIES_WHEN {
        let found = key
            .split('.')
            .try_fold(&expected, |value, part| value.get(part));
        assert!(found.is_some(), "the sample does not set {key}");
    }
}

#[test]
fn a_theme_file_loads_and_is_written_back_the_same() {
    let sample = include_str!("formats/theme-1.json");
    let theme = ThemeFile::parse(sample).unwrap();
    assert_eq!(theme.themes[0].name, "Dusk Dark");
    assert_eq!(
        serde_json::to_value(&theme).unwrap(),
        serde_json::from_str::<serde_json::Value>(sample).unwrap()
    );
}
