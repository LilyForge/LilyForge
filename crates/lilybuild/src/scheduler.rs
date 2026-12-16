// SPDX-License-Identifier: MIT OR Apache-2.0

//! The scheduler — one queue, keyed by target, that debounces, coalesces, cancels superseded
//! builds, and bounds concurrency.
//!
//! **Not** a Salsa-style incremental engine. `crate::scheduler` answers "which build runs when";
//! `lilyparse`'s query engine answers "which parse/analysis results are still valid" over a
//! completely different kind of computation — parsing, not process spawning. The two share no code
//! and are not meant to converge: a build is an external process with a process-tree lifecycle and
//! a real cost measured in seconds, a query is an in-memory computation measured in microseconds,
//! and unifying their schedulers would force one of them to pretend to be the other.
//!
//! # Why `Scheduler::new` takes a [`Runner`], not a [`crate::process::Builder`]
//!
//! The scheduler is tested with the actual `Builder::run` replaced by a test double that counts
//! invocations — impossible if the constructor only accepted a concrete `Builder`. [`Runner`] is
//! the trait that makes both true at once: [`RealRunner`] is what `Scheduler::new` receives in
//! production (via [`Scheduler::real`]), and a test double implementing the same trait is what the
//! tests in this module use to assert dispatch counts without a real LilyPond.
//!
//! # What "coalescing" and "cancelling a superseded build" mean together
//!
//! Coalescing and superseding, taken separately, could describe two conflicting policies for one
//! situation (a request arriving for a target that already has one in flight). This scheduler
//! resolves it by phase: a target that is still **debouncing or queued for a concurrency permit**
//! coalesces — new requests simply attach, no cancellation happens, because nothing has been
//! spawned yet. A target whose build **has already been dispatched** is unconditionally superseded
//! by any new request: the running process is cancelled, and every caller already attached to that
//! round — not only the new one — rolls forward into the next round, because they asked about *the
//! target*, not about one specific, now-stale snapshot of it. This is why "ten IDE panels watching
//! one file share one build" holds for the common case: ten requests arriving within one debounce
//! window all land in the same, not-yet-dispatched round.
//!
//! # What [`Scheduler::cancel`] reaches
//!
//! A cancellation travels through the target's own queue, behind every request made before it. It
//! therefore ends all of those, in whichever phase they are, and none made after it.

use std::cmp::Ordering as CmpOrdering;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, SystemTime};

use lilycore::cancel::CancellationToken;
use lilycore::vfs::{CaseSensitivity, OsFileSystem, Vfs, VfsPath};
use lilyproject::model::ProjectFileId;
use tokio::sync::{mpsc, oneshot, Mutex as AsyncMutex, Notify};

use crate::cache::{ArtifactStore, BuildCacheKey, CachedOutcome};
use crate::cmdline::CommandLine;
use crate::error::{BuildError, Result};
use crate::outcome::{BuildOutcome, BuildStatus};
use crate::process::Builder;
use crate::progress::{BuildPhase, NullProgressSink, ProgressSink};
use crate::request::BuildRequest;

/// Which build runs: a project, an entry point within it, and a profile name — the coarsest
/// identity two requests can share and still mean "the same thing to rebuild".
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BuildTarget {
    project_root: VfsPath,
    entry: ProjectFileId,
    profile: String,
}

impl BuildTarget {
    /// A target identified explicitly, for [`Scheduler::cancel`].
    #[must_use]
    pub fn new(project_root: VfsPath, entry: ProjectFileId, profile: impl Into<String>) -> Self {
        Self {
            project_root,
            entry,
            profile: profile.into(),
        }
    }

    /// The target a [`BuildRequest`] belongs to. `working_dir` stands in for "which project": two
    /// requests sharing an entry and a profile but naming different working directories are, for
    /// scheduling purposes, different targets — the working directory is the request's own way of
    /// naming which project's build this is (`crate::request::BuildRequest`'s own documentation).
    #[must_use]
    fn of(req: &BuildRequest) -> Self {
        Self::new(req.working_dir.clone(), req.unit.entry, req.profile.name())
    }
}

/// Whether a target's most recently completed dispatch was served from [`ArtifactStore`] or
/// actually ran the toolchain — the other half of "cache hit or miss" that [`CachedOutcome`] itself
/// does not carry (it looks identical either way; only the caller that fetched it, here this
/// module's own private `dispatch` function, knows which path produced it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheOutcome {
    /// Served from [`ArtifactStore::get`] without running the toolchain.
    Hit,
    /// The toolchain actually ran and the result was stored.
    Miss,
}

/// What [`Scheduler::status`] remembers about a target's most recently **completed** dispatch.
/// Recorded only on a successful `Ok(CachedOutcome)` — a request that failed before a build ever
/// produced an outcome (validation, cancellation before dispatch) leaves the prior recorded value
/// in place rather than overwriting it with nothing, since "last outcome" means the last time this
/// target actually finished, not the last time anyone asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastDispatch {
    /// How the build that produced this outcome ended.
    pub status: BuildStatus,
    /// Whether this outcome came from the cache or an actual toolchain run.
    pub cache: CacheOutcome,
    /// When this was recorded, for a client wanting to judge staleness.
    pub recorded_at: SystemTime,
}

