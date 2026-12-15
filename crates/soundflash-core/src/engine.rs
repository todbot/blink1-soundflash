// SPDX-FileCopyrightText: 2026 Tod Kurt / todbot for ThingM Corporation
// SPDX-License-Identifier: GPL-3.0-or-later
//! Ties an audio source, the detector and the flash controller together
//! on one thread.

use crate::detector::{DetectorState, SoundDetector, Transition};
use crate::flash::{FlashController, LedOut, Rgb};
use crate::level::{to_dbfs, Level, LevelSlot, DB_FLOOR};
use crate::settings::Settings;
use crate::source::{AudioLevelSource, TargetNotRunning};
use serde::Serialize;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_millis(20);
/// With no new buffer for this long, the source has gone quiet (an idle
/// app's tap delivers nothing at all) and the level is silence.
const STALE: Duration = Duration::from_millis(150);
const REARM_DEBOUNCE: Duration = Duration::from_millis(500);
const RETRY: Duration = Duration::from_secs(2);
/// A tick this late means the machine slept; capture may be dead.
const WAKE_GAP: Duration = Duration::from_secs(5);
const TEST_FLASH: Duration = Duration::from_secs(2);

pub type LedSink = Box<dyn FnMut(LedOut) + Send>;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Status {
    pub level_db: f32,
    pub peak_db: f32,
    pub state: DetectorState,
    pub flashing: bool,
    pub capturing: bool,
    /// The target app isn't running audio yet. Not an error.
    pub waiting_for_target: bool,
    pub error: Option<String>,
}

impl Default for Status {
    fn default() -> Self {
        Self {
            level_db: DB_FLOOR,
            peak_db: DB_FLOOR,
            state: DetectorState::Idle,
            flashing: false,
            capturing: false,
            waiting_for_target: false,
            error: None,
        }
    }
}

enum Cmd {
    Settings(Box<Settings>),
    TestFlash,
    SourceChanged,
    Quit,
}

/// The engine logic with time passed in, so it can be tested without a
/// thread or a clock.
struct Core {
    source: Box<dyn AudioLevelSource>,
    slot: Arc<LevelSlot>,
    settings: Settings,
    detector: SoundDetector,
    flash: FlashController,
    led: LedSink,
    last_seq: u64,
    last_update: Duration,
    level: Level,
    last_tick: Duration,
    rearm_at: Option<Duration>,
    waiting: bool,
    error: Option<String>,
}

impl Core {
    fn new(source: Box<dyn AudioLevelSource>, settings: Settings, led: LedSink) -> Self {
        Self {
            source,
            slot: Arc::new(LevelSlot::new()),
            detector: SoundDetector::new(settings.detector_params()),
            flash: FlashController::new(settings.flash_config()),
            settings,
            led,
            last_seq: 0,
            last_update: Duration::ZERO,
            level: Level::default(),
            last_tick: Duration::ZERO,
            rearm_at: Some(Duration::ZERO),
            waiting: false,
            error: None,
        }
    }

    fn set_settings(&mut self, new: Settings, now: Duration) {
        let rearm = new.enabled != self.settings.enabled || new.target != self.settings.target;
        self.detector.set_params(new.detector_params());
        self.flash.set_config(new.flash_config());
        self.settings = new;
        if rearm {
            self.detector.reset();
            self.flash.stop();
            self.rearm_at = Some(now);
        }
    }

    fn source_changed(&mut self, now: Duration) {
        let at = now + REARM_DEBOUNCE;
        self.rearm_at = Some(self.rearm_at.map_or(at, |t| t.min(at)));
    }

    fn arm(&mut self, now: Duration) {
        self.source.stop();
        self.rearm_at = None;
        self.waiting = false;
        self.error = None;
        if !self.settings.enabled {
            return;
        }
        let result = self.source.start(&self.settings.target, self.slot.clone());
        log::debug!("arm {:?}: {result:?}", self.settings.target);
        if let Err(e) = result {
            if e.is::<TargetNotRunning>() {
                self.waiting = true;
            } else {
                self.error = Some(e.to_string());
            }
            self.rearm_at = Some(now + RETRY);
        }
    }

    fn tick(&mut self, now: Duration) -> Status {
        if now.saturating_sub(self.last_tick) > WAKE_GAP {
            self.rearm_at = Some(now);
        }
        self.last_tick = now;
        if self.rearm_at.is_some_and(|t| now >= t) {
            self.arm(now);
        }

        let (level, seq) = self.slot.take();
        let capturing = self.source.is_running();
        if seq != self.last_seq {
            self.last_seq = seq;
            self.last_update = now;
            self.level = level;
        } else if !capturing || now.saturating_sub(self.last_update) > STALE {
            self.level = Level::default();
        }
        let (level_db, peak_db) = (to_dbfs(self.level.rms), to_dbfs(self.level.peak));

        if self.settings.enabled {
            if self.detector.update(now, level_db) == Some(Transition::Stopped) {
                self.flash.stop();
            }
            // Not just on Started: with a flash count, flashing can end
            // while the detector still holds, and sound may then return.
            let sounding = self.detector.state() == DetectorState::Sounding;
            self.flash.set_sound_present(sounding);
            if sounding && !self.flash.is_active() {
                self.flash.start(now);
            }
        } else {
            self.flash.set_sound_present(false);
        }
        if let Some(out) = self.flash.tick(now) {
            (self.led)(out);
        }

        Status {
            level_db,
            peak_db,
            state: self.detector.state(),
            flashing: self.flash.is_active(),
            capturing,
            waiting_for_target: self.waiting,
            error: self.error.clone(),
        }
    }

