// SPDX-License-Identifier: MIT OR Apache-2.0

//! The theme builder in the manual (`docs/book/src/theme-builder/`) exports theme files with its own
//! JavaScript. `apps/lilyforge/src/design-system/themes/themeBuilder.test.ts` writes one such export
//! to `tests/fixtures/theme-builder-export.json`; this parses it with the parser LilyForge installs
//! themes with, so the builder cannot produce a file the application refuses.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lilybridge::theme::{ThemeBase, ThemeFile};

#[test]
fn a_theme_builder_export_is_a_valid_theme_file() {
    let text = include_str!("fixtures/theme-builder-export.json");
    let file = ThemeFile::parse(text)
        .unwrap_or_else(|error| panic!("the builder's export was refused: {error}"));
    assert_eq!(file.id, "nord");
    assert_eq!(file.themes.len(), 2);
    assert_eq!(file.themes[0].base, ThemeBase::Dark);
    assert_eq!(
        file.themes[0].colors.element_hover.as_deref(),
        Some("#eceff40f")
    );
    assert_eq!(file.themes[1].colors.entries().count(), 1);
}