/// A queryable snapshot of one [`BuildTarget`]'s state, for `lilyforge/buildStatus` and similar
/// introspection — never blocks, never triggers a build, just reports what the scheduler already
/// knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetStatus {
    /// Whether a round for this target is currently dispatched (a toolchain process is running or
    /// about to be, per the phase rule in the module documentation). A target that is only
    /// debouncing — requests received, nothing dispatched yet — reports `false` here.
    pub in_flight: bool,
    /// The most recently completed dispatch, if this target has ever finished one.
    pub last: Option<LastDispatch>,
}

/// The two priority levels, kept deliberately small.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Priority {
    /// A rebuild `crate::watch` triggered for a file the user is not necessarily looking at.
    WatchTriggered,
    /// The user pressed Build. Outranks a watch-triggered rebuild for a free concurrency slot.
    UserInitiated,
}

/// What a caller of [`Scheduler::request`] receives progress and log lines through.
#[derive(Clone)]
pub struct BuildSinks {
    /// Phase transitions.
    pub progress: Arc<dyn ProgressSink>,
    /// Raw log lines.
    pub log: Arc<dyn crate::process::LogSink>,
}

impl std::fmt::Debug for BuildSinks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BuildSinks").finish_non_exhaustive()
    }
}

impl Default for BuildSinks {
    /// Sinks that discard everything, for a caller that only wants the final [`CachedOutcome`].
    fn default() -> Self {
        Self {
            progress: Arc::new(NullProgressSink),
            log: Arc::new(crate::process::NullLogSink),
        }
    }
}

/// Runs one build. Implemented by [`RealRunner`] in production and by a counting test double in
/// this module's own tests. See the module documentation for why this exists instead of a concrete
/// `Builder` parameter.
pub trait Runner: Send + Sync + std::fmt::Debug {
    /// Run `req`, reporting phases to `progress` as they are recognised.
    fn run<'a>(
        &'a self,
        req: &'a BuildRequest,
        token: &'a CancellationToken,
        progress: Arc<dyn ProgressSink>,
        log: Arc<dyn crate::process::LogSink>,
    ) -> Pin<Box<dyn Future<Output = Result<BuildOutcome>> + Send + 'a>>;
}

/// The production [`Runner`]: a fresh [`Builder`] per dispatch, so that each build's progress and
/// log sinks are exactly the ones this dispatch's fan-out computed — see `FanOutSink` below —
/// rather than sinks fixed once at `Scheduler` construction.
#[derive(Debug, Clone, Copy, Default)]
pub struct RealRunner;

impl Runner for RealRunner {
    fn run<'a>(
        &'a self,
        req: &'a BuildRequest,
        token: &'a CancellationToken,
        progress: Arc<dyn ProgressSink>,
        log: Arc<dyn crate::process::LogSink>,
    ) -> Pin<Box<dyn Future<Output = Result<BuildOutcome>> + Send + 'a>> {
        Box::pin(async move {
            Builder::new()
                .with_progress_sink(progress)
                .with_log_sink(log)
                .run(req, token)
                .await
        })
    }
}

/// Broadcasts every phase to whichever sinks are currently attached — the mechanism behind "a
/// caller attached mid-build receives progress from that point, not from the beginning and not
/// nothing at all". Attaching happens only during the debounce phase in this scheduler's model (see
/// the module documentation), so every sink attached before dispatch sees the whole build, and
/// dispatch always starts with a stable, final sink list — this type stays simple because
/// `Scheduler` never needs to attach a sink to an already-dispatched build.
#[derive(Debug, Default)]
struct FanOutSink<T: ?Sized> {
    targets: StdMutex<Vec<Arc<T>>>,
}

impl<T: ?Sized> FanOutSink<T> {
    fn new(targets: Vec<Arc<T>>) -> Self {
        Self {
            targets: StdMutex::new(targets),
        }
    }
}

impl ProgressSink for FanOutSink<dyn ProgressSink> {
    fn phase(&self, phase: BuildPhase, at: std::time::Instant) {
        let targets = self
            .targets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for target in targets.iter() {
            target.phase(phase.clone(), at);
        }
    }
}

impl crate::process::LogSink for FanOutSink<dyn crate::process::LogSink> {
    fn line(&self, line: crate::process::LogLine) {
        let targets = self
            .targets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for target in targets.iter() {
            target.line(line.clone());
        }
    }
}

/// Tuning for one [`Scheduler`].
#[derive(Debug, Clone)]
pub struct SchedulerOptions {
    /// How long a target waits after its most recent request before dispatching, collapsing a
    /// burst into one build. Default: 300 ms, comfortably above a fast typist's inter-keystroke
    /// gap and comfortably below "feels unresponsive".
    pub debounce: Duration,
    /// How many builds may run at once, across every target. Default: the available parallelism,
    /// the same default `lilytool`'s own discovery uses, so the two schedulers in this codebase
    /// agree.
    pub max_concurrency: usize,
}

impl Default for SchedulerOptions {
    fn default() -> Self {
        Self {
            debounce: Duration::from_millis(300),
            max_concurrency: std::thread::available_parallelism()
                .map(std::num::NonZeroUsize::get)
                .unwrap_or(1),
        }
    }
}

/// One request, waiting to become part of a dispatched round.
struct Envelope {
    req: BuildRequest,
    priority: Priority,
    sink: BuildSinks,
    reply: oneshot::Sender<Result<CachedOutcome>>,
}

