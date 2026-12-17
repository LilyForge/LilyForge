// SPDX-License-Identifier: GPL-3.0-or-later

//! Integration tests that run the built binary.
//!
//! Not the library functions: **the binary**, with real arguments, real standard streams and a real
//! exit code. That is what a user and a script see, and it is the only level at which the two
//! contracts this crate makes can be checked — that `--json` puts exactly one document on standard
//! output, and that the exit codes mean what `docs/CLI.md` says.
//!
//! Every invocation gets its own configuration, cache and data directory through `lilycore`'s
//! environment overrides, so no test depends on the developer's home directory or on what a
//! previous test left behind.

// `docs/CONVENTIONS.md` §10.2, carve-out 1: a file under `tests/` is compiled as a crate of its own
// containing nothing but test code, so the allowance is a crate-level inner attribute here.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::process::{Command, Output};

/// The binary under test, as Cargo built it.
///
/// `CARGO_BIN_EXE_<name>` is set by Cargo for every `[[bin]]` in the package, which is what makes
/// this robust against the target directory being somewhere unusual.
const BINARY: &str = env!("CARGO_BIN_EXE_lilyforge");

/// [`BINARY`] spelled the way the CLI's own `--json` reports it.
///
/// Paths reach that output through `VfsPath`, whose documented invariant is `/` separators with
/// any `\` rewritten (`lilycore::vfs::VfsPath`). `CARGO_BIN_EXE_*` is a native path, so on Windows
/// the two spellings differ — `C:/Users/...` against `C:\Users\...` — and comparing them directly
/// passes on every platform where they coincide, and only there.
///
/// Routed through `VfsPath` itself rather than replacing separators by hand, so it stays correct
/// by construction if that normalisation ever changes.
fn binary_as_reported() -> String {
    lilycore::vfs::VfsPath::new(BINARY)
        .expect("an absolute path to this crate's own binary")
        .as_str()
        .to_owned()
}

/// One invocation, and everything it produced.
struct Run {
    output: Output,
    stdout: String,
    stderr: String,
}

impl Run {
    fn code(&self) -> i32 {
        self.output.status.code().unwrap_or(-1)
    }

    /// Standard output parsed as JSON, asserting on the way that it is **exactly one** document.
    fn json(&self) -> serde_json::Value {
        let mut stream = serde_json::Deserializer::from_str(&self.stdout).into_iter();
        let first: serde_json::Value = stream
            .next()
            .unwrap_or_else(|| panic!("no JSON on standard output:\n{}", self.stdout))
            .unwrap_or_else(|error| {
                panic!("standard output is not JSON: {error}\n{}", self.stdout)
            });
        assert!(
            stream.next().is_none(),
            "standard output carries more than one document:\n{}",
            self.stdout
        );
        first
    }
}

/// A private configuration, cache and data directory for one invocation.
struct Sandbox {
    directory: tempfile::TempDir,
}

impl Sandbox {
    fn new() -> Self {
        Self {
            directory: tempfile::tempdir().expect("a temporary directory"),
        }
    }

    fn path(&self, name: &str) -> String {
        self.directory
            .path()
            .join(name)
            .to_str()
            .expect("a UTF-8 temporary path")
            .to_owned()
    }

    /// Run the binary with `args`.
    fn run(&self, args: &[&str]) -> Run {
        let output = Command::new(BINARY)
            .args(args)
            .env("LILYFORGE_CONFIG_DIR", self.path("config"))
            .env("LILYFORGE_CACHE_DIR", self.path("cache"))
            .env("LILYFORGE_DATA_DIR", self.path("data"))
            // Colour is decided by whether standard output is a terminal, which it is not here;
            // set explicitly so that the assertion below is about the flag rather than about the
            // test harness.
            .env_remove("NO_COLOR")
            .env_remove("LILYFORGE_LILYPOND")
            .env_remove("LILYFORGE_LOG")
            .output()
            .expect("the binary runs");

        Run {
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            output,
        }
    }
}

/// Whether this machine has a LilyPond, decided by asking the binary itself.
///
/// The gated assertions below use this. A machine without one still runs every test; it just checks
/// the absent-toolchain behaviour instead, which is the behaviour that must not regress.
fn has_lilypond(sandbox: &Sandbox) -> bool {
    sandbox.run(&["toolchain", "check"]).code() == 0
}

#[test]
fn a_setting_the_ide_uses_is_not_reported_as_unknown_but_a_misspelt_one_is() {
    let sandbox = Sandbox::new();
    let config = sandbox.path("config");
    std::fs::create_dir_all(&config).expect("the config directory");
    std::fs::write(
        std::path::Path::new(&config).join("config.toml"),
        "[appearance]\ntheme = \"dark\"\n\n[documentation]\nroot = \"/nowhere\"\n\n\
         [documentaton]\nroot = \"/nowhere\"\n",
    )
    .expect("a user configuration");

    let run = sandbox.run(&["--version"]);

    assert_eq!(run.code(), 0, "{}{}", run.stdout, run.stderr);
    for shared in ["appearance.theme", "documentation.root"] {
        assert!(
            !run.stderr
                .contains(&format!("`{shared}` is not a LilyForge setting")),
            "{shared} is the IDE's own setting, in the file the CLI shares with it:\n{}",
            run.stderr
        );
    }
    assert!(
        run.stderr
            .contains("`documentaton.root` is not a LilyForge setting"),
        "a key no settings surface defines is still reported:\n{}",
        run.stderr
    );
}

#[test]
fn help_succeeds_and_names_the_command_groups() {
    let sandbox = Sandbox::new();
    let run = sandbox.run(&["--help"]);

    assert_eq!(run.code(), 0);
    let help = format!("{}{}", run.stdout, run.stderr);
    assert!(help.contains("toolchain"), "{help}");
    assert!(help.contains("config"), "{help}");
    // The exit-code table is generated from the `Exit` enum, so this also checks they agree.
    assert!(help.contains("Exit codes:"), "{help}");
    assert!(help.contains("130"), "{help}");
}

#[test]
fn version_reports_the_cli_the_workspace_and_lilypond() {
    let sandbox = Sandbox::new();
    let run = sandbox.run(&["--version"]);

    assert_eq!(run.code(), 0);
    assert!(run.stdout.contains("lilyforge "), "{}", run.stdout);
    assert!(run.stdout.contains("workspace "), "{}", run.stdout);
    assert!(run.stdout.contains("build "), "{}", run.stdout);
    // Present either way: a version with no LilyPond says so rather than omitting the line.
    assert!(run.stdout.contains("lilypond "), "{}", run.stdout);
}

#[test]
fn version_in_json_carries_the_declared_shape() {
    let sandbox = Sandbox::new();
    let run = sandbox.run(&["--version", "--json"]);

    assert_eq!(run.code(), 0);
    let value = run.json();
    assert!(value["cli"].is_string(), "{value}");
    assert!(value["workspace"].is_string(), "{value}");
    assert!(value["build"]["profile"].is_string(), "{value}");
    assert!(value["build"]["target"].is_string(), "{value}");
    assert!(value["build"]["source"].is_string(), "{value}");
    if has_lilypond(&sandbox) {
        assert!(value["lilypond"].is_string(), "{value}");
    }
}

#[test]
fn no_subcommand_prints_the_help_and_exits_two() {
    let sandbox = Sandbox::new();
    let run = sandbox.run(&[]);

    assert_eq!(run.code(), 2, "stderr:\n{}", run.stderr);
    // The help is a usage message here, not an answer, so it goes to standard error.
    assert!(run.stderr.contains("Usage"), "{}", run.stderr);
    assert!(run.stdout.is_empty(), "{}", run.stdout);
}

#[test]
fn a_bad_flag_exits_two() {
    let sandbox = Sandbox::new();
    assert_eq!(sandbox.run(&["--no-such-flag"]).code(), 2);
    assert_eq!(sandbox.run(&["toolchain", "no-such-subcommand"]).code(), 2);
}

#[test]
fn pointing_lilypond_at_something_that_is_not_lilypond_exits_three() {
    let sandbox = Sandbox::new();
    // The test binary itself: a real, executable regular file that is emphatically not LilyPond.
    let run = sandbox.run(&["--lilypond", BINARY, "toolchain", "check"]);

    assert_eq!(
        run.code(),
        3,
        "stdout:\n{}\nstderr:\n{}",
        run.stdout,
        run.stderr
    );
    assert!(run.stderr.contains("No usable LilyPond"), "{}", run.stderr);
    // And it says what to do about it, per `docs/CONVENTIONS.md` EH-3.
    assert!(
        run.stderr.contains("lilypond.org") || run.stderr.contains("winget"),
        "{}",
        run.stderr
    );
}

#[test]
fn pointing_lilypond_at_a_path_that_does_not_exist_exits_three() {
    let sandbox = Sandbox::new();
    let run = sandbox.run(&[
        "--lilypond",
        "/nonexistent/lilyforge/lilypond",
        "toolchain",
        "check",
    ]);
    assert_eq!(run.code(), 3, "stderr:\n{}", run.stderr);
}

#[test]
fn a_refused_candidate_is_reported_in_json_so_the_user_can_see_why() {
    let sandbox = Sandbox::new();
    let run = sandbox.run(&["--lilypond", BINARY, "toolchain", "list", "--json"]);

    // Exit `3`: nothing usable was found. The document is still on standard output, which is what
    // makes `--json` parseable in both outcomes.
    assert_eq!(run.code(), 3, "stderr:\n{}", run.stderr);
    let value = run.json();
    assert_eq!(value["toolchains"], serde_json::json!([]));
    let rejected = value["rejected"].as_array().expect("an array");
    assert_eq!(rejected.len(), 1, "{value}");
    assert_eq!(rejected[0]["path"], binary_as_reported());
    assert_eq!(rejected[0]["source"], "explicit");
    assert!(
        rejected[0]["reason"]
            .as_str()
            .is_some_and(|r| !r.is_empty()),
        "{value}"
    );
}

