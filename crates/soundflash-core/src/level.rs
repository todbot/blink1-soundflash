// SPDX-FileCopyrightText: 2026 Tod Kurt / todbot for ThingM Corporation
// SPDX-License-Identifier: GPL-3.0-or-later
//! Lock-free handoff of audio levels from the OS audio callback to the
//! engine thread.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

pub const DB_FLOOR: f32 = -100.0;

/// Linear levels, 1.0 = full scale.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Level {
    pub rms: f32,
    pub peak: f32,
}

/// Holds the loudest buffer since the reader last took it, so a reader
/// slower than the audio callback can't miss a short sound.
#[derive(Default)]
pub struct LevelSlot {
    rms: AtomicU32,
    peak: AtomicU32,
    seq: AtomicU64,
}

/// Non-negative floats order the same as their bit patterns, which lets
/// an integer fetch_max keep the loudest value. Anything else (negative,
/// NaN) would break that order, so it becomes 0.
#[inline]
fn bits(level: f32) -> u32 {
    if level > 0.0 {
        level.to_bits()
    } else {
        0
    }
}

impl LevelSlot {
    pub const fn new() -> Self {
        Self { rms: AtomicU32::new(0), peak: AtomicU32::new(0), seq: AtomicU64::new(0) }
    }

    /// RT-safe: called from the audio callback, once per buffer.
    #[inline]
    pub fn store(&self, rms: f32, peak: f32) {
        self.rms.fetch_max(bits(rms), Ordering::Relaxed);
        self.peak.fetch_max(bits(peak), Ordering::Relaxed);
        self.seq.fetch_add(1, Ordering::Release);
    }

    /// Loudest level since the last `take`, and the count of buffers
    /// stored so far. An unchanged count means no new buffer arrived.
    /// Single reader only.
    pub fn take(&self) -> (Level, u64) {
        let seq = self.seq.load(Ordering::Acquire);
        let level = Level {
            rms: f32::from_bits(self.rms.swap(0, Ordering::Relaxed)),
            peak: f32::from_bits(self.peak.swap(0, Ordering::Relaxed)),
        };
        (level, seq)
    }
}

pub fn to_dbfs(linear: f32) -> f32 {
    if linear > 0.0 {
        (20.0 * linear.log10()).max(DB_FLOOR)
    } else {
        DB_FLOOR
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn take_returns_loudest_since_last_take() {
        let slot = LevelSlot::new();
        assert_eq!(slot.take(), (Level::default(), 0));
        slot.store(0.25, 0.75);
        slot.store(0.5, 0.6);
        slot.store(0.1, 0.2);
        assert_eq!(slot.take(), (Level { rms: 0.5, peak: 0.75 }, 3));
        assert_eq!(slot.take(), (Level::default(), 3));
        slot.store(1.0e-7, 1.0);
        assert_eq!(slot.take(), (Level { rms: 1.0e-7, peak: 1.0 }, 4));
    }

    #[test]
    fn bad_values_count_as_silence() {
        let slot = LevelSlot::new();
        slot.store(0.3, 0.3);
        slot.store(f32::NAN, -1.0);
        assert_eq!(slot.take().0, Level { rms: 0.3, peak: 0.3 });
    }

    #[test]
    fn dbfs() {
        assert_eq!(to_dbfs(1.0), 0.0);
        assert!((to_dbfs(0.1) + 20.0).abs() < 1e-4);
        assert_eq!(to_dbfs(0.0), DB_FLOOR);
        assert_eq!(to_dbfs(1.0e-9), DB_FLOOR);
        assert_eq!(to_dbfs(f32::NAN), DB_FLOOR);
    }
}
