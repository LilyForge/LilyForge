# ADR-0014 — Route AppKit termination through the recovery barrier

## Status

Accepted. The real macOS quit/recovery pass is recorded in
prepackaging validation.

## Context

The desktop application protects dirty buffers on window close by flushing recovery, saving the
session and marking the shutdown clean before destroying the window. AppKit's native Quit action
also covers Command-Q, the Dock and Apple events. With the pinned Tauri 2.11.5/tao 0.35.3 it bypasses
the cancelable Rust exit events: tao's application delegate implements `applicationWillTerminate:`
but not `applicationShouldTerminate:`. The final debounced edit and clean marker are then unprotected.

[AppKit asks its delegate before termination](https://developer.apple.com/documentation/appkit/nsapplicationdelegate/applicationshouldterminate(_:)).
Canceling that request allows ordinary event processing to continue. The Rust bindings expose this
native boundary through unsafe Objective-C APIs, requiring a confined exception to the unsafe-code
convention.

## Decision

Only the desktop application's macOS `native_termination` module may use unsafe Rust, to install a
same-size subclass of the existing delegate with `applicationShouldTerminate:`. It adds no instance
variables and preserves every inherited delegate method. `objc2` and `objc2-app-kit`, already in the
Tauri dependency closure, provide typed signatures and runtime registration.

Native termination is canceled and routed to the existing window-close request. The frontend's
existing durable barrier and bounded failure policy remain authoritative; final window destruction
ends the process. A failure to request close cancels termination. No window allows native termination.
Installation failure prevents startup rather than silently restoring the unsafe quit path.

The application uses `deny(unsafe_code)` at its crate root, with one macOS-only module exemption.
Libraries retain `forbid(unsafe_code)`. Every unsafe operation documents its lifetime, ABI and
instance-layout invariants. This decision introduces no native domain logic or new IPC capability.

## Alternatives considered

- Replace the Quit menu with a custom command: covers its accelerator, but leaves Dock and Apple
  event termination outside the barrier.
- Return `NSTerminateLater`: AppKit enters a modal termination loop, which complicates delivery of
  the ordinary webview/IPC work that must complete. Cancel and close reuse the tested run loop.
- Replace the whole delegate: risks losing Tauri launch, URL, reopen and notification behavior.
- Modify or vendor tao: widens the maintenance and upgrade boundary for one local platform hook.

## Consequences

Native quit and window close share one persistence sequence and failure policy. No project file is
automatically saved; dirty source remains protected in the recovery journal.

The application now owns a small Objective-C runtime boundary and must revalidate it when Tauri's
delegate implementation changes. Tests must include native AppKit termination, not only a Rust
routing unit test. The module's one process-wide AppHandle remains retained until process exit.

## References

- [Recovery design](../DESKTOP-RECOVERY-DESIGN.md)
- [Source](../../apps/lilyforge/src-tauri/src/native_termination.rs)
- [objc2 class-changing invariants](https://docs.rs/objc2/0.6.4/objc2/runtime/struct.AnyObject.html#method.set_class)
- [Pinned tao delegate](https://docs.rs/crate/tao/0.35.3/source/src/platform_impl/macos/app_delegate.rs)
