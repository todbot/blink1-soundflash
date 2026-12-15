// SPDX-FileCopyrightText: 2026 Tod Kurt / todbot for ThingM Corporation
// SPDX-License-Identifier: GPL-3.0-or-later
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod platform;
mod tray;

use blink1_hid::{Blink1Manager, LedCommand};
use serde::Serialize;
use soundflash_core::{Engine, LedOut, Settings, Status};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::sleep;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, RunEvent, WindowEvent};

pub const POPOVER: &str = "popover";

const STATUS_FAST: Duration = Duration::from_millis(33);
const STATUS_SLOW: Duration = Duration::from_millis(500);
const TRAY_BLINK: Duration = Duration::from_millis(250);
const HEALTH_CHECK: Duration = Duration::from_secs(1);
/// Silence this long while the target is playing suggests the audio
/// capture permission is missing: a denied tap reports no error, only
/// silence.
const DEAF_AFTER: Duration = Duration::from_secs(10);


pub struct AppState {
    pub engine: Engine,
    pub blink1: Option<Arc<Blink1Manager>>,
    pub settings: Mutex<Settings>,
    pub settings_path: PathBuf,
    pub maybe_no_permission: AtomicBool,
    pub blink1control_running: AtomicBool,
    pub per_app_supported: bool,
}

impl AppState {
    pub fn settings(&self) -> MutexGuard<'_, Settings> {
        self.settings.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn status(&self) -> AppStatus {
        AppStatus {
            status: self.engine.status(),
            enabled: self.settings().enabled,
            devices: self.blink1.as_ref().map_or(0, |b| b.device_count()),
            maybe_no_permission: self.maybe_no_permission.load(Ordering::Relaxed),
            per_app_supported: self.per_app_supported,
            blink1control_running: self.blink1control_running.load(Ordering::Relaxed),
        }
    }
}

#[derive(Clone, Serialize)]
pub struct AppStatus {
    #[serde(flatten)]
    pub status: Status,
    pub enabled: bool,
    pub devices: usize,
    pub maybe_no_permission: bool,
    /// False on Windows 10: only "all system audio" works there.
    pub per_app_supported: bool,
    /// Blink1Control2 drives the same LEDs, so the two apps fight.
    pub blink1control_running: bool,
}

/// Watches for "capturing, target is playing, yet we hear nothing".
#[derive(Default)]
struct Health {
    last_check: Option<Instant>,
    /// Any sound at all proves the permission is granted.
    heard_sound: bool,
    deaf_since: Option<Instant>,
}

impl Health {
    fn update(&mut self, state: &AppState, status: &Status) {
        if status.level_db > soundflash_core::level::DB_FLOOR {
            self.heard_sound = true;
        }
        if self.last_check.is_some_and(|t| t.elapsed() < HEALTH_CHECK) {
            return;
        }
        self.last_check = Some(Instant::now());

        let settings = state.settings().clone();
        let suspect = !self.heard_sound
            && settings.enabled
            && status.capturing
            && platform::playing_but_maybe_unheard(&settings.target);
        self.deaf_since = match (suspect, self.deaf_since) {
            (false, _) => None,
            (true, None) => Some(Instant::now()),
            (true, since) => since,
        };
        let deaf = self.deaf_since.is_some_and(|t| t.elapsed() >= DEAF_AFTER);
        if state.maybe_no_permission.swap(deaf, Ordering::Relaxed) != deaf {
            log::warn!("target is playing but capture is silent (no permission?): {deaf}");
        }
        let b1c2 = platform::blink1control_running();
        if state.blink1control_running.swap(b1c2, Ordering::Relaxed) != b1c2 {
            log::info!("Blink1Control2 running: {b1c2}");
        }
    }
}

fn led_command(out: LedOut) -> LedCommand {
    let rgb = [out.rgb.r, out.rgb.g, out.rgb.b];
    match out.fade_ms {
        0 => LedCommand::Set { rgb },
        ms => LedCommand::FadeTo { rgb, ms },
    }
}

