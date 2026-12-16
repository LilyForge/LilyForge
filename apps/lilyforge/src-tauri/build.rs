// SPDX-License-Identifier: GPL-3.0-or-later

//! Generates the code Tauri's own macros need from `tauri.conf.json`: window/bundle metadata and
//! the capabilities ACL under `capabilities/`.
//!
//! `app_manifest().commands([...])` names this crate's own `#[tauri::command]`s (`src/commands.rs`)
//! so Tauri v2's ACL autogenerates an `allow-<name>` permission for each. **A command added to
//! `src/commands.rs` and not added here has no permission to grant**, and the capability file
//! naming one fails the build — which is the right way round: the list below is the audit trail for
//! what this application can be permitted to do, and it is meant to be short enough to read.
//! Without this, `tauri_build::build()`'s default `AppManifest` declares no commands, no
//! application-level ACL manifest is emitted at all, and every IPC call — including this
//! application's own — is refused with `"not allowed. Plugin not found"` before the command body
//! runs. This is exactly the kind of thing that only surfaces once the transport actually runs
//! inside a real Tauri process: fixed here, proven by `tests/dispatch_pipeline.rs`.

// A build script runs before any `tracing` subscriber exists, so `cargo:warning=` on stdout —
// Cargo's own convention for surfacing build-script diagnostics — is the only place this can go,
// on the same precedent as `xtask::report`'s identical, narrowly scoped carve-out
// (`docs/CONVENTIONS.md` §10.2).
#[allow(clippy::print_stdout)]
fn main() {
    let attributes =
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(&[
            "dispatch_request",
            "cancel_request",
            "relaunch_in_safe_mode",
            "finish_shutdown",
            // Every name here becomes an `allow-<kebab-case>` permission the capability file must then
            // grant explicitly — which is the property that makes this list the audit trail for
            // what the shipped application can ask the operating system to do.
            "reveal_path",
            "open_external",
            "platform_capabilities",
            "check_for_update",
            "install_update",
            "cancel_update",
            "system_info",
            "save_diagnostic_report",
            "choose_save_path",
        ]));
    if let Err(error) = tauri_build::try_build(attributes) {
        println!("cargo:warning=tauri_build::try_build failed: {error}");
        std::process::exit(1);
    }
    give_test_binaries_the_common_controls_manifest();
}

/// Declare `ComCtl32` v6 for this crate's **test** binaries, as `tauri_build` already does for the
/// binary itself.
///
/// `tauri.conf.json` turns on Tauri's `common-controls-v6` feature, so the windowing code links
/// four `ComCtl32` exports that exist only in version 6 — `SetWindowSubclass`,
/// `RemoveWindowSubclass`, `DefSubclassProc` and `TaskDialogIndirect`. Windows hands a process
/// version 6 only when its manifest asks for that side-by-side assembly; without one it maps the
/// version 5 in `System32`, which exports none of them, and the loader kills the process before
/// `main` with `STATUS_ENTRYPOINT_NOT_FOUND` (0xc0000139) and no message of any kind.
///
/// `tauri_build::try_build` embeds that manifest, but into the *binary* target. An integration
/// test under `tests/` is its own executable and does not inherit it, which is why
/// `tests/dispatch_pipeline.rs` — which links the same Tauri — could never start on Windows while
/// the binary's own unit tests ran fine. Confirmed by reading the failing executable's import
/// table rather than inferred: it imports exactly those four names.
///
/// `rustc-link-arg-tests` is the symmetric hook to the `-bins` one Tauri uses, so this reaches
/// test executables and nothing else.
///
/// Keyed on the **target**, not the host: a build script is compiled for the machine doing the
/// building, so `cfg!(windows)` here would answer the wrong question on a cross-compile.
#[allow(clippy::print_stdout)]
fn give_test_binaries_the_common_controls_manifest() {
    let is_windows = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
    let is_msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if !is_windows || !is_msvc {
        return;
    }
    println!("cargo:rustc-link-arg-tests=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg-tests=/MANIFESTDEPENDENCY:type='win32' \
         name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' \
         publicKeyToken='6595b64144ccf1df' language='*'"
    );
}
