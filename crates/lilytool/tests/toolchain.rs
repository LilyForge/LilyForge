// SPDX-License-Identifier: MIT OR Apache-2.0

//! Tests that need a real LilyPond, and tests that need a real process.
//!
//! The first group is gated by [`require_lilypond`], which prints when it declines to run — a
//! silently skipped test is a lie about coverage (`docs/CONVENTIONS.md` §6).
//!
//! The second group is not gated: timeout and cancellation are properties of
//! [`lilytool::exec`] rather than of LilyPond, and they are exercised against a script that sleeps,
//! which every machine has.

// `docs/CONVENTIONS.md` §10.2, carve-out 1: a file under `tests/` is compiled as a crate of its own
// containing nothing but test code, so the allowance is a crate-level inner attribute here.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::time::{Duration, Instant};

use lilycore::cancel::CancellationToken;
use lilycore::vfs::VfsPath;
use lilyfixtures::require_lilypond;
use lilytool::{Backend, ProbeOptions, Toolchain, ToolchainRegistry, VersionRequirement};

/// Full identification of whatever is installed.
#[test]
fn the_installed_toolchain_identifies_completely() {
    let Some(toolchain) = require_lilypond() else {
        return;
    };

    assert!(
        toolchain.version() >= lilytool::MINIMUM_SUPPORTED_VERSION,
        "{}",
        toolchain.version()
    );

    // The data tree exists and holds the two files the later phases read. The semantic model extracts the
    // builtin database from the first; the probe writes its probe against the modules beside it.
    let define_grobs = toolchain
        .scm_dir()
        .join("lily")
        .unwrap()
        .join("define-grobs.scm")
        .unwrap();
    assert!(
        define_grobs.as_std_path().is_file(),
        "{define_grobs} is not there"
    );

    let engraver_init = toolchain.ly_dir().join("engraver-init.ly").unwrap();
    assert!(
        engraver_init.as_std_path().is_file(),
        "{engraver_init} is not there"
    );

    // The Scheme channel is the one that should have answered.
    assert_eq!(
        toolchain.identified_via(),
        lilytool::IdentificationChannel::Scheme
    );
    assert!(toolchain.guile_version().is_some());

    // `convert-ly` ships with every distribution this ecosystem supports; `lilybuild` drives it.
    assert!(
        toolchain.companions().convert_ly.is_some(),
        "no convert-ly beside {}",
        toolchain.binary()
    );
}

/// **This test is meant to fail loudly if a capability is missing.**
///
/// Every option and backend named here is consumed by a later phase. Discovering an absence now is
/// the point of probing at all — the alternative is finding out in `groblens`, several thousand
/// lines later.
#[test]
fn the_installed_toolchain_has_every_capability_the_ecosystem_depends_on() {
    let Some(toolchain) = require_lilypond() else {
        return;
    };
    let capabilities = toolchain.capabilities();

    assert_eq!(
        capabilities.missing_required_options(),
        Vec::<&str>::new(),
        "LilyPond {} at {} lacks options later phases depend on",
        toolchain.version(),
        toolchain.binary()
    );

    // ADR-0007 makes SVG the inspection substrate for `groblens` and `grobtrace`. Without it there
    // is nothing to correlate grobs against.
    assert!(
        capabilities.supports_backend(&Backend::Svg),
        "no svg backend on LilyPond {}",
        toolchain.version()
    );

    // `point-and-click` defaults to on, which `lilybuild` relies on knowing.
    assert_eq!(capabilities.option_default("point-and-click"), Some("#t"));

    assert!(
        capabilities.formats().iter().any(|format| format == "svg"),
        "svg is not an accepted --formats value: {:?}",
        capabilities.formats()
    );
}

/// The answer does not depend on the locale.
///
/// The Scheme channel is not translated, so identifying the same binary under an Italian locale and
/// under `LC_ALL=C` must produce the same facts. `lilytool::exec` forces `LC_ALL=C` on the child, so
/// what this really proves is that the process's *own* locale does not leak into the answer.
#[test]
fn identification_is_the_same_under_any_locale() {
    let Some(installed) = require_lilypond() else {
        return;
    };

    let under = |locale: &str| {
        // Set on this process, which is what a user with an Italian desktop has. The child's
        // locale is forced by `exec`; this asserts that the forcing works.
        std::env::set_var("LC_ALL", locale);
        std::env::set_var("LANG", locale);
        let identified =
            Toolchain::identify(installed.binary(), &patient(), &CancellationToken::new());
        std::env::remove_var("LC_ALL");
        std::env::remove_var("LANG");
        identified.expect("the installed LilyPond identifies")
    };

    let italian = under("it_IT.UTF-8");
    let c = under("C");

    assert_eq!(italian.version(), c.version());
    assert_eq!(italian.datadir(), c.datadir());
    assert_eq!(italian.guile_version(), c.guile_version());
    assert_eq!(italian.identified_via(), c.identified_via());
    assert_eq!(italian.capabilities().options(), c.capabilities().options());
}

