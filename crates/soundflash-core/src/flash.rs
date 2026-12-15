// SPDX-FileCopyrightText: 2026 Tod Kurt / todbot for ThingM Corporation
// SPDX-License-Identifier: GPL-3.0-or-later
//! Flash patterns as a pure state machine: time in, LED commands out.

use serde::{Deserialize, Serialize};
use std::str::FromStr;
use std::time::Duration;

const STROBE_MS: u32 = 150;
const PULSE_MS: u32 = 300;
/// Half-cycle of the slow pulse used once `max_flash` is exceeded.
const SLOW_MS: u32 = 1000;
const FADE_OUT_MS: u32 = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const BLACK: Rgb = Rgb { r: 0, g: 0, b: 0 };
    pub const WHITE: Rgb = Rgb { r: 255, g: 255, b: 255 };
}

impl FromStr for Rgb {
    type Err = String;

    /// "RRGGBB" with optional leading '#'.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let hex = s.strip_prefix('#').unwrap_or(s);
        if hex.len() != 6 || !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(format!("bad color '{s}', expected RRGGBB"));
        }
        let v = u32::from_str_radix(hex, 16).map_err(|e| e.to_string())?;
        Ok(Rgb { r: (v >> 16) as u8, g: (v >> 8) as u8, b: v as u8 })
    }
}

