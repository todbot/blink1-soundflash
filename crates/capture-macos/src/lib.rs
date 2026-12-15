// SPDX-FileCopyrightText: 2026 Tod Kurt / todbot for ThingM Corporation
// SPDX-License-Identifier: GPL-3.0-or-later
//! Audio level capture on macOS via Core Audio process taps (14.2+).
#![cfg(target_os = "macos")]

use soundflash_core::{AudioLevelSource, LevelSlot, Target, TargetInfo, TargetNotRunning};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::fmt;
use std::ptr;
use std::sync::{Arc, Mutex};

mod ffi {
    use super::*;

    #[repr(C)]
    pub struct SfTap {
        _private: [u8; 0],
    }

    #[repr(C)]
    pub struct SfProcInfo {
        pub pid: i32,
        pub bundle_id: [c_char; 256],
        pub name: [c_char; 256],
        pub owner: [c_char; 256],
        pub is_running_output: u8,
    }

    pub type LevelCb = extern "C" fn(ctx: *mut c_void, rms: f32, peak: f32);
    pub type ChangeCb = extern "C" fn(ctx: *mut c_void, reason: c_int);
    pub const SF_CHANGE_PROCESSES: c_int = 0;

    pub const SF_ERR_NO_PROCESS: c_int = 1;
    pub const SF_ERR_BAD_FORMAT: c_int = 2;

    extern "C" {
        pub fn sf_list_processes(out: *mut SfProcInfo, max_count: c_int) -> c_int;
        pub fn sf_list_apps(out: *mut SfProcInfo, max_count: c_int) -> c_int;
        pub fn sf_is_app_running(bundle_id: *const c_char) -> c_int;
        pub fn sf_is_playing(bundle_id: *const c_char) -> c_int;
        pub fn sf_matching_pids(bundle_id: *const c_char, out: *mut i32, max: c_int) -> c_int;
        pub fn sf_tap_start(
            bundle_id: *const c_char,
            pid: i32,
            cb: LevelCb,
            ctx: *mut c_void,
            out_tap: *mut *mut SfTap,
        ) -> c_int;
        pub fn sf_tap_stop(tap: *mut SfTap);
        pub fn sf_set_change_listener(cb: ChangeCb, ctx: *mut c_void);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TapError {
    /// No audio process matches the target yet. Retry when it launches.
    NoProcess,
    BadFormat,
    Os(i32),
}

impl fmt::Display for TapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TapError::NoProcess => write!(f, "target app is not running audio"),
            TapError::BadFormat => write!(f, "audio tap is not 32-bit float"),
            TapError::Os(code) => {
                let bytes = code.to_be_bytes();
                if bytes.iter().all(|b| b.is_ascii_graphic() || *b == b' ') {
                    let fourcc = String::from_utf8_lossy(&bytes);
                    write!(f, "Core Audio error '{fourcc}' ({code})")
                } else {
                    write!(f, "Core Audio error {code}")
                }
            }
        }
    }
}

impl std::error::Error for TapError {}

/// One process known to Core Audio.
#[derive(Debug, Clone)]
pub struct AudioProcess {
    pub pid: i32,
    /// Empty for processes without a bundle (command-line tools).
    pub bundle_id: String,
    /// Localized app name, or empty.
    pub name: String,
    /// Bundle ID of the app macOS holds responsible for this process
    /// (Safari for its media helper), or empty.
    pub owner: String,
    pub is_running_output: bool,
}

/// Every process known to the audio system, helpers and daemons included.
pub fn list_processes() -> Vec<AudioProcess> {
    list_with(ffi::sf_list_processes)
}

/// Running regular (Dock) apps. `is_running_output` includes helpers.
pub fn list_apps() -> Vec<AudioProcess> {
    list_with(ffi::sf_list_apps)
}

