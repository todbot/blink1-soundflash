// SPDX-FileCopyrightText: 2026 Tod Kurt / todbot for ThingM Corporation
// SPDX-License-Identifier: GPL-3.0-or-later
//! Audio level capture on Windows via WASAPI loopback.
//!
//! All system audio: loopback on the default render endpoint (Windows 10+).
//! One app: process loopback of the app's process tree (build 20348+, in
//! practice Windows 11).
#![cfg(windows)]

mod capture;
mod procs;

use anyhow::{bail, Result};
use capture::{Capture, What};
use soundflash_core::{AudioLevelSource, LevelSlot, Target, TargetInfo, TargetNotRunning};
use std::sync::{Arc, Mutex};

pub use procs::{is_exe_running, list_sessions, AudioSession};

/// First build with process loopback (per-app capture).
const PROCESS_LOOPBACK_BUILD: u32 = 20348;

pub type ChangeFn = Box<dyn Fn() + Send + Sync>;
pub(crate) type SharedChange = Arc<Mutex<Option<ChangeFn>>>;

pub(crate) fn fire_change(change: &SharedChange) {
    if let Ok(guard) = change.lock() {
        if let Some(cb) = guard.as_ref() {
            cb();
        }
    }
}

/// False on Windows 10: only "all system audio" works there.
pub fn per_app_supported() -> bool {
    procs::windows_build() >= PROCESS_LOOPBACK_BUILD
}

/// One capture per running instance of the app.
const MAX_INSTANCES: usize = 8;

#[derive(Default)]
pub struct WinSource {
    /// Several for an app with several instances. They share the
    /// LevelSlot, which keeps the loudest.
    captures: Vec<Capture>,
    change: SharedChange,
}

impl WinSource {
    pub fn new() -> Self {
        Self::default()
    }
}

impl AudioLevelSource for WinSource {
    /// Apps with an audio session on the default output, sorted by name.
    /// Empty where per-app capture isn't supported.
    fn list_targets(&self) -> Result<Vec<TargetInfo>> {
        if !per_app_supported() {
            return Ok(Vec::new());
        }
        let procs = procs::processes();
        let mut targets: Vec<TargetInfo> = Vec::new();
        // our own loopback capture shows up as a playing session
        for s in list_sessions()?.into_iter().filter(|s| !procs::is_ours(s.pid, &procs)) {
            let target = Target::WinExe { exe_name: s.exe_name.clone() };
            match targets.iter_mut().find(|t| t.target == target) {
                Some(t) => t.is_playing |= s.is_active,
                None => targets.push(TargetInfo {
                    target,
                    display_name: s.display_name(),
                    pid: Some(s.pid),
                    is_playing: s.is_active,
                }),
            }
        }
        targets.sort_by_key(|t| t.display_name.to_lowercase());
        Ok(targets)
    }

    fn start(&mut self, target: &Target, slot: Arc<LevelSlot>) -> Result<()> {
        self.stop();
        match target {
            Target::AllAudio => {
                self.captures.push(Capture::start(What::AllAudio, slot, self.change.clone())?);
            }
            Target::WinExe { exe_name } => {
                if !per_app_supported() {
                    bail!("Per-app listening needs Windows 11");
                }
                let roots: Arc<[u32]> = procs::root_pids(exe_name).into();
                if roots.is_empty() {
                    return Err(TargetNotRunning.into());
                }
                let exe: Arc<str> = exe_name.as_str().into();
                for &pid in roots.iter().take(MAX_INSTANCES) {
                    let what = What::Process { pid, exe: exe.clone(), roots: roots.clone() };
                    match Capture::start(what, slot.clone(), self.change.clone()) {
                        Ok(c) => self.captures.push(c),
                        // an instance can exit between listing and opening
                        Err(e) => log::warn!("capture of pid {pid} failed: {e:#}"),
                    }
                }
                if self.captures.is_empty() {
                    bail!("could not capture {exe_name}");
                }
            }
            Target::MacBundle { .. } => bail!("macOS target on Windows"),
        }
        Ok(())
    }

    fn stop(&mut self) {
        self.captures.clear();
    }

    fn is_running(&self) -> bool {
        self.captures.iter().any(|c| c.is_running())
    }

    fn set_change_callback(&mut self, cb: ChangeFn) {
        *self.change.lock().unwrap_or_else(|e| e.into_inner()) = Some(cb);
    }
}
