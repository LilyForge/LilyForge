// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`PlaybackSession`]: one timeline playing through one output, and every request made of it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::thread::{JoinHandle, Thread};
use std::time::Duration;

use super::audio::{self, AnySynth};
use super::port;
use crate::control::{Control, TrackMask, TransportState};
use crate::engine::Engine;
use crate::output::{ActiveOutput, ActiveVoice, BackendKind, PlaybackFault, PlaybackSnapshot};
use crate::scheduler::{PortScheduler, Sequencer};
#[cfg(feature = "soundfont")]
use crate::soundfont::LoadedSoundFont;
use crate::timeline::{MidiTimeline, MAX_TRACKS};
use crate::voice::ProofreadingVoice;

/// How long closing a session waits for its thread before detaching it.
pub const SHUTDOWN_DEADLINE: Duration = Duration::from_secs(2);

/// How long opening a session waits for the platform to produce a stream or a connection.
const OPEN_DEADLINE: Duration = Duration::from_secs(10);

/// What to open.
#[derive(Debug, Clone)]
pub struct OutputRequest {
    /// The backend.
    pub backend: BackendKind,
    /// The device or port, by [`crate::output::OutputDevice::id`]; `None` for the default.
    pub device_id: Option<String>,
    /// For the synthesizer, a SoundFont to render with. Ignored by a MIDI port.
    #[cfg(feature = "soundfont")]
    pub soundfont: Option<LoadedSoundFont>,
    /// Why a SoundFont the user asked for could not be loaded, to report beside the fallback voice.
    pub soundfont_problem: Option<String>,
}

impl OutputRequest {
    /// The default synthesizer on the default audio device, with the proofreading voice.
    #[must_use]
    pub fn default_synthesizer() -> Self {
        Self {
            backend: BackendKind::Synthesizer,
            device_id: None,
            #[cfg(feature = "soundfont")]
            soundfont: None,
            soundfont_problem: None,
        }
    }
}

/// Why a session could not be opened.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OpenError {
    /// The backend has no output at all on this machine.
    #[error("no {} is available", match backend { BackendKind::Synthesizer => "audio output device", BackendKind::MidiPort => "MIDI output port" })]
    NoDevice {
        /// The backend asked for.
        backend: BackendKind,
    },
    /// The requested device or port is not present now.
    #[error("the output `{id}` is not available")]
    DeviceNotFound {
        /// The identifier asked for.
        id: String,
    },
    /// The audio stream could not be built or started.
    #[error("the audio output could not be started: {0}")]
    Stream(String),
    /// The MIDI port could not be opened.
    #[error("the MIDI port could not be opened: {0}")]
    Port(String),
    /// The platform did not answer in time, or the session's thread could not start.
    #[error("the output did not start: {0}")]
    Thread(String),
}

/// A playing (or ready) session. See the module documentation of [`crate::native`].
pub struct PlaybackSession {
    timeline: Arc<MidiTimeline>,
    control: Arc<Control>,
    output: ActiveOutput,
    muted: TrackMask,
    soloed: TrackMask,
    worker: Option<Worker>,
}

struct Worker {
    shutdown: Arc<AtomicBool>,
    thread: Thread,
    done: mpsc::Receiver<()>,
    handle: JoinHandle<()>,
    wakes_on_request: bool,
}

impl std::fmt::Debug for PlaybackSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlaybackSession")
            .field("output", &self.output)
            .finish_non_exhaustive()
    }
}

