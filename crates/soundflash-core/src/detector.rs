// SPDX-FileCopyrightText: 2026 Tod Kurt / todbot for ThingM Corporation
// SPDX-License-Identifier: GPL-3.0-or-later
//! Turns a stream of levels into Started / Stopped sound events.

use std::time::Duration;

/// Sound must fall this far below the threshold to count as stopped.
pub const HYSTERESIS_DB: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DetectorParams {
    pub threshold_db: f32,
    /// Sound shorter than this is ignored. Zero by default: what the
    /// level meter shows crossing the threshold must flash, and short
    /// alert sounds (the system beep) are over within 80 ms.
    pub min_on: Duration,
    /// Silence shorter than this doesn't end the event (ring cadence gaps).
    pub hold: Duration,
}

impl Default for DetectorParams {
    fn default() -> Self {
        Self {
            threshold_db: -45.0,
            min_on: Duration::ZERO,
            hold: Duration::from_millis(4500),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transition {
    Started,
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DetectorState {
    Idle,
    Arming,
    Sounding,
    Holding,
}

pub struct SoundDetector {
    params: DetectorParams,
    state: DetectorState,
    since: Duration,
}

impl SoundDetector {
    pub fn new(params: DetectorParams) -> Self {
        Self { params, state: DetectorState::Idle, since: Duration::ZERO }
    }

    pub fn set_params(&mut self, params: DetectorParams) {
        self.params = params;
    }

    pub fn reset(&mut self) {
        self.state = DetectorState::Idle;
    }

    pub fn state(&self) -> DetectorState {
        self.state
    }

    /// True between Started and Stopped.
    pub fn is_active(&self) -> bool {
        matches!(self.state, DetectorState::Sounding | DetectorState::Holding)
    }

    /// `t` must not go backwards. Call at a steady rate, about 50 Hz.
    pub fn update(&mut self, t: Duration, rms_dbfs: f32) -> Option<Transition> {
        use DetectorState::*;
        let loud = rms_dbfs >= self.params.threshold_db;
        let quiet = rms_dbfs < self.params.threshold_db - HYSTERESIS_DB;
        let elapsed = t.saturating_sub(self.since);

        match self.state {
            Idle if loud => {
                self.enter(Arming, t);
                self.arm(Duration::ZERO, t)
            }
            Idle => None,
            Arming if quiet => {
                self.enter(Idle, t);
                None
            }
            Arming => self.arm(elapsed, t),
            Sounding => {
                if quiet {
                    self.enter(Holding, t);
                }
                None
            }
            Holding if loud => {
                self.enter(Sounding, t);
                None
            }
            Holding if elapsed >= self.params.hold => {
                self.enter(Idle, t);
                Some(Transition::Stopped)
            }
            Holding => None,
        }
    }

    fn arm(&mut self, elapsed: Duration, t: Duration) -> Option<Transition> {
        if elapsed < self.params.min_on {
            return None;
        }
        self.enter(DetectorState::Sounding, t);
        Some(Transition::Started)
    }

    fn enter(&mut self, state: DetectorState, t: Duration) {
        self.state = state;
        self.since = t;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Transition::*;

    const STEP_MS: u64 = 20;
    const LOUD: f32 = -30.0;
    const SILENT: f32 = -100.0;

    fn min_on_80() -> DetectorParams {
        DetectorParams { min_on: Duration::from_millis(80), ..Default::default() }
    }

    struct Sim {
        det: SoundDetector,
        t_ms: u64,
        events: Vec<(u64, Transition)>,
    }

    impl Sim {
        fn new(params: DetectorParams) -> Self {
            Self { det: SoundDetector::new(params), t_ms: 0, events: vec![] }
        }

        fn feed(&mut self, ms: u64, db: f32) -> &mut Self {
            let end = self.t_ms + ms;
            while self.t_ms < end {
                let t = Duration::from_millis(self.t_ms);
                if let Some(tr) = self.det.update(t, db) {
                    self.events.push((self.t_ms, tr));
                }
                self.t_ms += STEP_MS;
            }
            self
        }

        fn count(&self, tr: Transition) -> usize {
            self.events.iter().filter(|e| e.1 == tr).count()
        }
    }

    #[test]
    fn min_on_rejects_click() {
        let mut s = Sim::new(min_on_80());
        s.feed(500, SILENT).feed(40, LOUD).feed(3000, SILENT);
        assert!(s.events.is_empty());
        assert_eq!(s.det.state(), DetectorState::Idle);
    }

    #[test]
    fn starts_after_min_on_and_stops_after_hold() {
        let mut s = Sim::new(min_on_80());
        s.feed(100, SILENT).feed(500, LOUD).feed(6000, SILENT);
        // sound 100..600 ms: start at 100+80, stop at 600+4500
        assert_eq!(s.events, vec![(180, Started), (5100, Stopped)]);
    }

    #[test]
    fn hysteresis() {
        let mut s = Sim::new(DetectorParams::default());
        // in the band between release (-51) and threshold (-45)
        s.feed(2000, -48.0);
        assert!(s.events.is_empty(), "band level must not start an event");

        s.feed(500, -40.0).feed(5000, -48.0);
        assert_eq!(s.count(Started), 1);
        assert_eq!(s.count(Stopped), 0, "band level must not end an event");

        s.feed(6000, -52.0);
        assert_eq!(s.count(Stopped), 1);
    }

    #[test]
    fn cadence_gaps_shorter_than_hold_are_one_event() {
        let mut s = Sim::new(DetectorParams::default());
        for _ in 0..3 {
            s.feed(400, LOUD).feed(200, SILENT).feed(400, LOUD).feed(1000, SILENT);
        }
        s.feed(6000, SILENT);
        assert_eq!((s.count(Started), s.count(Stopped)), (1, 1));
    }

    // US ring cadence. The default hold must outlast the 4 s gap so the
    // LED doesn't go dark between rings.
    #[test]
    fn ring_2s_on_4s_off() {
        let ring = |s: &mut Sim| {
            for _ in 0..3 {
                s.feed(2000, LOUD).feed(4000, SILENT);
            }
            s.feed(6000, SILENT);
        };

        let mut s = Sim::new(DetectorParams::default());
        ring(&mut s);
        assert_eq!((s.count(Started), s.count(Stopped)), (1, 1));

        let short_hold = DetectorParams {
            hold: Duration::from_millis(1500),
            ..Default::default()
        };
        let mut s = Sim::new(short_hold);
        ring(&mut s);
        assert_eq!((s.count(Started), s.count(Stopped)), (3, 3));
    }

    #[test]
    fn by_default_one_loud_reading_starts() {
        let mut s = Sim::new(DetectorParams::default());
        s.feed(100, SILENT).feed(20, LOUD).feed(6000, SILENT);
        assert_eq!(s.events, vec![(100, Started), (4620, Stopped)]);
    }
}