fn load_settings(path: &Path) -> Settings {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Settings::default();
    };
    serde_json::from_str(&text).unwrap_or_else(|e| {
        log::warn!("ignoring bad settings file {path:?}: {e}");
        Settings::default()
    })
}

pub fn save_settings(path: &Path, settings: &Settings) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, serde_json::to_string_pretty(settings)?)?;
    Ok(())
}

fn status_loop(app: AppHandle) {
    let t0 = Instant::now();
    let mut last_emit = t0;
    let mut last_icon = None;
    let mut health = Health::default();
    loop {
        // hidden, only the tray icon needs service
        let visible = tray::popover_visible();
        sleep(if visible { STATUS_FAST } else { TRAY_BLINK });
        let state = app.state::<AppState>();
        health.update(&state, &state.engine.status());
        let status = state.status();

        let interval = if visible { STATUS_FAST } else { STATUS_SLOW };
        if last_emit.elapsed() >= interval {
            let _ = app.emit("status", &status);
            last_emit = Instant::now();
        }

        let blink_on = (t0.elapsed().as_millis() / TRAY_BLINK.as_millis()).is_multiple_of(2);
        let icon = tray::Icon::for_status(&status, blink_on);
        if last_icon != Some(icon) {
            tray::set_icon(&app, icon);
            last_icon = Some(icon);
        }
    }
}

fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "macos")]
    app.set_activation_policy(tauri::ActivationPolicy::Accessory);

    let settings_path = app.path().app_config_dir()?.join("settings.json");
    let settings = load_settings(&settings_path);

    let blink1 = match Blink1Manager::new() {
        Ok(m) => Some(Arc::new(m)),
        Err(e) => {
            log::error!("USB HID unavailable: {e}");
            None
        }
    };
    let sink = blink1.clone();
    let engine = Engine::start(
        platform::source(),
        settings.clone(),
        Box::new(move |out| {
            log::debug!("led {:?} fade {} ms", out.rgb, out.fade_ms);
            if let Some(b) = &sink {
                b.send(led_command(out));
            }
        }),
    );

    tray::create(app.handle(), settings.enabled)?;
    app.manage(AppState {
        engine,
        blink1,
        settings: Mutex::new(settings),
        settings_path,
        maybe_no_permission: AtomicBool::new(false),
        blink1control_running: AtomicBool::new(false),
        per_app_supported: platform::per_app_supported(),
    });

    let handle = app.handle().clone();
    std::thread::Builder::new()
        .name("soundflash-status".into())
        .spawn(move || status_loop(handle))?;
    Ok(())
}

/// Leave the LEDs dark when the app goes away.
fn leds_off(app: &AppHandle) {
    let state = app.state::<AppState>();
    let off = Settings { enabled: false, ..state.settings().clone() };
    state.engine.set_settings(off);
    sleep(Duration::from_millis(100));
    if let Some(b) = &state.blink1 {
        b.send(LedCommand::OFF);
    }
    sleep(Duration::from_millis(100));
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            tray::show_popover(app);
        }))
        .plugin(tauri_plugin_positioner::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            commands::get_status,
            commands::get_settings,
            commands::set_settings,
            commands::list_targets,
            commands::choose_app,
            commands::test_flash,
            commands::open_permission_settings,
            commands::set_pinned,
            commands::open_download_page,
            commands::quit,
        ])
        .setup(setup)
        .on_window_event(|window, event| {
            if window.label() != POPOVER {
                return;
            }
            match event {
                WindowEvent::Focused(false) => tray::hide_popover_on_blur(window.app_handle()),
                WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    tray::hide_popover(window.app_handle());
                }
                _ => {}
            }
        })
        .build(tauri::generate_context!())
        .expect("error building blink1-soundflash")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                leds_off(app);
            }
        });
}
