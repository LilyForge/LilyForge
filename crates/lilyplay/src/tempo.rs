// SPDX-License-Identifier: MIT OR Apache-2.0

//! Exact conversion between ticks and time, and between ticks and bars.
//!
//! # Exactness
//!
//! A tempo segment starting at tick `t₀` with `μ` microseconds per quarter note places tick `t` at
//! `start + (t − t₀)·μ / ppq` microseconds. Summing floored per-segment results would drift by up to
//! one microsecond per tempo change; [`TempoMap`] instead keeps each segment's start as the exact
//! numerator `Σ Δt·μ` — in units of *microseconds × ppq* — and floors only once, at the query. A
//! score with ten thousand tempo changes therefore places its last note exactly where a single
//! rational computation would.
//!
//! Before the first tempo event the tempo is 120 quarter notes per minute (500,000 µs), the
//! specification's default; before the first time signature the meter is 4/4.

/// Microseconds per quarter note before any tempo event: 120 BPM.
pub const DEFAULT_MICROS_PER_QUARTER: u32 = 500_000;

/// One constant-tempo stretch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TempoSegment {
    tick: u64,
    /// The segment's start, as microseconds × ppq.
    start_scaled: u128,
    micros_per_quarter: u32,
}

/// The tempo changes of a file, in tick order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TempoMap {
    ppq: u16,
    segments: Vec<TempoSegment>,
}

impl TempoMap {
    /// A map from `(tick, microseconds per quarter note)` changes in any order. Of several changes
    /// at one tick the last in the input wins, as it would when the file is played.
    #[must_use]
    pub fn new(ppq: u16, mut changes: Vec<(u64, u32)>) -> Self {
        let ppq = ppq.max(1);
        changes.sort_by_key(|(tick, _)| *tick);
        let mut segments = vec![TempoSegment {
            tick: 0,
            start_scaled: 0,
            micros_per_quarter: DEFAULT_MICROS_PER_QUARTER,
        }];
        for (tick, micros) in changes {
            let micros = micros.max(1);
            let Some(last) = segments.last_mut() else {
                continue;
            };
            if last.tick == tick {
                last.micros_per_quarter = micros;
                continue;
            }
            let start_scaled = last.start_scaled
                + u128::from(tick - last.tick) * u128::from(last.micros_per_quarter);
            segments.push(TempoSegment {
                tick,
                start_scaled,
                micros_per_quarter: micros,
            });
        }
        Self { ppq, segments }
    }

    /// Ticks per quarter note.
    #[must_use]
    pub fn ppq(&self) -> u16 {
        self.ppq
    }

    fn segment_for_tick(&self, tick: u64) -> &TempoSegment {
        let index = self
            .segments
            .partition_point(|segment| segment.tick <= tick)
            .saturating_sub(1);
        &self.segments[index]
    }

    /// Microseconds from the start to `tick`, floored.
    #[must_use]
    pub fn micros_at(&self, tick: u64) -> u64 {
        let segment = self.segment_for_tick(tick);
        let scaled = segment.start_scaled
            + u128::from(tick - segment.tick) * u128::from(segment.micros_per_quarter);
        u64::try_from(scaled / u128::from(self.ppq)).unwrap_or(u64::MAX)
    }

    /// The last tick whose [`TempoMap::micros_at`] is no later than `micros`.
    #[must_use]
    pub fn tick_at(&self, micros: u64) -> u64 {
        // `micros_at(t) ≤ m` ⟺ `scaled(t) < (m + 1)·ppq`, so the largest such tick is the floor
        // of the scaled position one below that bound.
        let target = (u128::from(micros) + 1) * u128::from(self.ppq) - 1;
        let index = self
            .segments
            .partition_point(|segment| segment.start_scaled <= target)
            .saturating_sub(1);
        let segment = &self.segments[index];
        let ticks = (target - segment.start_scaled) / u128::from(segment.micros_per_quarter);
        segment
            .tick
            .saturating_add(u64::try_from(ticks).unwrap_or(u64::MAX))
    }

