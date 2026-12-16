// SPDX-License-Identifier: MIT OR Apache-2.0

//! Real-LilyPond-gated: [`grobtrace::scheme::eval`] against a dedicated real LilyPond process.
//! `docs/CONVENTIONS.md` §6 via `lilyfixtures::require_lilypond`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::time::Duration;

use grobtrace::analysis::AnalysisCompleteness;
use grobtrace::scheme::{eval, EvalContext, SchemeRequest, SchemeValue};
use lilybuild::request::{BuildProfile, BuildRequest};
use lilybuild::trust::{ResourceLimits, TrustDecision};
use lilybuild::Builder;
use lilycore::cancel::CancellationToken;
use lilycore::vfs::VfsPath;
use lilyproject::include::CompilationUnit;
use lilyproject::model::ProjectFileId;
use lilytool::Toolchain;

fn base_request(toolchain: &Toolchain, dir: &std::path::Path) -> BuildRequest {
    let entry_path = dir.join("_lilyforge_eval.ly");
    std::fs::write(&entry_path, "").expect("can create the scratch entry file");
    let entry_path =
        VfsPath::new(camino::Utf8Path::from_path(&entry_path).expect("a UTF-8 temporary path"))
            .expect("an absolute path");
    let root = VfsPath::new(camino::Utf8Path::from_path(dir).expect("a UTF-8 temporary path"))
        .expect("an absolute path");

    let entry = ProjectFileId::from_raw(0);
    let mut paths = BTreeMap::new();
    paths.insert(entry, entry_path);
    BuildRequest {
        unit: CompilationUnit {
            entry,
            files: vec![entry],
            system_includes: Vec::new(),
            unresolved: Vec::new(),
        },
        paths,
        profile: BuildProfile::check(),
        toolchain: toolchain.clone(),
        working_dir: root.clone(),
        output_dir: root,
        include_paths: Vec::new(),
        timeout: None,
        approval: lilybuild::trust::Approval::for_level(lilybuild::trust::TrustLevel::Trusted),
    }
}

#[tokio::test]
async fn a_primitive_arithmetic_expression_evaluates_to_a_real_integer() {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };
    let dir = tempfile::tempdir().expect("a temporary directory");
    let base = base_request(&toolchain, dir.path());

    let request = SchemeRequest::new("(+ 1 2)", TrustDecision::Proceed);
    let builder = Builder::new();
    let token = CancellationToken::new();
    let result = eval(&request, base, &builder, &token)
        .await
        .expect("evaluation runs");

    assert_eq!(result.completeness, AnalysisCompleteness::Complete);
    assert_eq!(result.value, Some(SchemeValue::Integer(3)));
}

#[tokio::test]
async fn a_list_of_strings_round_trips_through_the_bounded_printer() {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };
    let dir = tempfile::tempdir().expect("a temporary directory");
    let base = base_request(&toolchain, dir.path());

    let request = SchemeRequest::new(r#"(list "a" "b" "c")"#, TrustDecision::Proceed);
    let builder = Builder::new();
    let token = CancellationToken::new();
    let result = eval(&request, base, &builder, &token)
        .await
        .expect("evaluation runs");

    assert_eq!(
        result.value,
        Some(SchemeValue::List(vec![
            SchemeValue::String("a".to_owned()),
            SchemeValue::String("b".to_owned()),
            SchemeValue::String("c".to_owned()),
        ]))
    );
}

#[tokio::test]
async fn ly_version_reports_the_real_installed_toolchain() {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };
    let dir = tempfile::tempdir().expect("a temporary directory");
    let base = base_request(&toolchain, dir.path());

    let request = SchemeRequest::new("(ly:version)", TrustDecision::Proceed);
    let builder = Builder::new();
    let token = CancellationToken::new();
    let result = eval(&request, base, &builder, &token)
        .await
        .expect("evaluation runs");

    let Some(SchemeValue::List(parts)) = result.value else {
        panic!("expected a list, got {:?}", result.value);
    };
    let Some(SchemeValue::Integer(major)) = parts.first() else {
        panic!("expected the major version first");
    };
    assert_eq!(*major, 2, "every supported LilyPond line is 2.x");
}

#[tokio::test]
async fn an_infinite_loop_is_killed_at_the_declared_timeout() {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };
    let dir = tempfile::tempdir().expect("a temporary directory");
    let base = base_request(&toolchain, dir.path());

    let request = SchemeRequest::new("(let loop () (loop))", TrustDecision::Proceed).with_limits(
        ResourceLimits {
            timeout: Duration::from_secs(2),
            memory_ceiling: None,
        },
    );
    let builder = Builder::new();
    let token = CancellationToken::new();

    let started = std::time::Instant::now();
    let result = eval(&request, base, &builder, &token)
        .await
        .expect("evaluation runs (a timeout is a result, not an error)");
    let elapsed = started.elapsed();

    assert_eq!(result.value, None);
    assert_eq!(
        result.completeness,
        AnalysisCompleteness::Unavailable("timeout".to_owned())
    );
    assert!(
        elapsed < Duration::from_secs(15),
        "the process tree must actually be gone before eval() returns, elapsed={elapsed:?}"
    );
}

#[tokio::test]
async fn an_untrusted_request_is_refused_before_any_process_is_spawned() {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };
    let dir = tempfile::tempdir().expect("a temporary directory");
    let base = base_request(&toolchain, dir.path());

    let request = SchemeRequest::new("(+ 1 2)", TrustDecision::Refused);
    let builder = Builder::new();
    let token = CancellationToken::new();
    let outcome = eval(&request, base, &builder, &token).await;

    assert!(matches!(
        outcome,
        Err(grobtrace::scheme::SchemeError::TrustRefused)
    ));
}

#[tokio::test]
async fn a_bare_context_still_evaluates_with_no_score_included() {
    let Some(toolchain) = lilyfixtures::require_lilypond() else {
        return;
    };
    let dir = tempfile::tempdir().expect("a temporary directory");
    let base = base_request(&toolchain, dir.path());

    let request =
        SchemeRequest::new("(* 6 7)", TrustDecision::Proceed).with_context(EvalContext::bare());
    let builder = Builder::new();
    let token = CancellationToken::new();
    let result = eval(&request, base, &builder, &token)
        .await
        .expect("evaluation runs");

    assert_eq!(result.value, Some(SchemeValue::Integer(42)));
}
