// SPDX-License-Identifier: MIT OR Apache-2.0

//! The build pipeline's own overhead, isolated from LilyPond: [`BuildCacheKey::compute`],
//! [`TexteditUri::parse`] plus its `Span` conversion, and the scheduler's admission overhead with a
//! no-op [`Runner`] — the same "measure the code, not the machine" discipline
//! `crates/lilybuild/benches/parse.rs` already follows. See `crates/lilybuild/README.md` for the
//! measured figures and the machine they were taken on.

// `docs/CONVENTIONS.md` §10.2(1): a file under `benches/` is its own crate containing nothing
// shipped, so the test carve-out is written as a crate-level attribute here.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion};
use lilybuild::cache::{ArtifactStore, BuildCacheKey};
use lilybuild::cmdline::CommandLine;
use lilybuild::error::Result;
use lilybuild::outcome::{BuildOutcome, BuildStatus, Invocation, RawLog};
use lilybuild::pointclick::TexteditUri;
use lilybuild::process::LogSink;
use lilybuild::progress::ProgressSink;
use lilybuild::request::{BuildProfile, BuildRequest};
use lilybuild::scheduler::{BuildSinks, Priority, Runner, Scheduler, SchedulerOptions};
use lilycore::cancel::CancellationToken;
use lilycore::vfs::VfsPath;
use lilyproject::include::CompilationUnit;
use lilyproject::model::ProjectFileId;
use lilytool::{DiscoverySource, LilyPondVersion, Toolchain};

fn toolchain() -> Toolchain {
    Toolchain::from_parts(
        VfsPath::new(std::env::current_exe().unwrap().to_str().unwrap()).unwrap(),
        LilyPondVersion::new(2, 26, 0),
        VfsPath::new("/opt/lily/share/lilypond").unwrap(),
        lilytool::Capabilities::from_option_help(
            "Options supported by `ly:set-option':\n  \
             point-and-click (#t)  x\n  crop (#f)  x\n  preview (#f)  x\n  \
             print-pages (#t)  x\n  backend ('ps)  Possible values are 'ps, 'cairo, and 'svg.\n",
        )
        .unwrap(),
        DiscoverySource::Path,
    )
}

/// A `BuildRequest` naming `file_count` files, each a real temporary file so
/// `BuildCacheKey::compute`'s content hashing has real bytes to read.
fn request_with_files(dir: &std::path::Path, file_count: usize) -> BuildRequest {
    let mut paths = BTreeMap::new();
    let mut files = Vec::with_capacity(file_count);
    for i in 0..file_count {
        let id = ProjectFileId::from_raw(u32::try_from(i).unwrap());
        let path = dir.join(format!("file{i}.ly"));
        std::fs::write(&path, format!("{{ c4 d e f }} % file {i}\n")).unwrap();
        paths.insert(
            id,
            VfsPath::new(camino::Utf8Path::from_path(&path).unwrap()).unwrap(),
        );
        files.push(id);
    }
    let output_dir = VfsPath::new(camino::Utf8Path::from_path(dir).unwrap()).unwrap();

    BuildRequest {
        unit: CompilationUnit {
            entry: files[0],
            files,
            system_includes: Vec::new(),
            unresolved: Vec::new(),
        },
        paths,
        profile: BuildProfile::check(),
        toolchain: toolchain(),
        working_dir: output_dir.clone(),
        output_dir,
        include_paths: Vec::new(),
        timeout: None,
        approval: lilybuild::trust::Approval::for_level(lilybuild::trust::TrustLevel::Trusted),
    }
}

fn bench_cache_key(c: &mut Criterion) {
    let dir = tempfile::tempdir().unwrap();
    let mut group = c.benchmark_group("BuildCacheKey::compute");
    for &count in &[1usize, 5, 20] {
        let req = request_with_files(dir.path(), count);
        let caps = req.toolchain.capabilities().clone();
        let cmdline = CommandLine::build(&req, &caps).unwrap();
        group.bench_with_input(BenchmarkId::from_parameter(count), &count, |b, _| {
            b.iter(|| BuildCacheKey::compute(&req, &cmdline).unwrap());
        });
    }
    group.finish();
}

fn bench_textedit_parse(c: &mut Criterion) {
    let (mut vfs, fs) = lilycore::vfs::Vfs::in_memory();
    let path = VfsPath::new("/scores/score.ly").unwrap();
    fs.insert_str(path.clone(), "{ c4^\\markup \"ééé\" d }\n");
    let raw = "textedit:///scores/score.ly:1:19:20";

    c.bench_function("TexteditUri::parse + to_span", |b| {
        b.iter(|| {
            let uri = TexteditUri::parse(raw).unwrap();
            uri.to_span(&mut vfs).unwrap()
        });
    });
}

#[derive(Debug, Default)]
struct NoOpRunner;

impl Runner for NoOpRunner {
    fn run<'a>(
        &'a self,
        req: &'a BuildRequest,
        _token: &'a CancellationToken,
        _progress: Arc<dyn ProgressSink>,
        _log: Arc<dyn LogSink>,
    ) -> Pin<Box<dyn Future<Output = Result<BuildOutcome>> + Send + 'a>> {
        Box::pin(async move {
            Ok(BuildOutcome {
                status: BuildStatus::Succeeded,
                exit_code: Some(0),
                diagnostics: Vec::new(),
                files: BTreeMap::new(),
                artifacts: Vec::new(),
                meta: lilybuild::parse::BuildMeta {
                    failed_files: Vec::new(),
                    locale_understood: true,
                    lilypond_version: req.toolchain.version(),
                },
                phases: Vec::new(),
                invocation: Invocation {
                    binary: req.toolchain.binary().clone(),
                    binary_version: req.toolchain.version(),
                    argv: Vec::new(),
                    cwd: req.working_dir.clone(),
                    env: Vec::new(),
                    locale: "C".to_owned(),
                    locale_confirmed: true,
                },
                log: RawLog::default(),
            })
        })
    }
}

fn bench_scheduler_admission(c: &mut Criterion) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let cache_dir = tempfile::tempdir().unwrap();

    c.bench_function(
        "Scheduler admission overhead (no-op runner, no contention)",
        |b| {
            b.to_async(&runtime).iter_batched(
                || {
                    let store = ArtifactStore::new(
                        VfsPath::new(camino::Utf8Path::from_path(cache_dir.path()).unwrap())
                            .unwrap(),
                    );
                    let scheduler = Scheduler::new(
                        Arc::new(NoOpRunner),
                        store,
                        SchedulerOptions {
                            debounce: std::time::Duration::from_millis(0),
                            max_concurrency: 4,
                        },
                    );
                    let mut req = request_with_files(dir.path(), 1);
                    // A unique working dir per iteration, so each is a distinct target and a distinct
                    // cache key — this measures admission, not repeated cache hits.
                    req.working_dir = VfsPath::new(format!(
                        "{}-{}",
                        req.working_dir.as_str(),
                        fastrand_like_counter()
                    ))
                    .unwrap();
                    (scheduler, req)
                },
                |(scheduler, req)| async move {
                    scheduler
                        .request(req, Priority::UserInitiated, BuildSinks::default())
                        .await
                        .unwrap()
                },
                criterion::BatchSize::SmallInput,
            );
        },
    );
}

/// A cheap, dependency-free per-call counter — this crate has no random-number dependency and
/// does not need one for a value that only has to be unique within one benchmark run.
fn fastrand_like_counter() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    COUNTER.fetch_add(1, Ordering::Relaxed)
}

criterion_group!(
    benches,
    bench_cache_key,
    bench_textedit_parse,
    bench_scheduler_admission
);
criterion_main!(benches);