    /// Microseconds per quarter note in force at `tick`.
    #[must_use]
    pub fn micros_per_quarter_at(&self, tick: u64) -> u32 {
        self.segment_for_tick(tick).micros_per_quarter
    }

    /// How many tempo segments the map holds, the implicit initial one included.
    #[must_use]
    pub fn len(&self) -> usize {
        self.segments.len()
    }

    /// Never true: a map always holds its initial segment.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        false
    }

    /// Each segment as `(tick, microseconds per quarter note)`.
    pub fn changes(&self) -> impl Iterator<Item = (u64, u32)> + '_ {
        self.segments
            .iter()
            .map(|segment| (segment.tick, segment.micros_per_quarter))
    }
}

/// A position in bars and beats, both 1-based, as a score would count them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub struct BarBeat {
    /// The bar, counted from 1 at the start of the file.
    pub bar: u32,
    /// The beat within the bar, from 1, in the time signature's denominator.
    pub beat: u32,
    /// Ticks past the start of the beat.
    pub tick_in_beat: u32,
    /// The time signature in force, numerator first.
    pub signature: (u8, u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MeterSegment {
    tick: u64,
    first_bar: u32,
    numerator: u8,
    denominator_power: u8,
}

/// The time-signature changes of a file.
///
/// Bars are counted from each change as though it fell on a bar line, which is what LilyPond
/// writes. A change in the middle of a bar restarts the count there: the display then disagrees
/// with the printed score, and it is labelled as a display, never used for mapping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeterMap {
    ppq: u16,
    segments: Vec<MeterSegment>,
}

impl MeterMap {
    /// A map from `(tick, numerator, denominator as a power of two)` changes in any order.
    #[must_use]
    pub fn new(ppq: u16, mut changes: Vec<(u64, u8, u8)>) -> Self {
        let ppq = ppq.max(1);
        changes.sort_by_key(|(tick, _, _)| *tick);
        let mut segments = vec![MeterSegment {
            tick: 0,
            first_bar: 1,
            numerator: 4,
            denominator_power: 2,
        }];
        for (tick, numerator, denominator_power) in changes {
            let numerator = numerator.max(1);
            let denominator_power = denominator_power.min(6);
            let Some(last) = segments.last().copied() else {
                continue;
            };
            if last.tick == tick {
                if let Some(slot) = segments.last_mut() {
                    slot.numerator = numerator;
                    slot.denominator_power = denominator_power;
                }
                continue;
            }
            let bar_ticks = Self::bar_ticks(ppq, last.numerator, last.denominator_power);
            let bars = (tick - last.tick).div_ceil(bar_ticks);
            segments.push(MeterSegment {
                tick,
                first_bar: last
                    .first_bar
                    .saturating_add(u32::try_from(bars).unwrap_or(u32::MAX)),
                numerator,
                denominator_power,
            });
        }
        Self { ppq, segments }
    }

    fn beat_ticks(ppq: u16, denominator_power: u8) -> u64 {
        // A quarter note is `ppq` ticks; a beat of 1/2ⁿ is ppq·4/2ⁿ.
        ((u64::from(ppq) * 4) >> denominator_power).max(1)
    }

    fn bar_ticks(ppq: u16, numerator: u8, denominator_power: u8) -> u64 {
        Self::beat_ticks(ppq, denominator_power) * u64::from(numerator)
    }

