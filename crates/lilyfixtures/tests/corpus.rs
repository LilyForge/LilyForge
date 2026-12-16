// SPDX-License-Identifier: MIT OR Apache-2.0

//! The corpus's own tests.
//!
//! Most of these run everywhere and need no LilyPond: the manifest parses, every declared file
//! exists, every category meets its stated floor, the filters select what they say they select, and
//! materialisation is correct and safe under concurrency.
//!
//! The last one is gated. It compiles the whole corpus with a real LilyPond and checks every
//! declared expectation — the same work `lilyforge fixtures verify` does — and it announces itself
//! loudly when it cannot run, because a silently skipped test is a lie about coverage.

// `docs/CONVENTIONS.md` §10.2, carve-out 1: a file under `tests/` is compiled as a crate of its own
// containing nothing but test code, so the allowance is a crate-level inner attribute here.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeSet;

use lilyfixtures::generate::LONG_FILE_MINIMUM_LINES;
use lilyfixtures::{
    fixture_snapshot_name, materialise, memory_vfs, require_lilypond, verify, Category, Corpus,
    ExpectationKind, FixtureFilter, MANIFEST_VERSION, MEMORY_ROOT,
};
use lilytool::LilyPondVersion;

fn corpus() -> Corpus {
    Corpus::load().expect("the corpus loads from a checkout")
}

#[test]
fn the_manifest_parses_and_declares_the_schema_this_build_understands() {
    let corpus = corpus();
    assert_eq!(corpus.manifest_version(), MANIFEST_VERSION);
    assert!(!corpus.is_empty());
    for fixture in corpus.all() {
        assert_eq!(fixture.metadata().manifest_version, MANIFEST_VERSION);
    }
}

/// The load-bearing consistency check: every declared fixture, and every include it declares, is
/// really there. Reports all of them at once rather than the first.
#[test]
fn every_declared_file_exists() {
    let corpus = corpus();
    let missing = corpus.missing_files();
    assert!(
        missing.is_empty(),
        "{} declared file(s) are missing: {missing:#?}",
        missing.len()
    );
}

/// The other half: nothing on disk is undeclared. A `.ly` with no manifest entry is a fixture
/// nobody can select, which is the same as not having written it.
#[test]
fn every_file_on_disk_is_declared() {
    let corpus = corpus();
    let declared: BTreeSet<String> = corpus
        .all()
        .iter()
        .map(|fixture| fixture.metadata().path.to_string())
        .collect();

    let mut undeclared = Vec::new();
    for category in Category::ALL {
        let directory = corpus.root().join(category.name());
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            // `Path::extension` rather than `ends_with(".ly")`, which clippy flags as a
            // case-sensitive extension comparison — a fair complaint on a case-insensitive
            // filesystem, where `BARE-NOTE.LY` is the same file.
            if std::path::Path::new(&name).extension() != Some(std::ffi::OsStr::new("ly")) {
                continue;
            }
            let relative = format!("{}/{name}", category.name());
            if !declared.contains(&relative) {
                undeclared.push(relative);
            }
        }
    }

    assert!(
        undeclared.is_empty(),
        "{} file(s) on disk have no manifest entry: {undeclared:#?}",
        undeclared.len()
    );
}

#[test]
fn the_corpus_meets_every_stated_minimum() {
    let counts = corpus().counts();
    let mut short = Vec::new();
    for category in Category::ALL {
        let held = counts.get(&category).copied().unwrap_or_default();
        if held < category.minimum() {
            short.push(format!(
                "{category}: {held} fixtures, minimum {}",
                category.minimum()
            ));
        }
    }
    assert!(short.is_empty(), "categories below their floor: {short:#?}");
}

#[test]
fn every_fixture_is_documented_and_uniquely_identified() {
    let corpus = corpus();
    let mut seen = BTreeSet::new();

    for fixture in corpus.all() {
        let meta = fixture.metadata();
        assert!(seen.insert(meta.id.clone()), "duplicate id `{}`", meta.id);
        assert!(
            meta.id.starts_with(&format!("{}/", meta.category)),
            "`{}` is not in its category's namespace",
            meta.id
        );
        // A description that restates the file name is not documentation
        // (`docs/CONVENTIONS.md` §5), which is not mechanically checkable — but an absent or
        // one-word one is.
        assert!(
            meta.description.split_whitespace().count() >= 6,
            "`{}` has no real description: {:?}",
            meta.id,
            meta.description
        );
        assert!(!meta.tags.is_empty(), "`{}` carries no tags", meta.id);
    }
}

/// The corpus's licensing rule, mechanised: external material must record its licence.
#[test]
fn nothing_external_is_carried_without_a_licence() {
    for fixture in corpus().all() {
        let source = &fixture.metadata().source;
        if !source.is_original() {
            assert!(
                source.licence.is_some(),
                "`{}` came from `{}` and records no licence",
                fixture.id(),
                source.origin
            );
        }
    }
}