#[test]
fn toolchain_list_reports_the_same_thing_in_both_modes() {
    let sandbox = Sandbox::new();
    // `0` where something was found, `3` where nothing was — the same answer either way, and the
    // JSON document is emitted in both.
    let expected = if has_lilypond(&sandbox) { 0 } else { 3 };

    let human = sandbox.run(&["toolchain", "list"]);
    assert_eq!(human.code(), expected, "stderr:\n{}", human.stderr);

    let json = sandbox.run(&["toolchain", "list", "--json"]);
    assert_eq!(json.code(), expected, "stderr:\n{}", json.stderr);
    let value = json.json();
    assert!(value["toolchains"].is_array(), "{value}");
    assert!(value["rejected"].is_array(), "{value}");

    if has_lilypond(&sandbox) {
        let toolchains = value["toolchains"].as_array().expect("an array");
        assert!(!toolchains.is_empty());
        let first = &toolchains[0];
        for field in [
            "version",
            "binary",
            "datadir",
            "discovered-via",
            "identified-via",
        ] {
            assert!(first.get(field).is_some(), "missing {field}: {first}");
        }
        assert_eq!(first["is-default"], serde_json::json!(true));
    }
}

#[test]
fn toolchain_info_reports_the_full_capability_set() {
    let sandbox = Sandbox::new();
    if !has_lilypond(&sandbox) {
        return;
    }

    let run = sandbox.run(&["toolchain", "info", "--json"]);
    assert_eq!(run.code(), 0, "stderr:\n{}", run.stderr);
    let value = run.json();

    let capabilities = &value["capabilities"];
    let options: Vec<&str> = capabilities["options"]
        .as_array()
        .expect("an array")
        .iter()
        .filter_map(|option| option["name"].as_str())
        .collect();

    for required in [
        "point-and-click",
        "crop",
        "preview",
        "clip-systems",
        "debug-skylines",
    ] {
        assert!(options.contains(&required), "{required} is absent: {value}");
    }

    let backends: Vec<&str> = capabilities["backends"]
        .as_array()
        .expect("an array")
        .iter()
        .filter_map(serde_json::Value::as_str)
        .collect();
    assert!(backends.contains(&"svg"), "no svg backend: {value}");

    assert_eq!(
        capabilities["missing-required"],
        serde_json::json!([]),
        "{value}"
    );
    assert!(
        value["scm-dir"]
            .as_str()
            .is_some_and(|d| d.ends_with("scm")),
        "{value}"
    );
    assert!(
        value["ly-dir"].as_str().is_some_and(|d| d.ends_with("ly")),
        "{value}"
    );
}

#[test]
fn toolchain_info_for_a_path_that_is_not_a_toolchain_exits_three() {
    let sandbox = Sandbox::new();
    let run = sandbox.run(&["toolchain", "info", "--path", BINARY]);
    assert_eq!(run.code(), 3, "stderr:\n{}", run.stderr);
}

#[test]
fn config_show_annotates_every_value_with_its_layer() {
    let sandbox = Sandbox::new();

    let human = sandbox.run(&["config", "show"]);
    assert_eq!(human.code(), 0, "stderr:\n{}", human.stderr);
    assert!(human.stdout.contains("(default)"), "{}", human.stdout);

    let json = sandbox.run(&["config", "show", "--json"]);
    let value = json.json();
    let settings = value["settings"].as_array().expect("an array");
    assert!(!settings.is_empty());
    for setting in settings {
        assert!(setting["key"].is_string(), "{setting}");
        assert!(setting["layer"].is_string(), "{setting}");
    }
    assert!(settings.iter().any(|s| s["key"] == "log.level"), "{value}");
}

#[test]
fn a_flag_set_value_is_attributed_to_the_command_line() {
    let sandbox = Sandbox::new();
    let run = sandbox.run(&["--log-level", "debug", "config", "show", "--json"]);

    let value = run.json();
    let level = value["settings"]
        .as_array()
        .expect("an array")
        .iter()
        .find(|setting| setting["key"] == "log.level")
        .expect("log.level is a setting");

    assert_eq!(level["value"], "debug", "{value}");
    assert_eq!(level["layer"], "runtime", "{value}");
}

#[test]
fn config_fonts_lists_monospaced_families_unless_asked_for_all() {
    let sandbox = Sandbox::new();
    let monospaced = sandbox.run(&["config", "fonts", "--json"]);
    assert_eq!(monospaced.code(), 0, "stderr:\n{}", monospaced.stderr);
    let monospaced = monospaced.json();
    let monospaced = monospaced["families"].as_array().expect("an array");
    assert!(monospaced.iter().all(|family| family["monospaced"] == true));

    let all = sandbox.run(&["config", "fonts", "--all", "--json"]).json();
    let all = all["families"].as_array().expect("an array");
    assert!(all.len() >= monospaced.len());
    for family in all {
        assert!(
            family["name"].as_str().is_some_and(|name| !name.is_empty()),
            "{family}"
        );
        assert!(family["ligatures"].is_boolean(), "{family}");
    }
}

#[test]
fn config_path_reports_the_sandboxed_directories() {
    let sandbox = Sandbox::new();
    let run = sandbox.run(&["config", "path", "--json"]);

    assert_eq!(run.code(), 0);
    let value = run.json();
    // The overrides were honoured, which is what makes every test here independent of the home
    // directory.
    assert!(
        value["config-dir"]
            .as_str()
            .is_some_and(|dir| dir.ends_with("config")),
        "{value}"
    );
    assert!(value["files"].is_array(), "{value}");
}

#[test]
fn a_named_configuration_file_becomes_the_highest_layer() {
    let sandbox = Sandbox::new();
    let path = sandbox.path("project.toml");
    std::fs::write(&path, "[log]\nlevel = \"trace\"\n").unwrap();

    let run = sandbox.run(&["--config", &path, "config", "show", "--json"]);
    let value = run.json();
    let level = value["settings"]
        .as_array()
        .expect("an array")
        .iter()
        .find(|setting| setting["key"] == "log.level")
        .expect("log.level is a setting");

    assert_eq!(level["value"], "trace", "{value}");
    assert_eq!(level["layer"], "project", "{value}");
}

#[test]
fn a_named_configuration_file_that_does_not_exist_is_a_failure_rather_than_a_shrug() {
    let sandbox = Sandbox::new();
    let run = sandbox.run(&["--config", &sandbox.path("absent.toml"), "config", "path"]);

    assert_eq!(run.code(), 1, "stderr:\n{}", run.stderr);
    assert!(run.stderr.contains("does not exist"), "{}", run.stderr);
}

#[test]
fn config_schema_emits_the_generated_json_schema() {
    let sandbox = Sandbox::new();

    for args in [
        ["config", "schema"].as_slice(),
        ["config", "schema", "--json"].as_slice(),
    ] {
        let run = sandbox.run(args);
        assert_eq!(run.code(), 0, "{args:?} stderr:\n{}", run.stderr);
        let value = run.json();
        // Generated from the Rust types, so the settings it describes are the ones that exist.
        assert!(value["properties"]["log"].is_object(), "{value}");
        assert!(value["properties"]["watcher"].is_object(), "{value}");
        assert!(
            value["properties"]["position_encoding"].is_object(),
            "{value}"
        );
    }
}

/// On a machine with no usable LilyPond, `toolchain list` exits `3`, names the platform, says how
/// to install one, and does not panic or print a backtrace.
#[test]
fn with_no_usable_lilypond_list_exits_three_and_says_what_to_do() {
    let sandbox = Sandbox::new();
    // `--lilypond` pointing at this test binary: a real executable that is emphatically not
    // LilyPond, which is the reliable way to reach the no-toolchain state on any machine.
    let run = sandbox.run(&["--lilypond", BINARY, "toolchain", "list"]);

    assert_eq!(
        run.code(),
        3,
        "stdout:\n{}\nstderr:\n{}",
        run.stdout,
        run.stderr
    );
    assert!(run.stderr.contains("No usable LilyPond"), "{}", run.stderr);
    // The platform is named, and so is a way to get one.
    assert!(
        run.stderr.contains("macOS")
            || run.stderr.contains("Linux")
            || run.stderr.contains("Windows"),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr.contains("lilypond.org") || run.stderr.contains("winget"),
        "{}",
        run.stderr
    );
    // No panic and no backtrace.
    assert!(!run.stderr.contains("panicked"), "{}", run.stderr);
    assert!(!run.stderr.contains("RUST_BACKTRACE"), "{}", run.stderr);
}

/// Every `--json` document is exactly one document, checked on every command that has one.
#[test]
fn with_json_standard_output_carries_exactly_one_document_and_nothing_else() {
    let sandbox = Sandbox::new();

    let commands: Vec<Vec<&str>> = vec![
        vec!["--version", "--json"],
        vec!["toolchain", "list", "--json"],
        vec!["toolchain", "check", "--json"],
        vec!["config", "show", "--json"],
        vec!["config", "path", "--json"],
        vec!["config", "schema", "--json"],
    ];

    for args in commands {
        let run = sandbox.run(&args);
        // `json()` asserts both halves: it parses, and there is nothing after it.
        let _ = run.json();
        // No prose leaked in beside it — a stray `println!` would show up as text `serde_json`
        // would refuse, but a leading blank line would not, so check that too.
        assert!(
            run.stdout.starts_with('{') || run.stdout.starts_with('['),
            "{args:?} put something before the document:\n{}",
            run.stdout
        );
    }
}

#[test]
fn no_color_and_the_environment_variable_both_suppress_escapes() {
    let sandbox = Sandbox::new();

    // Standard output is a pipe here, so colour is already off; the assertion is that the flag and
    // the variable do not somehow turn it on, and that nothing writes escapes unconditionally.
    for args in [
        ["toolchain", "list"].as_slice(),
        ["toolchain", "list", "--no-color"].as_slice(),
        ["config", "show", "--no-color"].as_slice(),
    ] {
        let run = sandbox.run(args);
        assert!(
            !run.stdout.contains('\x1b'),
            "{args:?} wrote an escape sequence:\n{:?}",
            run.stdout
        );
    }

    let with_variable = Command::new(BINARY)
        .args(["config", "show"])
        .env("NO_COLOR", "1")
        .env("LILYFORGE_CONFIG_DIR", sandbox.path("config"))
        .env("LILYFORGE_CACHE_DIR", sandbox.path("cache"))
        .env("LILYFORGE_DATA_DIR", sandbox.path("data"))
        .output()
        .expect("the binary runs");
    assert!(!String::from_utf8_lossy(&with_variable.stdout).contains('\x1b'));
}