impl PlaybackSession {
    /// Start `request` for `timeline`, stopped at the start.
    ///
    /// Blocks until the platform has produced the stream or connection, for at most ten seconds.
    ///
    /// # Errors
    ///
    /// [`OpenError::NoDevice`] or [`OpenError::DeviceNotFound`] when there is nothing to play
    /// through; [`OpenError::Stream`], [`OpenError::Port`] or [`OpenError::Thread`] when the
    /// platform refuses or does not answer.
    pub fn open(timeline: Arc<MidiTimeline>, request: OutputRequest) -> Result<Self, OpenError> {
        let control = Arc::new(Control::new());
        let shutdown = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = mpsc::channel::<Result<ActiveOutput, OpenError>>();
        let (done_tx, done_rx) = mpsc::channel::<()>();
        let backend = request.backend;

        let spawned = {
            let timeline = Arc::clone(&timeline);
            let control = Arc::clone(&control);
            let shutdown = Arc::clone(&shutdown);
            let builder = std::thread::Builder::new().name(match backend {
                BackendKind::Synthesizer => "lilyplay-audio".to_owned(),
                BackendKind::MidiPort => "lilyplay-midi-port".to_owned(),
            });
            builder.spawn(move || {
                match backend {
                    BackendKind::Synthesizer => {
                        run_synthesizer(timeline, &control, &request, &shutdown, &ready_tx);
                    }
                    BackendKind::MidiPort => {
                        run_port(timeline, &control, &request, &shutdown, &ready_tx);
                    }
                }
                let _ = done_tx.send(());
            })
        };
        let handle = spawned.map_err(|error| OpenError::Thread(error.to_string()))?;
        let worker = Worker {
            shutdown,
            thread: handle.thread().clone(),
            done: done_rx,
            handle,
            wakes_on_request: backend == BackendKind::MidiPort,
        };

        match ready_rx.recv_timeout(OPEN_DEADLINE) {
            Ok(Ok(output)) => Ok(Self {
                timeline,
                control,
                output,
                muted: TrackMask::NONE,
                soloed: TrackMask::NONE,
                worker: Some(worker),
            }),
            Ok(Err(error)) => {
                finish(worker);
                Err(error)
            }
            Err(RecvTimeoutError::Timeout) => {
                finish(worker);
                Err(OpenError::Thread(format!(
                    "no answer from the platform within {} seconds",
                    OPEN_DEADLINE.as_secs()
                )))
            }
            Err(RecvTimeoutError::Disconnected) => {
                finish(worker);
                Err(OpenError::Thread(
                    "the output thread ended before it started".to_owned(),
                ))
            }
        }
    }

    /// The timeline being played.
    #[must_use]
    pub fn timeline(&self) -> &Arc<MidiTimeline> {
        &self.timeline
    }

    /// The output being played through.
    #[must_use]
    pub fn output(&self) -> &ActiveOutput {
        &self.output
    }

    fn wake(&self) {
        if let Some(worker) = &self.worker {
            if worker.wakes_on_request {
                worker.thread.unpark();
            }
        }
    }

    /// Play from the current position.
    pub fn play(&self) {
        self.control.request_state(TransportState::Playing);
        self.wake();
    }

    /// Pause, holding the position.
    pub fn pause(&self) {
        self.control.request_state(TransportState::Paused);
        self.wake();
    }

    /// Stop and return to the start.
    pub fn stop(&self) {
        self.control.request_state(TransportState::Stopped);
        self.wake();
    }

    /// Move to `micros`, clamped to the duration. A stopped session is paused there; a playing one
    /// keeps playing from there.
    pub fn seek(&self, micros: u64) {
        if self.control.requested_state() == TransportState::Stopped {
            self.control.request_state(TransportState::Paused);
        }
        self.control
            .request_seek(micros.min(self.timeline.duration_micros()));
        self.wake();
    }

    /// Set the proofreading speed, in percent; clamped to 25–200.
    pub fn set_speed(&self, percent: u32) {
        self.control.request_speed(percent);
        self.wake();
    }

    /// Set the output volume, in decibels; clamped to the range [`crate::control::MIN_VOLUME_DB`]
    /// to [`crate::control::MAX_VOLUME_DB`]. The synthesizer applies it within one block, without a
    /// click; a MIDI port has no audio to apply it to.
    pub fn set_volume_db(&self, db: i32) {
        self.control.request_volume_db(db);
    }

    /// Mute or unmute a track.
    pub fn set_muted(&mut self, track: u16, muted: bool) {
        self.muted.set(track, muted);
        self.apply_audible();
    }

    /// Solo or unsolo a track.
    pub fn set_soloed(&mut self, track: u16, soloed: bool) {
        self.soloed.set(track, soloed);
        self.apply_audible();
    }

    fn apply_audible(&self) {
        self.control
            .request_audible(TrackMask::audible(&self.muted, &self.soloed));
        self.wake();
    }

    /// What the transport displays now. Never blocks the real-time side.
    #[must_use]
    pub fn snapshot(&self) -> PlaybackSnapshot {
        let (state, micros) = self.control.published();
        let faults = self.control.faults();
        let members = |mask: &TrackMask| {
            (0..u16::try_from(MAX_TRACKS).unwrap_or(u16::MAX))
                .filter(|track| mask.contains(*track))
                .collect()
        };
        PlaybackSnapshot {
            state,
            position: self.timeline.position(micros),
            duration_micros: self.timeline.duration_micros(),
            speed_percent: self.control.speed_percent(),
            volume_db: self.control.volume_db(),
            muted: members(&self.muted),
            soloed: members(&self.soloed),
            output: self.output.clone(),
            fault: faults.device_lost.then_some(PlaybackFault::DeviceLost),
            late_blocks: faults.late_blocks,
        }
    }

