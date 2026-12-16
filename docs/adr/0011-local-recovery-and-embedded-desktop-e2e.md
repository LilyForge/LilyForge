# ADR-0011 — Rust-owned local recovery and feature-gated embedded desktop E2E

**Status**: Accepted

## Context

Dirty-close prompts cannot protect source after a crash or forced termination. Browser-owned
storage cannot provide the required atomic replacement, app-data ownership, fingerprinting or
corruption isolation. Desktop qualification also needs one provider across WKWebView, WebView2 and
WebKitGTK without exposing automation in release builds.

## Decision

Dirty buffers are protected by a versioned Rust service in `lilyproject`. TypeScript sends complete
Monaco snapshots and renders typed recovery choices; it does not decide identity, disk divergence
or persistence. The service writes one atomic JSON file per buffer plus a running/clean lifecycle
marker in app data. Recovery never saves source automatically. `--safe-mode` suppresses automatic
session/layout restoration while retaining core editing and recovery access.

Real desktop E2E uses `@wdio/tauri-service` with `tauri-plugin-wdio-webdriver`'s embedded provider.
The Rust dependency, server registration and custom-protocol E2E bundle are compiled only with the
`e2e` feature.

## Alternatives considered

- `localStorage`/IndexedDB: rejected because durability and corruption handling would belong to the
  webview and could not share Rust path/fingerprint contracts.
- one aggregate journal file: rejected because one malformed or torn resource could hide every
  buffer and unrelated files would contend on every edit.
- deltas: rejected because full snapshots fit documented bounds and avoid reconstruction chains.
- direct `tauri-driver`: retained only as a documented Windows/Linux fallback; it is not the one
  canonical cross-platform route and cannot drive macOS directly.

## Consequences

Recovery can be tested without UI and one bad entry does not reject siblings. The journal contains
sensitive source in app data and therefore needs strict size, retention and privacy rules. Full
snapshots use more I/O than deltas. E2E builds have a distinct feature surface and must never be
mistaken for release binaries. The embedded provider remains young and currently emits some noisy
legacy-driver diagnostics.

## References

- [Desktop recovery design](../DESKTOP-RECOVERY-DESIGN.md)
- [Tauri WebDriver testing](https://v2.tauri.app/develop/tests/webdriver/)
- [WebdriverIO Tauri testing](https://webdriver.io/docs/desktop-testing/tauri/)
- Crash recovery