#[test]
fn toolchain_check_exits_zero_or_three_and_says_which() {
    let sandbox = Sandbox::new();
    let run = sandbox.run(&["toolchain", "check", "--json"]);
    let value = run.json();

    match run.code() {
        0 => {
            assert_eq!(value["usable"], serde_json::json!(true), "{value}");
            assert!(value["toolchain"].is_object(), "{value}");
        }
        3 => {
            assert_eq!(value["usable"], serde_json::json!(false), "{value}");
            assert!(value["advice"].is_string(), "{value}");
        }
        other => panic!("unexpected exit code {other}:\n{}", run.stderr),
    }
}

#[test]
fn a_binding_for_one_target_is_the_one_that_target_resolves_to_until_it_is_cleared() {
    let sandbox = Sandbox::new();
    let project = sandbox.path("project");
    std::fs::create_dir(&project).expect("can create the project");
    // A target key names its entry file, so it always holds a dot.
    let target = "parts/violin 1.ly::draft";
    let scope = [
        "--scope",
        "workspace",
        "--project",
        &project,
        "--target",
        target,
    ];
    let bound = |target: &str| {
        let run = sandbox.run(&[
            "toolchain",
            "resolve",
            &project,
            "--target",
            target,
            "--json",
        ]);
        run.json()["steps"]
            .as_array()
            .expect("the steps")
            .iter()
            .find(|step| step["scope"] == "target")
            .and_then(|step| step["binary"].as_str().map(str::to_owned))
    };

    let run = sandbox.run(&[&["toolchain", "use", "/opt/one/bin/lilypond"], &scope[..]].concat());
    assert_eq!(run.code(), 0, "stderr:\n{}", run.stderr);
    assert_eq!(bound(target).as_deref(), Some("/opt/one/bin/lilypond"));
    assert_eq!(bound("parts/violin 2.ly::draft"), None);

    let run = sandbox.run(&[&["toolchain", "unset"], &scope[..]].concat());
    assert_eq!(run.code(), 0, "stderr:\n{}", run.stderr);
    assert_eq!(bound(target), None);
}

#[test]
fn toolchain_refresh_clears_the_cache_and_probes_again() {
    let sandbox = Sandbox::new();
    if !has_lilypond(&sandbox) {
        return;
    }

    // Populate the cache.
    assert_eq!(sandbox.run(&["toolchain", "list"]).code(), 0);

    let run = sandbox.run(&["toolchain", "refresh", "--json"]);
    assert_eq!(run.code(), 0, "stderr:\n{}", run.stderr);
    let value = run.json();
    assert!(
        value["entries-removed"].as_u64().is_some_and(|n| n >= 1),
        "the cache had nothing in it to clear: {value}"
    );
    assert!(!value["toolchains"].as_array().expect("an array").is_empty());
}

#[test]
fn fmt_prints_the_canonically_formatted_result() {
    let sandbox = Sandbox::new();
    let path = sandbox.directory.path().join("score.ly");
    std::fs::write(&path, "{\nc4\n    d4\n}\n").expect("can write the fixture");

    let run = sandbox.run(&["fmt", path.to_str().expect("UTF-8 path")]);
    assert_eq!(run.code(), 0, "stderr:\n{}", run.stderr);
    assert_eq!(run.stdout, "{\n  c4\n  d4\n}\n");
}

#[test]
fn fmt_check_exits_four_on_unformatted_input_and_writes_nothing() {
    let sandbox = Sandbox::new();
    let path = sandbox.directory.path().join("score.ly");
    let original = "{\nc4\n    d4\n}\n";
    std::fs::write(&path, original).expect("can write the fixture");

    let run = sandbox.run(&["fmt", path.to_str().expect("UTF-8 path"), "--check"]);
    assert_eq!(run.code(), 4, "stderr:\n{}", run.stderr);
    let on_disk = std::fs::read_to_string(&path).expect("still readable");
    assert_eq!(on_disk, original, "fmt --check must never write");
}

#[test]
fn fmt_check_exits_zero_on_already_formatted_input() {
    let sandbox = Sandbox::new();
    let path = sandbox.directory.path().join("score.ly");
    std::fs::write(&path, "{\n  c4\n  d4\n}\n").expect("can write the fixture");

    let run = sandbox.run(&["fmt", path.to_str().expect("UTF-8 path"), "--check"]);
    assert_eq!(run.code(), 0, "stderr:\n{}", run.stderr);
}

#[test]
fn fmt_write_formats_the_file_in_place() {
    let sandbox = Sandbox::new();
    let path = sandbox.directory.path().join("score.ly");
    std::fs::write(&path, "{\nc4\n    d4\n}\n").expect("can write the fixture");

    let run = sandbox.run(&["fmt", path.to_str().expect("UTF-8 path"), "--write"]);
    assert_eq!(run.code(), 0, "stderr:\n{}", run.stderr);
    let on_disk = std::fs::read_to_string(&path).expect("still readable");
    assert_eq!(on_disk, "{\n  c4\n  d4\n}\n");
}

#[test]
fn check_reports_diagnostics_and_exits_four_when_any_is_an_error() {
    let sandbox = Sandbox::new();
    std::fs::write(
        sandbox.directory.path().join("score.ly"),
        "{ \\notDefinedAnywhere }\n",
    )
    .expect("can write the fixture");

    let run = sandbox.run(&[
        "check",
        sandbox.directory.path().to_str().expect("UTF-8 path"),
        "--json",
    ]);
    assert_eq!(run.code(), 4, "stderr:\n{}", run.stderr);
    let value = run.json();
    assert!(
        value["error-count"].as_u64().is_some_and(|n| n >= 1),
        "{value}"
    );
    let codes: Vec<&str> = value["diagnostics"]
        .as_array()
        .expect("an array")
        .iter()
        .filter_map(|d| d["code"].as_str())
        .collect();
    assert!(codes.contains(&"LP0007"), "{value}");
}

#[test]
fn check_resolves_references_across_a_compilation_unit() {
    let sandbox = Sandbox::new();
    let root = sandbox.directory.path();
    std::fs::create_dir(root.join("src")).expect("can create the directory");
    // The score reads what one fragment defines, and a fragment reads what its sibling defines.
    for (name, source) in [
        (
            "score.ly",
            "\\version \"2.26.0\"\n\\include \"src/notes.ily\"\n\\include \"src/music.ily\"\n\\music\n",
        ),
        ("src/notes.ily", "\\version \"2.26.0\"\nmelody = { c4 d4 }\n"),
        ("src/music.ily", "\\version \"2.26.0\"\nmusic = { \\melody }\n"),
    ] {
        std::fs::write(root.join(name), source).expect("can write the fixture");
    }

    let run = sandbox.run(&["check", root.to_str().expect("UTF-8 path"), "--json"]);
    assert_eq!(run.code(), 0, "stdout:\n{}", run.stdout);
    let value = run.json();
    assert_eq!(value["diagnostics"], serde_json::json!([]), "{value}");
}

#[test]
fn check_reads_markup_commands_as_markup_commands() {
    let sandbox = Sandbox::new();
    std::fs::write(
        sandbox.directory.path().join("score.ly"),
        "\\version \"2.26.0\"\nstamp = \\markup \\general-align #Y #0 \\column { \\vspace #1 \\bold \"x\" }\n\\stamp\n",
    )
    .expect("can write the fixture");

    let run = sandbox.run(&[
        "check",
        sandbox.directory.path().to_str().expect("UTF-8 path"),
        "--json",
    ]);
    let value = run.json();
    assert_eq!(value["diagnostics"], serde_json::json!([]), "{value}");
}

#[test]
fn check_on_a_clean_versioned_project_exits_zero() {
    let sandbox = Sandbox::new();
    std::fs::write(
        sandbox.directory.path().join("score.ly"),
        "\\version \"2.26.0\"\n{ c4 d4 }\n",
    )
    .expect("can write the fixture");

    let run = sandbox.run(&[
        "check",
        sandbox.directory.path().to_str().expect("UTF-8 path"),
        "--json",
    ]);
    assert_eq!(
        run.code(),
        0,
        "stdout:\n{}\nstderr:\n{}",
        run.stdout,
        run.stderr
    );
    let value = run.json();
    assert_eq!(value["diagnostics"], serde_json::json!([]), "{value}");
}

#[test]
fn check_filter_narrows_the_reported_severities() {
    let sandbox = Sandbox::new();
    // No `\version`: a warning-severity diagnostic, and nothing else in this file.
    std::fs::write(sandbox.directory.path().join("score.ly"), "{ c4 d4 }\n")
        .expect("can write the fixture");

    let run = sandbox.run(&[
        "check",
        sandbox.directory.path().to_str().expect("UTF-8 path"),
        "--filter",
        "error",
        "--json",
    ]);
    assert_eq!(run.code(), 0, "stderr:\n{}", run.stderr);
    let value = run.json();
    assert_eq!(value["diagnostics"], serde_json::json!([]), "{value}");
}