    /// Each meter segment as `(tick, first bar, numerator, denominator)`, the implicit initial 4/4
    /// included.
    pub fn changes(&self) -> impl Iterator<Item = (u64, u32, u8, u8)> + '_ {
        self.segments.iter().map(|segment| {
            (
                segment.tick,
                segment.first_bar,
                segment.numerator,
                1 << segment.denominator_power,
            )
        })
    }

    /// Where `tick` falls in bars and beats.
    #[must_use]
    pub fn bar_beat(&self, tick: u64) -> BarBeat {
        let index = self
            .segments
            .partition_point(|segment| segment.tick <= tick)
            .saturating_sub(1);
        let segment = self.segments[index];
        let beat_ticks = Self::beat_ticks(self.ppq, segment.denominator_power);
        let bar_ticks = beat_ticks * u64::from(segment.numerator);
        let offset = tick - segment.tick;
        let bars = offset / bar_ticks;
        let in_bar = offset % bar_ticks;
        BarBeat {
            bar: segment
                .first_bar
                .saturating_add(u32::try_from(bars).unwrap_or(u32::MAX)),
            beat: u32::try_from(in_bar / beat_ticks).unwrap_or(u32::MAX) + 1,
            tick_in_beat: u32::try_from(in_bar % beat_ticks).unwrap_or(u32::MAX),
            signature: (segment.numerator, 1 << segment.denominator_power),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use proptest::prelude::*;

    use super::*;

    #[test]
    fn default_tempo_is_120_bpm() {
        let map = TempoMap::new(384, Vec::new());
        assert_eq!(map.micros_at(384), 500_000);
        assert_eq!(map.tick_at(500_000), 384);
        assert_eq!(map.micros_per_quarter_at(0), 500_000);
    }

    #[test]
    fn a_tempo_change_starts_a_new_segment() {
        // 90 BPM for four bars of 4/4, then 120.
        let map = TempoMap::new(384, vec![(0, 666_667), (6144, 500_000)]);
        assert_eq!(map.len(), 2);
        // 16 quarters at 666,667 µs.
        assert_eq!(map.micros_at(6144), 10_666_672);
        assert_eq!(map.micros_at(6144 + 384), 10_666_672 + 500_000);
        assert_eq!(map.tick_at(10_666_672 + 500_000), 6144 + 384);
        assert_eq!(map.micros_per_quarter_at(6143), 666_667);
        assert_eq!(map.micros_per_quarter_at(6144), 500_000);
    }

    #[test]
    fn the_last_change_at_a_tick_wins() {
        let map = TempoMap::new(384, vec![(0, 400_000), (0, 600_000)]);
        assert_eq!(map.micros_per_quarter_at(0), 600_000);
    }

    #[test]
    fn many_tempo_changes_do_not_accumulate_rounding() {
        // 10,000 segments of one tick each at a tempo that does not divide evenly.
        let changes: Vec<(u64, u32)> = (0..10_000).map(|t| (t, 333_333)).collect();
        let map = TempoMap::new(384, changes);
        let exact = u128::from(10_000u64) * 333_333 / 384;
        assert_eq!(u128::from(map.micros_at(10_000)), exact);
    }

    proptest! {
        #[test]
        fn tick_at_inverts_micros_at(
            tempos in proptest::collection::vec((1u64..5000, 100_000u32..2_000_000), 0..20),
            tick in 0u64..200_000,
        ) {
            let mut at = 0;
            let changes = tempos.into_iter().map(|(delta, tempo)| { at += delta; (at, tempo) }).collect();
            let map = TempoMap::new(384, changes);
            let micros = map.micros_at(tick);
            // Flooring can map two adjacent ticks to one microsecond only when a tick is shorter
            // than a microsecond, which these tempos never produce.
            prop_assert_eq!(map.tick_at(micros), tick);
            prop_assert!(map.micros_at(tick + 1) > micros);
        }
    }

    #[test]
    fn bars_and_beats_follow_the_meter() {
        let map = MeterMap::new(384, vec![(0, 4, 2), (3072, 3, 3)]);
        assert_eq!(
            map.bar_beat(0),
            BarBeat {
                bar: 1,
                beat: 1,
                tick_in_beat: 0,
                signature: (4, 4)
            }
        );
        assert_eq!(map.bar_beat(384 * 5 + 10).bar, 2);
        assert_eq!(map.bar_beat(384 * 5 + 10).beat, 2);
        assert_eq!(map.bar_beat(384 * 5 + 10).tick_in_beat, 10);
        // 3/8 from bar 3: an eighth is 192 ticks.
        let at = map.bar_beat(3072 + 192 * 4);
        assert_eq!((at.bar, at.beat, at.signature), (4, 2, (3, 8)));
    }

    #[test]
    fn a_mid_bar_meter_change_restarts_the_count_at_the_next_bar_number() {
        let map = MeterMap::new(384, vec![(0, 4, 2), (384, 2, 2)]);
        assert_eq!(map.bar_beat(384).bar, 2);
    }
}