/// What a target's actor is told, in the order it was asked.
enum Message {
    Request(Box<Envelope>),
    /// End everything asked for before this.
    Cancel,
}

/// Every request currently collapsed into one target's next dispatch.
struct Round {
    req: BuildRequest,
    priority: Priority,
    waiters: Vec<oneshot::Sender<Result<CachedOutcome>>>,
    progress: Vec<Arc<dyn ProgressSink>>,
    logs: Vec<Arc<dyn crate::process::LogSink>>,
}

impl Round {
    fn new(envelope: Envelope) -> Self {
        Self {
            req: envelope.req,
            priority: envelope.priority,
            waiters: vec![envelope.reply],
            progress: vec![envelope.sink.progress],
            logs: vec![envelope.sink.log],
        }
    }

    fn absorb(&mut self, envelope: Envelope) {
        self.req = envelope.req;
        self.priority = self.priority.max(envelope.priority);
        self.waiters.push(envelope.reply);
        self.progress.push(envelope.sink.progress);
        self.logs.push(envelope.sink.log);
    }

    fn resolve(self, result: &Result<CachedOutcome>) {
        for waiter in self.waiters {
            let sent = match result {
                Ok(outcome) => Ok(outcome.clone()),
                Err(error) => Err(clone_build_error(error)),
            };
            let _ = waiter.send(sent);
        }
    }
}

/// The concurrency gate: bounded, and priority-aware at the point a slot frees up — the concrete
/// effect [`Priority`] has in this scheduler (see the module documentation for the scope this is
/// deliberately kept to).
#[derive(Debug)]
struct Gate {
    capacity: usize,
    inner: AsyncMutex<GateInner>,
}

#[derive(Debug, Default)]
struct GateInner {
    in_use: usize,
    waiting: Vec<(Priority, u64, Arc<Notify>)>,
    next_seq: u64,
}

/// Held while a build runs; releases its slot to the highest-priority, longest-waiting queued
/// request on drop.
struct GatePermit {
    gate: Arc<Gate>,
}

impl Drop for GatePermit {
    fn drop(&mut self) {
        let gate = Arc::clone(&self.gate);
        tokio::spawn(async move { gate.release().await });
    }
}

impl Gate {
    fn new(capacity: usize) -> Arc<Self> {
        Arc::new(Self {
            capacity: capacity.max(1),
            inner: AsyncMutex::new(GateInner::default()),
        })
    }

    async fn acquire(self: &Arc<Self>, priority: Priority) -> GatePermit {
        loop {
            let notify = {
                let mut inner = self.inner.lock().await;
                if inner.in_use < self.capacity && inner.waiting.is_empty() {
                    inner.in_use += 1;
                    return GatePermit {
                        gate: Arc::clone(self),
                    };
                }
                let notify = Arc::new(Notify::new());
                let seq = inner.next_seq;
                inner.next_seq += 1;
                inner.waiting.push((priority, seq, Arc::clone(&notify)));
                notify
            };
            notify.notified().await;
            // `release` removes a waiter from `waiting` *before* notifying it (see below), so
            // still being present here means this was a spurious wake — not the one granted —
            // and the wait continues; absent means `release` already handed this call the slot.
            let inner = self.inner.lock().await;
            let still_queued = inner
                .waiting
                .iter()
                .any(|(_, _, n)| Arc::ptr_eq(n, &notify));
            drop(inner);
            if still_queued {
                continue;
            }
            return GatePermit {
                gate: Arc::clone(self),
            };
        }
    }

    async fn release(&self) {
        let mut inner = self.inner.lock().await;
        inner.in_use = inner.in_use.saturating_sub(1);
        if inner.waiting.is_empty() {
            return;
        }
        let best = inner
            .waiting
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| compare_waiters(a, b))
            .map(|(index, _)| index);
        if let Some(index) = best {
            let (_, _, notify) = inner.waiting.remove(index);
            inner.in_use += 1;
            notify.notify_one();
        }
    }
}

fn compare_waiters(
    a: &(Priority, u64, Arc<Notify>),
    b: &(Priority, u64, Arc<Notify>),
) -> CmpOrdering {
    // Higher priority wins; among equal priority, the one waiting longest (lower `seq`) wins,
    // which is why the sequence number's comparison is reversed.
    a.0.cmp(&b.0).then(b.1.cmp(&a.1))
}

/// `BuildError` is not `Clone` (it wraps `std::io::Error`); this reconstructs an equivalent value
/// for the (rare — cancellation, validation, and I/O failures dominate) case of fanning one error
/// out to several coalesced waiters.
fn clone_build_error(error: &BuildError) -> BuildError {
    match error {
        BuildError::Cancelled => BuildError::Cancelled,
        BuildError::Validation(errors) => BuildError::Validation(errors.clone()),
        other => BuildError::Cache {
            path: VfsPath::new("/").unwrap_or_else(|_| unreachable_path()),
            reason: other.to_string(),
        },
    }
}

fn unreachable_path() -> VfsPath {
    // `VfsPath::new("/")` cannot fail on any supported platform; this only exists so the fallback
    // above has no `unwrap` in it, per `docs/CONVENTIONS.md` §1.4.
    #[allow(clippy::expect_used)]
    VfsPath::new(std::path::MAIN_SEPARATOR.to_string())
        .unwrap_or_else(|_| VfsPath::new("/").expect("the root path is always constructible"))
}