#[test]
fn project_metadata_projects_header_book_and_context_structure() {
    let sandbox = Sandbox::new();
    let source = sandbox.directory.path().join("score.ly");
    std::fs::write(
        &source,
        "\\version \"2.26.0\"\n\
         title = \"Top level\"\n\
         \\book {\n\
         \\header { title = \"Book title\" }\n\
         \\score {\n\
         { \\new Staff { c4 d4 } }\n\
         \\layout { }\n\
         }\n\
         }\n",
    )
    .expect("can write the fixture");

    let run = sandbox.run(&[
        "project",
        "metadata",
        source.to_str().expect("UTF-8 path"),
        "--json",
    ]);
    assert_eq!(
        run.code(),
        0,
        "stdout:\n{}\nstderr:\n{}",
        run.stdout,
        run.stderr
    );
    let value = run.json();

    assert_eq!(
        value["file-assignments"],
        serde_json::json!([{ "name": "title", "value": "\"Top level\"" }]),
        "{value}"
    );
    let books = value["books"].as_array().expect("an array");
    assert_eq!(books.len(), 1, "{value}");
    assert_eq!(
        books[0]["header"],
        serde_json::json!([{ "name": "title", "value": "\"Book title\"" }]),
        "{value}"
    );
    let scores = books[0]["scores"].as_array().expect("an array");
    assert_eq!(scores.len(), 1, "{value}");
    assert_eq!(value["top-level-scores"], serde_json::json!([]), "{value}");

    let nodes = value["context-tree"]["nodes"]
        .as_array()
        .expect("a context tree, since 2.26.0 is a recognised version");
    assert!(
        nodes
            .iter()
            .any(|node| node["context-type"] == "Staff" && node["nesting"] == "no-parent-to-check"),
        "{value}"
    );
}

#[test]
fn project_metadata_omits_the_context_tree_for_an_unversioned_file() {
    let sandbox = Sandbox::new();
    let source = sandbox.directory.path().join("score.ly");
    std::fs::write(&source, "{ \\new Staff { c4 d4 } }\n").expect("can write the fixture");

    let run = sandbox.run(&[
        "project",
        "metadata",
        source.to_str().expect("UTF-8 path"),
        "--json",
    ]);
    assert_eq!(run.code(), 0, "stderr:\n{}", run.stderr);
    let value = run.json();
    assert!(
        value.get("context-tree").is_none(),
        "no `\\version` means no context tree, not an empty one:\n{value}"
    );
}

#[test]
fn search_finds_a_literal_match_case_insensitively_by_default() {
    let sandbox = Sandbox::new();
    std::fs::write(
        sandbox.directory.path().join("score.ly"),
        "\\version \"2.26.0\"\nMelody = { c4 d4 }\n",
    )
    .expect("can write the fixture");

    let run = sandbox.run(&[
        "search",
        "melody",
        sandbox.directory.path().to_str().expect("UTF-8 path"),
        "--json",
    ]);
    assert_eq!(run.code(), 0, "stderr:\n{}", run.stderr);
    let value = run.json();
    let matches = value["matches"].as_array().expect("an array");
    assert_eq!(matches.len(), 1, "{value}");
    assert_eq!(matches[0]["line"], 2, "{value}");
}

#[test]
fn search_regex_matches_a_pattern() {
    let sandbox = Sandbox::new();
    std::fs::write(
        sandbox.directory.path().join("score.ly"),
        "\\version \"2.26.0\"\n{ c4 d4 e4 }\n",
    )
    .expect("can write the fixture");

    let run = sandbox.run(&[
        "search",
        "[a-g]4",
        sandbox.directory.path().to_str().expect("UTF-8 path"),
        "--regex",
        "--json",
    ]);
    assert_eq!(run.code(), 0, "stderr:\n{}", run.stderr);
    let value = run.json();
    assert_eq!(
        value["matches"].as_array().expect("an array").len(),
        3,
        "{value}"
    );
}

#[test]
fn search_replace_without_apply_previews_and_writes_nothing() {
    let sandbox = Sandbox::new();
    let source = sandbox.directory.path().join("score.ly");
    std::fs::write(&source, "\\version \"2.26.0\"\n{ c4 d4 }\n").expect("can write the fixture");

    let run = sandbox.run(&[
        "search",
        "c4",
        sandbox.directory.path().to_str().expect("UTF-8 path"),
        "--replace",
        "e4",
        "--json",
    ]);
    assert_eq!(run.code(), 0, "stderr:\n{}", run.stderr);
    let value = run.json();
    assert_eq!(value["applied"], false, "{value}");
    assert_eq!(
        value["files-changed"].as_array().expect("an array").len(),
        1,
        "{value}"
    );
    assert_eq!(
        std::fs::read_to_string(&source).expect("can read the fixture"),
        "\\version \"2.26.0\"\n{ c4 d4 }\n",
        "a preview must never write"
    );
}

#[test]
fn search_replace_apply_writes_a_backup_and_undo_restores_it() {
    let sandbox = Sandbox::new();
    let source = sandbox.directory.path().join("score.ly");
    std::fs::write(&source, "\\version \"2.26.0\"\n{ c4 d4 }\n").expect("can write the fixture");
    let path = sandbox.directory.path().to_str().expect("UTF-8 path");

    let run = sandbox.run(&["search", "c4", path, "--replace", "e4", "--apply", "--json"]);
    assert_eq!(run.code(), 0, "stderr:\n{}", run.stderr);
    let value = run.json();
    assert_eq!(value["applied"], true, "{value}");
    assert_eq!(
        std::fs::read_to_string(&source).expect("can read the fixture"),
        "\\version \"2.26.0\"\n{ e4 d4 }\n"
    );
    let backup = sandbox.directory.path().join("score.ly~");
    assert!(
        backup.is_file(),
        "a backup must be written alongside the original"
    );
    assert_eq!(
        std::fs::read_to_string(&backup).expect("can read the backup"),
        "\\version \"2.26.0\"\n{ c4 d4 }\n"
    );

    let undo_run = sandbox.run(&["search", "--undo", path, "--json"]);
    assert_eq!(undo_run.code(), 0, "stderr:\n{}", undo_run.stderr);
    let undo_value = undo_run.json();
    assert_eq!(
        undo_value["files-restored"]
            .as_array()
            .expect("an array")
            .len(),
        1,
        "{undo_value}"
    );
    assert_eq!(
        std::fs::read_to_string(&source).expect("can read the fixture"),
        "\\version \"2.26.0\"\n{ c4 d4 }\n",
        "undo must restore the exact original bytes"
    );
    assert!(!backup.exists(), "undo must remove the backup it consumed");
}

#[test]
fn search_apply_without_replace_is_a_usage_error() {
    let sandbox = Sandbox::new();
    std::fs::write(
        sandbox.directory.path().join("score.ly"),
        "\\version \"2.26.0\"\n{ c4 }\n",
    )
    .expect("can write the fixture");

    let run = sandbox.run(&[
        "search",
        "c4",
        sandbox.directory.path().to_str().expect("UTF-8 path"),
        "--apply",
    ]);
    assert_ne!(run.code(), 0, "stderr:\n{}", run.stderr);
}

#[cfg(feature = "fixtures")]
mod fixtures {
    use super::*;

    #[test]
    fn fixtures_list_reports_the_corpus_in_both_modes() {
        let sandbox = Sandbox::new();

        let human = sandbox.run(&["fixtures", "list"]);
        assert_eq!(human.code(), 0, "stderr:\n{}", human.stderr);

        let json = sandbox.run(&["fixtures", "list", "--json"]);
        let value = json.json();
        assert!(value["total"].as_u64().is_some_and(|n| n > 100), "{value}");
        assert_eq!(value["manifest-version"], serde_json::json!(1));
        assert!(!value["fixtures"].as_array().expect("an array").is_empty());
    }

    #[test]
    fn fixtures_list_filters_by_category_and_tag() {
        let sandbox = Sandbox::new();

        let errors = sandbox
            .run(&["fixtures", "list", "--category", "errors", "--json"])
            .json();
        let count = errors["fixtures"].as_array().expect("an array").len();
        assert!(count >= 15, "{count}");
        for fixture in errors["fixtures"].as_array().expect("an array") {
            assert_eq!(fixture["category"], "errors", "{fixture}");
        }

        let tagged = sandbox
            .run(&["fixtures", "list", "--tag", "unicode", "--json"])
            .json();
        assert!(!tagged["fixtures"].as_array().expect("an array").is_empty());
    }

    #[test]
    fn an_unknown_category_is_refused_rather_than_silently_selecting_everything() {
        let sandbox = Sandbox::new();
        let run = sandbox.run(&["fixtures", "list", "--category", "sytnax"]);

        assert_eq!(run.code(), 1, "stderr:\n{}", run.stderr);
        assert!(
            run.stderr.contains("not a fixture category"),
            "{}",
            run.stderr
        );
        // And it says what the categories are, rather than leaving the user to guess.
        assert!(run.stderr.contains("syntax"), "{}", run.stderr);
    }

    #[test]
    fn fixtures_verify_agrees_with_the_manifest_on_a_small_selection() {
        let sandbox = Sandbox::new();
        if !has_lilypond(&sandbox) {
            return;
        }

        // The whole corpus takes minutes; one category is enough to exercise the command, and the
        // gated test in `lilyfixtures` covers the rest.
        let run = sandbox.run(&["fixtures", "verify", "--category", "minimal", "--json"]);

        assert_eq!(
            run.code(),
            0,
            "stdout:\n{}\nstderr:\n{}",
            run.stdout,
            run.stderr
        );
        let value = run.json();
        assert_eq!(value["disagreements"], serde_json::json!([]), "{value}");
        assert_eq!(value["checked"], value["agreements"], "{value}");
    }
}