    fn shutdown(&mut self) {
        self.source.stop();
        if self.flash.is_active() {
            (self.led)(LedOut { rgb: Rgb::BLACK, fade_ms: 0 });
        }
    }
}

pub struct Engine {
    tx: Sender<Cmd>,
    status: Arc<Mutex<Status>>,
    thread: Option<JoinHandle<()>>,
}

impl Engine {
    pub fn start(mut source: Box<dyn AudioLevelSource>, settings: Settings, led: LedSink) -> Self {
        let (tx, rx) = mpsc::channel();
        let status = Arc::new(Mutex::new(Status::default()));

        let change_tx = tx.clone();
        source.set_change_callback(Box::new(move || {
            let _ = change_tx.send(Cmd::SourceChanged);
        }));

        let shared = status.clone();
        let thread = thread::Builder::new()
            .name("soundflash-engine".into())
            .spawn(move || {
                let mut core = Core::new(source, settings, led);
                let t0 = Instant::now();
                let mut next_tick = Duration::ZERO;
                loop {
                    let wait = next_tick.saturating_sub(t0.elapsed());
                    match rx.recv_timeout(wait) {
                        Ok(Cmd::Settings(s)) => core.set_settings(*s, t0.elapsed()),
                        Ok(Cmd::TestFlash) => core.flash.test_flash(t0.elapsed(), TEST_FLASH),
                        Ok(Cmd::SourceChanged) => core.source_changed(t0.elapsed()),
                        Ok(Cmd::Quit) | Err(RecvTimeoutError::Disconnected) => break,
                        Err(RecvTimeoutError::Timeout) => {}
                    }
                    let now = t0.elapsed();
                    if now >= next_tick {
                        let st = core.tick(now);
                        *shared.lock().unwrap_or_else(|e| e.into_inner()) = st;
                        next_tick = now + TICK;
                    }
                }
                core.shutdown();
            })
            .expect("spawn soundflash-engine thread");

        Self { tx, status, thread: Some(thread) }
    }

    pub fn set_settings(&self, settings: Settings) {
        let _ = self.tx.send(Cmd::Settings(Box::new(settings)));
    }

    pub fn test_flash(&self) {
        let _ = self.tx.send(Cmd::TestFlash);
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Quit);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::{Target, TargetInfo};
    use std::sync::atomic::{AtomicU32, Ordering};

    #[derive(Default)]
    struct Shared {
        slot: Mutex<Option<Arc<LevelSlot>>>,
        starts: AtomicU32,
        /// 0 = start ok, 1 = target not running, 2 = other error
        fail: AtomicU32,
    }

    struct FakeSource(Arc<Shared>);

    impl AudioLevelSource for FakeSource {
        fn list_targets(&self) -> anyhow::Result<Vec<TargetInfo>> {
            Ok(vec![])
        }
        fn start(&mut self, _: &Target, slot: Arc<LevelSlot>) -> anyhow::Result<()> {
            self.0.starts.fetch_add(1, Ordering::Relaxed);
            match self.0.fail.load(Ordering::Relaxed) {
                0 => {
                    *self.0.slot.lock().unwrap() = Some(slot);
                    Ok(())
                }
                1 => Err(TargetNotRunning.into()),
                _ => anyhow::bail!("boom"),
            }
        }
        fn stop(&mut self) {
            *self.0.slot.lock().unwrap() = None;
        }
        fn is_running(&self) -> bool {
            self.0.slot.lock().unwrap().is_some()
        }
        fn set_change_callback(&mut self, _: Box<dyn Fn() + Send + Sync>) {}
    }

    struct Rig {
        core: Core,
        shared: Arc<Shared>,
        leds: Arc<Mutex<Vec<LedOut>>>,
        t_ms: u64,
    }

    impl Rig {
        fn new() -> Self {
            let shared = Arc::new(Shared::default());
            let leds = Arc::new(Mutex::new(vec![]));
            let sink = leds.clone();
            let core = Core::new(
                Box::new(FakeSource(shared.clone())),
                Settings::default(),
                Box::new(move |out| sink.lock().unwrap().push(out)),
            );
            Self { core, shared, leds, t_ms: 0 }
        }

