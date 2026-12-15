// SPDX-FileCopyrightText: 2026 Tod Kurt / todbot for ThingM Corporation
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::{commands, AppState, AppStatus, POPOVER};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};
use tauri_plugin_positioner::{Position, WindowExt};

const TRAY_ID: &str = "main";

/// TrayCenter needs a tray event to know where the icon is.
static TRAY_SEEN: AtomicBool = AtomicBool::new(false);
/// A file dialog takes focus from the popover; don't hide it for that.
static DIALOG_OPEN: AtomicBool = AtomicBool::new(false);
/// Tracked here so the status loop needn't ask the main thread 30x a second.
static POPOVER_VISIBLE: AtomicBool = AtomicBool::new(false);
/// "Keep open": the user wants to watch the meter while using other apps.
static PINNED: AtomicBool = AtomicBool::new(false);
static LAST_BLUR_HIDE: Mutex<Option<Instant>> = Mutex::new(None);

pub struct TrayMenu {
    pub enabled: CheckMenuItem<Wry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Off,
    Listening,
    Sound,
    SoundAlt,
    Warning,
}

impl Icon {
    pub fn for_status(st: &AppStatus, blink_on: bool) -> Icon {
        if !st.enabled {
            Icon::Off
        } else if st.status.error.is_some() || st.maybe_no_permission || st.devices == 0 {
            Icon::Warning
        } else if st.status.flashing {
            if blink_on {
                Icon::Sound
            } else {
                Icon::SoundAlt
            }
        } else {
            Icon::Listening
        }
    }

    fn image(self) -> Image<'static> {
        // macOS: black + alpha template images. Windows: color, since
        // its taskbar may be dark or light.
        #[cfg(target_os = "macos")]
        let png: &[u8] = match self {
            Icon::Off => include_bytes!("../icons/tray-idle.png"),
            Icon::Listening => include_bytes!("../icons/tray-listening.png"),
            Icon::Sound => include_bytes!("../icons/tray-sound.png"),
            Icon::SoundAlt => include_bytes!("../icons/tray-sound-alt.png"),
            Icon::Warning => include_bytes!("../icons/tray-warning.png"),
        };
        #[cfg(windows)]
        let png: &[u8] = match self {
            Icon::Off => include_bytes!("../icons/tray-win-idle.png"),
            Icon::Listening => include_bytes!("../icons/tray-win-listening.png"),
            Icon::Sound => include_bytes!("../icons/tray-win-sound.png"),
            Icon::SoundAlt => include_bytes!("../icons/tray-win-sound-alt.png"),
            Icon::Warning => include_bytes!("../icons/tray-win-warning.png"),
        };
        Image::from_bytes(png).expect("bundled tray icon")
    }

    fn tooltip(self) -> &'static str {
        match self {
            Icon::Off => "blink1-soundflash: off",
            Icon::Listening => "blink1-soundflash: listening",
            Icon::Sound | Icon::SoundAlt => "blink1-soundflash: sound detected",
            Icon::Warning => "blink1-soundflash: needs attention",
        }
    }
}

pub fn set_icon(app: &AppHandle, icon: Icon) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    let _ = tray.set_icon_templated(Some(icon.image()));
    let _ = tray.set_tooltip(Some(icon.tooltip()));
}

pub fn create(app: &AppHandle, enabled: bool) -> tauri::Result<()> {
    let enabled = CheckMenuItem::with_id(app, "enabled", "Enabled", true, enabled, None::<&str>)?;
    let test = MenuItem::with_id(app, "test", "Test flash", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&enabled, &test, &sep, &quit])?;
    app.manage(TrayMenu { enabled });

    TrayIconBuilder::with_id(TRAY_ID)
        .icon_templated(Icon::Listening.image())
        .tooltip(Icon::Listening.tooltip())
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "enabled" => {
                let mut settings = app.state::<AppState>().settings().clone();
                settings.enabled = !settings.enabled;
                if let Err(e) = commands::apply_settings(app, settings) {
                    log::error!("toggling enabled: {e}");
                }
            }
            "test" => app.state::<AppState>().engine.test_flash(),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            tauri_plugin_positioner::on_tray_event(tray.app_handle(), &event);
            TRAY_SEEN.store(true, Ordering::Relaxed);
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                toggle_popover(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

pub fn show_popover(app: &AppHandle) {
    let Some(win) = app.get_webview_window(POPOVER) else {
        return;
    };
    // TrayCenter is "above the icon, or below it when there's no room
    // above": right for both the Windows taskbar and the macOS menu bar.
    // Constrained keeps it on screen when the icon is near an edge.
    let _ = if TRAY_SEEN.load(Ordering::Relaxed) {
        win.move_window_constrained(Position::TrayCenter)
    } else {
        win.move_window(Position::TopRight)
    };
    let _ = win.show();
    let _ = win.set_focus();
    POPOVER_VISIBLE.store(true, Ordering::Relaxed);
}

pub fn hide_popover(app: &AppHandle) {
    if let Some(win) = app.get_webview_window(POPOVER) {
        let _ = win.hide();
    }
    POPOVER_VISIBLE.store(false, Ordering::Relaxed);
}

pub fn popover_visible() -> bool {
    POPOVER_VISIBLE.load(Ordering::Relaxed)
}

fn toggle_popover(app: &AppHandle) {
    if popover_visible() {
        hide_popover(app);
        return;
    }
    // Clicking the tray icon blurs (and so hides) an open popover just
    // before this click arrives. That click means "close", not "reopen".
    let just_hidden = LAST_BLUR_HIDE
        .lock()
        .ok()
        .and_then(|t| *t)
        .is_some_and(|t| t.elapsed() < Duration::from_millis(300));
    if !just_hidden {
        show_popover(app);
    }
}

pub fn hide_popover_on_blur(app: &AppHandle) {
    if DIALOG_OPEN.load(Ordering::Relaxed) || PINNED.load(Ordering::Relaxed) {
        return;
    }
    hide_popover(app);
    if let Ok(mut t) = LAST_BLUR_HIDE.lock() {
        *t = Some(Instant::now());
    }
}

pub fn set_pinned(pinned: bool) {
    PINNED.store(pinned, Ordering::Relaxed);
}

pub fn set_dialog_open(app: &AppHandle, open: bool) {
    DIALOG_OPEN.store(open, Ordering::Relaxed);
    if !open {
        show_popover(app);
    }
}