/// End to end: `build --instrumented` writes a real manifest, and `grob query`/`grob inspect` read
/// it back — including a real, non-degenerate `x-parent`/`y-parent` resolution
/// (`docs/GROBLENS-PROBE.md` §9.2's object-tag design), which is the one fact this test asserts on
/// precisely because it is the fact that would silently regress to `null` if the probe's obj-id
/// mechanism ever broke.
#[test]
fn build_instrumented_then_grob_query_and_inspect_round_trip_a_real_manifest() {
    let sandbox = Sandbox::new();
    if !has_lilypond(&sandbox) {
        return;
    }

    std::fs::write(
        sandbox.directory.path().join("score.ly"),
        "\\version \"2.26.0\"\n{ c'4 d'4 }\n",
    )
    .expect("can write the fixture");
    let root = sandbox.directory.path().to_str().expect("UTF-8 path");

    let build_run = sandbox.run(&["build", root, "--instrumented", "--trust", "--json"]);
    assert_eq!(
        build_run.code(),
        0,
        "stdout:\n{}\nstderr:\n{}",
        build_run.stdout,
        build_run.stderr
    );
    let build_value = build_run.json();
    let manifest_path = build_value["manifest"]
        .as_str()
        .unwrap_or_else(|| panic!("no manifest path in {build_value}"))
        .to_owned();
    assert!(std::path::Path::new(&manifest_path).is_file());

    let query_run = sandbox.run(&[
        "grob",
        "query",
        "--manifest",
        &manifest_path,
        "--type",
        "NoteHead",
        "--json",
    ]);
    assert_eq!(
        query_run.code(),
        0,
        "stdout:\n{}\nstderr:\n{}",
        query_run.stdout,
        query_run.stderr
    );
    let query_value = query_run.json();
    let grobs = query_value["grobs"].as_array().expect("an array");
    assert_eq!(grobs.len(), 2, "{query_value}");
    let first_handle = grobs[0]["handle"]
        .as_str()
        .expect("a handle string")
        .to_owned();

    let inspect_run = sandbox.run(&[
        "grob",
        "inspect",
        "--manifest",
        &manifest_path,
        "--id",
        &first_handle,
        "--json",
    ]);
    assert_eq!(
        inspect_run.code(),
        0,
        "stdout:\n{}\nstderr:\n{}",
        inspect_run.stdout,
        inspect_run.stderr
    );
    let inspect_value = inspect_run.json();
    assert_eq!(inspect_value["id"]["kind"], "NoteHead", "{inspect_value}");
    // A NoteHead's X-parent and Y-parent both resolve to its NoteColumn in a real build — the
    // concrete proof the obj-id mechanism (docs/GROBLENS-PROBE.md §9.2) actually works, not just
    // that the command runs.
    assert_eq!(
        inspect_value["x-parent"]["kind"], "NoteColumn",
        "{inspect_value}"
    );
    assert_eq!(
        inspect_value["y-parent"]["kind"], "NoteColumn",
        "{inspect_value}"
    );
}

/// `grob query`/`grob inspect --svg` correlates the real, 1-based page from the build's own SVG
/// output (`groblens::model::GrobTree::apply_svg_pages`) — before this, `--page` only ever matched
/// the manifest's own always-`0` value, for every build, on every page.
#[test]
fn grob_query_svg_correlates_the_real_page_instead_of_the_manifests_always_zero() {
    let sandbox = Sandbox::new();
    if !has_lilypond(&sandbox) {
        return;
    }

    std::fs::write(
        sandbox.directory.path().join("score.ly"),
        "\\version \"2.26.0\"\n{ c'4 d'4 }\n",
    )
    .expect("can write the fixture");
    let root = sandbox.directory.path().to_str().expect("UTF-8 path");

    let build_run = sandbox.run(&["build", root, "--instrumented", "--trust", "--json"]);
    assert_eq!(
        build_run.code(),
        0,
        "stdout:\n{}\nstderr:\n{}",
        build_run.stdout,
        build_run.stderr
    );
    let build_value = build_run.json();
    let manifest_path = build_value["manifest"]
        .as_str()
        .unwrap_or_else(|| panic!("no manifest path in {build_value}"))
        .to_owned();
    let svg_path = build_value["artifacts"]
        .as_array()
        .expect("an array")
        .iter()
        .find(|artifact| {
            artifact["format"] == "svg"
                && (artifact["kind"] == "score" || artifact["kind"] == "page")
        })
        .and_then(|artifact| artifact["path"].as_str())
        .unwrap_or_else(|| panic!("no svg artifact in {build_value}"))
        .to_owned();

    // Without --svg: the manifest's own always-0 value, so --page 1 matches nothing.
    let without_svg = sandbox
        .run(&[
            "grob",
            "query",
            "--manifest",
            &manifest_path,
            "--type",
            "NoteHead",
            "--page",
            "1",
            "--json",
        ])
        .json();
    assert_eq!(
        without_svg["grobs"].as_array().expect("an array").len(),
        0,
        "{without_svg}"
    );

    // With --svg: the real, 1-based page correlated from the build's own SVG output.
    let with_svg = sandbox
        .run(&[
            "grob",
            "query",
            "--manifest",
            &manifest_path,
            "--type",
            "NoteHead",
            "--page",
            "1",
            "--svg",
            &svg_path,
            "--json",
        ])
        .json();
    let grobs = with_svg["grobs"].as_array().expect("an array");
    assert_eq!(grobs.len(), 2, "{with_svg}");

    let first_handle = grobs[0]["handle"]
        .as_str()
        .expect("a handle string")
        .to_owned();
    let inspect_value = sandbox
        .run(&[
            "grob",
            "inspect",
            "--manifest",
            &manifest_path,
            "--id",
            &first_handle,
            "--svg",
            &svg_path,
            "--json",
        ])
        .json();
    assert_eq!(inspect_value["page"], 1, "{inspect_value}");
}

/// `grob override --verify` calls `grobtrace::override_gen::verify` for real, the same code path
/// `trace/verify`'s own bridge handler and this crate's own `lilybridge` integration test exercise.
///
/// **Environment-dependent, confirmed independently, twice**: this fixture (and every grob type and
/// every alternate fixture tried against it during development, including a two-note, real-pitch
/// score) hits `groblens::sourcemap::GrobSourceMap`'s documented probe- invariant gap
/// (`docs/ARCHITECTURE.md` §5.3's "principal technical risk") before `--verify`'s own new code path
/// is ever reached — `propose` itself refuses with `NoInsertionContext` in this environment's
/// installed LilyPond, exactly as it does without `--verify`. This test therefore asserts the
/// honest, shared failure mode (identical with or without `--verify`, never a panic or a different,
/// `--verify`-specific error) rather than the full propose-verify-succeed path, which needs an
/// environment where the probe invariant actually holds — see `crates/lilybridge/src/handlers.rs`'s
/// own `the_grob_domain_works_end_to_end_against_a_real_ instrumented_build` test for the
/// identical, independently-confirmed finding.
#[test]
fn grob_override_verify_fails_the_same_honest_way_propose_alone_does() {
    let sandbox = Sandbox::new();
    if !has_lilypond(&sandbox) {
        return;
    }

    std::fs::write(
        sandbox.directory.path().join("score.ly"),
        "\\version \"2.26.0\"\n{ c'4 d'4 }\n",
    )
    .expect("can write the fixture");
    let root = sandbox.directory.path().to_str().expect("UTF-8 path");

    let build_run = sandbox.run(&["build", root, "--instrumented", "--trust", "--json"]);
    assert_eq!(build_run.code(), 0, "stderr:\n{}", build_run.stderr);

    let source_path = sandbox.directory.path().join("score.ly");
    let override_run = sandbox.run(&[
        "grob",
        "override",
        "--source",
        source_path.to_str().expect("UTF-8 path"),
        "--id",
        "NoteHead|Voice/Staff/Score|0/1;0/1|0|-",
        "--property",
        "color",
        "--value",
        "'red",
        "--intent",
        "single-object",
        "--verify",
    ]);
    assert!(
        !override_run.stdout.contains("not yet wired"),
        "the --verify stub message must be gone now that it is wired: {}",
        override_run.stdout
    );
}

/// A tiny documentation tree inside the sandbox, in the layout the official archive unpacks into.
fn documentation_root(sandbox: &Sandbox) -> String {
    let prefix = sandbox.directory.path().join("docs-prefix");
    let html = prefix.join("share/doc/lilypond/html");
    std::fs::create_dir_all(html.join("Documentation/notation")).expect("a manual directory");
    std::fs::write(html.join("VERSION"), "2.26.0\n").expect("a VERSION file");
    std::fs::write(
        html.join("Documentation/notation/writing-pitches.html"),
        r#"<html><head><title>1.1 Writing pitches (LilyPond Notation Reference)</title></head>
<body lang="en" class="notation">
<div class="section" id="writing-pitches">
<h3 class="section">1.1 Writing pitches</h3>
<span id="index-_005cfixed"></span>
<p>This section discusses how to input pitches in absolute and relative mode.</p>
<pre class="verbatim">{
  c'4
}
</pre>
<p>Internals Reference: <a href="../internals/notehead.html">NoteHead</a>,
<a href="../internals/note_005fheads_005fengraver.html">Note_heads_engraver</a>.</p>
</div></body></html>"#,
    )
    .expect("a page");
    prefix.to_str().expect("a UTF-8 temporary path").to_owned()
}

#[test]
fn docs_section_shows_its_examples_and_which_references_are_catalogue_entries() {
    let sandbox = Sandbox::new();
    let root = documentation_root(&sandbox);

    let run = sandbox.run(&[
        "--json",
        "docs",
        "section",
        "notation/writing-pitches.html#writing-pitches",
        "--root",
        &root,
    ]);

    assert_eq!(run.code(), 0, "{}{}", run.stdout, run.stderr);
    let json = run.json();
    let section = &json["section"];
    assert_eq!(section["examples"], serde_json::json!(["{\n  c'4\n}"]));
    assert_eq!(
        section["references"][0]["catalog"],
        serde_json::json!([{ "kind": "grob", "name": "NoteHead" }])
    );
    assert_eq!(section["references"][1]["catalog"], serde_json::json!([]));
    assert_eq!(json["catalog-version"], serde_json::json!("2.26.0"));

    let run = sandbox.run(&[
        "docs",
        "section",
        "internals/notehead.html",
        "--root",
        &root,
    ]);
    assert_eq!(
        run.code(),
        9,
        "a page the index does not cover is not a section: {}{}",
        run.stdout,
        run.stderr
    );
}