/// True if an app with this bundle ID is running, menu bar apps included.
pub fn is_app_running(bundle_id: &str) -> bool {
    let Ok(id) = CString::new(bundle_id) else {
        return false;
    };
    // SAFETY: id is a valid C string for the call.
    unsafe { ffi::sf_is_app_running(id.as_ptr()) != 0 }
}

/// True if the target is sending audio to an output right now.
pub fn is_playing(target: &Target) -> bool {
    let id = match target {
        Target::AllAudio => None,
        Target::MacBundle { bundle_id } => match CString::new(bundle_id.as_str()) {
            Ok(id) => Some(id),
            Err(_) => return false,
        },
        Target::WinExe { .. } => return false,
    };
    // SAFETY: the pointer is NULL or a valid C string for the call.
    unsafe { ffi::sf_is_playing(id.as_ref().map_or(ptr::null(), |i| i.as_ptr())) != 0 }
}

fn list_with(f: unsafe extern "C" fn(*mut ffi::SfProcInfo, c_int) -> c_int) -> Vec<AudioProcess> {
    const MAX: usize = 512;
    let mut buf: Vec<ffi::SfProcInfo> = Vec::with_capacity(MAX);
    // SAFETY: the shim writes at most MAX entries and returns how many.
    unsafe {
        let n = f(buf.as_mut_ptr(), MAX as c_int);
        buf.set_len(n.clamp(0, MAX as c_int) as usize);
    }
    buf.iter()
        .map(|p| AudioProcess {
            pid: p.pid,
            bundle_id: c_chars(&p.bundle_id),
            name: c_chars(&p.name),
            owner: c_chars(&p.owner),
            is_running_output: p.is_running_output != 0,
        })
        .collect()
}

fn c_chars(buf: &[c_char; 256]) -> String {
    // SAFETY: the shim NUL-terminates within the array (strlcpy).
    unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned()
}

// Runs on the real-time audio thread: must not allocate, lock or panic.
extern "C" fn level_cb(ctx: *mut c_void, rms: f32, peak: f32) {
    // SAFETY: ctx is the Arc<LevelSlot> leaked in Tap::start, kept alive
    // until after sf_tap_stop returns.
    let slot = unsafe { &*(ctx as *const LevelSlot) };
    slot.store(rms, peak);
}

struct Tap {
    raw: *mut ffi::SfTap,
    slot: *const LevelSlot,
}

// SAFETY: the shim's start/stop may be called from any thread.
unsafe impl Send for Tap {}

impl Tap {
    fn start(bundle_id: Option<&str>, pid: i32, slot: Arc<LevelSlot>) -> Result<Tap, TapError> {
        let bundle = bundle_id.map(|b| CString::new(b).map_err(|_| TapError::NoProcess));
        let bundle = bundle.transpose()?;
        let bundle_ptr = bundle.as_ref().map_or(ptr::null(), |b| b.as_ptr());
        let slot = Arc::into_raw(slot);
        let mut raw = ptr::null_mut();
        // SAFETY: pointers are valid for the call; slot outlives the tap.
        let rc = unsafe {
            ffi::sf_tap_start(bundle_ptr, pid, level_cb, slot as *mut c_void, &mut raw)
        };
        if rc == 0 {
            return Ok(Tap { raw, slot });
        }
        // SAFETY: the tap never started, so nothing else holds the pointer.
        drop(unsafe { Arc::from_raw(slot) });
        Err(match rc {
            ffi::SF_ERR_NO_PROCESS => TapError::NoProcess,
            ffi::SF_ERR_BAD_FORMAT => TapError::BadFormat,
            code => TapError::Os(code),
        })
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        // SAFETY: the callback can't run once sf_tap_stop returns, so
        // only then is the slot reference released.
        unsafe {
            ffi::sf_tap_stop(self.raw);
            drop(Arc::from_raw(self.slot));
        }
    }
}

type ChangeFn = Box<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct Watch {
    cb: Option<ChangeFn>,
    /// Bundle ID being tapped and the pids the tap was built from.
    tapped: Option<(String, Vec<i32>)>,
}

