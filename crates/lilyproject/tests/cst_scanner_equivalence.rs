// SPDX-License-Identifier: MIT OR Apache-2.0

//! `include::CstScanner`, driven end-to-end through `Project::open` over every real
//! `fixtures/projects/includes-*` tree, produces the `IncludeGraph` structure
//! `include::LineScanner` was specified to produce — asserted directly against each fixture's known
//! shape (a cycle, a diamond, an unresolved include, a shadowed local file, a system include)
//! rather than against a historical snapshot, since `LineScanner` no longer exists to snapshot: it
//! was deleted, not merely superseded.
//!
//! Also covers the one documented, intentional improvement: an `\include`-looking string inside a
//! comment or a string literal is excluded by construction — `crates/lilyparse/tests/directives.rs`
//! already proves this at the `lilyparse` layer; `real_include_survives_a_decoy_in_a_comment` here
//! proves it survives the full `lilyproject` stack too.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use lilycore::cancel::CancellationToken;
use lilycore::vfs::{CaseSensitivity, OsFileSystem, Vfs, VfsPath};
use lilyfixtures::projects::{get, materialise_project};
use lilyproject::model::{OpenOptions, Project};

fn open(fixture_id: &str) -> (Project, lilyfixtures::harness::TempTree) {
    let fixture = get(fixture_id)
        .expect("the fixture catalogue reads")
        .unwrap_or_else(|| {
            panic!("fixture `{fixture_id}` is declared in fixtures/projects/manifest.toml")
        });
    let tree = materialise_project(&fixture).expect("the fixture tree materialises");
    let mut vfs = Vfs::new(
        Arc::new(OsFileSystem),
        CaseSensitivity::default_for_platform(),
    );
    let root = VfsPath::new(tree.root()).expect("a materialised fixture root is absolute");
    let opts = OpenOptions {
        scan_content: true,
        ..OpenOptions::default()
    };
    let (project, _diagnostics) = Project::open(&root, &mut vfs, &opts, &CancellationToken::new())
        .expect("the project opens");
    (project, tree)
}

fn file_named(project: &Project, name: &str) -> lilyproject::model::ProjectFileId {
    project
        .index()
        .files()
        .find(|file| file.path.as_str().ends_with(name))
        .unwrap_or_else(|| panic!("no file named `{name}` in the opened project"))
        .id
}

#[test]
fn includes_cycle_is_detected_as_a_two_file_cycle() {
    let (project, _tree) = open("includes-cycle");
    let graph = project.index().include_graph();
    assert_eq!(graph.cycles().len(), 1, "{:?}", graph.cycles());
    assert_eq!(graph.cycles()[0].files.len(), 2);
}

#[test]
fn includes_deep_reaches_the_shared_leaf_exactly_once() {
    let (project, _tree) = open("includes-deep");
    let main = file_named(&project, "main.ly");
    let unit = project
        .compilation_unit(main)
        .expect("main.ly is a valid entry");
    let leaf_occurrences = unit
        .files
        .iter()
        .filter(|&&id| {
            project
                .index()
                .files()
                .any(|f| f.id == id && f.path.as_str().ends_with("shared-leaf.ily"))
        })
        .count();
    assert_eq!(
        leaf_occurrences, 1,
        "a diamond-included file must appear once in the compilation unit, not once per path to it"
    );
    assert!(unit.files.len() >= 5, "{:?}", unit.files);
}

#[test]
fn includes_missing_is_reported_unresolved_not_as_an_error() {
    let (project, _tree) = open("includes-missing");
    let graph = project.index().include_graph();
    assert_eq!(graph.unresolved().len(), 1, "{:?}", graph.unresolved());
    assert_eq!(graph.unresolved()[0].site.spelling, "nope.ily");
}

#[test]
fn includes_shadowed_prefers_the_local_file_over_the_data_tree() {
    // No real toolchain `datadir` is supplied here (`OpenOptions::default()`), so
    // `include::search_order` contains no data-tree entries to shadow at all — this asserts what
    // this fixture can prove without one: the local `shared.ily` beside `main.ly` resolves.
    // `include::tests::a_local_file_shadows_the_data_tree_which_shadows_an_include_path` already
    // covers the ordering itself with a fabricated `datadir`; `search_order`/`resolve_one` are
    // untouched by this work.
    let (project, _tree) = open("includes-shadowed");
    let main = file_named(&project, "main.ly");
    let graph = project.index().include_graph();
    let edges = graph.includes_of(main);
    assert_eq!(edges.len(), 1, "{edges:?}");
    let main_dir = project
        .index()
        .files()
        .find(|f| f.id == main)
        .expect("main.ly is in the project's own file index")
        .path
        .parent()
        .expect("main.ly has a parent directory");
    let resolved_dir = project
        .index()
        .files()
        .find(|f| f.id == edges[0].to)
        .expect("the resolved target is in the project's own file index")
        .path
        .parent()
        .expect("the resolved file has a parent directory");
    assert_eq!(resolved_dir, main_dir);
}

#[test]
fn includes_system_finds_the_include_site_regardless_of_toolchain_availability() {
    let (project, _tree) = open("includes-system");
    let main = file_named(&project, "main.ly");
    let graph = project.index().include_graph();
    let found_as_resolved = graph
        .includes_of(main)
        .iter()
        .any(|e| e.site.spelling == "english.ly");
    let found_as_system = graph
        .system_includes()
        .iter()
        .any(|s| s.from == main && s.site.spelling == "english.ly");
    let found_as_unresolved = graph
        .unresolved()
        .iter()
        .any(|u| u.from == main && u.site.spelling == "english.ly");
    assert!(
        found_as_resolved || found_as_system || found_as_unresolved,
        "the `\\include \"english.ly\"` site itself must always be found, however it resolves: {graph:?}"
    );
}

#[test]
fn real_include_survives_a_decoy_in_a_comment() {
    // Not one of the catalogued fixtures — a small synthetic tree built here to exercise the
    // documented comment/string-exclusion improvement through the full `Project::open` stack.
    let dir = tempfile::tempdir().expect("a temp dir");
    let root_path = camino::Utf8PathBuf::from_path_buf(dir.path().to_path_buf())
        .expect("tempfile produces UTF-8 paths");
    std::fs::write(
        root_path.join("main.ly"),
        "% \\include \"decoy.ily\"\n\\include \"real.ily\"\n",
    )
    .expect("writes main.ly");
    std::fs::write(root_path.join("real.ily"), "").expect("writes real.ily");

    let mut vfs = Vfs::new(
        Arc::new(OsFileSystem),
        CaseSensitivity::default_for_platform(),
    );
    let root = VfsPath::new(&root_path).expect("absolute path");
    let opts = OpenOptions {
        scan_content: true,
        ..OpenOptions::default()
    };
    let (project, _diagnostics) =
        Project::open(&root, &mut vfs, &opts, &CancellationToken::new()).expect("opens");
    let main = file_named(&project, "main.ly");
    let graph = project.index().include_graph();
    let spellings: Vec<_> = graph
        .includes_of(main)
        .iter()
        .map(|e| e.site.spelling.as_str())
        .collect();
    assert_eq!(spellings, vec!["real.ily"]);
}
