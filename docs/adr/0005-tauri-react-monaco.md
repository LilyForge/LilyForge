# ADR-0005 — Tauri v2, React, TypeScript and Monaco for the desktop IDE

**Status**: Accepted

## Context

`apps/lilyforge` is a cross-platform desktop application for macOS, Windows and Linux. Its
requirements are unusual in combination: a code editor of professional quality, an SVG score
viewer that stays fluid on 200-page documents with interactive overlays drawn on top, and a Rust
backend holding the entire domain model ([ADR-0004](0004-logic-in-rust.md)).

The editor requirement is heavy. Users expect multiple cursors, folding, minimap, find-and-replace
with regex, and full LSP integration — completion, hover, diagnostics, semantic tokens, code
actions, rename. Building that is a multi-year project on its own, so the real question is which
existing editor component to adopt and what that choice implies for the rest of the stack.

## Decision

Build the IDE on **Tauri v2**, with a **React + TypeScript (strict)** frontend and **Monaco** as
the editor component.

Tauri hosts the frontend in the platform's native webview and the domain logic in a genuine Rust
process, which matches the architecture rather than fighting it: the crates are linked directly
into the application binary and communicate over `lilybridge`
([ADR-0008](0008-lilybridge-boundary.md)) rather than over a socket to a separate server.

Monaco is bundled with the application. **No CDN, no network dependency** — required by non-goal 7
in [NON-GOALS.md](../NON-GOALS.md) and by the frontend hardening in
[ARCHITECTURE.md](../ARCHITECTURE.md) §11.

The LSP connection runs from Monaco through `lilybridge` to the in-process `lilyls` library, not
over stdio to a child process. `apps/lilyls-server` exists for third-party editors and is not used
by our own IDE.

## Alternatives considered

**Electron.** The best-supported option for a Monaco-based desktop editor, and the one VS Code
itself uses, so every rough edge is already known and solved. Rejected on two grounds. First,
bundling Chromium costs roughly 150 MB per install against Tauri's few megabytes, and ships a
browser engine we must then keep patched. Second and more important, the natural Electron
architecture puts application logic in Node, which is exactly the drift
[ADR-0004](0004-logic-in-rust.md) forbids; using Electron with a Rust backend means running a
separate process and reintroducing an IPC boundary anyway, at which point Electron's advantage is
only Chromium's consistency.

**A native Rust GUI — `egui` or `iced`.** Single language, no webview, no JavaScript toolchain,
and a clean fit with a Rust backend. Rejected because neither has an editor component of Monaco's
capability, so we would be writing the code editor ourselves — a project comparable in size to the
parser. Their text editing, accessibility support and platform integration are also well behind
what a daily-use editor needs.

**Qt, via C++ or Rust bindings.** Mature, native, excellent widget set, good accessibility.
Rejected for its licensing complexity in a permissively licensed project, the weight of its binding
layer, and again the absence of a Monaco-class editor component; QScintilla is capable but is not
in the same class for LSP integration.

**Web-only, served from a local process.** Would make the IDE reachable from a browser and
simplify distribution. Rejected: filesystem access, native file dialogs, watching, process
management and offline operation all become awkward or impossible, and "start a server to edit a
local file" is poor ergonomics for a desktop tool.

## Consequences

**Positive.**

- Small binaries and fast startup relative to Electron; no bundled browser engine to maintain.
- A genuine Rust backend in the same process as the domain crates, with no serialisation to a
  separate server for local calls.
- Familiar editor behaviour from day one, and an LSP integration path that is well-trodden.
- A large ecosystem of accessible React components, and TypeScript's type system to enforce the
  thin-frontend rule at the boundary via generated types.
- Tauri's security model — restrictive allowlist and CSP — aligns with the threat model in
  [ARCHITECTURE.md](../ARCHITECTURE.md) §11.

**Negative, and the first is the one that will actually hurt.**

- **Platform webview differences.** Tauri uses WKWebView on macOS, WebView2 on Windows and
  WebKitGTK on Linux. These are three different engines with different bugs, different SVG
  rendering performance and different CSS support, and the Linux one is the weakest. Every visual
  feature must be tested on all three, and SVG preview performance — the thing our overlays depend
  on — is exactly where they differ most.
- **A JavaScript toolchain dependency.** Node, Vite and npm enter the build from the shell, with
  their supply-chain surface, their version churn and their contribution to CI time. `cargo build`
  alone no longer produces the product.
- **Monaco is large and opinionated.** Bundling it costs megabytes and build complexity, its
  extension points are designed around VS Code's assumptions, and its LSP mapping is close to but
  not exactly the protocol — position encoding in particular must be negotiated deliberately
.
- **Two languages, two test frameworks, two sets of conventions**, and contributors who are
  comfortable in only one of them.
- **Tauri v2 is younger than Electron.** Fewer answered questions, a smaller plugin ecosystem, and
  a real chance of hitting bugs that nobody has hit before, particularly in packaging and
  auto-update, when the project is packaged.

## References

- [ADR-0004](0004-logic-in-rust.md) — what the frontend is not allowed to do.
- [ADR-0007](0007-svg-primary-backend.md) — why webview SVG performance matters so much.
- [ADR-0008](0008-lilybridge-boundary.md) — how the two halves communicate.
- [ARCHITECTURE.md](../ARCHITECTURE.md) §3.11, §11.
- The IDE and packaging.
