// SPDX-License-Identifier: MIT OR Apache-2.0

//! Filesystem watching, with debouncing and honest platform limitations.
//!
//! Requires the `watch` feature. Behind it because `lilyparse` never watches anything and should not
//! carry `notify`'s three platform backends in its dependency closure.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TryRecvError};
use std::sync::Arc;
use std::time::Duration;

use camino::Utf8Path;
use notify::event::{CreateKind, ModifyKind, RemoveKind, RenameMode};
use notify::{EventKind, RecursiveMode};
use notify_debouncer_full::{new_debouncer, DebounceEventResult, Debouncer, RecommendedCache};

use crate::cancel::CancellationToken;
use crate::error::{CoreError, Result};
use crate::vfs::{VfsPath, WatcherConfig};

/// What happened to a path.
///
/// Deliberately coarser than `notify`'s own event kinds. The backends do not agree on the finer
/// distinctions, so exposing them would export the disagreement to nine crates; these four are the
/// ones every backend can be mapped onto without inventing information.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileEventKind {
    /// The path appeared.
    Created,
    /// Its contents or its metadata changed.
    Modified,
    /// It went away.
    Removed,
    /// It was renamed, and the backend told us where from.
    Renamed {
        /// The path it had before.
        from: VfsPath,
    },
}

/// One thing that happened to one path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEvent {
    /// The path it happened to. For a rename, the new path.
    pub path: VfsPath,
    /// What happened.
    pub kind: FileEventKind,
}

/// A debounced batch of events, plus whether anything was lost getting here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEventBatch {
    /// The events, in the order the debouncer emitted them.
    pub events: Vec<FileEvent>,
    /// **Events may have been missed since the last batch.**
    ///
    /// Set when the delivery channel was full and a batch had to be dropped, and when the backend
    /// itself reported an overflow. A consumer that sees this must rescan whatever it cares about
    /// rather than trusting its incremental state: silently losing a change is worse than a
    /// redundant rescan, and this flag is what makes the loss not silent.
    pub possibly_missed_events: bool,
}

/// A debounced recursive filesystem watcher.
///
/// # Directories, not files
///
/// [`watch`](Self::watch) takes a directory and watches it recursively. **Per-file watches are not
/// offered**, and that is not a simplification: editors do not write files in place. They write a
/// temporary file and rename it over the target, so the inode a per-file watch was registered on is
/// discarded by the very save the watch existed to observe. Watching the containing directory sees
/// the rename; watching the file misses it, on every platform, in the single most common case.
///
/// # Platform limitations, stated rather than papered over
///
/// - **Rename pairing is not guaranteed.** `notify-debouncer-full` tracks file identity and pairs
///   renames when it can, so most renames arrive as [`FileEventKind::Renamed`]. When it cannot — the
///   two halves arrived too far apart, or the backend did not report identity — the same rename
///   arrives as a [`FileEventKind::Removed`] and a [`FileEventKind::Created`]. A consumer must handle
///   both shapes.
/// - **Coalescing differs.** Linux `inotify` reports a save as several events; macOS `FSEvents`
///   coalesces by directory and can report a directory without saying which file inside it changed;
///   Windows `ReadDirectoryChangesW` reports its own mixture. Debouncing narrows this, and does not
///   eliminate it.
/// - **Overflow is possible.** Every backend has a bounded kernel queue, and a `git checkout` of a
///   large repository can overrun it. That surfaces as
///   [`FileEventBatch::possibly_missed_events`].
/// - **Network and virtual filesystems may report nothing at all.** SMB, NFS and some container
///   bind mounts do not deliver change notifications. A consumer that must be correct on such a
///   volume needs a poll or an explicit refresh; watching is best-effort everywhere.
/// - **Moves out of a watched tree** arrive as removals, because the destination is not watched.
///
/// # Concurrency
///
/// The debouncer owns its own thread. Batches are delivered through a **bounded** channel of
/// [`WatcherConfig::queue_capacity`] batches: when it is full, the newest batch is dropped, a `warn`
/// is logged, and the next batch that does get through carries
/// [`FileEventBatch::possibly_missed_events`]. Blocking the debouncer's thread instead would let a
/// slow consumer stall the backend until its kernel queue overflowed, which loses events *and* takes
/// the flag's honesty with it.
///
/// Dropping a `FileWatcher` stops the thread and releases every watch.
pub struct FileWatcher {
    /// Kept alive: dropping it stops the watching thread.
    debouncer: Debouncer<notify::RecommendedWatcher, RecommendedCache>,
    events: Receiver<FileEventBatch>,
    cancel: CancellationToken,
    /// Watched roots, so that [`FileWatcher::watched`] can report them.
    roots: Vec<VfsPath>,
}

