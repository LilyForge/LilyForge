// SPDX-License-Identifier: MIT OR Apache-2.0

//! Benchmarks for the two pure-CPU operations in `lilytool`: parsing a `-dhelp` listing, and
//! reading and writing a capability-cache entry.
//!
//! # What is deliberately not benchmarked
//!
//! **Process spawning.** Identification's cost is dominated by the operating system loading a
//! twenty-megabyte binary and Guile initialising itself, neither of which this crate can change and
//! both of which vary by an order of magnitude with the state of the page cache. A benchmark of it
//! would produce noise with a number attached, and `docs/CONVENTIONS.md` §8 forbids claiming a
//! performance property that has not been measured — which includes measuring the wrong thing and
//! reporting the result as if it meant something.
//!
//! The spawn cost is measured instead, once, as a wall-clock figure in `crates/lilytool/README.md`,
//! beside the machine it was measured on. That is the honest form for a number the code does not
//! control.

// `docs/CONVENTIONS.md` §10.2, carve-out 1: a file under `benches/` is compiled as a crate of its
// own containing nothing but benchmark code, so the allowance is a crate-level inner attribute.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use lilycore::vfs::{MemoryFileSystem, VfsPath};
use lilytool::{
    BinaryFingerprint, Capabilities, CapabilityCache, IdentificationChannel, LilyPondVersion,
    ProbedFacts,
};

const DHELP_224: &str = include_str!("../tests/data/dhelp-2.24.4.txt");
const DHELP_226: &str = include_str!("../tests/data/dhelp-2.26.0.txt");
const HELP_226: &str = include_str!("../tests/data/help-2.26.0.txt");

fn parsing(c: &mut Criterion) {
    let mut group = c.benchmark_group("dhelp");

    group.bench_function("parse 2.24.4", |b| {
        b.iter(|| Capabilities::from_option_help(black_box(DHELP_224)).unwrap());
    });
    group.bench_function("parse 2.26.0", |b| {
        b.iter(|| Capabilities::from_option_help(black_box(DHELP_226)).unwrap());
    });
    // With the `--help` scan too, which is what identification actually does.
    group.bench_function("parse 2.26.0 with formats", |b| {
        b.iter(|| {
            Capabilities::from_probe_output(black_box(DHELP_226), Some(black_box(HELP_226)))
                .unwrap()
        });
    });

    group.finish();
}

fn caching(c: &mut Criterion) {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let root = VfsPath::new(directory.path().to_str().expect("a UTF-8 temporary path"))
        .expect("an absolute path");
    let cache = CapabilityCache::new(root.join("toolchain").expect("a valid join"));

    let filesystem = MemoryFileSystem::new();
    let binary = VfsPath::new("/usr/bin/lilypond").expect("an absolute path");
    filesystem.insert_str(binary.clone(), "a stand-in for a real binary");
    let fingerprint = BinaryFingerprint::of(&filesystem, &binary).expect("the file exists");

    let facts = ProbedFacts {
        version: LilyPondVersion::new(2, 26, 0),
        guile_version: Some("3.0.11".to_owned()),
        datadir: "/opt/homebrew/share/lilypond/2.26.0".to_owned(),
        identified_via: IdentificationChannel::Scheme,
        capabilities: Capabilities::from_probe_output(DHELP_226, Some(HELP_226))
            .expect("the listing is well formed")
            .probed_from(fingerprint.clone()),
    };

    let mut group = c.benchmark_group("cache");

    group.bench_function("store", |b| {
        b.iter(|| cache.put(black_box(&facts)).unwrap());
    });

    cache.put(&facts).expect("the entry is written");
    group.bench_function("load", |b| {
        b.iter(|| cache.get(black_box(&fingerprint)).unwrap());
    });

    group.finish();
}

criterion_group!(benches, parsing, caching);
criterion_main!(benches);