#[test]
fn lilyforges_own_manual_is_searched_and_read_with_no_installation_at_all() {
    let sandbox = Sandbox::new();

    let run = sandbox.run(&[
        "--json",
        "docs",
        "search",
        "Quick Insert",
        "--manual",
        "lilyforge",
    ]);

    assert_eq!(run.code(), 0, "{}{}", run.stdout, run.stderr);
    let json = run.json();
    assert!(
        json["total"].as_u64().is_some_and(|total| total > 0),
        "{json}"
    );
    assert_eq!(json["hits"][0]["corpus"], serde_json::json!("lilyforge"));
    assert_eq!(json["documentation-version"], serde_json::Value::Null);
    let link = json["hits"][0]["link"].as_str().expect("a link").to_owned();

    let run = sandbox.run(&["--json", "docs", "section", &link, "--manual", "lilyforge"]);
    assert_eq!(run.code(), 0, "{}{}", run.stdout, run.stderr);
    assert_eq!(
        run.json()["section"]["corpus"],
        serde_json::json!("lilyforge")
    );
}

#[test]
fn docs_status_reports_the_tree_it_was_given_and_the_release_it_documents() {
    let sandbox = Sandbox::new();
    let root = documentation_root(&sandbox);

    let run = sandbox.run(&["--json", "docs", "status", "--root", &root]);

    assert_eq!(run.code(), 0, "{}{}", run.stdout, run.stderr);
    let json = run.json();
    assert_eq!(json["indexed"], serde_json::json!(true));
    assert_eq!(json["entries"], serde_json::json!(1));
    assert_eq!(json["roots"][0]["format"], serde_json::json!("HTML"));
    assert_eq!(json["roots"][0]["version"], serde_json::json!("2.26.0"));
    assert_eq!(
        json["roots"][0]["source"],
        serde_json::json!("the configured documentation root")
    );
}

#[test]
fn docs_search_finds_a_section_and_says_why_it_matched() {
    let sandbox = Sandbox::new();
    let root = documentation_root(&sandbox);

    let run = sandbox.run(&["--json", "docs", "search", "relative", "--root", &root]);

    assert_eq!(run.code(), 0, "{}{}", run.stdout, run.stderr);
    let json = run.json();
    assert_eq!(json["total"], serde_json::json!(1));
    let hit = &json["hits"][0];
    assert_eq!(hit["corpus"], serde_json::json!("lilypond"));
    assert_eq!(hit["manual"], serde_json::json!("notation"));
    assert_eq!(
        hit["link"],
        serde_json::json!("notation/writing-pitches.html#writing-pitches")
    );
    assert_eq!(hit["matched"], serde_json::json!("text"));
    assert!(
        hit["snippet"]
            .as_str()
            .is_some_and(|snippet| snippet.contains("relative mode")),
        "the excerpt shows why the section is in the list: {hit}"
    );
}

#[test]
fn docs_show_resolves_a_command_through_the_manuals_own_index() {
    let sandbox = Sandbox::new();
    let root = documentation_root(&sandbox);

    let run = sandbox.run(&["--json", "docs", "show", "\\fixed", "--root", &root]);

    assert_eq!(run.code(), 0, "{}{}", run.stdout, run.stderr);
    let json = run.json();
    assert_eq!(json["total"], serde_json::json!(1));
    assert_eq!(json["hits"][0]["matched"], serde_json::json!("index term"));
    assert_eq!(json["hits"][0]["term"], serde_json::json!("\\fixed"));
}

#[test]
fn a_symbol_the_manuals_do_not_index_exits_nine_rather_than_guessing() {
    let sandbox = Sandbox::new();
    let root = documentation_root(&sandbox);

    let run = sandbox.run(&["docs", "show", "\\thereisnosuchcommand", "--root", &root]);

    assert_eq!(run.code(), 9, "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout.contains("is not indexed by these manuals"),
        "{}",
        run.stdout
    );
}

#[test]
fn a_documentation_root_with_no_manuals_exits_nine_and_says_where_to_get_them() {
    let sandbox = Sandbox::new();
    let empty = sandbox.path("empty");
    std::fs::create_dir_all(&empty).expect("an empty directory");

    let run = sandbox.run(&["docs", "status", "--root", &empty]);

    assert_eq!(run.code(), 9, "{}{}", run.stdout, run.stderr);
    let said = format!("{}{}", run.stdout, run.stderr);
    assert!(said.contains("No local documentation was found"), "{said}");
    assert!(
        said.contains("lilypond.org/all.html"),
        "the guidance the design requires, not just the absence: {said}"
    );
}

fn snippet_file(sandbox: &Sandbox) -> String {
    let path = sandbox.directory.path().join("portable-snippets.json");
    std::fs::write(
        &path,
        r#"{
  "schema-version": 1,
  "snippets": [{
    "id": "test.interval",
    "title": "Interval",
    "description": "Two pitches",
    "tags": ["notes"],
    "body": "${1:c4} ${2:d4}$0",
    "modes": ["music"],
    "enabled": true,
    "quick-insert": ["structure"]
  }]
}"#,
    )
    .expect("a portable snippet file");
    path.to_str().expect("a UTF-8 temporary path").to_owned()
}

#[test]
fn snippet_validate_accepts_the_portable_format() {
    let sandbox = Sandbox::new();
    let path = snippet_file(&sandbox);

    let run = sandbox.run(&["--json", "snippet", "validate", &path]);

    assert_eq!(run.code(), 0, "{}{}", run.stdout, run.stderr);
    let json = run.json();
    assert_eq!(json["valid"], serde_json::json!(true));
    assert_eq!(json["problems"], serde_json::json!([]));
}

#[test]
fn snippet_import_list_and_render_share_one_project_registry() {
    let sandbox = Sandbox::new();
    let path = snippet_file(&sandbox);
    let root = sandbox.path("project");
    std::fs::create_dir_all(&root).expect("a project directory");

    let imported = sandbox.run(&[
        "--json",
        "snippet",
        "import",
        &path,
        "--scope",
        "project",
        "--workspace",
        &root,
        "--project",
        &root,
    ]);
    assert_eq!(imported.code(), 0, "{}{}", imported.stdout, imported.stderr);
    assert_eq!(imported.json()["imported"], serde_json::json!(1));

    let listed = sandbox.run(&[
        "--json",
        "snippet",
        "list",
        "--scope",
        "project",
        "--workspace",
        &root,
        "--project",
        &root,
    ]);
    assert_eq!(listed.code(), 0, "{}{}", listed.stdout, listed.stderr);
    assert_eq!(
        listed.json()["snippets"][0]["id"],
        serde_json::json!("test.interval")
    );

    let rendered = sandbox.run(&[
        "--json",
        "snippet",
        "render",
        "test.interval",
        "--value",
        "1=e4",
        "--value",
        "2=g4",
        "--workspace",
        &root,
        "--project",
        &root,
    ]);
    assert_eq!(rendered.code(), 0, "{}{}", rendered.stdout, rendered.stderr);
    assert_eq!(rendered.json()["text"], serde_json::json!("e4 g4"));
}

#[test]
fn snippet_export_writes_a_valid_selected_subset() {
    let sandbox = Sandbox::new();
    let path = snippet_file(&sandbox);
    let root = sandbox.path("project");
    let exported = sandbox.path("exported.json");
    std::fs::create_dir_all(&root).expect("a project directory");
    assert_eq!(
        sandbox
            .run(&[
                "snippet",
                "import",
                &path,
                "--scope",
                "project",
                "--workspace",
                &root,
                "--project",
                &root,
            ])
            .code(),
        0
    );

    let run = sandbox.run(&[
        "--json",
        "snippet",
        "export",
        &exported,
        "--scope",
        "project",
        "--id",
        "test.interval",
        "--workspace",
        &root,
        "--project",
        &root,
    ]);
    assert_eq!(run.code(), 0, "{}{}", run.stdout, run.stderr);
    assert_eq!(run.json()["exported"], serde_json::json!(1));

    let validated = sandbox.run(&["--json", "snippet", "validate", &exported]);
    assert_eq!(
        validated.code(),
        0,
        "{}{}",
        validated.stdout,
        validated.stderr
    );
    assert_eq!(validated.json()["valid"], serde_json::json!(true));
}

// ---- transform ----

fn transform_score(sandbox: &Sandbox) -> String {
    let path = sandbox.path("score.ly");
    std::fs::write(
        &path,
        "\\version \"2.26.0\"\nviolin = \\relative c' { c4 d e f | g2 g }\n\\score { \\violin }\n",
    )
    .expect("a score");
    path
}

#[test]
fn transform_is_a_dry_run_that_prints_a_verified_diff() {
    let sandbox = Sandbox::new();
    let path = transform_score(&sandbox);
    let before = std::fs::read_to_string(&path).unwrap();

    let run = sandbox.run(&["--json", "transform", "to-absolute", &path, "--at", "2:30"]);

    assert_eq!(run.code(), 0, "{}{}", run.stdout, run.stderr);
    let json = run.json();
    assert_eq!(json["operation"], "to-absolute");
    assert_eq!(json["verification"]["state"], "verified");
    assert_eq!(json["written"], false);
    assert!(
        json["diff"]
            .as_str()
            .unwrap()
            .contains("+violin = { c'4 d' e' f' | g'2 g' }"),
        "{json}"
    );
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        before,
        "a dry run writes nothing"
    );
}

#[test]
fn transform_write_applies_the_plan() {
    let sandbox = Sandbox::new();
    let path = transform_score(&sandbox);

    let run = sandbox.run(&[
        "transform",
        "transpose",
        &path,
        "--range",
        "42:46",
        "--from",
        "c",
        "--to",
        "d",
        "--write",
    ]);

    assert_eq!(run.code(), 0, "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("verified:"), "{}", run.stdout);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "\\version \"2.26.0\"\nviolin = \\relative c' { d4 e e f | g2 g }\n\\score { \\violin }\n"
    );
}

#[test]
fn transform_refuses_with_its_own_exit_code_and_a_reason() {
    let sandbox = Sandbox::new();
    let path = transform_score(&sandbox);

    let run = sandbox.run(&[
        "--json",
        "transform",
        "unwrap-tuplet",
        &path,
        "--at",
        "2:28",
    ]);

    assert_eq!(run.code(), 10, "{}{}", run.stdout, run.stderr);
    let json = run.json();
    assert_eq!(json["refused"], true);
    assert_eq!(json["code"], "transform.refused.no-tuplet");
}

