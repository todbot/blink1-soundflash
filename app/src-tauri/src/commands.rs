use crate::tray::{self, TrayMenu};
use crate::{platform_source, save_settings, AppState, AppStatus};
use serde::Serialize;
use soundflash_core::{Settings, Target, TargetInfo};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_dialog::DialogExt;

/// Keep in sync with the meter / slider range in the frontend.
const THRESHOLD_RANGE: (f32, f32) = (-70.0, -10.0);

#[derive(Serialize)]
pub struct ChosenApp {
    target: Target,
    display_name: String,
}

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
    platform_source().list_targets().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn choose_app(app: AppHandle) -> Result<Option<ChosenApp>, String> {
    tray::set_dialog_open(&app, true);
    let picked = app
        .dialog()
        .file()
        .set_title("Choose the app to listen to")
        .set_directory("/Applications")
        .add_filter("Applications", &["app"])
        .blocking_pick_file();
    tray::set_dialog_open(&app, false);

    let Some(picked) = picked else {
        return Ok(None);
    };
    let path = picked.into_path().map_err(|e| e.to_string())?;
    chosen_app(&path).map(Some)
}

#[cfg(target_os = "macos")]
fn chosen_app(app_path: &std::path::Path) -> Result<ChosenApp, String> {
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

#[tauri::command]
pub fn test_flash(state: State<AppState>) {
    state.engine.test_flash();
}

#[tauri::command]
pub fn open_permission_settings() -> Result<(), String> {
    std::process::Command::new("open")
        // "System Audio Recording Only" is a section of this pane
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture")
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_pinned(pinned: bool) {
    tray::set_pinned(pinned);
}

#[tauri::command]
pub fn quit(app: AppHandle) {
    app.exit(0);
}
