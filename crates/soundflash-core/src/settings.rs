// SPDX-FileCopyrightText: 2026 Tod Kurt / todbot for ThingM Corporation
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::detector::DetectorParams;
use crate::flash::{FlashConfig, Pattern, Rgb};
use crate::source::Target;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Persisted as one `settings.json`. Missing fields take their defaults.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub enabled: bool,
    pub target: Target,
    /// Display name of `target`, for when the app isn't running.
    pub target_name: String,
    pub threshold_db: f32,
    pub min_on_ms: u32,
    pub hold_ms: u32,
    pub pattern: Pattern,
    pub color: Rgb,
    /// Flashes per sound for strobe and pulse. 0 = until the sound stops.
    pub flash_count: u32,
    pub max_flash_secs: u32,
    pub launch_at_login: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            target: Target::AllAudio,
            target_name: String::new(),
            threshold_db: -45.0,
            min_on_ms: 0,
            hold_ms: 4500,
            pattern: Pattern::Strobe,
            color: Rgb::WHITE,
            flash_count: 0,
            max_flash_secs: 60,
            launch_at_login: false,
        }
    }
}

impl Settings {
    pub fn detector_params(&self) -> DetectorParams {
        DetectorParams {
            threshold_db: self.threshold_db,
            min_on: Duration::from_millis(self.min_on_ms as u64),
            hold: Duration::from_millis(self.hold_ms as u64),
        }
    }

    pub fn flash_config(&self) -> FlashConfig {
        FlashConfig {
            pattern: self.pattern,
            color: self.color,
            max_flash: Duration::from_secs(self.max_flash_secs as u64),
            min_cycles: self.flash_count,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_detector_and_flash_defaults() {
        let s = Settings::default();
        assert_eq!(s.detector_params(), DetectorParams::default());
        assert_eq!(s.flash_config(), FlashConfig::default());
    }

    #[test]
    fn json_round_trip() {
        let s = Settings {
            target: Target::MacBundle { bundle_id: "com.example.vrs".into() },
            color: "#FF0080".parse().unwrap(),
            pattern: Pattern::Pulse,
            ..Default::default()
        };
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains("\"#FF0080\""), "{json}");
        assert!(json.contains("\"pulse\""), "{json}");
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), s);
    }

    #[test]
    fn missing_fields_use_defaults() {
        let s: Settings = serde_json::from_str(r#"{"threshold_db": -30.0}"#).unwrap();
        assert_eq!(s, Settings { threshold_db: -30.0, ..Default::default() });
    }
}