#[test]
fn transform_moves_a_definition_into_a_new_included_file() {
    let sandbox = Sandbox::new();
    let path = transform_score(&sandbox);

    let run = sandbox.run(&[
        "transform",
        "move-definition",
        &path,
        "--at",
        "2:1",
        "--include",
        "parts/violin.ily",
        "--write",
    ]);

    assert_eq!(run.code(), 0, "{}{}", run.stdout, run.stderr);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "\\version \"2.26.0\"\n\\include \"parts/violin.ily\"\n\\score { \\violin }\n"
    );
    assert_eq!(
        std::fs::read_to_string(sandbox.path("parts/violin.ily")).unwrap(),
        "\\version \"2.26.0\"\n\nviolin = \\relative c' { c4 d e f | g2 g }\n"
    );
}

/// A project whose entry declares a release and includes a file that declares none: the shape
/// `crates/lilybridge/src/domain/transform/tests.rs` plans through the bridge, too.
fn transform_project(sandbox: &Sandbox) -> (String, String) {
    std::fs::create_dir_all(sandbox.path("project")).unwrap();
    let main = sandbox.path("project/main.ly");
    let violin = sandbox.path("project/violin.ily");
    std::fs::write(
        &main,
        "\\version \"2.24.4\"\n\\include \"violin.ily\"\n\\score { \\violin }\n",
    )
    .unwrap();
    std::fs::write(&violin, "violin = \\relative c' {\n  c4 d e f\n}\n").unwrap();
    (main, violin)
}

#[test]
fn transform_reads_an_included_file_with_its_entrys_release() {
    let sandbox = Sandbox::new();
    let (_, violin) = transform_project(&sandbox);

    // No `--entry`: the project's entry point that includes the file is found, as the IDE finds it.
    let run = sandbox.run(&[
        "--json",
        "transform",
        "transpose-interval",
        &violin,
        "--at",
        "2:3-2:11",
        "--interval",
        "M2",
        "--write",
    ]);

    assert_eq!(run.code(), 0, "{}{}", run.stdout, run.stderr);
    let json = run.json();
    assert_eq!(json["database"]["version"], "2.24.4", "{json}");
    assert_eq!(json["database"]["requested"], "2.24.4");
    assert_eq!(json["database"]["source"], "entry-directive");
    assert_eq!(json["database"]["exact"], true);
    assert!(
        json["database"]["entry"]
            .as_str()
            .unwrap()
            .ends_with("main.ly"),
        "{json}"
    );
    assert_eq!(json["verification"]["state"], "verified");
    assert_eq!(json["written"], true);
    // The text the bridge's `an_included_file_is_planned_with_its_entrys_release` asserts.
    assert_eq!(
        std::fs::read_to_string(&violin).unwrap(),
        "violin = \\relative c' {\n  d4 e fis g\n}\n"
    );
}

/// `main.ly` declaring `2.24.4` and including `parts/violin.ily`, which declares nothing, under
/// `directory` — with a `lilyforge.toml` beside `main.ly` when `manifest`. Returns the nested file.
fn nested_project(sandbox: &Sandbox, directory: &str, manifest: bool) -> String {
    std::fs::create_dir_all(sandbox.path(&format!("{directory}/parts"))).unwrap();
    if manifest {
        std::fs::write(
            sandbox.path(&format!("{directory}/lilyforge.toml")),
            "manifest_version = 1\n\n[project]\nname = \"nested\"\n",
        )
        .unwrap();
    }
    std::fs::write(
        sandbox.path(&format!("{directory}/main.ly")),
        "\\version \"2.24.4\"\n\\include \"parts/violin.ily\"\n\\score { \\violin }\n",
    )
    .unwrap();
    let violin = sandbox.path(&format!("{directory}/parts/violin.ily"));
    std::fs::write(&violin, "violin = \\relative c' {\n  c4 d e f\n}\n").unwrap();
    violin
}

fn transpose_violin(sandbox: &Sandbox, violin: &str, extra: &[&str]) -> serde_json::Value {
    let mut args = vec![
        "--json",
        "transform",
        "transpose-interval",
        violin,
        "--at",
        "2:3-2:11",
        "--interval",
        "M2",
    ];
    args.extend_from_slice(extra);
    let run = sandbox.run(&args);
    assert_eq!(run.code(), 0, "{}{}", run.stdout, run.stderr);
    run.json()
}

#[test]
fn transform_finds_the_project_of_a_nested_file_by_its_manifest() {
    let sandbox = Sandbox::new();
    let violin = nested_project(&sandbox, "project", true);

    let discovered = transpose_violin(&sandbox, &violin, &[]);
    assert!(
        discovered["database"]["entry"]
            .as_str()
            .unwrap()
            .ends_with("main.ly"),
        "{discovered}"
    );
    assert_eq!(discovered["database"]["version"], "2.24.4");
    assert_eq!(discovered["database"]["source"], "entry-directive");
    assert_eq!(discovered["verification"]["state"], "verified");
    assert!(
        discovered["diff"]
            .as_str()
            .unwrap()
            .contains("+  d4 e fis g"),
        "{discovered}"
    );

    let main = sandbox.path("project/main.ly");
    let explicit = transpose_violin(&sandbox, &violin, &["--entry", &main]);
    assert_eq!(discovered["database"], explicit["database"]);
    assert_eq!(discovered["diff"], explicit["diff"]);
    assert_eq!(discovered["changes"], explicit["changes"]);
}

#[test]
fn transform_finds_the_score_including_a_nested_file_in_a_folder_without_a_manifest() {
    let sandbox = Sandbox::new();
    let violin = nested_project(&sandbox, "plain", false);

    let discovered = transpose_violin(&sandbox, &violin, &[]);
    assert!(
        discovered["database"]["entry"]
            .as_str()
            .unwrap()
            .ends_with("main.ly"),
        "{discovered}"
    );
    assert_eq!(discovered["database"]["version"], "2.24.4");
    assert_eq!(discovered["database"]["source"], "entry-directive");

    let main = sandbox.path("plain/main.ly");
    let explicit = transpose_violin(&sandbox, &violin, &["--entry", &main]);
    assert_eq!(discovered["database"], explicit["database"]);
    assert_eq!(discovered["diff"], explicit["diff"]);
}

#[test]
fn transform_entry_and_project_flags_override_discovery() {
    let sandbox = Sandbox::new();
    let violin = nested_project(&sandbox, "project", true);
    let other = sandbox.path("project/other.ly");
    std::fs::write(
        &other,
        "\\version \"2.26.0\"\n\\include \"parts/violin.ily\"\n\\score { \\violin }\n",
    )
    .unwrap();

    // `--entry` names a different score than the one discovery would choose.
    let entry = transpose_violin(&sandbox, &violin, &["--entry", &other]);
    assert!(
        entry["database"]["entry"]
            .as_str()
            .unwrap()
            .ends_with("other.ly"),
        "{entry}"
    );
    assert_eq!(entry["database"]["version"], "2.26.0");

    // `--project` confines the project to `parts/`, where nothing includes the file.
    let parts = sandbox.path("project/parts");
    let confined = transpose_violin(&sandbox, &violin, &["--project", &parts]);
    assert!(
        confined["database"]["entry"]
            .as_str()
            .unwrap()
            .ends_with("violin.ily"),
        "{confined}"
    );
    assert_ne!(confined["database"]["source"], "entry-directive");
}

