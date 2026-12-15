// SPDX-FileCopyrightText: 2026 Tod Kurt / todbot for ThingM Corporation
// SPDX-License-Identifier: GPL-3.0-or-later
//! Everything that differs between macOS and Windows.

use soundflash_core::{AudioLevelSource, Target};
use std::path::Path;

#[cfg(not(any(target_os = "macos", windows)))]
compile_error!("no audio capture backend for this OS yet");

pub struct ChosenApp {
    pub target: Target,
    pub display_name: String,
}

#[cfg(target_os = "macos")]
mod imp {
    use super::*;

    pub const APP_DIALOG_DIR: &str = "/Applications";
    pub const APP_DIALOG_FILTER: (&str, &[&str]) = ("Applications", &["app"]);

    pub fn source() -> Box<dyn AudioLevelSource> {
        Box::new(capture_macos::MacSource::new())
    }

    pub fn per_app_supported() -> bool {
        true
    }

    pub fn blink1control_running() -> bool {
        capture_macos::is_app_running("com.thingm.blink1control2")
    }

    /// A tap without the audio-capture permission reports no error, only
    /// silence. So "the target is playing and we hear nothing" is the
    /// only sign of it.
    pub fn playing_but_maybe_unheard(target: &Target) -> bool {
        capture_macos::is_playing(target)
    }

    pub fn chosen_app(app_path: &Path) -> Result<ChosenApp, String> {
        let info = plist::Value::from_file(app_path.join("Contents/Info.plist"))
            .map_err(|e| format!("can't read that app's Info.plist: {e}"))?;
        let get = |key: &str| {
            info.as_dictionary()
                .and_then(|d| d.get(key))
                .and_then(|v| v.as_string())
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        let bundle_id = get("CFBundleIdentifier").ok_or("that app has no bundle identifier")?;
        let display_name = get("CFBundleDisplayName")
            .or_else(|| get("CFBundleName"))
            .or_else(|| app_path.file_stem().map(|s| s.to_string_lossy().into_owned()))
            .unwrap_or_else(|| bundle_id.clone());
        Ok(ChosenApp { target: Target::MacBundle { bundle_id }, display_name })
    }

    pub fn open_permission_settings() -> Result<(), String> {
        std::process::Command::new("open")
            // "System Audio Recording Only" is a section of this pane
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture")
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

#[cfg(windows)]
mod imp {
    use super::*;

    pub const APP_DIALOG_DIR: &str = "C:\\Program Files";
    pub const APP_DIALOG_FILTER: (&str, &[&str]) = ("Programs", &["exe"]);

    pub fn source() -> Box<dyn AudioLevelSource> {
        Box::new(capture_windows::WinSource::new())
    }

    pub fn per_app_supported() -> bool {
        capture_windows::per_app_supported()
    }

    pub fn blink1control_running() -> bool {
        capture_windows::is_exe_running("Blink1Control2.exe")
    }

    /// Windows needs no permission to capture audio.
    pub fn playing_but_maybe_unheard(_target: &Target) -> bool {
        false
    }

    pub fn chosen_app(exe_path: &Path) -> Result<ChosenApp, String> {
        let exe_name = exe_path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .ok_or("that is not a program file")?;
        let display_name = exe_path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| exe_name.clone());
        Ok(ChosenApp { target: Target::WinExe { exe_name }, display_name })
    }

    pub fn open_permission_settings() -> Result<(), String> {
        Ok(())
    }
}

pub use imp::*;