static WATCH: Mutex<Watch> = Mutex::new(Watch { cb: None, tapped: None });

fn watch() -> std::sync::MutexGuard<'static, Watch> {
    WATCH.lock().unwrap_or_else(|e| e.into_inner())
}

/// Pids of the audio processes a tap on this app is built from.
fn matching_pids(bundle_id: &str) -> Vec<i32> {
    const MAX: usize = 256;
    let Ok(id) = CString::new(bundle_id) else {
        return Vec::new();
    };
    let mut pids = vec![0i32; MAX];
    // SAFETY: the shim writes at most MAX pids and returns how many.
    let n = unsafe { ffi::sf_matching_pids(id.as_ptr(), pids.as_mut_ptr(), MAX as c_int) };
    pids.truncate(n.clamp(0, MAX as c_int) as usize);
    pids.sort_unstable();
    pids
}

extern "C" fn change_cb(_ctx: *mut c_void, reason: c_int) {
    let w = watch();
    // The process list changes whenever any app starts or stops audio.
    // Only a change to the tapped app's own processes needs a new tap.
    if reason == ffi::SF_CHANGE_PROCESSES {
        match &w.tapped {
            Some((bundle_id, pids)) if matching_pids(bundle_id) != *pids => {}
            _ => return,
        }
    }
    if let Some(cb) = w.cb.as_ref() {
        cb();
    }
}

#[derive(Default)]
pub struct MacSource {
    tap: Option<Tap>,
}

impl MacSource {
    pub fn new() -> Self {
        Self::default()
    }

    /// Dev aid: tap one process by pid, for tools without a bundle ID.
    pub fn start_pid(&mut self, pid: i32, slot: Arc<LevelSlot>) -> Result<(), TapError> {
        self.stop();
        self.tap = Some(Tap::start(None, pid, slot)?);
        Ok(())
    }
}

impl AudioLevelSource for MacSource {
    /// Running apps the user could pick, sorted by name.
    fn list_targets(&self) -> anyhow::Result<Vec<TargetInfo>> {
        let mut targets: Vec<TargetInfo> = list_apps()
            .into_iter()
            .map(|p| TargetInfo {
                display_name: if p.name.is_empty() { p.bundle_id.clone() } else { p.name },
                target: Target::MacBundle { bundle_id: p.bundle_id },
                pid: Some(p.pid as u32),
                is_playing: p.is_running_output,
            })
            .collect();
        targets.sort_by_key(|t| t.display_name.to_lowercase());
        targets.dedup_by(|a, b| a.target == b.target);
        Ok(targets)
    }

    fn start(&mut self, target: &Target, slot: Arc<LevelSlot>) -> anyhow::Result<()> {
        self.stop();
        let tap = match target {
            Target::AllAudio => Tap::start(None, 0, slot)?,
            Target::MacBundle { bundle_id } => {
                // set even when the app isn't running yet (empty pids), so
                // its launch fires the change callback
                watch().tapped = Some((bundle_id.clone(), matching_pids(bundle_id)));
                match Tap::start(Some(bundle_id), 0, slot) {
                    Err(TapError::NoProcess) => return Err(TargetNotRunning.into()),
                    other => other?,
                }
            }
            Target::WinExe { .. } => anyhow::bail!("Windows target on macOS"),
        };
        self.tap = Some(tap);
        Ok(())
    }

    fn stop(&mut self) {
        watch().tapped = None;
        self.tap = None;
    }

    fn is_running(&self) -> bool {
        self.tap.is_some()
    }

    fn set_change_callback(&mut self, cb: Box<dyn Fn() + Send + Sync>) {
        watch().cb = Some(cb);
        // SAFETY: change_cb is a plain fn; the shim installs listeners once.
        unsafe { ffi::sf_set_change_listener(change_cb, ptr::null_mut()) };
    }
}