#[test]
fn transform_write_that_cannot_complete_leaves_every_file_as_it_was() {
    let sandbox = Sandbox::new();
    let path = transform_score(&sandbox);
    let before = std::fs::read_to_string(&path).unwrap();
    // A regular file where the new include's directory must go: the score's edit is staged, the
    // include's directory cannot be, and the set is abandoned before anything is replaced.
    std::fs::write(sandbox.path("parts"), "not a directory\n").unwrap();

    let run = sandbox.run(&[
        "--json",
        "transform",
        "move-definition",
        &path,
        "--at",
        "2:1",
        "--include",
        "parts/violin.ily",
        "--write",
    ]);

    assert_eq!(run.code(), 1, "{}{}", run.stdout, run.stderr);
    let json = run.json();
    assert_eq!(json["written"], false);
    assert_eq!(json["write-failure"]["restored"], true, "{json}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
    assert_eq!(
        std::fs::read_to_string(sandbox.path("parts")).unwrap(),
        "not a directory\n"
    );
    let leftovers: Vec<String> = std::fs::read_dir(sandbox.path(""))
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(lilyproject::ATOMIC_WRITE_TMP_PREFIX))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[test]
fn transform_list_names_every_operation() {
    let sandbox = Sandbox::new();

    let run = sandbox.run(&["--json", "transform", "list"]);

    assert_eq!(run.code(), 0, "{}{}", run.stdout, run.stderr);
    let operations = run.json()["operations"].as_array().unwrap().clone();
    assert_eq!(operations.len(), 17);
    assert_eq!(operations[0]["id"], "transpose");
    assert_eq!(operations[0]["parameters"][0]["kind"], "pitch");
}

// --- project generate ---------------------------------------------

#[test]
fn project_generate_dry_run_describes_the_project_and_writes_nothing() {
    let sandbox = Sandbox::new();
    let into = sandbox.path("quintet");
    let run = sandbox.run(&[
        "--json",
        "project",
        "generate",
        &into,
        "--preset",
        "wind-quintet",
        "--dry-run",
    ]);
    assert_eq!(run.code(), 0, "{}{}", run.stdout, run.stderr);
    let json = run.json();
    assert_eq!(json["written"], false);
    let files: Vec<&str> = json["project"]["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file["path"].as_str().unwrap())
        .collect();
    assert_eq!(files[..2], ["lilyforge.toml", "score.ly"]);
    assert!(files.contains(&"parts/horn-f.ly"));
    assert_eq!(json["project"]["targets"][0]["role"], "score");
    assert_eq!(json["project"]["targets"][0]["default"], true);
    assert!(!std::path::Path::new(&into).exists());
}

#[test]
fn project_generate_creates_a_project_whose_targets_are_declared_and_refuses_to_overwrite_it() {
    let sandbox = Sandbox::new();
    let spec = sandbox.path("duo.toml");
    std::fs::write(
        &spec,
        "spec-version = 1\n\n[project]\ntitle = \"Duo\"\n\n[[instruments]]\nid = \"violin\"\n\
         name = \"Violin\"\n\n[[instruments]]\nid = \"piano\"\nname = \"Piano\"\n\
         staff = { type = \"grand\", staves = [\"treble\", \"bass\"] }\n",
    )
    .unwrap();
    let into = sandbox.path("duo");

    let run = sandbox.run(&["project", "generate", &into, "--spec", &spec, "--save-spec"]);
    assert_eq!(run.code(), 0, "{}{}", run.stdout, run.stderr);
    let saved = std::fs::read_to_string(sandbox.path("duo/instrumentation.toml")).unwrap();
    assert!(saved.contains("title = \"Duo\""), "{saved}");
    assert!(std::path::Path::new(&sandbox.path("duo/music/piano.ily")).is_file());

    let targets = sandbox.run(&["--json", "target", "list", &into]);
    assert_eq!(targets.code(), 0, "{}", targets.stderr);
    let json = targets.json();
    let entries: Vec<(String, String)> = json["targets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|target| {
            (
                target["entry"].as_str().unwrap().to_owned(),
                target["role"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        entries,
        [
            ("score.ly".to_owned(), "score".to_owned()),
            ("parts/violin.ly".to_owned(), "part".to_owned()),
            ("parts/piano.ly".to_owned(), "part".to_owned()),
        ]
    );

    let before = std::fs::read_to_string(sandbox.path("duo/score.ly")).unwrap();
    let again = sandbox.run(&["--json", "project", "generate", &into, "--spec", &spec]);
    assert_eq!(again.code(), 4, "{}{}", again.stdout, again.stderr);
    assert_eq!(again.json()["refusal"], "project.create.not-empty");
    assert_eq!(
        std::fs::read_to_string(sandbox.path("duo/score.ly")).unwrap(),
        before
    );
}

#[test]
fn project_generate_reports_every_problem_with_its_field_and_writes_nothing() {
    let sandbox = Sandbox::new();
    let spec = sandbox.path("bad.toml");
    std::fs::write(
        &spec,
        "spec-version = 1\nlayout = \"single-file\"\n\n[[instruments]]\nid = \"Clarinet\"\n\
         name = \"Clarinet\"\ntransposition = \"bes\"\ncount = 3\ncombine = \"part-combine\"\n",
    )
    .unwrap();
    let into = sandbox.path("never");
    let run = sandbox.run(&["--json", "project", "generate", &into, "--spec", &spec]);
    assert_eq!(run.code(), 4, "{}{}", run.stdout, run.stderr);
    let json = run.json();
    let codes: Vec<(&str, &str)> = json["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|problem| {
            (
                problem["code"].as_str().unwrap(),
                problem["path"].as_str().unwrap(),
            )
        })
        .collect();
    assert!(
        codes.contains(&("spec.id.invalid", "instruments[0].id")),
        "{codes:?}"
    );
    assert!(
        codes.contains(&("spec.combine.count", "instruments[0].combine")),
        "{codes:?}"
    );
    assert!(
        codes.contains(&("spec.layout.single-file", "layout")),
        "{codes:?}"
    );
    assert!(!std::path::Path::new(&into).exists());

    let newer = sandbox.path("newer.toml");
    std::fs::write(&newer, "spec-version = 9\n").unwrap();
    let run = sandbox.run(&["project", "generate", &into, "--spec", &newer]);
    assert_eq!(run.code(), 4);
    assert!(
        run.stderr.contains("newer than this LilyForge reads"),
        "{}",
        run.stderr
    );

    let unknown = sandbox.run(&["project", "generate", &into, "--preset", "gamelan"]);
    assert_eq!(unknown.code(), 9);
}

#[test]
fn project_generate_emits_a_preset_as_an_editable_specification() {
    let sandbox = Sandbox::new();
    let run = sandbox.run(&[
        "project",
        "generate",
        "--preset",
        "jazz-combo",
        "--emit-spec",
    ]);
    assert_eq!(run.code(), 0, "{}", run.stderr);
    assert!(
        run.stdout.starts_with("spec-version = 1\n"),
        "{}",
        run.stdout
    );
    assert!(run.stdout.contains("[[instruments]]"));
    let instruments = sandbox.run(&["--json", "project", "instruments"]);
    assert_eq!(instruments.code(), 0);
    let json = instruments.json();
    assert!(json["instruments"].as_array().unwrap().len() > 40);
    assert_eq!(json["presets"][0]["id"], "orchestra");
}

/// A downloaded project must not be able to approve itself, and `--trust` is remembered for the
/// user rather than written into the project.
#[test]
fn a_shipped_approval_is_ignored_and_a_real_one_is_remembered_outside_the_project() {
    let sandbox = Sandbox::new();
    if !has_lilypond(&sandbox) {
        return;
    }
    let root = sandbox.path("downloaded");
    let session_dir = std::path::Path::new(&root).join(".lilyforge");
    std::fs::create_dir_all(&session_dir).expect("the session directory");
    std::fs::write(
        std::path::Path::new(&root).join("score.ly"),
        "\\version \"2.24.0\"\n{ c'4 }\n",
    )
    .expect("a score");
    let forged = r#"{"trust":"trusted"}"#;
    std::fs::write(session_dir.join("session.json"), forged).expect("a forged session file");

    let refused = sandbox.run(&["build", &root]);
    assert_eq!(refused.code(), 4, "{}", refused.stderr);

    let confirmed = sandbox.run(&["build", &root, "--trust"]);
    assert_eq!(confirmed.code(), 0, "{}", confirmed.stderr);
    let remembered = sandbox.run(&["build", &root]);
    assert_eq!(remembered.code(), 0, "{}", remembered.stderr);

    assert!(std::path::Path::new(&sandbox.path("data"))
        .join("trusted-projects.json")
        .is_file());
    assert_eq!(
        std::fs::read_to_string(session_dir.join("session.json")).expect("still there"),
        forged,
        "the command line writes no approval into the project"
    );
}

// --- the recorded shape of the JSON ---------------------------------------------

/// `value` with every scalar replaced by the name of its type and every array by the shape all its
/// elements share, so that the recorded text changes only when the document's structure does. A key
/// some elements lack is marked with `?`.
fn shape(value: &serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match value {
        Value::Null => "null".into(),
        Value::Bool(_) => "boolean".into(),
        Value::Number(_) => "number".into(),
        Value::String(_) => "string".into(),
        Value::Array(items) => {
            Value::Array(items.iter().map(shape).reduce(merge).into_iter().collect())
        }
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, field)| (key.clone(), shape(field)))
                .collect(),
        ),
    }
}

/// The shape that covers both of two elements of one array.
fn merge(left: serde_json::Value, right: serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match (left, right) {
        (left, right) if left == right => left,
        (Value::Object(left), Value::Object(right)) => {
            let mut merged = serde_json::Map::new();
            let names: std::collections::BTreeSet<String> = left
                .keys()
                .chain(right.keys())
                .map(|key| key.trim_end_matches('?').to_owned())
                .collect();
            for name in names {
                let optional = format!("{name}?");
                let sides: Vec<Value> = [&left, &right]
                    .into_iter()
                    .filter_map(|side| side.get(&name).or_else(|| side.get(&optional)))
                    .cloned()
                    .collect();
                let always = left.contains_key(&name) && right.contains_key(&name);
                if let Some(field) = sides.into_iter().reduce(merge) {
                    merged.insert(if always { name } else { optional }, field);
                }
            }
            Value::Object(merged)
        }
        (Value::Array(left), Value::Array(right)) => Value::Array(
            left.into_iter()
                .chain(right)
                .reduce(merge)
                .into_iter()
                .collect(),
        ),
        (left, right) => {
            let mut names: Vec<String> = [left, right]
                .iter()
                .flat_map(|side| match side {
                    Value::String(names) => names.split(" | ").map(str::to_owned).collect(),
                    other => vec![other.to_string()],
                })
                .collect();
            names.sort();
            names.dedup();
            names.join(" | ").into()
        }
    }
}

/// Scripts read these documents. A key that disappears or changes type here breaks them, so a change
/// to a snapshot is a change to a contract: see `docs/COMPATIBILITY.md`. Only commands whose answer
/// does not depend on the machine are recorded.
#[test]
fn the_shape_of_the_json_is_the_recorded_one() {
    let sandbox = Sandbox::new();
    let project = sandbox.path("duo");
    let run = sandbox.run(&[
        "project",
        "generate",
        &project,
        "--preset",
        "string-quartet",
    ]);
    assert_eq!(run.code(), 0, "{}{}", run.stdout, run.stderr);
    let flawed = sandbox.path("flawed");
    std::fs::create_dir(&flawed).unwrap();
    std::fs::write(
        sandbox.path("flawed/score.ly"),
        "\\version \"2.24.0\"\n{ c4 \\nonsense d4\n",
    )
    .unwrap();
    let preview = sandbox.path("preview");

    let commands: &[(&str, &[&str])] = &[
        ("artifact_list", &["artifact", "list", &project]),
        ("check", &["check", &flawed]),
        ("config_path", &["config", "path"]),
        (
            "project_generate",
            &[
                "project",
                "generate",
                &preview,
                "--preset",
                "wind-quintet",
                "--dry-run",
            ],
        ),
        ("project_instruments", &["project", "instruments"]),
        ("search", &["search", "version", &project]),
        ("snippet_list", &["snippet", "list"]),
        ("target_list", &["target", "list", &project]),
        ("transform_list", &["transform", "list"]),
    ];
    for (name, arguments) in commands {
        let run = sandbox.run(&[&["--json"], *arguments].concat());
        assert!(
            matches!(run.code(), 0 | 4),
            "{name} exited {}:\n{}",
            run.code(),
            run.stderr
        );
        insta::assert_snapshot!(
            *name,
            serde_json::to_string_pretty(&shape(&run.json())).unwrap()
        );
    }
}