impl TryFrom<String> for Rgb {
    type Error = String;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

impl From<Rgb> for String {
    fn from(c: Rgb) -> String {
        format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pattern {
    #[default]
    Strobe,
    Pulse,
    Solid,
}

impl Pattern {
    /// Length of one on+off cycle. None for Solid, which doesn't cycle.
    pub fn cycle(self) -> Option<Duration> {
        match self {
            Pattern::Strobe => Some(Duration::from_millis(2 * STROBE_MS as u64)),
            Pattern::Pulse => Some(Duration::from_millis(2 * PULSE_MS as u64)),
            Pattern::Solid => None,
        }
    }
}

impl FromStr for Pattern {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "strobe" => Ok(Pattern::Strobe),
            "pulse" => Ok(Pattern::Pulse),
            "solid" => Ok(Pattern::Solid),
            _ => Err(format!("bad pattern '{s}', expected strobe, pulse or solid")),
        }
    }
}

/// One LED command: go to `rgb` over `fade_ms` (0 = immediately).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LedOut {
    pub rgb: Rgb,
    pub fade_ms: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlashConfig {
    pub pattern: Pattern,
    pub color: Rgb,
    /// After this much continuous flashing, drop to a slow pulse.
    pub max_flash: Duration,
    /// Flash count for Strobe and Pulse. 0 = flash until stopped.
    /// N = a sound that ends within N flashes gets exactly N; one still
    /// going after N flashes keeps flashing until stopped.
    pub min_cycles: u32,
}

impl Default for FlashConfig {
    fn default() -> Self {
        Self {
            pattern: Pattern::Strobe,
            color: Rgb::WHITE,
            max_flash: Duration::from_secs(60),
            min_cycles: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Off,
    Running,
    /// Finishing the current on-phase before fading out.
    Stopping,
}

pub struct FlashController {
    cfg: FlashConfig,
    mode: Mode,
    started_at: Duration,
    capped: bool,
    /// None until the first phase has been emitted.
    phase_on: Option<bool>,
    phase_start: Duration,
    /// None = phase lasts until stopped (Solid).
    phase_dur: Option<Duration>,
    test_end: Option<Duration>,
    sound_present: bool,
    cycles_done: u32,
    /// The sound outlasted `min_cycles`, so the count no longer applies.
    outlasted: bool,
}

impl FlashController {
    pub fn new(cfg: FlashConfig) -> Self {
        Self {
            cfg,
            mode: Mode::Off,
            started_at: Duration::ZERO,
            capped: false,
            phase_on: None,
            phase_start: Duration::ZERO,
            phase_dur: None,
            test_end: None,
            sound_present: false,
            cycles_done: 0,
            outlasted: false,
        }
    }

    /// Takes effect at the next phase change.
    pub fn set_config(&mut self, cfg: FlashConfig) {
        self.cfg = cfg;
    }

    /// Whether sound is present right now (not merely held). Only used
    /// with `min_cycles`. Call before each `tick`.
    pub fn set_sound_present(&mut self, present: bool) {
        self.sound_present = present;
    }

    pub fn is_active(&self) -> bool {
        self.mode != Mode::Off
    }

    /// Sound started. Cancels any test flash's end time, so a real event
    /// that begins during a test keeps flashing.
    pub fn start(&mut self, t: Duration) {
        self.test_end = None;
        if self.mode == Mode::Off {
            self.started_at = t;
            self.capped = false;
            self.phase_on = None;
            self.cycles_done = 0;
            self.outlasted = false;
        }
        self.mode = Mode::Running;
    }

    /// Sound stopped.
    pub fn stop(&mut self) {
        self.test_end = None;
        match (self.mode, self.phase_on) {
            (Mode::Off, _) => {}
            (_, None) => self.mode = Mode::Off,
            _ => self.mode = Mode::Stopping,
        }
    }

    /// Run the pattern without audio: for `dur`, or for `min_cycles`
    /// flashes when a count is set. Ignored while flashing.
    pub fn test_flash(&mut self, t: Duration, dur: Duration) {
        if self.mode == Mode::Off {
            self.start(t);
            let counted = self.cfg.min_cycles > 0 && self.cfg.pattern.cycle().is_some();
            self.test_end = (!counted).then_some(t + dur);
        }
    }

    /// Call at a steady rate. Returns a command only when the LED should
    /// change.
    pub fn tick(&mut self, t: Duration) -> Option<LedOut> {
        if self.mode == Mode::Off {
            return None;
        }
        if self.test_end.is_some_and(|end| t >= end) {
            self.stop();
        }
        let Some(on) = self.phase_on else {
            return Some(self.begin_phase(t, true));
        };

        let done = self
            .phase_dur
            .is_some_and(|d| t.saturating_sub(self.phase_start) >= d);

        let cycle_ended = done && !on;
        if cycle_ended {
            self.cycles_done = self.cycles_done.saturating_add(1);
        }
        let counting = self.cfg.min_cycles > 0
            && self.phase_dur.is_some()
            && !self.capped
            && !self.outlasted;
        let owed = counting && self.cycles_done < self.cfg.min_cycles;
        if counting && !owed && cycle_ended {
            if self.sound_present && self.mode == Mode::Running {
                self.outlasted = true;
            } else {
                return Some(self.finish());
            }
        }

        if self.mode == Mode::Stopping
            && !owed
            && (!on || done || self.phase_dur.is_none())
        {
            return Some(self.finish());
        }

        if !self.capped && t.saturating_sub(self.started_at) >= self.cfg.max_flash {
            self.capped = true;
            if self.phase_dur.is_none() {
                return Some(self.begin_phase(t, false));
            }
        }

        done.then(|| self.begin_phase(t, !on))
    }

    fn finish(&mut self) -> LedOut {
        self.mode = Mode::Off;
        self.phase_on = None;
        self.test_end = None;
        LedOut { rgb: Rgb::BLACK, fade_ms: FADE_OUT_MS }
    }

    fn begin_phase(&mut self, t: Duration, on: bool) -> LedOut {
        let (dur_ms, fade_ms) = match (self.capped, self.cfg.pattern) {
            (true, _) => (Some(SLOW_MS), SLOW_MS),
            (false, Pattern::Strobe) => (Some(STROBE_MS), 0),
            (false, Pattern::Pulse) => (Some(PULSE_MS), PULSE_MS),
            (false, Pattern::Solid) => (None, 0),
        };
        // Advance from the scheduled time, not the tick time, so tick
        // jitter doesn't stretch every phase.
        let scheduled = self.phase_start + self.phase_dur.unwrap_or_default();
        let late = t.saturating_sub(scheduled);
        self.phase_start = match self.phase_on {
            Some(_) if self.phase_dur.is_some() && late < Duration::from_millis(100) => scheduled,
            _ => t,
        };
        self.phase_on = Some(on);
        self.phase_dur = dur_ms.map(|ms| Duration::from_millis(ms as u64));
        let rgb = if on { self.cfg.color } else { Rgb::BLACK };
        LedOut { rgb, fade_ms }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON: Rgb = Rgb::WHITE;
    const OFF: Rgb = Rgb::BLACK;

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }

    fn cfg(pattern: Pattern) -> FlashConfig {
        FlashConfig { pattern, ..Default::default() }
    }

    /// Tick every 10 ms over [from, to), returning (ms, rgb, fade_ms).
    fn run(fc: &mut FlashController, from: u64, to: u64) -> Vec<(u64, Rgb, u32)> {
        (from..to)
            .step_by(10)
            .filter_map(|t| fc.tick(ms(t)).map(|o| (t, o.rgb, o.fade_ms)))
            .collect()
    }

    #[test]
    fn rgb_parse() {
        assert_eq!("#FF8000".parse(), Ok(Rgb { r: 255, g: 128, b: 0 }));
        assert_eq!("0a0b0c".parse(), Ok(Rgb { r: 10, g: 11, b: 12 }));
        assert!("fff".parse::<Rgb>().is_err());
        assert!("+12345".parse::<Rgb>().is_err());
        assert_eq!(String::from(Rgb { r: 255, g: 128, b: 0 }), "#FF8000");
    }

    #[test]
    fn idle_emits_nothing() {
        let mut fc = FlashController::new(cfg(Pattern::Strobe));
        assert!(run(&mut fc, 0, 1000).is_empty());
    }

    #[test]
    fn strobe_timing() {
        let mut fc = FlashController::new(cfg(Pattern::Strobe));
        fc.start(ms(0));
        assert_eq!(
            run(&mut fc, 0, 500),
            vec![(0, ON, 0), (150, OFF, 0), (300, ON, 0), (450, OFF, 0)]
        );
    }

    #[test]
    fn strobe_does_not_drift_with_coarse_ticks() {
        let mut fc = FlashController::new(cfg(Pattern::Strobe));
        fc.start(ms(0));
        // 20 ms ticks can't land on 150 ms; phases must still average 150
        let times: Vec<u64> = (0..=3000)
            .step_by(20)
            .filter(|&t| fc.tick(ms(t)).is_some())
            .collect();
        assert_eq!(times.len(), 21);
        assert_eq!(*times.last().unwrap(), 3000);
    }

    #[test]
    fn pulse_fades() {
        let mut fc = FlashController::new(cfg(Pattern::Pulse));
        fc.start(ms(0));
        assert_eq!(
            run(&mut fc, 0, 700),
            vec![(0, ON, 300), (300, OFF, 300), (600, ON, 300)]
        );
    }

    #[test]
    fn solid_stays_on_until_stopped() {
        let mut fc = FlashController::new(cfg(Pattern::Solid));
        fc.start(ms(0));
        assert_eq!(run(&mut fc, 0, 10_000), vec![(0, ON, 0)]);
        fc.stop();
        assert_eq!(run(&mut fc, 10_000, 11_000), vec![(10_000, OFF, 200)]);
        assert!(!fc.is_active());
    }

    #[test]
    fn stop_finishes_on_phase_then_fades_out() {
        let mut fc = FlashController::new(cfg(Pattern::Strobe));
        fc.start(ms(0));
        run(&mut fc, 0, 50);
        fc.stop();
        assert!(fc.is_active());
        assert_eq!(run(&mut fc, 50, 1000), vec![(150, OFF, 200)]);
        assert!(!fc.is_active());
    }

    #[test]
    fn stop_in_off_phase_is_immediate() {
        let mut fc = FlashController::new(cfg(Pattern::Strobe));
        fc.start(ms(0));
        run(&mut fc, 0, 200);
        fc.stop();
        assert_eq!(run(&mut fc, 200, 1000), vec![(200, OFF, 200)]);
    }

    #[test]
    fn restart_while_stopping_keeps_flashing() {
        let mut fc = FlashController::new(cfg(Pattern::Strobe));
        fc.start(ms(0));
        run(&mut fc, 0, 50);
        fc.stop();
        fc.start(ms(60));
        assert_eq!(run(&mut fc, 60, 310), vec![(150, OFF, 0), (300, ON, 0)]);
    }

    #[test]
    fn cap_drops_to_slow_pulse() {
        let mut fc = FlashController::new(cfg(Pattern::Strobe));
        fc.start(ms(0));
        let before = run(&mut fc, 0, 60_000);
        assert!(before.iter().all(|e| e.2 == 0));
        let after = run(&mut fc, 60_000, 65_000);
        assert_eq!(
            after,
            vec![
                (60_000, ON, 1000),
                (61_000, OFF, 1000),
                (62_000, ON, 1000),
                (63_000, OFF, 1000),
                (64_000, ON, 1000),
            ]
        );
    }

    #[test]
    fn cap_applies_to_solid() {
        let mut fc = FlashController::new(cfg(Pattern::Solid));
        fc.start(ms(0));
        run(&mut fc, 0, 60_000);
        assert_eq!(
            run(&mut fc, 60_000, 62_500),
            vec![(60_000, OFF, 1000), (61_000, ON, 1000), (62_000, OFF, 1000)]
        );
    }

    #[test]
    fn cap_resets_on_next_event() {
        let mut fc = FlashController::new(cfg(Pattern::Strobe));
        fc.start(ms(0));
        run(&mut fc, 0, 61_000);
        fc.stop();
        run(&mut fc, 61_000, 64_000);
        assert!(!fc.is_active());
        fc.start(ms(70_000));
        assert_eq!(run(&mut fc, 70_000, 70_160), vec![(70_000, ON, 0), (70_150, OFF, 0)]);
    }

    #[test]
    fn test_flash_runs_whole_cycles_then_stops() {
        let mut fc = FlashController::new(cfg(Pattern::Strobe));
        fc.test_flash(ms(1000), ms(900));
        let out = run(&mut fc, 1000, 3000);
        assert_eq!(out.iter().filter(|e| e.1 == ON).count(), 3);
        assert_eq!(out.last(), Some(&(1900, OFF, 200)));
        assert!(!fc.is_active());
    }

    fn counted(n: u32) -> FlashController {
        FlashController::new(FlashConfig { min_cycles: n, ..cfg(Pattern::Strobe) })
    }

    fn ons(out: &[(u64, Rgb, u32)]) -> usize {
        out.iter().filter(|e| e.1 == ON).count()
    }

    #[test]
    fn count_short_sound_gets_exactly_n() {
        let mut fc = counted(3);
        fc.start(ms(0));
        fc.set_sound_present(true);
        let mut out = run(&mut fc, 0, 100);
        fc.set_sound_present(false);
        out.extend(run(&mut fc, 100, 5000));
        assert_eq!(ons(&out), 3);
        assert_eq!(out.last(), Some(&(900, OFF, 200)));
        assert!(!fc.is_active());
        fc.stop(); // the detector's late Stopped changes nothing
        assert!(run(&mut fc, 5000, 6000).is_empty());
    }

    #[test]
    fn count_long_sound_flashes_until_stopped() {
        let mut fc = counted(3);
        fc.start(ms(0));
        fc.set_sound_present(true);
        let mut out = run(&mut fc, 0, 2000);
        fc.set_sound_present(false); // held: quiet, but not stopped
        out.extend(run(&mut fc, 2000, 4000));
        assert!(fc.is_active());
        assert_eq!(ons(&out), 14);
        fc.stop();
        run(&mut fc, 4000, 5000);
        assert!(!fc.is_active());
    }

    #[test]
    fn count_is_finished_even_if_stopped_early() {
        let mut fc = counted(3);
        fc.start(ms(0));
        run(&mut fc, 0, 50);
        fc.stop();
        let out = run(&mut fc, 50, 5000);
        assert_eq!(ons(&out), 2); // plus the one before stop
        assert_eq!(out.last(), Some(&(900, OFF, 200)));
    }

    #[test]
    fn count_restarts_for_the_next_sound() {
        let mut fc = counted(2);
        fc.start(ms(0));
        assert_eq!(ons(&run(&mut fc, 0, 3000)), 2);
        fc.start(ms(3000));
        assert_eq!(ons(&run(&mut fc, 3000, 6000)), 2);
    }

    #[test]
    fn count_test_flash_gives_n_flashes() {
        let mut fc = counted(5);
        fc.test_flash(ms(0), ms(600));
        assert_eq!(ons(&run(&mut fc, 0, 5000)), 5);
        assert!(!fc.is_active());
    }

    #[test]
    fn count_is_ignored_for_solid() {
        let mut fc =
            FlashController::new(FlashConfig { min_cycles: 3, ..cfg(Pattern::Solid) });
        fc.start(ms(0));
        assert_eq!(run(&mut fc, 0, 10_000), vec![(0, ON, 0)]);
        assert!(fc.is_active());
    }

    #[test]
    fn real_start_during_test_flash_outlives_it() {
        let mut fc = FlashController::new(cfg(Pattern::Strobe));
        fc.test_flash(ms(0), ms(600));
        run(&mut fc, 0, 300);
        fc.start(ms(300));
        run(&mut fc, 300, 5000);
        assert!(fc.is_active());
    }
}
