// SPDX-FileCopyrightText: 2026 Tod Kurt / todbot for ThingM Corporation
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::level::LevelSlot;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Target {
    #[default]
    AllAudio,
    MacBundle { bundle_id: String },
    /// Matched case-insensitively, e.g. "ntouch.exe".
    WinExe { exe_name: String },
}

#[derive(Clone, Debug, Serialize)]
pub struct TargetInfo {
    pub target: Target,
    pub display_name: String,
    pub pid: Option<u32>,
    pub is_playing: bool,
}

/// `start` error: the target app has no audio process yet. Callers
/// should wait and retry rather than report a failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetNotRunning;

impl std::fmt::Display for TargetNotRunning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "target app is not running audio")
    }
}

impl std::error::Error for TargetNotRunning {}

pub trait AudioLevelSource: Send {
    fn list_targets(&self) -> anyhow::Result<Vec<TargetInfo>>;

    /// Start capturing. The OS audio callback writes into `slot`.
    /// Must not block.
    fn start(&mut self, target: &Target, slot: Arc<LevelSlot>) -> anyhow::Result<()>;

    fn stop(&mut self);

    fn is_running(&self) -> bool;

    /// Called when capture may need re-arming: target launched or quit,
    /// default output device changed, wake from sleep.
    fn set_change_callback(&mut self, cb: Box<dyn Fn() + Send + Sync>);
}
