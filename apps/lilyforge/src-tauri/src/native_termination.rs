// SPDX-License-Identifier: GPL-3.0-or-later

//! Route `AppKit` termination through the ordinary, cancelable window-close barrier (ADR-0014).
//!
//! The existing delegate is preserved, including its launch, URL and termination notifications.
//! A same-size subclass adds only `applicationShouldTerminate:`. Canceling `AppKit`'s request keeps
//! the ordinary run loop alive while the frontend flushes recovery and the session; the existing
//! `finish_shutdown`/`Destroyed` path ends the process after that barrier, without a nested modal
//! termination loop. No domain or persistence logic lives at this native boundary.

use std::sync::OnceLock;

use objc2::runtime::{AnyObject, ClassBuilder, Sel};
use objc2::{sel, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSApplicationTerminateReply};
use tauri::Manager as _;

static APP: OnceLock<tauri::AppHandle> = OnceLock::new();

/// Install once, on `AppKit`'s main thread, after Tauri has created its application delegate.
pub(crate) fn install(app: &tauri::AppHandle) -> anyhow::Result<()> {
    let main_thread = MainThreadMarker::new().ok_or_else(|| {
        anyhow::anyhow!("the termination barrier requires the AppKit main thread")
    })?;
    let application = NSApplication::sharedApplication(main_thread);
    let delegate = application
        .delegate()
        .ok_or_else(|| anyhow::anyhow!("Tauri did not install an application delegate"))?;
    let delegate_object: &AnyObject = (*delegate).as_ref();
    let original_class = delegate_object.class();
    let mut subclass = ClassBuilder::new(c"LilyForgeTerminationDelegate", original_class)
        .ok_or_else(|| anyhow::anyhow!("the termination delegate is already registered"))?;
    let callback: extern "C" fn(
        *mut AnyObject,
        Sel,
        *mut NSApplication,
    ) -> NSApplicationTerminateReply = should_terminate;
    // SAFETY: The selector's signature is exactly NSApplicationDelegate's documented method:
    // an Objective-C receiver, selector, non-null NSApplication and NSUInteger-backed reply.
    // No other inherited method is replaced and the subclass has no added instance variables.
    unsafe {
        subclass.add_method(sel!(applicationShouldTerminate:), callback);
    }
    let subclass = subclass.register();
    APP.set(app.clone())
        .map_err(|_| anyhow::anyhow!("the termination barrier is already installed"))?;
    // SAFETY: The delegate is retained for this call. On the main thread, during setup and
    // before user input, its class is changed to a direct subclass with identical instance size
    // and no ivars. All inherited methods retain their implementations and compatible signatures.
    // Tauri owns the same instance and keeps it alive for the application lifetime.
    let previous = unsafe { AnyObject::set_class(delegate_object, subclass) };
    anyhow::ensure!(
        std::ptr::eq(previous, original_class),
        "the application delegate changed during termination-barrier installation"
    );
    Ok(())
}

extern "C" fn should_terminate(
    _receiver: *mut AnyObject,
    _selector: Sel,
    _application: *mut NSApplication,
) -> NSApplicationTerminateReply {
    route_termination(|| {
        let app = APP
            .get()
            .ok_or_else(|| "the termination barrier is unavailable".to_owned())?;
        let Some(window) = app.get_webview_window("main") else {
            return Ok(false);
        };
        window.close().map_err(|error| error.to_string())?;
        Ok(true)
    })
}

fn route_termination(close: impl FnOnce() -> Result<bool, String>) -> NSApplicationTerminateReply {
    match close() {
        // The frontend owns the flush and final destruction. Repeated native quit requests are
        // also canceled; its existing closing guard joins them rather than starting another flush.
        Ok(true) => NSApplicationTerminateReply::TerminateCancel,
        Ok(false) => NSApplicationTerminateReply::TerminateNow,
        Err(error) => {
            tracing::error!(%error, "native termination canceled: could not request a safe close");
            NSApplicationTerminateReply::TerminateCancel
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_quit_is_canceled_after_requesting_the_close_barrier() {
        let mut requested = false;
        let reply = route_termination(|| {
            requested = true;
            Ok(true)
        });
        assert!(requested);
        assert_eq!(reply, NSApplicationTerminateReply::TerminateCancel);
    }

    #[test]
    fn a_failed_close_never_allows_an_unflushed_exit() {
        assert_eq!(
            route_termination(|| Err("window unavailable".to_owned())),
            NSApplicationTerminateReply::TerminateCancel
        );
    }

    #[test]
    fn no_window_can_finish_native_termination() {
        assert_eq!(
            route_termination(|| Ok(false)),
            NSApplicationTerminateReply::TerminateNow
        );
    }
}
