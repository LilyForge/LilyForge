// SPDX-License-Identifier: MIT OR Apache-2.0

//! Hierarchical cooperative cancellation.
//!
//! **Owns**: [`CancellationToken`] and [`Cancelled`].
//!
//! **Does not own**: any policy about *when* to cancel. Debouncing, superseding one build with the
//! next, and abandoning analysis because the user typed again are decisions for `lilybuild`,
//! `lilyls` and `lilyparse`. This module provides the signal and nothing else.
//!
//! # Why this is not `tokio_util::sync::CancellationToken`
//!
//! `lilyparse` is synchronous. It checks for cancellation in the innermost loops of the lexer and
//! the parser, on a plain thread, with no async runtime anywhere in the process — the CLI's
//! `lilyforge fmt` is exactly that shape. A token whose polling path required a runtime context, or
//! whose mere existence pulled `tokio` into the dependency closure of anyone who wanted only a
//! parser, would be the wrong primitive. So the token is built on
//! [`AtomicBool`], is available with `--no-default-features`, and
//! grows an awaiting half only when the `async` feature is on.
//!
//! # The cancellation-point discipline
//!
//! Cancellation is cooperative: nothing is aborted, and a token that nobody checks has no effect.
//! The rules every LilyForge crate follows, cited as **AC-3** by
//! [`docs/ARCHITECTURE.md`][arch] §4:
//!
//! 1. **Every operation that can outlast a frame takes a `&CancellationToken`** and documents, in
//!    its own rustdoc, where it checks. "Somewhere inside" is not a contract.
//! 2. **Check at loop heads, not at leaves.** A check costs a relaxed atomic load, but a check per
//!    token in a lexer is still measurable; a check per line, per node, or per file is not.
//! 3. **Check before expensive work, not only after.** Cancelling a build after it has spawned
//!    LilyPond saves nothing.
//! 4. **A cancelled operation leaves no partial state visible to another reader.** Build the new
//!    value locally, publish it as the last step, and return [`Cancelled`] before publishing if the
//!    token has fired. Never mutate shared state incrementally and then bail out halfway: the next
//!    reader cannot tell a half-finished result from a finished one. Where partial results *are*
//!    the point — [`docs/CONVENTIONS.md`][conv] EH-5 — they are returned as a value that says it is
//!    partial, not left behind in a cache.
//! 5. **Cancellation is not an error.** It is an expected outcome, distinguished from failure so
//!    that `lilyls` does not report "analysis failed" every time the user presses a key.
//!
//! [arch]: https://github.com/LilyForge/LilyForge/blob/main/docs/ARCHITECTURE.md
//! [`AtomicBool`]: std::sync::atomic::AtomicBool
//! [conv]: https://github.com/LilyForge/LilyForge/blob/main/docs/CONVENTIONS.md

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

/// The outcome of an operation that stopped because its token was cancelled.
///
/// Its own type rather than a variant of [`CoreError`](crate::error::CoreError), because it is not a
/// failure: it carries no context, needs no remedy, and must not be reported to the user as a
/// problem with their score. A crate that can both fail and be cancelled represents the two as
/// distinct variants of its own error enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
#[error("cancelled")]
pub struct Cancelled;

/// One node of the cancellation tree.
///
/// Separate from [`CancellationToken`] so that a clone of the token shares the node, and so that a
/// parent can hold a [`Weak`] reference to a child without keeping it alive.
#[derive(Debug)]
struct Node {
    /// The flag the polling path reads. This is the only field touched by
    /// [`CancellationToken::is_cancelled`], which is why that method is lock-free.
    cancelled: AtomicBool,
    children: Mutex<Children>,
    #[cfg(feature = "async")]
    notify: tokio::sync::Notify,
}

/// A node's children, with the bookkeeping that stops the list growing without bound.
#[derive(Debug, Default)]
struct Children {
    nodes: Vec<Weak<Node>>,
    /// The length at which dead entries are swept. Doubling it after each sweep makes the total
    /// cost of sweeping amortised-constant per child, rather than quadratic in a long-lived
    /// parent that spawns a child per keystroke.
    prune_at: usize,
}