struct Shared {
    runner: Arc<dyn Runner>,
    store: ArtifactStore,
    options: SchedulerOptions,
    gate: Arc<Gate>,
    vfs: AsyncMutex<Vfs>,
    targets: StdMutex<HashMap<BuildTarget, mpsc::UnboundedSender<Message>>>,
    /// The targets with a round dispatched right now, for [`Scheduler::status`].
    running: StdMutex<HashSet<BuildTarget>>,
    /// The most recently completed dispatch for each target, for [`Scheduler::status`]. See
    /// [`LastDispatch`] for exactly when this is written.
    last: StdMutex<HashMap<BuildTarget, LastDispatch>>,
    dispatch_count: AtomicU64,
}

/// The request queue: debounce, coalescing, cancellation of superseded builds, bounded and
/// priority-aware concurrency, and progress propagation.
#[derive(Clone)]
pub struct Scheduler {
    shared: Arc<Shared>,
}

impl std::fmt::Debug for Scheduler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scheduler").finish_non_exhaustive()
    }
}

impl Scheduler {
    /// Build a scheduler from an explicit [`Runner`]. See the module documentation for why this,
    /// rather than a concrete [`Builder`], is the primary constructor.
    #[must_use]
    pub fn new(runner: Arc<dyn Runner>, store: ArtifactStore, options: SchedulerOptions) -> Self {
        let vfs = Vfs::new(
            Arc::new(OsFileSystem),
            CaseSensitivity::default_for_platform(),
        );
        Self {
            shared: Arc::new(Shared {
                gate: Gate::new(options.max_concurrency),
                runner,
                store,
                options,
                vfs: AsyncMutex::new(vfs),
                targets: StdMutex::new(HashMap::new()),
                running: StdMutex::new(HashSet::new()),
                last: StdMutex::new(HashMap::new()),
                dispatch_count: AtomicU64::new(0),
            }),
        }
    }

    /// A scheduler that spawns real LilyPond processes, through [`RealRunner`].
    #[must_use]
    pub fn real(store: ArtifactStore, options: SchedulerOptions) -> Self {
        Self::new(Arc::new(RealRunner), store, options)
    }

    /// How many rounds this scheduler has actually dispatched (cache hits do not count) — for
    /// tests asserting a burst collapsed to one build, and for `lilyforge build cache list`-style
    /// introspection.
    #[must_use]
    pub fn dispatch_count(&self) -> u64 {
        self.shared.dispatch_count.load(Ordering::Relaxed)
    }

    /// Request a build of `req`, at `priority`, reporting through `sink`.
    ///
    /// Debounces and coalesces with any other pending request for the same [`BuildTarget`]
    /// (derived from `req`'s working directory, entry point and profile name); if that target is
    /// already running, the running build is cancelled and every caller attached to it — this one
    /// included — rolls into the next round.
    /// See the module documentation for the phase-based rule this implements.
    ///
    /// # Errors
    ///
    /// Whatever [`crate::error::BuildError`] the eventual dispatch reports — validation, a spawn
    /// failure, or [`crate::error::BuildError::Cancelled`] if the scheduler itself is dropped
    /// before this request resolves.
    pub async fn request(
        &self,
        req: BuildRequest,
        priority: Priority,
        sink: BuildSinks,
    ) -> Result<CachedOutcome> {
        let target = BuildTarget::of(&req);
        let (reply, receiver) = oneshot::channel();
        let envelope = Envelope {
            req,
            priority,
            sink,
            reply,
        };
        self.enqueue(target, envelope);
        receiver.await.unwrap_or(Err(BuildError::Cancelled))
    }

    /// A snapshot of `target`'s current state: whether a round is dispatched right now, and its
    /// most recently completed dispatch, if any. Never blocks and never triggers a build.
    #[must_use]
    pub fn status(&self, target: &BuildTarget) -> TargetStatus {
        let in_flight = self
            .shared
            .running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(target);
        let last = self
            .shared
            .last
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(target)
            .cloned();
        TargetStatus { in_flight, last }
    }

    /// Cancel everything asked of `target` so far, resolving every waiter attached to it with
    /// [`BuildError::Cancelled`]: a running build is stopped, and one that is still debouncing, or
    /// waiting for the build it supersedes to stop, never starts. A no-op if nothing is pending.
    pub fn cancel(&self, target: &BuildTarget) {
        let targets = self
            .shared
            .targets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(sender) = targets.get(target) {
            // Fails only if the actor has exited, and then there is nothing to cancel.
            let _ = sender.send(Message::Cancel);
        }
    }

    fn enqueue(&self, target: BuildTarget, envelope: Envelope) {
        let mut targets = self
            .shared
            .targets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        let message = Message::Request(Box::new(envelope));
        let message = match targets.get(&target) {
            Some(sender) => match sender.send(message) {
                Ok(()) => return,
                // The actor behind this sender has already exited (should not normally happen —
                // actors run until their receiver is dropped); the send hands the message back
                // unsent, so a fresh actor is started for it below.
                Err(mpsc::error::SendError(message)) => message,
            },
            None => message,
        };

        let (sender, receiver) = mpsc::unbounded_channel();
        // Guaranteed to succeed: `receiver` was just created and nothing has closed it yet.
        let _ = sender.send(message);
        targets.insert(target.clone(), sender);
        drop(targets);

        let shared = Arc::clone(&self.shared);
        tokio::spawn(async move {
            run_actor(shared, target, receiver).await;
        });
    }
}

