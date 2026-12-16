// SPDX-License-Identifier: MIT OR Apache-2.0

//! Enforces, rather than merely states, that `tauri` is resolved only when `tauri-ipc` is
//! explicitly enabled — by asking `cargo metadata` directly rather than re-deriving Cargo's own
//! feature-unification logic.
//!
//! This file once also enforced the mirror-image absence: that `groblens`/ `grobtrace` were never
//! resolved dependencies at all. That test
//! (`groblens_and_grobtrace_are_never_resolved_dependencies`) did its job and was removed here, now
//! that `crate::dto::grob`/`crate::dto::geometry`/`crate::dto::trace` are real and both crates are
//! legitimate `Cargo.toml` dependencies — `cargo xtask check-layers` continues to enforce the
//! layer-policy side (that the edge is `services` -> `boundary`, never the reverse).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashSet;

/// The names of every crate `lilybridge` resolves to, with `cargo metadata` run under
/// `extra_args` (e.g. `["--all-features"]`, or `[]` for the default feature set).
fn resolved_lilybridge_dependency_names(extra_args: &[&str]) -> HashSet<String> {
    let mut command = std::process::Command::new(env!("CARGO"));
    command
        .args(["metadata", "--format-version=1"])
        .args(extra_args)
        .current_dir(env!("CARGO_MANIFEST_DIR"));

    let output = command.output().expect("cargo metadata failed to run");
    assert!(
        output.status.success(),
        "cargo metadata {extra_args:?} exited with {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );

    let metadata: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("cargo metadata did not print valid JSON");

    let packages = metadata
        .get("packages")
        .and_then(serde_json::Value::as_array)
        .expect("cargo metadata always prints a package list");
    let lilybridge_id = packages
        .iter()
        .find(|package| {
            package.get("name").and_then(serde_json::Value::as_str) == Some("lilybridge")
        })
        .and_then(|package| package.get("id"))
        .and_then(serde_json::Value::as_str)
        .expect("the workspace always contains a `lilybridge` package");

    let resolve = metadata
        .get("resolve")
        .and_then(|resolve| resolve.get("nodes"))
        .and_then(serde_json::Value::as_array)
        .expect("cargo metadata always prints a resolve graph");

    let lilybridge_node = resolve
        .iter()
        .find(|node| node.get("id").and_then(serde_json::Value::as_str) == Some(lilybridge_id))
        .expect("the resolve graph always contains lilybridge's own node");

    lilybridge_node
        .get("deps")
        .and_then(serde_json::Value::as_array)
        .expect("a resolve node always has a (possibly empty) deps array")
        .iter()
        .filter_map(|dep| dep.get("name").and_then(serde_json::Value::as_str))
        .map(str::to_owned)
        .collect()
}

#[test]
fn groblens_and_grobtrace_are_resolved_dependencies() {
    for args in [&[][..], &["--all-features"][..]] {
        let dependencies = resolved_lilybridge_dependency_names(args);
        assert!(
            dependencies.contains("groblens"),
            "lilybridge must depend on groblens (the grob inspector's grob/geometry domains); found \
             {dependencies:?} with args {args:?}"
        );
        assert!(
            dependencies.contains("grobtrace"),
            "lilybridge must depend on grobtrace (the grob inspector's trace domain); found \
             {dependencies:?} with args {args:?}"
        );
    }
}

/// `lilybridge`'s own declared manifest facts — `--no-deps` reports each workspace package's
/// `Cargo.toml` as written, independent of what any other member resolves — for the one package
/// named `name`.
fn package_manifest(name: &str) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO"))
        .args(["metadata", "--format-version=1", "--no-deps"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("cargo metadata --no-deps failed to run");
    assert!(output.status.success(), "cargo metadata --no-deps failed");

    let metadata: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("cargo metadata did not print valid JSON");
    metadata
        .get("packages")
        .and_then(serde_json::Value::as_array)
        .expect("cargo metadata always prints a package list")
        .iter()
        .find(|package| package.get("name").and_then(serde_json::Value::as_str) == Some(name))
        .cloned()
        .unwrap_or_else(|| panic!("the workspace always contains a `{name}` package"))
}

/// The manifest-level half of `tauri_is_resolved_only_when_tauri_ipc_is_explicitly_enabled`
/// (below): `tauri` is declared `optional = true` in `lilybridge`'s own `Cargo.toml`, and no
/// feature in its own `default` set turns it on.
///
/// Deliberately **not** phrased as "the workspace's resolved graph never contains `tauri` with no
/// extra arguments": since `apps/lilyforge` is a real, legitimate, non-optional consumer of `tauri`
/// in its own right, a plain `cargo metadata` over the whole workspace resolves `tauri` regardless
/// of any flag passed to this crate's own tests, by ordinary Cargo feature unification across
/// workspace members — exactly what `docs/DEPENDENCIES.md` §3.22 records. What must still hold, and
/// what this checks, is the fact that actually matters: `lilybridge`'s *own* manifest never
/// resolves `tauri` on its own account.
#[test]
fn tauri_is_declared_optional_and_outside_lilybridges_own_default_features() {
    let package = package_manifest("lilybridge");

    let default_features = package["features"]["default"]
        .as_array()
        .expect("lilybridge declares a `default` feature list");
    assert!(
        default_features.is_empty(),
        "lilybridge's own `default` feature set must stay empty; found: {default_features:?}"
    );

    let tauri_dependency = package["dependencies"]
        .as_array()
        .expect("lilybridge declares a dependency list")
        .iter()
        .find(|dependency| {
            dependency.get("name").and_then(serde_json::Value::as_str) == Some("tauri")
        })
        .expect("lilybridge declares a `tauri` dependency");
    assert_eq!(
        tauri_dependency
            .get("optional")
            .and_then(serde_json::Value::as_bool),
        Some(true),
        "lilybridge's `tauri` dependency must stay `optional = true`; found: {tauri_dependency:?}"
    );
}

/// The resolution-level half: turning `tauri-ipc` on for `lilybridge` specifically really does
/// pull `tauri` in. Unlike the "must not resolve by default" direction, this half is robust to
/// workspace feature unification: asking for the feature and finding the crate is true regardless
/// of who else in the workspace also asked for it.
#[test]
fn enabling_tauri_ipc_resolves_tauri() {
    let with_feature = resolved_lilybridge_dependency_names(&["--features", "tauri-ipc"]);
    assert!(
        with_feature.contains("tauri"),
        "enabling tauri-ipc must resolve tauri; found: {with_feature:?}"
    );
}