/// A cooperative cancellation signal, cheap to clone and cheap to check.
///
/// # Hierarchy
///
/// [`child`](Self::child) creates a token that is cancelled when its parent is, and never the
/// reverse. This is what makes "cancel the build" mean "cancel the LilyPond process, the log parser
/// and the artifact write" without the build knowing what it spawned, while leaving a cancelled
/// sub-task from an earlier attempt unable to take the whole build down with it.
///
/// Cancellation is **permanent and monotone**. There is no `reset`: a token goes from live to
/// cancelled once, and an operation that wants a fresh signal takes a fresh token. A resettable
/// token would make "I checked and it was live" meaningless.
///
/// # Concurrency
///
/// - [`is_cancelled`](Self::is_cancelled) and [`check`](Self::check) are lock-free: one atomic load.
/// - [`cancel`](Self::cancel) takes each node's child lock in turn as it walks the subtree
///   iteratively — never recursively, so a deep hierarchy cannot exhaust the stack — and holds no
///   lock across an `await`.
/// - [`child`](Self::child) takes the parent's child lock briefly.
/// - The type is `Send + Sync`, and cloning it is one atomic increment.
///
/// # Examples
///
/// The synchronous half needs no runtime:
///
/// ```
/// use lilycore::cancel::CancellationToken;
///
/// let root = CancellationToken::new();
/// let child = root.child();
///
/// assert!(child.check().is_ok());
/// root.cancel();
/// assert!(child.is_cancelled());
/// assert!(child.check().is_err());
/// ```
///
/// Cancelling a child leaves its parent alone:
///
/// ```
/// use lilycore::cancel::CancellationToken;
///
/// let root = CancellationToken::new();
/// let one = root.child();
/// let two = root.child();
///
/// one.cancel();
/// assert!(one.is_cancelled());
/// assert!(!two.is_cancelled());
/// assert!(!root.is_cancelled());
/// ```
#[derive(Debug, Clone)]
pub struct CancellationToken {
    inner: Arc<Node>,
}

impl Default for CancellationToken {
    fn default() -> Self {
        Self::new()
    }
}

