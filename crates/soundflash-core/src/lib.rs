// SPDX-FileCopyrightText: 2026 Tod Kurt / todbot for ThingM Corporation
// SPDX-License-Identifier: GPL-3.0-or-later
//! Platform-independent core of blink1-soundflash.

pub mod detector;
pub mod engine;
pub mod flash;
pub mod level;
pub mod settings;
pub mod source;

pub use detector::{DetectorParams, DetectorState, SoundDetector, Transition};
pub use engine::{Engine, LedSink, Status};
pub use flash::{FlashConfig, FlashController, LedOut, Pattern, Rgb};
pub use level::{to_dbfs, Level, LevelSlot};
pub use settings::Settings;
pub use source::{AudioLevelSource, Target, TargetInfo, TargetNotRunning};
