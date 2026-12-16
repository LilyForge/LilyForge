// SPDX-License-Identifier: MIT OR Apache-2.0

//! The MIDI-port backend: a [`PortScheduler`] on its own thread, sending through `midir`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use midir::{MidiOutput, MidiOutputConnection};

use crate::control::{Control, TransportState};
use crate::output::{Availability, BackendKind, OutputDevice};
use crate::scheduler::{Output, PortScheduler};
use crate::smf::ChannelMessage;

/// The client name LilyForge registers with the platform's MIDI service.
const CLIENT_NAME: &str = "LilyForge";

/// A wake-up later than its deadline by more than this counts as late.
const LATE_MICROS: u64 = 5_000;

pub(super) fn devices() -> Availability {
    let output = match MidiOutput::new(CLIENT_NAME) {
        Ok(output) => output,
        Err(error) => {
            return Availability::Failed {
                reason: error.to_string(),
            }
        }
    };
    let ports = output.ports();
    Availability::Listed {
        devices: ports
            .iter()
            .enumerate()
            .filter_map(|(index, port)| {
                Some(OutputDevice {
                    id: port.id(),
                    name: output.port_name(port).ok()?,
                    backend: BackendKind::MidiPort,
                    is_default: index == 0,
                })
            })
            .collect(),
    }
}

/// Open a connection to the port `id`, or to the first port. Returns the connection, the port's id
/// and its name.
pub(super) fn connect(
    id: Option<&str>,
) -> Result<(MidiOutputConnection, String, String), super::OpenError> {
    let output =
        MidiOutput::new(CLIENT_NAME).map_err(|error| super::OpenError::Port(error.to_string()))?;
    let port = match id {
        Some(id) => output
            .find_port_by_id(id)
            .ok_or_else(|| super::OpenError::DeviceNotFound { id: id.to_owned() })?,
        None => output
            .ports()
            .into_iter()
            .next()
            .ok_or(super::OpenError::NoDevice {
                backend: BackendKind::MidiPort,
            })?,
    };
    let port_id = port.id();
    let name = output.port_name(&port).unwrap_or_else(|_| port_id.clone());
    let connection = output
        .connect(&port, "LilyForge playback")
        .map_err(|error| super::OpenError::Port(error.to_string()))?;
    Ok((connection, port_id, name))
}

/// Sends to a connection and remembers whether the port has failed.
struct PortOutput {
    connection: MidiOutputConnection,
    failed: bool,
}

impl PortOutput {
    fn send(&mut self, bytes: &[u8]) {
        if !self.failed && self.connection.send(bytes).is_err() {
            self.failed = true;
        }
    }

    fn every_channel(&mut self, controller: u8) {
        for channel in 0..16u8 {
            self.send(&[0xB0 | channel, controller, 0]);
        }
    }
}

impl Output for PortOutput {
    fn message(&mut self, message: ChannelMessage) {
        let (bytes, len) = message.to_bytes();
        self.send(&bytes[..len]);
    }

    fn release_all(&mut self) {
        // All Notes Off on every channel: the receiving synthesizer's own releases apply.
        self.every_channel(123);
    }

    fn reset(&mut self) {
        // All Sound Off, then Reset All Controllers.
        self.every_channel(120);
        self.every_channel(121);
    }
}

/// The scheduling loop. Returns when `shutdown` is set or the port fails.
pub(super) fn run(
    connection: MidiOutputConnection,
    mut scheduler: PortScheduler,
    control: &Arc<Control>,
    shutdown: &AtomicBool,
) {
    let mut output = PortOutput {
        connection,
        failed: false,
    };
    let origin = Instant::now();
    let now = || u64::try_from(origin.elapsed().as_micros()).unwrap_or(u64::MAX);

    while !shutdown.load(Ordering::Acquire) {
        let next = scheduler.poll(now(), &mut output);
        if output.failed {
            control.report_device_lost();
            break;
        }
        let playing = scheduler.sequencer().state() == TransportState::Playing;
        loop {
            if shutdown.load(Ordering::Acquire) {
                break;
            }
            let current = now();
            if current >= next {
                if playing && current - next > LATE_MICROS {
                    control.report_late_block();
                }
                break;
            }
            let remaining = next - current;
            if playing && remaining <= 1_000 {
                // The last millisecond before a deadline: `park_timeout` lateness is ~0.7 ms at p50
                // (MIDI-PLAYBACK.md §8), so yield instead of sleeping through the deadline.
                std::thread::yield_now();
            } else {
                // A request unparks the thread, so a pause or seek is never held up by this sleep.
                std::thread::park_timeout(Duration::from_micros(
                    remaining.saturating_sub(1_000).max(100),
                ));
            }
        }
    }

    // Leave the receiving synthesizer silent, whatever state the transport was in.
    output.every_channel(123);
    output.every_channel(120);
    output.connection.close();
}