impl CancellationToken {
    /// A fresh, live root token.
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Node {
                cancelled: AtomicBool::new(false),
                children: Mutex::new(Children::default()),
                #[cfg(feature = "async")]
                notify: tokio::sync::Notify::new(),
            }),
        }
    }

    /// A token that is cancelled when this one is.
    ///
    /// If this token is already cancelled the child is returned already cancelled, so that a task
    /// spawned in the window between the parent firing and the child being created cannot start
    /// work that should never have begun.
    #[must_use]
    pub fn child(&self) -> Self {
        let child = Self::new();

        if self.is_cancelled() {
            child.cancel();
            return child;
        }

        // A poisoned lock means another thread panicked while registering a child. Cancellation is
        // a signal, not a resource: the honest degradation is a child that is not linked to its
        // parent, reported once, rather than propagating a panic through unrelated code.
        match self.inner.children.lock() {
            Ok(mut children) => {
                if children.nodes.len() >= children.prune_at {
                    children.nodes.retain(|node| node.strong_count() > 0);
                    children.prune_at = children.nodes.len().saturating_mul(2).max(16);
                }
                children.nodes.push(Arc::downgrade(&child.inner));
            }
            Err(_) => {
                tracing::warn!(
                    "a cancellation node's child list is poisoned; the new child is unlinked from \
                     its parent and must be cancelled directly"
                );
            }
        }

        // Re-check: the parent may have been cancelled between the check above and the
        // registration, in which case `cancel` walked a child list that did not yet contain us.
        if self.is_cancelled() {
            child.cancel();
        }

        child
    }

    /// Cancel this token and, transitively, every token descended from it.
    ///
    /// Idempotent. Calling it on an already-cancelled token does nothing and costs one atomic
    /// exchange.
    pub fn cancel(&self) {
        let mut pending = vec![Arc::clone(&self.inner)];

        while let Some(node) = pending.pop() {
            // `swap` rather than `store`, so that a second concurrent `cancel` does not walk the
            // same subtree again.
            if node.cancelled.swap(true, Ordering::Release) {
                continue;
            }

            #[cfg(feature = "async")]
            node.notify.notify_waiters();

            if let Ok(mut children) = node.children.lock() {
                // The list is drained: a cancelled node never gains children that are not
                // immediately cancelled by `child`, so nothing more will ever need walking.
                pending.extend(children.nodes.drain(..).filter_map(|child| child.upgrade()));
                children.prune_at = 0;
            }
        }
    }

    /// Whether this token has been cancelled.
    ///
    /// One [`Acquire`](Ordering::Acquire) load. This is the method hot loops call; see the
    /// cancellation-point discipline in the module documentation for how often to call it.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.inner.cancelled.load(Ordering::Acquire)
    }

    /// [`Ok`] while the token is live, [`Err`]`(`[`Cancelled`]`)` once it is not.
    ///
    /// The form hot loops use, so that a cancellation check is one `?` rather than four lines of
    /// `if`.
    ///
    /// # Errors
    ///
    /// [`Cancelled`] if the token has been cancelled.
    ///
    /// # Examples
    ///
    /// ```
    /// use lilycore::cancel::{Cancelled, CancellationToken};
    ///
    /// fn sum_lines(text: &str, cancel: &CancellationToken) -> Result<usize, Cancelled> {
    ///     let mut total = 0;
    ///     for line in text.lines() {
    ///         cancel.check()?;
    ///         total += line.len();
    ///     }
    ///     Ok(total)
    /// }
    ///
    /// let token = CancellationToken::new();
    /// assert_eq!(sum_lines("ab\ncd", &token), Ok(4));
    /// token.cancel();
    /// assert_eq!(sum_lines("ab\ncd", &token), Err(Cancelled));
    /// ```
    pub fn check(&self) -> Result<(), Cancelled> {
        if self.is_cancelled() {
            Err(Cancelled)
        } else {
            Ok(())
        }
    }

    /// Resolve once this token is cancelled.
    ///
    /// For async code, which cannot poll: an LSP request handler races this against the work it
    /// dispatched. Returns immediately if the token is already cancelled, and is safe to call from
    /// any number of tasks — every waiter is woken.
    ///
    /// Requires the `async` feature.
    #[cfg(feature = "async")]
    pub async fn cancelled(&self) {
        if self.is_cancelled() {
            return;
        }

        let notified = self.inner.notify.notified();
        let mut notified = std::pin::pin!(notified);
        // Register the waiter *before* the final flag check, so that a `cancel` racing with this
        // call either sets the flag we are about to read or wakes the waiter we have just
        // registered. Without `enable`, the waiter is only registered on first poll and the
        // notification between the check and the `await` would be lost.
        notified.as_mut().enable();

        if self.is_cancelled() {
            return;
        }

        notified.await;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::sync::Barrier;

    use super::*;

    #[test]
    fn cancellation_propagates_down_but_never_up() {
        let root = CancellationToken::new();
        let child = root.child();
        let grandchild = child.child();
        let sibling = root.child();

        child.cancel();

        assert!(child.is_cancelled());
        assert!(
            grandchild.is_cancelled(),
            "a grandchild is cancelled with its parent"
        );
        assert!(
            !root.is_cancelled(),
            "a parent is never cancelled by its child"
        );
        assert!(
            !sibling.is_cancelled(),
            "a sibling is never cancelled by its sibling"
        );
    }

    #[test]
    fn cancelling_the_root_reaches_every_descendant() {
        let root = CancellationToken::new();
        let tokens: Vec<_> = (0..8).map(|_| root.child()).collect();
        let deep: Vec<_> = tokens.iter().map(CancellationToken::child).collect();

        root.cancel();

        assert!(tokens.iter().all(CancellationToken::is_cancelled));
        assert!(deep.iter().all(CancellationToken::is_cancelled));
    }

    #[test]
    fn a_child_of_a_cancelled_token_is_born_cancelled() {
        let root = CancellationToken::new();
        root.cancel();
        let child = root.child();
        assert!(child.is_cancelled());
        assert!(child.child().is_cancelled());
    }

    #[test]
    fn cancelling_twice_is_idempotent() {
        let root = CancellationToken::new();
        let child = root.child();
        root.cancel();
        root.cancel();
        assert!(child.is_cancelled());
    }

    #[test]
    fn a_clone_shares_the_signal() {
        let token = CancellationToken::new();
        let clone = token.clone();
        token.cancel();
        assert!(clone.is_cancelled());
    }

    #[test]
    fn is_cancelled_works_on_a_plain_thread_with_no_runtime() {
        let token = CancellationToken::new();
        let child = token.child();
        let observed = Arc::new(AtomicBool::new(false));

        let worker = {
            let observed = Arc::clone(&observed);
            std::thread::spawn(move || {
                // A hot loop, exactly as `lilyparse` will use it, with no executor in sight.
                while child.check().is_ok() {
                    std::hint::spin_loop();
                }
                observed.store(true, Ordering::Release);
            })
        };

        token.cancel();
        worker.join().expect("the worker thread must not panic");
        assert!(observed.load(Ordering::Acquire));
    }

    /// A very deep hierarchy is walked iteratively, so cancelling it cannot exhaust the stack.
    #[test]
    fn a_deep_hierarchy_is_cancelled_without_recursion() {
        let root = CancellationToken::new();
        let mut chain = Vec::with_capacity(50_000);
        let mut current = root.clone();
        for _ in 0..50_000 {
            current = current.child();
            chain.push(current.clone());
        }

        root.cancel();

        assert!(chain.iter().all(CancellationToken::is_cancelled));
    }

    /// A parent that outlives thousands of children must not accumulate their dead nodes.
    #[test]
    fn dead_children_are_swept() {
        let root = CancellationToken::new();
        for _ in 0..10_000 {
            drop(root.child());
        }
        let live = root.inner.children.lock().unwrap().nodes.len();
        assert!(
            live < 64,
            "expected the child list to be swept, found {live} entries"
        );
    }

    /// Rule 4 of the discipline: a cancelled operation publishes nothing.
    #[test]
    fn a_cancelled_operation_leaves_no_partial_state() {
        /// Builds a value locally and publishes it only on success, per the discipline.
        fn accumulate(
            published: &Mutex<Vec<u32>>,
            upto: u32,
            cancel: &CancellationToken,
        ) -> Result<(), Cancelled> {
            let mut local = Vec::new();
            for i in 0..upto {
                cancel.check()?;
                local.push(i);
            }
            cancel.check()?;
            published
                .lock()
                .map(|mut slot| *slot = local)
                .map_err(|_| Cancelled)
        }

        let published = Mutex::new(Vec::new());
        let token = CancellationToken::new();
        token.cancel();

        assert_eq!(accumulate(&published, 100, &token), Err(Cancelled));
        assert!(
            published.lock().unwrap().is_empty(),
            "nothing may be published on cancellation"
        );
    }

    /// Cancelling concurrently with child creation must leave no child un-cancelled: the window
    /// between `child`'s first check and its registration in the parent's list is the interesting
    /// one, and it is why `child` checks a second time after registering.
    #[test]
    fn cancelling_races_child_creation_safely() {
        for _ in 0..200 {
            let root = CancellationToken::new();
            let barrier = Arc::new(Barrier::new(2));

            let maker = {
                let root = root.clone();
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    (0..64).map(|_| root.child()).collect::<Vec<_>>()
                })
            };

            barrier.wait();
            root.cancel();
            let children = maker.join().expect("the maker thread must not panic");

            // Checked only after the maker has finished: a child observed while `cancel` is still
            // in flight may legitimately still be live, and asserting on it mid-flight would be a
            // test of timing rather than of the invariant.
            let escaped = children
                .iter()
                .filter(|child| !child.is_cancelled())
                .count();
            assert_eq!(
                escaped, 0,
                "every child of a cancelled parent must end up cancelled, {escaped} did not"
            );
        }
    }

    #[cfg(feature = "async")]
    #[tokio::test]
    async fn cancelled_resolves_when_the_parent_fires() {
        let root = CancellationToken::new();
        let child = root.child();

        let waiter = tokio::spawn({
            let child = child.clone();
            async move { child.cancelled().await }
        });

        // Give the waiter a chance to register before the signal arrives.
        tokio::task::yield_now().await;
        root.cancel();

        tokio::time::timeout(std::time::Duration::from_secs(5), waiter)
            .await
            .expect("cancelled() must resolve once the token fires")
            .expect("the waiter task must not panic");
    }

    #[cfg(feature = "async")]
    #[tokio::test]
    async fn cancelled_returns_immediately_when_already_cancelled() {
        let token = CancellationToken::new();
        token.cancel();
        tokio::time::timeout(std::time::Duration::from_secs(5), token.cancelled())
            .await
            .expect("an already-cancelled token must not block");
    }

    #[cfg(feature = "async")]
    #[tokio::test]
    async fn every_waiter_is_woken() {
        let token = CancellationToken::new();
        let waiters: Vec<_> = (0..16)
            .map(|_| {
                let token = token.clone();
                tokio::spawn(async move { token.cancelled().await })
            })
            .collect();

        tokio::task::yield_now().await;
        token.cancel();

        for waiter in waiters {
            tokio::time::timeout(std::time::Duration::from_secs(5), waiter)
                .await
                .expect("every waiter must be woken")
                .expect("no waiter may panic");
        }
    }
}