#[test]
fn the_registry_finds_the_installed_toolchain_and_resolves_a_requirement_against_it() {
    let Some(installed) = require_lilypond() else {
        return;
    };

    let cache = tempfile::tempdir().unwrap();
    let cache_dir = VfsPath::new(cache.path().to_str().unwrap()).unwrap();
    let mut registry = ToolchainRegistry::new(cache_dir);
    registry
        .discover(
            &lilytool::DiscoveryOptions::default(),
            &CancellationToken::new(),
        )
        .unwrap();

    assert!(!registry.is_empty());
    assert!(registry.default().is_some());
    assert!(registry.by_path(installed.binary()).is_some());

    let requirement = VersionRequirement::AtLeast(lilytool::MINIMUM_SUPPORTED_VERSION);
    let selected = registry
        .select(&requirement)
        .expect("something satisfies 2.24");
    assert!(requirement.is_satisfied_by(selected.version()));

    // Nothing on this machine is LilyPond 99.
    assert!(registry
        .select(&VersionRequirement::AtLeast(
            lilytool::LilyPondVersion::new(99, 0, 0)
        ))
        .is_none());
}

/// The cache is what makes a warm discovery cheap. This asserts it is actually used: the second
/// discovery over the same cache directory must be substantially faster than the first, because it
/// spawns no processes at all.
#[test]
fn a_warm_cache_makes_discovery_spawn_nothing() {
    let Some(_installed) = require_lilypond() else {
        return;
    };

    let cache = tempfile::tempdir().unwrap();
    let cache_dir = VfsPath::new(cache.path().to_str().unwrap()).unwrap();
    let options = lilytool::DiscoveryOptions::default();

    let mut cold = ToolchainRegistry::new(cache_dir.clone());
    let started = Instant::now();
    cold.discover(&options, &CancellationToken::new()).unwrap();
    let cold_elapsed = started.elapsed();

    let mut warm = ToolchainRegistry::new(cache_dir);
    let started = Instant::now();
    warm.discover(&options, &CancellationToken::new()).unwrap();
    let warm_elapsed = started.elapsed();

    assert_eq!(cold.len(), warm.len());
    assert!(
        warm_elapsed < cold_elapsed,
        "the warm run ({warm_elapsed:?}) was not faster than the cold one ({cold_elapsed:?}); the \
         cache is not being consulted"
    );
}

/// A binary that sleeps for ever must be killed at the deadline rather than hang discovery.
///
/// Not gated: this is a property of `lilytool::exec` and needs `sleep`, not LilyPond.
#[test]
#[cfg(unix)]
fn a_hung_binary_is_killed_at_its_deadline() {
    let script = write_script("#!/bin/sh\nsleep 300\n");

    let options = ProbeOptions {
        timeout: Duration::from_millis(300),
        ..ProbeOptions::default()
    };

    let started = Instant::now();
    let error = identify_past_a_busy_text_file(&script.path, &options, &CancellationToken::new())
        .unwrap_err();
    let elapsed = started.elapsed();

    assert!(
        matches!(error, lilytool::ToolError::Timeout { .. }),
        "{error:?}"
    );
    // Killed near the deadline, not after the sleep. Generous, because a loaded CI runner is slow.
    assert!(elapsed < Duration::from_secs(10), "{elapsed:?}");
    assert!(error.is_candidate_rejection());
}

/// Cancelling must **kill the child**, not merely stop waiting for it.
///
/// The assertion is on the process, not on the call returning: a call that returned while leaving a
/// LilyPond running would pass a weaker test and would be exactly the bug this is here to catch.
#[test]
#[cfg(unix)]
fn cancellation_kills_the_child_process() {
    // The script records its own process id, so that the test can ask the operating system whether
    // it is gone rather than inferring it.
    let marker = std::env::temp_dir().join(format!("lilyforge-probe-{}.pid", std::process::id()));
    let _ = std::fs::remove_file(&marker);
    let script = write_script(&format!(
        "#!/bin/sh\necho $$ > {}\nsleep 300\n",
        marker.display()
    ));

    // Cancel once the script has recorded its process id, rather than after a fixed delay. A
    // fixed delay is a race on a loaded machine — `cargo test` runs this alongside everything else
    // — and the failure it produces is the test panicking on a marker file that is not there yet,
    // which says nothing about the behaviour under test.
    let token = CancellationToken::new();
    let cancelling = token.clone();
    let waiting_for = marker.clone();
    std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !waiting_for.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        // A moment more, so that the `sleep` the script runs has actually been reached.
        std::thread::sleep(Duration::from_millis(100));
        cancelling.cancel();
    });

    let options = ProbeOptions {
        timeout: Duration::from_secs(60),
        ..ProbeOptions::default()
    };
    let error = identify_past_a_busy_text_file(&script.path, &options, &token).unwrap_err();
    assert!(
        matches!(error, lilytool::ToolError::Cancelled { .. }),
        "{error:?}"
    );

    let recorded = std::fs::read_to_string(&marker).expect("the script recorded its pid");
    let pid: i32 = recorded.trim().parse().expect("a process id");
    let _ = std::fs::remove_file(&marker);

    // `kill -0` succeeds only for a process that exists. The child is a direct child of this
    // process and has been waited on, so it is not a zombie either.
    let alive = std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .status()
        .expect("kill runs")
        .success();
    assert!(!alive, "process {pid} survived cancellation");
}

