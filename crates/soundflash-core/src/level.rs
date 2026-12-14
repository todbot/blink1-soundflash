//! Lock-free handoff of the latest audio level from the OS audio callback
//! to the engine thread.

use std::sync::atomic::{AtomicU64, Ordering};

pub const DB_FLOOR: f32 = -100.0;

/// Linear levels, 1.0 = full scale.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Level {
    pub rms: f32,
    pub peak: f32,
}

#[derive(Default)]
pub struct LevelSlot {
    bits: AtomicU64,
    seq: AtomicU64,
}

impl LevelSlot {
    pub const fn new() -> Self {
        Self { bits: AtomicU64::new(0), seq: AtomicU64::new(0) }
    }

    /// RT-safe: called from the audio callback.
    #[inline]
    pub fn store(&self, rms: f32, peak: f32) {
        let bits = ((rms.to_bits() as u64) << 32) | peak.to_bits() as u64;
        self.bits.store(bits, Ordering::Relaxed);
        self.seq.fetch_add(1, Ordering::Release);
    }

    /// Latest level and the update count. An unchanged count between reads
    /// means the capture callback has stalled.
    pub fn load(&self) -> (Level, u64) {
        let seq = self.seq.load(Ordering::Acquire);
        let bits = self.bits.load(Ordering::Relaxed);
        let level = Level {
            rms: f32::from_bits((bits >> 32) as u32),
            peak: f32::from_bits(bits as u32),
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
    fn round_trip() {
        let slot = LevelSlot::new();
        assert_eq!(slot.load(), (Level::default(), 0));
        slot.store(0.25, 0.75);
        assert_eq!(slot.load(), (Level { rms: 0.25, peak: 0.75 }, 1));
        slot.store(1.0e-7, 1.0);
        assert_eq!(slot.load(), (Level { rms: 1.0e-7, peak: 1.0 }, 2));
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
