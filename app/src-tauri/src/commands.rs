// SPDX-FileCopyrightText: 2026 Tod Kurt / todbot for ThingM Corporation
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::tray::{self, TrayMenu};
use crate::{platform, save_settings, AppState, AppStatus};
use serde::Serialize;
use soundflash_core::{Settings, Target, TargetInfo};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

/// Keep in sync with the meter / slider range in the frontend.
const THRESHOLD_RANGE: (f32, f32) = (-70.0, -10.0);

#[derive(Serialize)]
pub struct ChosenApp {
    target: Target,
    display_name: String,
}

const DOWNLOAD_URL: &str = "https://github.com/todbot/blink1-soundflash/releases/latest";

/// Shared by the UI command and the tray menu.
pub fn apply_settings(app: &AppHandle, mut new: Settings) -> Result<(), String> {
    log::debug!("apply_settings: {new:?}");
    new.threshold_db = new.threshold_db.clamp(THRESHOLD_RANGE.0, THRESHOLD_RANGE.1);
    let state = app.state::<AppState>();
    *state.settings() = new.clone();
    state.engine.set_settings(new.clone());

    if let Some(menu) = app.try_state::<TrayMenu>() {
        let _ = menu.enabled.set_checked(new.enabled);
    }
    let _ = app.emit("settings", &new);

    let autolaunch = app.autolaunch();
    if autolaunch.is_enabled().unwrap_or(false) != new.launch_at_login {
        let result = if new.launch_at_login {
            autolaunch.enable()
        } else {
            autolaunch.disable()
        };
        result.map_err(|e| format!("launch at login: {e}"))?;
    }
    save_settings(&state.settings_path, &new).map_err(|e| format!("saving settings: {e}"))
}

#[tauri::command]
pub fn get_status(state: State<AppState>) -> AppStatus {
    state.status()
}

#[tauri::command]
pub fn get_settings(app: AppHandle, state: State<AppState>) -> Settings {
    log::debug!("ui: get_settings");
    let mut settings = state.settings().clone();
    // the OS is the truth: the user can remove login items themselves
    settings.launch_at_login = app.autolaunch().is_enabled().unwrap_or(false);
    settings
}

#[tauri::command]
pub fn set_settings(app: AppHandle, settings: Settings) -> Result<(), String> {
    apply_settings(&app, settings)
}

#[tauri::command]
pub fn list_targets() -> Result<Vec<TargetInfo>, String> {
    platform::source().list_targets().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn choose_app(app: AppHandle) -> Result<Option<ChosenApp>, String> {
    tray::set_dialog_open(&app, true);
    let picked = app
        .dialog()
        .file()
        .set_title("Choose the app to listen to")
        .set_directory(platform::APP_DIALOG_DIR)
        .add_filter(platform::APP_DIALOG_FILTER.0, platform::APP_DIALOG_FILTER.1)
        .blocking_pick_file();
    tray::set_dialog_open(&app, false);

    let Some(picked) = picked else {
        return Ok(None);
    };
    let path = picked.into_path().map_err(|e| e.to_string())?;
    let chosen = platform::chosen_app(&path)?;
    Ok(Some(ChosenApp { target: chosen.target, display_name: chosen.display_name }))
}

#[tauri::command]
pub fn test_flash(state: State<AppState>) {
    state.engine.test_flash();
}

#[tauri::command]
pub fn open_permission_settings() -> Result<(), String> {
    platform::open_permission_settings()
}

#[tauri::command]
pub fn set_pinned(pinned: bool) {
    tray::set_pinned(pinned);
}

#[tauri::command]
pub fn open_download_page(app: AppHandle) -> Result<(), String> {
    app.opener().open_url(DOWNLOAD_URL, None::<&str>).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn quit(app: AppHandle) {
    app.exit(0);
}