        /// Tick for `ms`. `level` Some = a buffer arrives every tick,
        /// None = the source delivers nothing.
        fn run(&mut self, ms: u64, level: Option<f32>) -> Status {
            let mut st = Status::default();
            for _ in 0..ms / 20 {
                if let (Some(l), Some(slot)) = (level, self.shared.slot.lock().unwrap().as_ref()) {
                    slot.store(l, l);
                }
                st = self.core.tick(Duration::from_millis(self.t_ms));
                self.t_ms += 20;
            }
            st
        }

        fn starts(&self) -> u32 {
            self.shared.starts.load(Ordering::Relaxed)
        }
    }

    const LOUD: f32 = 0.1; // -20 dBFS

    #[test]
    fn sound_starts_and_stops_flashing() {
        let mut rig = Rig::new();
        let st = rig.run(200, Some(0.0));
        assert!(st.capturing && !st.flashing);
        assert!(rig.leds.lock().unwrap().is_empty());

        let st = rig.run(500, Some(LOUD));
        assert!(st.flashing);
        assert!((st.level_db + 20.0).abs() < 0.1);
        assert_eq!(st.state, DetectorState::Sounding);

        let st = rig.run(6000, Some(0.0));
        assert!(!st.flashing);
        assert_eq!(st.state, DetectorState::Idle);
        assert_eq!(rig.leds.lock().unwrap().last().unwrap().rgb, Rgb::BLACK);
    }

    #[test]
    fn flash_count_applies_to_short_sounds_within_one_event() {
        let mut rig = Rig::new();
        let counted = Settings { flash_count: 3, ..Default::default() };
        rig.core.set_settings(counted, Duration::ZERO);
        let ons = |rig: &Rig| {
            rig.leds.lock().unwrap().iter().filter(|o| o.rgb != Rgb::BLACK).count()
        };

        rig.run(200, Some(0.0));
        rig.run(100, Some(LOUD));
        let st = rig.run(2000, Some(0.0));
        assert_eq!(ons(&rig), 3);
        assert!(!st.flashing);
        assert_eq!(st.state, DetectorState::Holding);

        // a second beep before the hold runs out flashes again
        rig.run(100, Some(LOUD));
        rig.run(2000, Some(0.0));
        assert_eq!(ons(&rig), 6);
    }

    #[test]
    fn stalled_source_counts_as_silence() {
        let mut rig = Rig::new();
        rig.run(500, Some(LOUD));
        // source goes quiet w/o ever delivering a silent buffer
        let st = rig.run(300, None);
        assert_eq!(st.level_db, DB_FLOOR);
        assert_eq!(st.state, DetectorState::Holding);
        let st = rig.run(6000, None);
        assert!(!st.flashing);
    }

    #[test]
    fn waits_and_retries_until_target_runs() {
        let mut rig = Rig::new();
        rig.shared.fail.store(1, Ordering::Relaxed);
        let st = rig.run(5000, None);
        assert!(st.waiting_for_target && !st.capturing && st.error.is_none());
        assert_eq!(rig.starts(), 3); // t = 0, 2 s, 4 s

        rig.shared.fail.store(0, Ordering::Relaxed);
        let st = rig.run(2000, Some(0.0));
        assert!(st.capturing && !st.waiting_for_target);
    }

    #[test]
    fn start_error_is_reported() {
        let mut rig = Rig::new();
        rig.shared.fail.store(2, Ordering::Relaxed);
        let st = rig.run(100, None);
        assert_eq!(st.error.as_deref(), Some("boom"));
        assert!(!st.waiting_for_target);
    }

    #[test]
    fn source_changes_are_debounced_into_one_rearm() {
        let mut rig = Rig::new();
        rig.run(1000, Some(0.0));
        assert_eq!(rig.starts(), 1);
        for _ in 0..5 {
            rig.core.source_changed(Duration::from_millis(rig.t_ms));
            rig.run(60, Some(0.0));
        }
        rig.run(1000, Some(0.0));
        assert_eq!(rig.starts(), 2);
    }

    #[test]
    fn rearms_after_sleep() {
        let mut rig = Rig::new();
        rig.run(1000, Some(0.0));
        rig.t_ms += 60_000;
        rig.run(100, Some(0.0));
        assert_eq!(rig.starts(), 2);
    }

    #[test]
    fn disabling_stops_capture_and_flash() {
        let mut rig = Rig::new();
        rig.run(500, Some(LOUD));
        let off = Settings { enabled: false, ..Default::default() };
        rig.core.set_settings(off, Duration::from_millis(rig.t_ms));
        let st = rig.run(1000, Some(LOUD));
        assert!(!st.capturing && !st.flashing);
        assert_eq!(st.state, DetectorState::Idle);
    }

    #[test]
    fn threshold_change_applies_without_rearm() {
        let mut rig = Rig::new();
        rig.run(200, Some(0.0));
        let strict = Settings { threshold_db: -10.0, ..Default::default() };
        rig.core.set_settings(strict, Duration::from_millis(rig.t_ms));
        let st = rig.run(500, Some(LOUD));
        assert!(!st.flashing);
        assert_eq!(rig.starts(), 1);
    }
}