#[test]
fn every_expectation_variant_is_represented() {
    let corpus = corpus();
    for kind in [
        ExpectationKind::Compiles,
        ExpectationKind::CompilesWithWarnings,
        ExpectationKind::FailsToCompile,
    ] {
        let selected = corpus.select(&FixtureFilter::new().with_expectation(kind));
        assert!(
            !selected.is_empty(),
            "no fixture claims `{kind}`, so nothing exercises that outcome"
        );
    }
}

#[test]
fn filters_select_the_expected_subsets() {
    let corpus = corpus();

    // An unconstrained filter is the whole corpus.
    assert_eq!(corpus.select(&FixtureFilter::new()).len(), corpus.len());

    // One category.
    let errors = corpus.select(&FixtureFilter::new().with_category(Category::Errors));
    assert!(errors.len() >= Category::Errors.minimum());
    assert!(errors
        .iter()
        .all(|fixture| fixture.metadata().category == Category::Errors));

    // Two categories is a union, not an intersection.
    let two = corpus.select(
        &FixtureFilter::new()
            .with_category(Category::Errors)
            .with_category(Category::Unicode),
    );
    let unicode = corpus.select(&FixtureFilter::new().with_category(Category::Unicode));
    assert_eq!(two.len(), errors.len() + unicode.len());

    // A tag crosses categories.
    let tagged = corpus.select(&FixtureFilter::new().with_tag("unicode"));
    assert!(tagged
        .iter()
        .any(|f| f.metadata().category == Category::Unicode));
    assert!(tagged
        .iter()
        .any(|f| f.metadata().category == Category::Markup));

    // A category and a tag together is a conjunction.
    let both = corpus.select(
        &FixtureFilter::new()
            .with_category(Category::Unicode)
            .with_tag("unicode"),
    );
    assert!(both.len() < tagged.len());

    // An identifier selects exactly one.
    let single = corpus.select(&FixtureFilter::new().with_id("minimal/bare-note"));
    assert_eq!(single.len(), 1);
    assert_eq!(single[0].id(), "minimal/bare-note");

    // A filter matching nothing yields nothing rather than everything.
    assert!(corpus
        .select(&FixtureFilter::new().with_tag("no-fixture-carries-this"))
        .is_empty());
}

#[test]
fn version_applicability_filters() {
    let corpus = corpus();
    let ancient = corpus.select(&FixtureFilter::new().applicable_to(LilyPondVersion::new(2, 0, 0)));
    let current =
        corpus.select(&FixtureFilter::new().applicable_to(LilyPondVersion::new(2, 26, 0)));
    // Nothing in the corpus is bounded today, so both select everything — asserted so that adding
    // a bounded fixture without updating this test is visible.
    assert_eq!(current.len(), corpus.len());
    assert_eq!(ancient.len(), corpus.len());
}

#[test]
fn every_fixture_is_readable_and_declares_a_version() {
    for fixture in corpus().all() {
        let text = fixture
            .text()
            .unwrap_or_else(|error| panic!("`{}`: {error}", fixture.id()));
        assert!(
            text.contains("\\version"),
            "`{}` has no \\version statement",
            fixture.id()
        );
        // Bytes and text agree except for what UTF-8 decoding does, which is nothing.
        assert_eq!(fixture.bytes().unwrap().len(), text.len());
    }
}

#[test]
fn the_generated_fixtures_are_produced_and_are_large() {
    let corpus = corpus();
    let large = corpus.select(&FixtureFilter::new().with_category(Category::Large));
    assert_eq!(large.len(), Category::Large.minimum());

    for fixture in large {
        assert!(fixture.metadata().generated, "`{}`", fixture.id());
        assert!(
            fixture.path().is_file(),
            "`{}` was not generated at {}",
            fixture.id(),
            fixture.path()
        );
    }

    let long = corpus.get("large/long-file").expect("the long file");
    assert!(long.text().unwrap().lines().count() > LONG_FILE_MINIMUM_LINES);
}

#[test]
fn materialisation_copies_a_fixture_and_the_files_it_includes() {
    let corpus = corpus();
    let nested = corpus.get("includes/nested-include").expect("the fixture");
    let tree = materialise(&[nested]).unwrap();

    let source = tree
        .path_of("includes/nested-include")
        .expect("in the tree");
    assert!(source.is_file());
    // Both levels of include arrived, at the relative positions the `\include` statements expect.
    assert!(tree.root().join("includes/parts/extra.ily").is_file());
    assert!(tree.root().join("includes/parts/common.ily").is_file());
    // And nothing else did.
    assert!(!tree.root().join("minimal/bare-note.ly").exists());
}