/// Cancellation must **return** promptly, not merely kill promptly.
///
/// A regression test for a real defect. The reader threads finish when the pipe's write end closes,
/// and a killed `/bin/sh` leaves its `sleep` holding it — so joining them made this call block for
/// the full three hundred seconds despite the child being dead within half a second. The fix is in
/// `lilytool::exec`: the readers are detached and collected with a deadline.
#[test]
#[cfg(unix)]
fn cancellation_returns_even_when_a_grandchild_still_holds_the_pipe() {
    // `sh` exits nothing of its own; `sleep` is a separate process that inherits the pipe.
    let script = write_script("#!/bin/sh\nsleep 300\n");

    let token = CancellationToken::new();
    let cancelling = token.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        cancelling.cancel();
    });

    let options = ProbeOptions {
        timeout: Duration::from_secs(600),
        ..ProbeOptions::default()
    };

    let started = Instant::now();
    let error = identify_past_a_busy_text_file(&script.path, &options, &token).unwrap_err();
    let elapsed = started.elapsed();

    assert!(
        matches!(error, lilytool::ToolError::Cancelled { .. }),
        "{error:?}"
    );
    assert!(
        elapsed < Duration::from_secs(5),
        "cancellation took {elapsed:?}; the reader threads are being joined again"
    );
}

#[test]
#[cfg(unix)]
fn a_binary_that_is_not_lilypond_is_rejected_by_name_and_does_not_abort_discovery() {
    let script = write_script("#!/bin/sh\necho 'GNU bash, version 5.2.37'\n");

    let error = identify_past_a_busy_text_file(&script.path, &patient(), &CancellationToken::new())
        .unwrap_err();

    assert!(
        matches!(error, lilytool::ToolError::NotLilyPond { .. }),
        "{error:?}"
    );
    assert_eq!(error.path(), Some(&script.path));
    assert!(error.is_candidate_rejection());
    assert!(error.to_string().contains("is not LilyPond"), "{error}");
}

#[test]
fn a_directory_is_never_executed() {
    let directory = VfsPath::new(env!("CARGO_MANIFEST_DIR")).unwrap();
    let error = Toolchain::identify(
        &directory,
        &ProbeOptions::default(),
        &CancellationToken::new(),
    )
    .unwrap_err();

    assert!(
        matches!(
            error,
            lilytool::ToolError::Refused {
                reason: lilytool::error::RefusalReason::IsDirectory,
                ..
            }
        ),
        "{error:?}"
    );
}

/// An executable script in a temporary directory, removed on drop.
#[cfg(unix)]
struct Script {
    path: VfsPath,
    _directory: tempfile::TempDir,
}

/// `ProbeOptions` whose timeout is not also a claim about how fast the machine is.
///
/// `DEFAULT_TIMEOUT` is ten seconds, documented as roughly a hundred times a probe's observed cost
/// on a warm machine — a bound meant to catch a candidate that hangs, sized on one machine. The
/// tests below are about *which* error a probe produces, and a test machine may be doing other
/// work: one took longer than ten seconds to run `#!/bin/sh` + `echo`, and the timeout fired
/// instead of the rejection the test is about. A minute still says "this must not hang" without
/// also asserting the host is idle.
fn patient() -> ProbeOptions {
    ProbeOptions {
        timeout: Duration::from_secs(60),
        ..ProbeOptions::default()
    }
}

/// [`Toolchain::identify`], retried past a transient `ETXTBSY`.
///
/// Writing an executable and running it from the same process is racy on Linux. If another thread
/// of this test binary forks while `write_script`'s file is still open for writing, that child
/// holds a duplicate of the descriptor until it execs, and `execve` refuses with `ETXTBSY` ("text
/// file busy") for as long as it does. This suite probes from several tests at once, so the window
/// is narrow but real.
///
/// Absorbed here rather than taught to the library: the writable descriptor belongs to this
/// harness, and nothing writes to a LilyPond binary while `lilytool` is probing it.
#[cfg(unix)]
fn identify_past_a_busy_text_file(
    path: &VfsPath,
    options: &ProbeOptions,
    token: &CancellationToken,
) -> Result<Toolchain, lilytool::ToolError> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let outcome = Toolchain::identify(path, options, token);
        let busy = matches!(
            &outcome,
            Err(lilytool::ToolError::Spawn { source, .. })
                if source.kind() == std::io::ErrorKind::ExecutableFileBusy
        );
        if !busy || Instant::now() >= deadline {
            return outcome;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(unix)]
fn write_script(contents: &str) -> Script {
    use std::os::unix::fs::PermissionsExt as _;

    let directory = tempfile::tempdir().expect("a temporary directory");
    let path = directory.path().join("probe-target");
    std::fs::write(&path, contents).expect("the script is written");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
        .expect("the script is executable");

    Script {
        path: VfsPath::new(path.to_str().expect("a UTF-8 temporary path")).expect("absolute"),
        _directory: directory,
    }
}