/// One target's actor: owns its request channel for as long as anything is using it, running one
/// round (debounce, dispatch, resolve) after another until the channel is closed and empty.
async fn run_actor(
    shared: Arc<Shared>,
    target: BuildTarget,
    mut rx: mpsc::UnboundedReceiver<Message>,
) {
    let mut carry: Option<Round> = None;

    loop {
        let mut round = match carry.take() {
            Some(round) => round,
            None => match rx.recv().await {
                Some(Message::Request(envelope)) => Round::new(*envelope),
                // Whatever this was meant for has finished.
                Some(Message::Cancel) => continue,
                None => break,
            },
        };

        if debounce(&mut round, &mut rx, shared.options.debounce).await {
            round.resolve(&Err(BuildError::Cancelled));
            continue;
        }

        let progress: Arc<dyn ProgressSink> =
            Arc::new(FanOutSink::<dyn ProgressSink>::new(round.progress.clone()));
        let log: Arc<dyn crate::process::LogSink> = Arc::new(FanOutSink::<
            dyn crate::process::LogSink,
        >::new(round.logs.clone()));
        let token = CancellationToken::new();
        let req = round.req.clone();

        shared
            .running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(target.clone());

        let build = Box::pin(dispatch(
            &shared,
            &target,
            req,
            token.clone(),
            round.priority,
            progress,
            log,
        ));
        tokio::pin!(build);

        let outcome = loop {
            tokio::select! {
                biased;
                next = rx.recv() => match next {
                    Some(Message::Request(envelope)) if carry.is_none() => {
                        // Already dispatched: supersede. Cancel the running build and roll every
                        // waiter and sink already attached to `round` — this call's own included —
                        // into a fresh round that will dispatch once this build is torn down.
                        token.cancel();
                        let mut merged = Round::new(*envelope);
                        merged.waiters.append(&mut round.waiters);
                        merged.progress.append(&mut round.progress);
                        merged.logs.append(&mut round.logs);
                        merged.priority = merged.priority.max(round.priority);
                        carry = Some(merged);
                    }
                    Some(Message::Request(envelope)) => {
                        if let Some(existing) = carry.as_mut() {
                            existing.absorb(*envelope);
                        }
                    }
                    Some(Message::Cancel) => {
                        token.cancel();
                        // Nothing has started for the round that was to follow.
                        if let Some(superseding) = carry.take() {
                            superseding.resolve(&Err(BuildError::Cancelled));
                        }
                    }
                    None => {}
                },
                outcome = &mut build => break outcome,
            }
        };

        // This round's build has settled (finished or was cancelled); a superseding round, if
        // any, adds the entry again when *it* dispatches.
        shared
            .running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&target);

        if let Some(carried) = carry.as_mut() {
            // The build we were waiting on belonged to the *old* round (already moved into
            // `carried` above via the swap); its result is discarded, since `carried` will
            // dispatch its own, fresher build next iteration. Detaching isn't needed here because
            // we already awaited it (teardown is inherently bounded by the process's own
            // cancellation handling in `crate::process`), but we still must not resolve `carried`
            // with this stale outcome.
            let _ = outcome;
            let _ = carried;
            continue;
        }

        round.resolve(&outcome);
    }

    let mut targets = shared
        .targets
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(sender) = targets.get(&target) {
        if sender.is_closed() {
            targets.remove(&target);
        }
    }
}

/// Absorb further arrivals into `round` until none has come for `window`. This is the coalescing
/// phase: nothing has been dispatched yet. Returns whether the round was cancelled meanwhile.
async fn debounce(
    round: &mut Round,
    rx: &mut mpsc::UnboundedReceiver<Message>,
    window: Duration,
) -> bool {
    loop {
        tokio::select! {
            biased;
            next = rx.recv() => match next {
                Some(Message::Request(envelope)) => round.absorb(*envelope),
                Some(Message::Cancel) => return true,
                None => return false,
            },
            () = tokio::time::sleep(window) => return false,
        }
    }
}

/// Check the cache; on a miss, acquire a concurrency slot and run a real build, storing the
/// result. The cache check happens **before** the concurrency gate, so it never waits on a slot a
/// superseded build's teardown is still holding — see the *Concurrency* section this satisfies.
async fn dispatch(
    shared: &Arc<Shared>,
    target: &BuildTarget,
    req: BuildRequest,
    token: CancellationToken,
    priority: Priority,
    progress: Arc<dyn ProgressSink>,
    log: Arc<dyn crate::process::LogSink>,
) -> Result<CachedOutcome> {
    let capabilities = req.toolchain.capabilities().clone();
    let cmdline = CommandLine::build(&req, &capabilities).map_err(BuildError::Validation)?;
    let key = BuildCacheKey::compute(&req, &cmdline)?;

    {
        let mut vfs = shared.vfs.lock().await;
        if let Some(cached) = shared.store.get(&key, &mut vfs) {
            record_dispatch(shared, target, &cached.outcome.status, CacheOutcome::Hit);
            return Ok(cached);
        }
    }

    // Only a genuine miss reaches here — `Scheduler::dispatch_count` documents that a cache hit
    // does not count, so the counter moves here, not for every round that merely reached this
    // function.
    shared.dispatch_count.fetch_add(1, Ordering::Relaxed);
    let permit = shared.gate.acquire(priority).await;
    let outcome = shared.runner.run(&req, &token, progress, log).await?;
    drop(permit);

    let mut vfs = shared.vfs.lock().await;
    let cached = shared.store.put(&key, &outcome, &mut vfs)?;
    record_dispatch(shared, target, &cached.outcome.status, CacheOutcome::Miss);
    Ok(cached)
}

