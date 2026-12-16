// SPDX-License-Identifier: MIT OR Apache-2.0

//! The synthesizer backend: an [`Engine`] inside a `cpal` output stream.

use std::str::FromStr;
use std::sync::Arc;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamError};

use crate::control::Control;
use crate::engine::{Engine, Synth};
use crate::output::{Availability, BackendKind, OutputDevice};
use crate::scheduler::Output;
use crate::smf::ChannelMessage;
use crate::voice::ProofreadingVoice;

#[cfg(feature = "soundfont")]
use crate::soundfont::SoundFontSynth;

/// Frames rendered per engine call when a device asks for more at once. Also the size of the
/// preallocated scratch buffers, so no callback ever grows them.
const CHUNK_FRAMES: usize = 4096;

/// The platform's audio host.
#[cfg(not(windows))]
fn host() -> cpal::Host {
    cpal::default_host()
}

/// The platform's audio host, first used from a thread that never ends.
///
/// `cpal` keeps one device enumerator for the whole process and initialises COM for it on the thread
/// that asks first, releasing COM when that thread ends. Every session here has a thread of its own,
/// so without this the first session to close could take COM with it, and the next call would reach
/// the enumerator in a library Windows had already unloaded: an access violation, seen where no other
/// thread of the process keeps COM alive.
#[cfg(windows)]
fn host() -> cpal::Host {
    static KEPT_ALIVE: std::sync::Once = std::sync::Once::new();
    KEPT_ALIVE.call_once(|| {
        let (asked, answer) = std::sync::mpsc::channel::<()>();
        let keeper = std::thread::Builder::new()
            .name("lilyplay-com".to_owned())
            .spawn(move || {
                // Creates the enumerator; which device it names does not matter here.
                let _ = cpal::default_host().default_output_device();
                drop(asked);
                loop {
                    std::thread::park();
                }
            });
        match keeper {
            // Returns once the sender is dropped.
            Ok(_) => drop(answer.recv()),
            Err(error) => tracing::warn!(%error, "cannot keep the audio system initialised"),
        }
    });
    cpal::default_host()
}

pub(super) fn devices() -> Availability {
    let host = host();
    let default_id = host
        .default_output_device()
        .and_then(|device| device.id().ok())
        .map(|id| id.to_string());
    match host.output_devices() {
        Ok(devices) => Availability::Listed {
            devices: devices
                .filter_map(|device| {
                    let id = device.id().ok()?.to_string();
                    let name = device
                        .description()
                        .map_or_else(|_| id.clone(), |description| description.name().to_owned());
                    Some(OutputDevice {
                        is_default: default_id.as_deref() == Some(id.as_str()),
                        id,
                        name,
                        backend: BackendKind::Synthesizer,
                    })
                })
                .collect(),
        },
        Err(error) => Availability::Failed {
            reason: error.to_string(),
        },
    }
}

/// Either voice, so one stream closure serves both.
pub(super) enum AnySynth {
    // Both boxed: each synthesizer's fixed state is kilobytes, and the enum moves into the stream.
    Proofreading(Box<ProofreadingVoice>),
    #[cfg(feature = "soundfont")]
    SoundFont(Box<SoundFontSynth>),
}

impl Output for AnySynth {
    fn message(&mut self, message: ChannelMessage) {
        match self {
            Self::Proofreading(voice) => voice.message(message),
            #[cfg(feature = "soundfont")]
            Self::SoundFont(synth) => synth.message(message),
        }
    }

    fn release_all(&mut self) {
        match self {
            Self::Proofreading(voice) => voice.release_all(),
            #[cfg(feature = "soundfont")]
            Self::SoundFont(synth) => synth.release_all(),
        }
    }

    fn reset(&mut self) {
        match self {
            Self::Proofreading(voice) => voice.reset(),
            #[cfg(feature = "soundfont")]
            Self::SoundFont(synth) => synth.reset(),
        }
    }
}

impl Synth for AnySynth {
    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        match self {
            Self::Proofreading(voice) => voice.render(left, right),
            #[cfg(feature = "soundfont")]
            Self::SoundFont(synth) => synth.render(left, right),
        }
    }
}