impl std::fmt::Debug for FileWatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The debouncer is not `Debug`, and its internals are not ours to describe.
        f.debug_struct("FileWatcher")
            .field("roots", &self.roots)
            .field("cancelled", &self.cancel.is_cancelled())
            .finish_non_exhaustive()
    }
}

impl FileWatcher {
    /// Start a watcher.
    ///
    /// Nothing is watched until [`watch`](Self::watch) is called. `cancel` stops
    /// [`recv`](Self::recv) returning; it does not by itself tear the watcher down, because dropping
    /// it is what does that and the caller may want to drain the queue first.
    ///
    /// # Errors
    ///
    /// [`CoreError::Watch`] if the platform backend cannot be started at all — no inotify instances
    /// left, for instance.
    pub fn new(config: &WatcherConfig, cancel: CancellationToken) -> Result<Self> {
        let (sender, events) = sync_channel::<FileEventBatch>(config.queue_capacity.max(1));
        let missed = Arc::new(AtomicBool::new(false));

        let handler = {
            let missed = Arc::clone(&missed);
            move |result: DebounceEventResult| handle(result, &sender, &missed)
        };

        let debouncer =
            new_debouncer(config.debounce(), None, handler).map_err(|error| CoreError::Watch {
                path: Utf8Path::new("").to_owned(),
                source: error,
            })?;

        Ok(Self {
            debouncer,
            events,
            cancel,
            roots: Vec::new(),
        })
    }

    /// Watch `directory` and everything below it.
    ///
    /// Watching a path that is not a directory is accepted by the backend and is a defect in the
    /// caller; see the type documentation for why.
    ///
    /// # Symbolic links
    ///
    /// The platform backends report the paths the kernel knows, which are the **symlink-resolved**
    /// ones: watch `/var/scores` on macOS and the events arrive naming `/private/var/scores`. A
    /// caller that compares an event's path against its own therefore watches a path it obtained from
    /// [`resolve_symlinks`](crate::vfs::resolve_symlinks). This crate does not resolve them for you,
    /// because resolution touches the filesystem and every other operation here is lexical.
    ///
    /// # Errors
    ///
    /// [`CoreError::Watch`] naming the directory, if the backend refuses it — it does not exist, it
    /// is not readable, or the platform's watch limit has been reached.
    pub fn watch(&mut self, directory: &VfsPath) -> Result<()> {
        self.debouncer
            .watch(directory.as_std_path(), RecursiveMode::Recursive)
            .map_err(|error| CoreError::Watch {
                path: directory.as_utf8_path().to_owned(),
                source: error,
            })?;
        if !self.roots.contains(directory) {
            self.roots.push(directory.clone());
        }
        tracing::debug!(directory = %directory, "watching");
        Ok(())
    }

    /// Stop watching `directory`.
    ///
    /// # Errors
    ///
    /// [`CoreError::Watch`] if the backend was not watching it.
    pub fn unwatch(&mut self, directory: &VfsPath) -> Result<()> {
        self.debouncer
            .unwatch(directory.as_std_path())
            .map_err(|error| CoreError::Watch {
                path: directory.as_utf8_path().to_owned(),
                source: error,
            })?;
        self.roots.retain(|root| root != directory);
        tracing::debug!(directory = %directory, "no longer watching");
        Ok(())
    }

    /// The directories being watched.
    #[must_use]
    pub fn watched(&self) -> &[VfsPath] {
        &self.roots
    }

    /// Take the next batch, without waiting.
    #[must_use]
    pub fn try_recv(&self) -> Option<FileEventBatch> {
        self.events.try_recv().ok()
    }

    /// Wait up to `timeout` for the next batch.
    ///
    /// `None` on timeout, on cancellation, or once the watching thread has stopped.
    #[must_use]
    pub fn recv_timeout(&self, timeout: Duration) -> Option<FileEventBatch> {
        if self.cancel.is_cancelled() {
            return None;
        }
        self.events.recv_timeout(timeout).ok()
    }