#[test]
fn materialisation_preserves_bytes_exactly() {
    let corpus = corpus();
    // The `encoding` fixtures are the ones where a byte-for-byte copy is the whole point: a
    // read-and-write would normalise the line endings and destroy what they exist to test.
    let encoding = corpus.select(&FixtureFilter::new().with_category(Category::Encoding));
    let tree = materialise(&encoding).unwrap();

    for fixture in encoding {
        let copied = std::fs::read(tree.path_of(fixture.id()).expect("in the tree")).unwrap();
        assert_eq!(copied, fixture.bytes().unwrap(), "`{}`", fixture.id());
    }
}

#[test]
fn two_concurrent_materialisations_do_not_collide() {
    let corpus = corpus();
    let selected: Vec<_> = corpus.select(&FixtureFilter::new().with_category(Category::Minimal));

    let roots: Vec<String> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    let tree = materialise(&selected).unwrap();
                    // Every worker sees its own copy of every file, complete.
                    for fixture in &selected {
                        let path = tree.path_of(fixture.id()).expect("in the tree");
                        assert_eq!(std::fs::read(path).unwrap(), fixture.bytes().unwrap());
                    }
                    tree.root().to_string()
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("the worker finished"))
            .collect()
    });

    let distinct: BTreeSet<&String> = roots.iter().collect();
    assert_eq!(distinct.len(), roots.len(), "two trees shared a directory");

    // And every one of them is gone, because each `TempTree` was dropped inside its worker.
    for root in &roots {
        assert!(
            !std::path::Path::new(root).exists(),
            "{root} outlived its tree"
        );
    }
}

#[test]
fn a_memory_vfs_holds_the_selection_and_touches_no_disk() {
    let corpus = corpus();
    let selected = corpus.select(&FixtureFilter::new().with_category(Category::Minimal));
    let mut vfs = memory_vfs(&selected).unwrap();

    for fixture in &selected {
        let path =
            lilycore::vfs::VfsPath::new(format!("{MEMORY_ROOT}/{}", fixture.metadata().path))
                .unwrap();
        let id = vfs.file_id(&path);
        assert_eq!(
            vfs.contents(id).unwrap().to_string(),
            fixture.text().unwrap()
        );
    }
}

#[test]
fn snapshot_names_carry_the_crate_that_produced_them() {
    let corpus = corpus();
    let fixture = corpus.get("minimal/bare-note").expect("the fixture");
    assert_eq!(
        fixture_snapshot_name("lilyparse", fixture),
        "lilyparse__minimal_bare_note"
    );
    assert_ne!(
        fixture_snapshot_name("lilyparse", fixture),
        fixture_snapshot_name("lilybuild", fixture)
    );
}

/// **Every fixture's stated expectation holds against the real LilyPond.**
///
/// Compiles every fixture with a real LilyPond and checks that what it does is what the manifest
/// says it does. Gated, and the gate prints when it declines to run.
///
/// `includes/cycle-a` is deliberately excluded from this automatic sweep. Its `\include` chain
/// resolves to a file including itself, and real GNU LilyPond 2.26.0 does not detect that and
/// stop the way `lilyforge`'s own `IncludeGraph` cycle detection does — measured empirically, it
/// recurses with no protection of its own, growing resident memory at roughly 1 GiB/s with no
/// sign of ever terminating (see that fixture's own corrected manifest description and
/// `crates/lilyfixtures/src/verify.rs`'s module documentation). `run::DEFAULT_TIMEOUT` bounds
/// every compile this sweep runs, but no timeout wide enough for `large/multi-movement`'s
/// legitimate ~15 s is anywhere near tight enough to keep that one fixture's memory use sane at
/// this growth rate, so it is left out of the sweep rather than trusted to hit the timeout safely
/// every time this test runs unattended. `lilyforge fixtures verify --id includes/cycle-a` still
/// exercises it directly, for a human who wants to watch it happen, with the timeout as a
/// last-resort bound rather than a tight one.
#[test]
fn every_declared_expectation_holds_against_a_real_lilypond() {
    let Some(toolchain) = require_lilypond() else {
        return;
    };

    let corpus = corpus();
    let applicable: Vec<&lilyfixtures::Fixture> = corpus
        .select(&FixtureFilter::new().applicable_to(toolchain.version()))
        .into_iter()
        .filter(|fixture| fixture.id() != "includes/cycle-a")
        .collect();
    assert!(!applicable.is_empty());

    let report = verify(&toolchain, &applicable).expect("LilyPond runs");
    let disagreements = report.disagreements();

    assert!(
        disagreements.is_empty(),
        "{} of {} fixtures did not do what the manifest claims, on LilyPond {}:\n{}",
        disagreements.len(),
        report.verifications.len(),
        toolchain.version(),
        disagreements
            .iter()
            .map(|d| format!(
                "  {}: declared {}, observed {}{}",
                d.id,
                d.declared,
                d.observed,
                d.detail
                    .as_deref()
                    .map(|detail| format!(" — {detail}"))
                    .unwrap_or_default()
            ))
            .collect::<Vec<_>>()
            .join("\n")
    );

    assert_eq!(report.agreements(), applicable.len());
}