    /// Stop the output and wait for its thread, for at most [`SHUTDOWN_DEADLINE`]. Returns whether
    /// the thread finished in time.
    pub fn close(mut self) -> bool {
        self.worker.take().is_none_or(finish)
    }
}

impl Drop for PlaybackSession {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            finish(worker);
        }
    }
}

/// Signal a worker and wait for it within the deadline; detach it when it does not finish.
fn finish(worker: Worker) -> bool {
    worker.shutdown.store(true, Ordering::Release);
    worker.thread.unpark();
    match worker.done.recv_timeout(SHUTDOWN_DEADLINE) {
        Ok(()) | Err(RecvTimeoutError::Disconnected) => {
            let _ = worker.handle.join();
            true
        }
        Err(RecvTimeoutError::Timeout) => {
            tracing::warn!(
                thread = worker.thread.name().unwrap_or("lilyplay"),
                deadline_ms = SHUTDOWN_DEADLINE.as_millis(),
                "a playback output did not stop in time and was detached"
            );
            false
        }
    }
}

fn park_until(shutdown: &AtomicBool) {
    while !shutdown.load(Ordering::Acquire) {
        std::thread::park();
    }
}

fn run_synthesizer(
    timeline: Arc<MidiTimeline>,
    control: &Arc<Control>,
    request: &OutputRequest,
    shutdown: &AtomicBool,
    ready: &mpsc::Sender<Result<ActiveOutput, OpenError>>,
) {
    let resolved = match audio::resolve(request.device_id.as_deref()) {
        Ok(resolved) => resolved,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    let sample_rate = resolved.config.sample_rate();
    let (synth, voice) = choose_voice(request, sample_rate);
    let engine = Engine::new(
        Sequencer::new(timeline, Arc::clone(control)),
        synth,
        sample_rate,
    );
    let stream = match audio::start(&resolved, engine, control) {
        Ok(stream) => stream,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    let _ = ready.send(Ok(ActiveOutput {
        backend: BackendKind::Synthesizer,
        device_id: resolved.id.clone(),
        device_name: resolved.name.clone(),
        voice,
        sample_rate: Some(sample_rate),
    }));
    park_until(shutdown);
    drop(stream);
}

#[cfg(feature = "soundfont")]
fn choose_voice(request: &OutputRequest, sample_rate: u32) -> (AnySynth, ActiveVoice) {
    if let Some(font) = &request.soundfont {
        match font.synthesizer(sample_rate) {
            Ok(synth) => {
                return (
                    AnySynth::SoundFont(Box::new(synth)),
                    ActiveVoice::SoundFont {
                        name: font.name.clone(),
                    },
                )
            }
            Err(error) => {
                return (
                    AnySynth::Proofreading(Box::new(ProofreadingVoice::new(sample_rate))),
                    ActiveVoice::Proofreading {
                        fallback_reason: Some(error.to_string()),
                    },
                )
            }
        }
    }
    (
        AnySynth::Proofreading(Box::new(ProofreadingVoice::new(sample_rate))),
        ActiveVoice::Proofreading {
            fallback_reason: request.soundfont_problem.clone(),
        },
    )
}

#[cfg(not(feature = "soundfont"))]
fn choose_voice(request: &OutputRequest, sample_rate: u32) -> (AnySynth, ActiveVoice) {
    (
        AnySynth::Proofreading(Box::new(ProofreadingVoice::new(sample_rate))),
        ActiveVoice::Proofreading {
            fallback_reason: request.soundfont_problem.clone(),
        },
    )
}

fn run_port(
    timeline: Arc<MidiTimeline>,
    control: &Arc<Control>,
    request: &OutputRequest,
    shutdown: &AtomicBool,
    ready: &mpsc::Sender<Result<ActiveOutput, OpenError>>,
) {
    let (connection, device_id, device_name) = match port::connect(request.device_id.as_deref()) {
        Ok(connected) => connected,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    let scheduler = PortScheduler::new(Sequencer::new(timeline, Arc::clone(control)));
    let _ = ready.send(Ok(ActiveOutput {
        backend: BackendKind::MidiPort,
        device_id,
        device_name,
        voice: ActiveVoice::External,
        sample_rate: None,
    }));
    port::run(connection, scheduler, control, shutdown);
}