    /// Wait for the next batch, until the token is cancelled.
    ///
    /// `None` once the token is cancelled or the watching thread has stopped.
    ///
    /// Cancellation is observed by polling on a short interval rather than by interrupting the
    /// blocked receive, so this returns within roughly [`Self::CANCEL_POLL`] of the token firing.
    /// That is deliberate: the alternative is a second channel and a second thread, and the latency
    /// of noticing that a watcher should shut down does not matter.
    #[must_use]
    pub fn recv(&self) -> Option<FileEventBatch> {
        loop {
            if self.cancel.is_cancelled() {
                return None;
            }
            match self.events.recv_timeout(Self::CANCEL_POLL) {
                Ok(batch) => return Some(batch),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return None,
            }
        }
    }

    /// How often [`recv`](Self::recv) checks its cancellation token while waiting.
    pub const CANCEL_POLL: Duration = Duration::from_millis(50);

    /// Drain every batch that has already arrived.
    #[must_use]
    pub fn drain(&self) -> Vec<FileEventBatch> {
        let mut batches = Vec::new();
        loop {
            match self.events.try_recv() {
                Ok(batch) => batches.push(batch),
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => return batches,
            }
        }
    }

    /// Move the watcher onto a blocking thread and deliver its batches to an async receiver.
    ///
    /// The `tokio` driver: the watcher's own delivery is a blocking channel, because the debouncer's
    /// thread is not async and must never be made to wait on an executor. This forwards it onto
    /// [`tokio::task::spawn_blocking`], which is where blocking receives belong
    /// ([`docs/ARCHITECTURE.md`][arch] §8).
    ///
    /// [arch]: https://github.com/LilyForge/LilyForge/blob/main/docs/ARCHITECTURE.md
    ///
    /// The returned receiver closes when the watcher's token is cancelled or the backend stops. The
    /// watcher is consumed: it lives on the blocking thread from here on, and dropping the receiver
    /// does not stop it — cancel the token for that.
    ///
    /// Requires the `async` feature, and must be called from inside a `tokio` runtime.
    ///
    /// # Panics
    ///
    /// None here. `tokio::task::spawn_blocking` itself panics if there is no runtime, which is a
    /// programming error the runtime documents and which this function cannot make into a value
    /// without pretending to have started a task it did not.
    #[cfg(feature = "async")]
    #[must_use]
    pub fn into_async_receiver(
        self,
        capacity: usize,
    ) -> tokio::sync::mpsc::Receiver<FileEventBatch> {
        let (sender, receiver) = tokio::sync::mpsc::channel(capacity.max(1));
        tokio::task::spawn_blocking(move || {
            while let Some(batch) = self.recv() {
                if sender.blocking_send(batch).is_err() {
                    // The consumer is gone; there is nobody left to tell.
                    break;
                }
            }
        });
        receiver
    }
}

/// Turn one debouncer callback into at most one batch on the channel.
fn handle(result: DebounceEventResult, sender: &SyncSender<FileEventBatch>, missed: &AtomicBool) {
    let events = match result {
        Ok(events) => events,
        Err(errors) => {
            for error in &errors {
                tracing::warn!(%error, "the filesystem watcher reported an error");
            }
            // An error from the backend means its view and ours may have diverged.
            missed.store(true, Ordering::Release);
            return;
        }
    };

    let mut translated = Vec::with_capacity(events.len());
    for event in &events {
        // `notify` sets this when the platform backend's own queue overflowed.
        if event.need_rescan() {
            missed.store(true, Ordering::Release);
        }
        translated.extend(translate(&event.event));
    }

    if translated.is_empty() {
        return;
    }

    let batch = FileEventBatch {
        events: translated,
        possibly_missed_events: missed.swap(false, Ordering::AcqRel),
    };

    if let Err(std::sync::mpsc::TrySendError::Full(batch)) = sender.try_send(batch) {
        // Put the flag back, so that the next batch that does get through carries it. Blocking here
        // would stall the backend until its kernel queue overflowed, which loses more.
        missed.store(true, Ordering::Release);
        tracing::warn!(
            events = batch.events.len(),
            "the watcher's event queue is full; dropping a batch and flagging possibly missed events"
        );
    }
}