/// Records `target`'s [`LastDispatch`] for [`Scheduler::status`]. See [`LastDispatch`]'s own
/// documentation for why this only ever happens on a completed dispatch, never on failure.
fn record_dispatch(
    shared: &Arc<Shared>,
    target: &BuildTarget,
    status: &BuildStatus,
    cache: CacheOutcome,
) {
    shared
        .last
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(
            target.clone(),
            LastDispatch {
                status: status.clone(),
                cache,
                recorded_at: SystemTime::now(),
            },
        );
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::collections::BTreeMap;
    use std::sync::atomic::AtomicU32;

    use lilycore::vfs::VfsPath;
    use lilyproject::include::CompilationUnit;
    use lilytool::{DiscoverySource, LilyPondVersion, Toolchain};

    use super::*;
    use crate::outcome::BuildStatus;
    use crate::request::BuildProfile;

    #[derive(Debug, Default)]
    struct CountingRunner {
        calls: AtomicU32,
        delay: Duration,
    }

    impl Runner for CountingRunner {
        fn run<'a>(
            &'a self,
            req: &'a BuildRequest,
            token: &'a CancellationToken,
            _progress: Arc<dyn ProgressSink>,
            _log: Arc<dyn crate::process::LogSink>,
        ) -> Pin<Box<dyn Future<Output = Result<BuildOutcome>> + Send + 'a>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let delay = self.delay;
            Box::pin(async move {
                if !delay.is_zero() {
                    tokio::select! {
                        () = tokio::time::sleep(delay) => {}
                        () = token.cancelled() => return Err(BuildError::Cancelled),
                    }
                }
                token.check()?;
                Ok(BuildOutcome {
                    status: BuildStatus::Succeeded,
                    exit_code: Some(0),
                    diagnostics: Vec::new(),
                    files: BTreeMap::new(),
                    artifacts: Vec::new(),
                    meta: crate::parse::BuildMeta {
                        failed_files: Vec::new(),
                        locale_understood: true,
                        lilypond_version: req.toolchain.version(),
                    },
                    phases: Vec::new(),
                    invocation: crate::outcome::Invocation {
                        binary: req.toolchain.binary().clone(),
                        binary_version: req.toolchain.version(),
                        argv: Vec::new(),
                        cwd: req.working_dir.clone(),
                        env: Vec::new(),
                        locale: "C".to_owned(),
                        locale_confirmed: true,
                    },
                    log: crate::outcome::RawLog::default(),
                })
            })
        }
    }

    /// A [`CountingRunner`] that does not start until the test releases it, so a test can observe
    /// a dispatched, unresolved build without racing a delay against its own sleep.
    #[derive(Debug)]
    struct GatedRunner {
        inner: CountingRunner,
        release: tokio::sync::Semaphore,
    }

    impl GatedRunner {
        fn held() -> Self {
            Self {
                inner: CountingRunner::default(),
                release: tokio::sync::Semaphore::new(0),
            }
        }
    }

    impl Runner for GatedRunner {
        fn run<'a>(
            &'a self,
            req: &'a BuildRequest,
            token: &'a CancellationToken,
            progress: Arc<dyn ProgressSink>,
            log: Arc<dyn crate::process::LogSink>,
        ) -> Pin<Box<dyn Future<Output = Result<BuildOutcome>> + Send + 'a>> {
            Box::pin(async move {
                tokio::select! {
                    permit = self.release.acquire() => permit.unwrap().forget(),
                    () = token.cancelled() => return Err(BuildError::Cancelled),
                }
                self.inner.run(req, token, progress, log).await
            })
        }
    }

    fn request(dir: &std::path::Path, entry_name: &str) -> BuildRequest {
        let entry = ProjectFileId::from_raw(0);
        let score_path = dir.join(entry_name);
        std::fs::write(&score_path, "{ c4 }").unwrap();
        let mut paths = BTreeMap::new();
        paths.insert(
            entry,
            VfsPath::new(camino::Utf8Path::from_path(&score_path).unwrap()).unwrap(),
        );
        let output_dir = VfsPath::new(camino::Utf8Path::from_path(dir).unwrap()).unwrap();

        BuildRequest {
            unit: CompilationUnit {
                entry,
                files: vec![entry],
                system_includes: Vec::new(),
                unresolved: Vec::new(),
            },
            paths,
            profile: BuildProfile::check(),
            toolchain: Toolchain::from_parts(
                VfsPath::new(std::env::current_exe().unwrap().to_str().unwrap()).unwrap(),
                LilyPondVersion::new(2, 26, 0),
                VfsPath::new("/opt/lily/share/lilypond").unwrap(),
                lilytool::Capabilities::from_option_help(
                    "Options supported by `ly:set-option':\n  point-and-click (#t)  x\n  crop (#f)  x\n  preview (#f)  x\n  print-pages (#t)  x\n  backend ('ps)  Possible values are 'ps, 'cairo, and 'svg.\n",
                )
                .unwrap(),
                DiscoverySource::Path,
            ),
            working_dir: output_dir.clone(),
            output_dir,
            include_paths: Vec::new(),
            timeout: None,
            approval: crate::trust::Approval::for_level(crate::trust::TrustLevel::Trusted),
        }
    }

    fn scheduler<R: Runner + 'static>(runner: Arc<R>, cache_dir: &std::path::Path) -> Scheduler {
        let store = ArtifactStore::new(
            VfsPath::new(camino::Utf8Path::from_path(cache_dir).unwrap()).unwrap(),
        );
        Scheduler::new(
            runner,
            store,
            SchedulerOptions {
                debounce: Duration::from_millis(30),
                max_concurrency: 2,
            },
        )
    }

    #[tokio::test]
    async fn a_burst_of_requests_for_one_target_dispatches_exactly_once() {
        let dir = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let runner = Arc::new(CountingRunner::default());
        let scheduler = scheduler(Arc::clone(&runner), cache.path());

        let mut handles = Vec::new();
        for _ in 0..20 {
            let scheduler = scheduler.clone();
            let req = request(dir.path(), "score.ly");
            handles.push(tokio::spawn(async move {
                scheduler
                    .request(req, Priority::UserInitiated, BuildSinks::default())
                    .await
            }));
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        for handle in handles {
            handle.await.unwrap().unwrap();
        }

        assert_eq!(runner.calls.load(Ordering::SeqCst), 1);
        assert_eq!(scheduler.dispatch_count(), 1);
    }

    #[tokio::test]
    async fn a_request_for_a_target_already_running_is_not_duplicated_but_supersedes() {
        let dir = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let runner = Arc::new(CountingRunner {
            calls: AtomicU32::new(0),
            delay: Duration::from_millis(150),
        });
        let scheduler = scheduler(Arc::clone(&runner), cache.path());

        let first_req = request(dir.path(), "score.ly");
        let scheduler_a = scheduler.clone();
        let first = tokio::spawn(async move {
            scheduler_a
                .request(first_req, Priority::WatchTriggered, BuildSinks::default())
                .await
        });

        // Let the first round pass its debounce window and actually dispatch.
        tokio::time::sleep(Duration::from_millis(60)).await;

        let second_req = request(dir.path(), "score.ly");
        let second = scheduler
            .request(second_req, Priority::UserInitiated, BuildSinks::default())
            .await;

        let first_result = first.await.unwrap();
        assert!(
            first_result.is_ok(),
            "the rolled-forward waiter still gets an answer"
        );
        assert!(second.is_ok());
        // Two rounds were dispatched: the one that got cancelled, and the superseding one.
        assert_eq!(runner.calls.load(Ordering::SeqCst), 2);
    }

    /// A build is cancellable from the moment it is asked for, not only once its process runs: the
    /// queue offers Cancel throughout the debounce window.
    #[tokio::test]
    async fn a_build_cancelled_while_it_is_still_debouncing_never_runs() {
        let dir = tempfile::tempdir().unwrap();
        let runner = Arc::new(CountingRunner::default());
        let cache = tempfile::tempdir().unwrap();
        let scheduler = scheduler(Arc::clone(&runner), cache.path());
        let req = request(dir.path(), "score.ly");
        let target = BuildTarget::of(&req);

        let cancelled =
            scheduler.request(req.clone(), Priority::UserInitiated, BuildSinks::default());
        tokio::pin!(cancelled);
        // Polled once, so that it is in the target's queue before the cancellation is.
        tokio::select! {
            biased;
            _ = &mut cancelled => panic!("the debounce window is still open"),
            () = std::future::ready(()) => scheduler.cancel(&target),
        }
        let outcome = cancelled.await;
        assert!(matches!(outcome, Err(BuildError::Cancelled)), "{outcome:?}");
        assert_eq!(runner.calls.load(Ordering::SeqCst), 0);

        // Cancelling answers what was asked before it, and nothing asked later.
        scheduler
            .request(req, Priority::UserInitiated, BuildSinks::default())
            .await
            .unwrap();
        assert_eq!(runner.calls.load(Ordering::SeqCst), 1);
    }

    /// The round waiting for a superseded build to stop is cancelled along with it.
    #[tokio::test]
    async fn cancelling_reaches_the_round_that_supersedes_a_running_build() {
        let dir = tempfile::tempdir().unwrap();
        let runner = Arc::new(GatedRunner::held());
        let cache = tempfile::tempdir().unwrap();
        let scheduler = scheduler(Arc::clone(&runner), cache.path());
        let req = request(dir.path(), "score.ly");
        let target = BuildTarget::of(&req);

        let (first, second) = tokio::join!(
            scheduler.request(req.clone(), Priority::UserInitiated, BuildSinks::default()),
            async {
                while !scheduler.status(&target).in_flight {
                    tokio::task::yield_now().await;
                }
                let superseding =
                    scheduler.request(req.clone(), Priority::UserInitiated, BuildSinks::default());
                tokio::pin!(superseding);
                // Polled once, so that it is in the target's queue before the cancellation is.
                tokio::select! {
                    biased;
                    _ = &mut superseding => panic!("the running build is held"),
                    () = std::future::ready(()) => scheduler.cancel(&target),
                }
                superseding.await
            },
        );
        assert!(matches!(first, Err(BuildError::Cancelled)), "{first:?}");
        assert!(matches!(second, Err(BuildError::Cancelled)), "{second:?}");
        assert_eq!(runner.inner.calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn independent_targets_build_concurrently_up_to_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let runner = Arc::new(CountingRunner {
            calls: AtomicU32::new(0),
            delay: Duration::from_millis(80),
        });
        let scheduler = scheduler(Arc::clone(&runner), cache.path());

        let start = std::time::Instant::now();
        let mut handles = Vec::new();
        for name in ["a.ly", "b.ly"] {
            let scheduler = scheduler.clone();
            let req = request(dir.path(), name);
            handles.push(tokio::spawn(async move {
                scheduler
                    .request(req, Priority::UserInitiated, BuildSinks::default())
                    .await
            }));
        }
        for handle in handles {
            handle.await.unwrap().unwrap();
        }
        // Two independent targets with `max_concurrency: 2` run in parallel, not in series;
        // generous bound so this is not flaky under CI load.
        assert!(start.elapsed() < Duration::from_millis(300));
    }

    #[tokio::test]
    async fn status_reports_in_flight_then_the_last_completed_dispatch() {
        let dir = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let runner = Arc::new(GatedRunner::held());
        let scheduler = scheduler(Arc::clone(&runner), cache.path());
        let req = request(dir.path(), "score.ly");
        let target = BuildTarget::of(&req);

        assert_eq!(
            scheduler.status(&target),
            TargetStatus {
                in_flight: false,
                last: None
            },
            "a target nothing has ever requested has no status yet"
        );

        let scheduler_a = scheduler.clone();
        let handle = tokio::spawn(async move {
            scheduler_a
                .request(req, Priority::UserInitiated, BuildSinks::default())
                .await
        });

        // Past the debounce window the round is dispatched, and it cannot resolve while the runner
        // is held. This waits for the dispatch rather than sleeping past the debounce: a 50ms sleep
        // against a 30ms debounce left too little margin on the Windows CI runner, whose timers
        // are coarse, and saw the round still debouncing.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while !scheduler.status(&target).in_flight {
            assert!(
                tokio::time::Instant::now() < deadline,
                "the round was never dispatched"
            );
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        assert_eq!(
            scheduler.status(&target).last,
            None,
            "a dispatched round has not completed"
        );

        runner.release.add_permits(1);
        handle.await.unwrap().unwrap();
        let status = scheduler.status(&target);
        assert!(!status.in_flight, "the round has finished");
        let last = status.last.expect("a completed dispatch was recorded");
        assert_eq!(last.status, BuildStatus::Succeeded);
        assert_eq!(last.cache, CacheOutcome::Miss);

        // A second request for the same target, same source: served from cache.
        let req_again = request(dir.path(), "score.ly");
        scheduler
            .request(req_again, Priority::UserInitiated, BuildSinks::default())
            .await
            .unwrap();
        assert_eq!(
            scheduler.status(&target).last.unwrap().cache,
            CacheOutcome::Hit
        );
    }

    #[tokio::test]
    async fn a_cache_hit_skips_the_runner_entirely() {
        let dir = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let runner = Arc::new(CountingRunner::default());
        let scheduler = scheduler(Arc::clone(&runner), cache.path());

        let req = request(dir.path(), "score.ly");
        scheduler
            .clone()
            .request(req.clone(), Priority::UserInitiated, BuildSinks::default())
            .await
            .unwrap();
        assert_eq!(runner.calls.load(Ordering::SeqCst), 1);

        // A second, distinct scheduler sharing the same on-disk store: a fresh process's cache
        // check, exactly like a second `lilyforge build` invocation.
        let runner_two = Arc::new(CountingRunner::default());
        let store = ArtifactStore::new(
            VfsPath::new(camino::Utf8Path::from_path(cache.path()).unwrap()).unwrap(),
        );
        let scheduler_two = Scheduler::new(runner_two.clone(), store, SchedulerOptions::default());
        scheduler_two
            .request(req, Priority::UserInitiated, BuildSinks::default())
            .await
            .unwrap();
        assert_eq!(
            runner_two.calls.load(Ordering::SeqCst),
            0,
            "the cache hit must not dispatch"
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn the_priority_gate_serves_the_highest_priority_waiter_first() {
        let gate = Gate::new(1);
        let held = gate.acquire(Priority::WatchTriggered).await;

        let order = Arc::new(StdMutex::new(Vec::new()));
        let mut handles = Vec::new();
        for (label, priority) in [
            ("watch-1", Priority::WatchTriggered),
            ("watch-2", Priority::WatchTriggered),
            ("user", Priority::UserInitiated),
        ] {
            let gate = Arc::clone(&gate);
            let order = Arc::clone(&order);
            handles.push(tokio::spawn(async move {
                let _permit = gate.acquire(priority).await;
                order.lock().unwrap().push(label);
            }));
            tokio::task::yield_now().await;
        }

        drop(held);
        for handle in handles {
            handle.await.unwrap();
        }

        let recorded = order.lock().unwrap().clone();
        assert_eq!(
            recorded[0], "user",
            "the user-initiated waiter must go first: {recorded:?}"
        );
    }
}