/// The device a request resolved to, before a stream exists.
pub(super) struct ResolvedDevice {
    pub(super) device: cpal::Device,
    pub(super) id: String,
    pub(super) name: String,
    pub(super) config: cpal::SupportedStreamConfig,
}

/// Find the requested device, or the default one.
pub(super) fn resolve(device_id: Option<&str>) -> Result<ResolvedDevice, super::OpenError> {
    let host = host();
    let device = match device_id {
        Some(id) => {
            let parsed = cpal::DeviceId::from_str(id)
                .map_err(|_| super::OpenError::DeviceNotFound { id: id.to_owned() })?;
            host.device_by_id(&parsed)
                .ok_or_else(|| super::OpenError::DeviceNotFound { id: id.to_owned() })?
        }
        None => host
            .default_output_device()
            .ok_or(super::OpenError::NoDevice {
                backend: BackendKind::Synthesizer,
            })?,
    };
    let id = device
        .id()
        .map_or_else(|_| String::from("default"), |id| id.to_string());
    let name = device
        .description()
        .map_or_else(|_| id.clone(), |description| description.name().to_owned());
    let config = device
        .default_output_config()
        .map_err(|error| super::OpenError::Stream(error.to_string()))?;
    Ok(ResolvedDevice {
        device,
        id,
        name,
        config,
    })
}

/// Build and start the stream. Called on the session's own thread, which keeps the result.
pub(super) fn start(
    resolved: &ResolvedDevice,
    engine: Engine<AnySynth>,
    control: &Arc<Control>,
) -> Result<cpal::Stream, super::OpenError> {
    let config = resolved.config.config();
    let channels = usize::from(config.channels.max(1));
    let stream = match resolved.config.sample_format() {
        SampleFormat::F32 => build::<f32>(&resolved.device, &config, channels, engine, control),
        SampleFormat::F64 => build::<f64>(&resolved.device, &config, channels, engine, control),
        SampleFormat::I16 => build::<i16>(&resolved.device, &config, channels, engine, control),
        SampleFormat::I32 => build::<i32>(&resolved.device, &config, channels, engine, control),
        SampleFormat::U16 => build::<u16>(&resolved.device, &config, channels, engine, control),
        other => {
            return Err(super::OpenError::Stream(format!(
                "the device's sample format {other} is not supported"
            )))
        }
    }?;
    stream
        .play()
        .map_err(|error| super::OpenError::Stream(error.to_string()))?;
    Ok(stream)
}

fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    channels: usize,
    mut engine: Engine<AnySynth>,
    control: &Arc<Control>,
) -> Result<cpal::Stream, super::OpenError>
where
    T: SizedSample + FromSample<f32>,
{
    let mut left = vec![0.0f32; CHUNK_FRAMES];
    let mut right = vec![0.0f32; CHUNK_FRAMES];
    let errors = Arc::clone(control);
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _info: &cpal::OutputCallbackInfo| {
                for frames in data.chunks_mut(CHUNK_FRAMES * channels) {
                    let count = frames.len() / channels;
                    let (l, r) = (&mut left[..count], &mut right[..count]);
                    engine.render(l, r);
                    for (frame, (l, r)) in frames.chunks_mut(channels).zip(l.iter().zip(r.iter())) {
                        if channels == 1 {
                            frame[0] = T::from_sample((l + r) * 0.5);
                            continue;
                        }
                        frame[0] = T::from_sample(*l);
                        frame[1] = T::from_sample(*r);
                        for sample in &mut frame[2..] {
                            *sample = T::EQUILIBRIUM;
                        }
                    }
                }
            },
            move |error| match error {
                StreamError::BufferUnderrun => errors.report_late_block(),
                StreamError::DeviceNotAvailable | StreamError::StreamInvalidated => {
                    errors.report_device_lost();
                }
                StreamError::BackendSpecific { err } => {
                    // A platform error the stream does not survive is reported as a lost device; the
                    // detail is logged once here, never from the audio callback.
                    tracing::warn!(error = %err, "the audio stream reported a platform error");
                    errors.report_device_lost();
                }
            },
            None,
        )
        .map_err(|error| super::OpenError::Stream(error.to_string()))
}