/// Translate one `notify` event into zero or more [`FileEvent`]s.
///
/// A path that is not valid UTF-8, or that is somehow relative, is dropped with a `warn`: such a path
/// cannot be a [`VfsPath`], and a watcher is not the place to fail the program over one.
fn translate(event: &notify::Event) -> Vec<FileEvent> {
    let paths: Vec<VfsPath> = event
        .paths
        .iter()
        .filter_map(|path| {
            let Some(text) = path.to_str() else {
                tracing::warn!(
                    path = %path.to_string_lossy(),
                    "ignoring a watcher path that is not valid UTF-8"
                );
                return None;
            };
            match VfsPath::new(Utf8Path::new(text)) {
                Ok(path) => Some(path),
                Err(error) => {
                    tracing::warn!(%error, "ignoring an unusable path from the watcher");
                    None
                }
            }
        })
        .collect();

    let kind = match event.kind {
        // A paired rename: `notify-debouncer-full` matched the two halves by file identity.
        EventKind::Modify(ModifyKind::Name(RenameMode::Both)) => {
            if let [from, to] = paths.as_slice() {
                return vec![FileEvent {
                    path: to.clone(),
                    kind: FileEventKind::Renamed { from: from.clone() },
                }];
            }
            // Unpaired after all: report what we can rather than inventing the other half.
            FileEventKind::Modified
        }
        // A creation, and the destination half of a rename the backend could not pair — from this
        // side of the watch the two are indistinguishable, and the file appearing is what a consumer
        // acts on either way.
        EventKind::Create(
            CreateKind::Any | CreateKind::File | CreateKind::Folder | CreateKind::Other,
        )
        | EventKind::Modify(ModifyKind::Name(RenameMode::To)) => FileEventKind::Created,
        // A removal, and the source half of an unpaired rename: the file is gone from here.
        EventKind::Remove(
            RemoveKind::Any | RemoveKind::File | RemoveKind::Folder | RemoveKind::Other,
        )
        | EventKind::Modify(ModifyKind::Name(RenameMode::From)) => FileEventKind::Removed,
        // Everything else that touches content or metadata is a modification. `Access` events are
        // not interesting to anything in LilyForge and are dropped.
        EventKind::Modify(_) | EventKind::Any | EventKind::Other => FileEventKind::Modified,
        EventKind::Access(_) => return Vec::new(),
    };

    paths
        .into_iter()
        .map(|path| FileEvent {
            path,
            kind: kind.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::time::Instant;

    use super::*;
    use crate::text::Text;
    use crate::vfs::{CaseSensitivity, MemoryFileSystem, Vfs};

    /// A watcher over a real temporary directory. These tests need a real filesystem by nature: a
    /// watcher's whole job is to observe one.
    struct Harness {
        _temp: tempfile::TempDir,
        root: VfsPath,
        watcher: FileWatcher,
        cancel: CancellationToken,
    }

    impl Harness {
        fn new() -> Self {
            let temp = tempfile::tempdir().expect("a temporary directory");
            // Resolved, because the backends report kernel paths: on macOS `/var/...` is a symlink
            // to `/private/var/...` and the events would not match the paths this harness builds.
            let root = crate::vfs::resolve_symlinks(
                &VfsPath::new(
                    Utf8Path::from_path(temp.path()).expect("tempfile produces UTF-8 paths"),
                )
                .expect("a temporary directory is absolute"),
            )
            .expect("a temporary directory can be resolved");

            let cancel = CancellationToken::new();
            let config = WatcherConfig {
                debounce_ms: 50,
                queue_capacity: 16,
            };
            let mut watcher =
                FileWatcher::new(&config, cancel.clone()).expect("the backend starts");
            watcher.watch(&root).expect("the directory is watchable");

            Self {
                _temp: temp,
                root,
                watcher,
                cancel,
            }
        }

        fn file(&self, name: &str) -> VfsPath {
            self.root.join(name).expect("a name within the root")
        }

        /// Wait for `path` to be reported once, then drain whatever else has queued up, so that a
        /// subsequent `wait_for` observes only the events caused by what happens next.
        fn settle(&self, path: &VfsPath) {
            let _ = self.wait_for(|events| touches(events, path));
            std::thread::sleep(Duration::from_millis(300));
            let _ = self.watcher.drain();
        }

        /// Collect events until `predicate` is satisfied or the deadline passes.
        ///
        /// Watchers are asynchronous and platform-dependent; a fixed sleep is how these tests become
        /// flaky. The generous deadline is for loaded CI runners.
        fn wait_for(&self, mut predicate: impl FnMut(&[FileEvent]) -> bool) -> Vec<FileEvent> {
            let deadline = Instant::now() + Duration::from_secs(20);
            let mut seen = Vec::new();
            while Instant::now() < deadline {
                if let Some(batch) = self.watcher.recv_timeout(Duration::from_millis(200)) {
                    seen.extend(batch.events);
                    if predicate(&seen) {
                        return seen;
                    }
                }
            }
            panic!("the expected events never arrived; saw {seen:?}");
        }
    }

    fn touches(events: &[FileEvent], path: &VfsPath) -> bool {
        events.iter().any(|event| {
            &event.path == path
                || matches!(&event.kind, FileEventKind::Renamed { from } if from == path)
        })
    }

    /// The mapping from `notify`'s event kinds to ours, tested directly.
    ///
    /// This is where the *kind* of an event is covered. The integration tests below cannot cover it:
    /// the backends coalesce differently — macOS `FSEvents` in particular reports a create followed by a
    /// write as a single creation — so asserting a kind against a real filesystem would assert the
    /// platform's coalescing policy rather than this crate's translation.
    mod translation {
        use notify::event::{AccessKind, DataChange, MetadataKind};

        use super::*;

        fn event(kind: EventKind, paths: &[&str]) -> notify::Event {
            notify::Event {
                kind,
                paths: paths.iter().map(std::path::PathBuf::from).collect(),
                attrs: notify::event::EventAttributes::new(),
            }
        }

        fn path(text: &str) -> VfsPath {
            VfsPath::new(text).expect("the test path is absolute")
        }

        #[test]
        fn a_creation_is_a_creation() {
            for kind in [
                CreateKind::Any,
                CreateKind::File,
                CreateKind::Folder,
                CreateKind::Other,
            ] {
                let translated = translate(&event(EventKind::Create(kind), &["/scores/hymn.ly"]));
                assert_eq!(
                    translated,
                    vec![FileEvent {
                        path: path("/scores/hymn.ly"),
                        kind: FileEventKind::Created
                    }]
                );
            }
        }

        #[test]
        fn a_removal_is_a_removal() {
            for kind in [
                RemoveKind::Any,
                RemoveKind::File,
                RemoveKind::Folder,
                RemoveKind::Other,
            ] {
                let translated = translate(&event(EventKind::Remove(kind), &["/scores/hymn.ly"]));
                assert_eq!(translated[0].kind, FileEventKind::Removed);
            }
        }

        #[test]
        fn a_content_or_metadata_change_is_a_modification() {
            for kind in [
                ModifyKind::Any,
                ModifyKind::Data(DataChange::Content),
                ModifyKind::Metadata(MetadataKind::WriteTime),
                ModifyKind::Other,
            ] {
                let translated = translate(&event(EventKind::Modify(kind), &["/scores/hymn.ly"]));
                assert_eq!(translated[0].kind, FileEventKind::Modified);
            }
        }

        #[test]
        fn a_paired_rename_carries_where_it_came_from() {
            let translated = translate(&event(
                EventKind::Modify(ModifyKind::Name(RenameMode::Both)),
                &["/scores/before.ly", "/scores/after.ly"],
            ));
            assert_eq!(
                translated,
                vec![FileEvent {
                    path: path("/scores/after.ly"),
                    kind: FileEventKind::Renamed {
                        from: path("/scores/before.ly")
                    },
                }]
            );
        }

        #[test]
        fn an_unpaired_rename_becomes_a_removal_and_a_creation() {
            let out = translate(&event(
                EventKind::Modify(ModifyKind::Name(RenameMode::From)),
                &["/scores/before.ly"],
            ));
            assert_eq!(out[0].kind, FileEventKind::Removed);

            let into = translate(&event(
                EventKind::Modify(ModifyKind::Name(RenameMode::To)),
                &["/scores/after.ly"],
            ));
            assert_eq!(into[0].kind, FileEventKind::Created);
        }

        /// A `Both` rename with the wrong number of paths must degrade rather than invent a half.
        #[test]
        fn a_rename_without_two_paths_degrades_to_a_modification() {
            let translated = translate(&event(
                EventKind::Modify(ModifyKind::Name(RenameMode::Both)),
                &["/scores/only.ly"],
            ));
            assert_eq!(translated[0].kind, FileEventKind::Modified);
        }

        #[test]
        fn access_events_are_dropped() {
            assert!(translate(&event(
                EventKind::Access(AccessKind::Read),
                &["/scores/hymn.ly"]
            ))
            .is_empty());
        }

        #[test]
        fn an_event_naming_several_paths_yields_one_per_path() {
            let translated = translate(&event(
                EventKind::Create(CreateKind::File),
                &["/scores/a.ly", "/scores/b.ly"],
            ));
            assert_eq!(translated.len(), 2);
            assert!(translated
                .iter()
                .all(|event| event.kind == FileEventKind::Created));
        }

        /// A path the watcher cannot represent is dropped, not propagated as a broken `VfsPath`.
        #[test]
        fn an_unusable_path_is_dropped() {
            assert!(translate(&event(
                EventKind::Create(CreateKind::File),
                &["relative.ly"]
            ))
            .is_empty());
        }
    }

    #[test]
    fn a_created_file_is_reported() {
        let harness = Harness::new();
        let file = harness.file("hymn.ly");
        std::fs::write(file.as_std_path(), "c d e\n").expect("the write succeeds");

        let events = harness.wait_for(|events| touches(events, &file));
        assert!(touches(&events, &file), "{events:?}");
    }

    #[test]
    fn a_modified_file_is_reported() {
        let harness = Harness::new();
        let file = harness.file("hymn.ly");
        std::fs::write(file.as_std_path(), "c d e\n").expect("the write succeeds");
        harness.settle(&file);

        std::fs::write(file.as_std_path(), "c d e f\n").expect("the second write succeeds");
        let events = harness.wait_for(|events| touches(events, &file));
        assert!(touches(&events, &file), "{events:?}");
    }

    #[test]
    fn a_removed_file_is_reported() {
        let harness = Harness::new();
        let file = harness.file("hymn.ly");
        std::fs::write(file.as_std_path(), "c d e\n").expect("the write succeeds");
        harness.settle(&file);

        std::fs::remove_file(file.as_std_path()).expect("the removal succeeds");
        let events = harness.wait_for(|events| touches(events, &file));
        assert!(touches(&events, &file), "{events:?}");
    }

    #[test]
    fn a_rename_is_reported() {
        let harness = Harness::new();
        let before = harness.file("before.ly");
        let after = harness.file("after.ly");
        std::fs::write(before.as_std_path(), "c d e\n").expect("the write succeeds");
        harness.settle(&before);

        std::fs::rename(before.as_std_path(), after.as_std_path()).expect("the rename succeeds");

        // Either shape is legitimate — a paired `Renamed`, or a `Removed` and a `Created` — and which
        // one arrives is the platform's business. What must happen is that the change is reported.
        let events = harness.wait_for(|events| touches(events, &after) || touches(events, &before));
        assert!(
            touches(&events, &after) || touches(&events, &before),
            "{events:?}"
        );
    }

    /// The case per-file watches exist to fail at: an editor writes a temporary file and renames it
    /// over the target. Watching the directory sees it.
    #[test]
    fn an_editor_style_atomic_save_is_reported_against_the_target() {
        let harness = Harness::new();
        let target = harness.file("hymn.ly");
        let temporary = harness.file("hymn.ly.tmp");
        std::fs::write(target.as_std_path(), "c d e\n").expect("the write succeeds");
        harness.settle(&target);

        std::fs::write(temporary.as_std_path(), "c d e f\n").expect("the temporary is written");
        std::fs::rename(temporary.as_std_path(), target.as_std_path())
            .expect("the rename over the target succeeds");

        let events = harness.wait_for(|events| touches(events, &target));
        assert!(touches(&events, &target), "{events:?}");
    }

    #[test]
    fn a_burst_is_coalesced_into_fewer_batches_than_writes() {
        let harness = Harness::new();
        let file = harness.file("hymn.ly");

        for revision in 0..40 {
            std::fs::write(file.as_std_path(), format!("revision {revision}\n"))
                .expect("the write succeeds");
        }

        let _ = harness.wait_for(|events| touches(events, &file));
        // Give the debouncer time to settle, then count what is left.
        std::thread::sleep(Duration::from_millis(400));
        let trailing = harness.watcher.drain();
        assert!(
            trailing.len() < 40,
            "forty writes produced {} further batches; debouncing did nothing",
            trailing.len()
        );
    }

    #[test]
    fn cancelling_stops_recv() {
        let harness = Harness::new();
        harness.cancel.cancel();
        let started = Instant::now();
        assert!(harness.watcher.recv().is_none());
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "recv must return promptly once cancelled"
        );
        assert!(harness
            .watcher
            .recv_timeout(Duration::from_secs(5))
            .is_none());
    }

    #[test]
    fn watching_a_missing_directory_names_it() {
        let cancel = CancellationToken::new();
        let mut watcher =
            FileWatcher::new(&WatcherConfig::default(), cancel).expect("the backend starts");
        let absent = VfsPath::new("/definitely/not/here/lilyforge-test").unwrap();
        match watcher.watch(&absent) {
            Err(CoreError::Watch { path, .. }) => assert_eq!(path, absent.as_utf8_path()),
            other => panic!("expected a Watch error, got {other:?}"),
        }
    }

    #[test]
    fn watched_reports_the_roots() {
        let harness = Harness::new();
        assert_eq!(
            harness.watcher.watched(),
            std::slice::from_ref(&harness.root)
        );
        let mut watcher = harness.watcher;
        watcher
            .unwatch(&harness.root)
            .expect("it was being watched");
        assert!(watcher.watched().is_empty());
    }

    /// The overlay rule, exercised against a real watcher: the event arrives, and the overlaid
    /// content does not change.
    #[test]
    fn a_watched_file_with_an_overlay_reports_the_event_and_keeps_the_overlay() {
        let harness = Harness::new();
        let file = harness.file("hymn.ly");
        std::fs::write(file.as_std_path(), "on disk\n").expect("the write succeeds");
        harness.settle(&file);

        // A store whose content for this file is an unsaved buffer.
        let fs = Arc::new(MemoryFileSystem::new());
        fs.insert_str(file.clone(), "on disk\n");
        let mut vfs = Vfs::new(fs, CaseSensitivity::Sensitive);
        let id = vfs.file_id(&file);
        vfs.set_overlay(id, Text::from_str("unsaved\n").unwrap());
        let version = vfs.version(id);

        std::fs::write(file.as_std_path(), "changed underneath\n").expect("the write succeeds");
        let events = harness.wait_for(|events| touches(events, &file));

        // The event reached us — which is what lets the language server tell the user.
        assert!(touches(&events, &file), "{events:?}");

        // And feeding it to the store changes neither the content nor the version.
        if let Some(id) = vfs.existing_file_id(&file) {
            vfs.notify_changed(id);
        }
        assert_eq!(vfs.contents(id).unwrap().to_string(), "unsaved\n");
        assert_eq!(vfs.version(id), version);
    }

    #[test]
    fn the_default_configuration_is_the_documented_one() {
        let config = WatcherConfig::default();
        assert_eq!(config.debounce(), Duration::from_millis(200));
        assert_eq!(config.debounce_ms, 200);
        assert_eq!(config.queue_capacity, 64);
    }

    #[cfg(feature = "async")]
    #[tokio::test]
    async fn the_async_driver_delivers_batches() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let root = crate::vfs::resolve_symlinks(
            &VfsPath::new(Utf8Path::from_path(temp.path()).expect("tempfile produces UTF-8 paths"))
                .expect("a temporary directory is absolute"),
        )
        .expect("a temporary directory can be resolved");

        let cancel = CancellationToken::new();
        let config = WatcherConfig {
            debounce_ms: 50,
            queue_capacity: 16,
        };
        let mut watcher = FileWatcher::new(&config, cancel.clone()).expect("the backend starts");
        watcher.watch(&root).expect("the directory is watchable");
        let mut receiver = watcher.into_async_receiver(8);

        let file = root.join("hymn.ly").unwrap();
        std::fs::write(file.as_std_path(), "c d e\n").expect("the write succeeds");

        let batch = tokio::time::timeout(Duration::from_secs(20), receiver.recv())
            .await
            .expect("a batch must arrive")
            .expect("the channel must stay open");
        assert!(!batch.events.is_empty());

        // Cancelling closes the channel, which is how the blocking task ends.
        cancel.cancel();
        let _ = tokio::time::timeout(Duration::from_secs(20), async {
            while receiver.recv().await.is_some() {}
        })
        .await;
    }
}
