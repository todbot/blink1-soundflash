// SPDX-FileCopyrightText: 2026 Tod Kurt / todbot for ThingM Corporation
// SPDX-License-Identifier: GPL-3.0-or-later
//! Commands that listen to audio: `list`, `meter`, `run`.

use crate::TargetArgs;
use anyhow::Result;
use blink1_hid::Blink1Manager;
use soundflash_core::{to_dbfs, AudioLevelSource, Engine, LevelSlot, Settings, Target};
use std::sync::Arc;
use std::thread::sleep;
use std::time::{Duration, Instant};

#[cfg(target_os = "macos")]
use capture_macos::MacSource as PlatformSource;
#[cfg(windows)]
use capture_windows::WinSource as PlatformSource;

#[cfg(target_os = "macos")]
pub fn list(apps: bool) -> Result<()> {
    use capture_macos::{list_apps, list_processes};
    let mut procs = if apps { list_apps() } else { list_processes() };
    procs.sort_by_key(|p| (!p.is_running_output, p.bundle_id.clone(), p.pid));
    println!("{:>7}  {:7}  {:40}  {:28}  NAME", "PID", "PLAYING", "BUNDLE ID", "BELONGS TO");
    for p in procs {
        let playing = if p.is_running_output { "yes" } else { "" };
        let owner = if p.owner == p.bundle_id { "" } else { &p.owner };
        println!("{:>7}  {:7}  {:40}  {:28}  {}", p.pid, playing, p.bundle_id, owner, p.name);
    }
    Ok(())
}

/// Audio sessions on the default output, or with `apps` the deduplicated
/// list the tray app's picker shows.
#[cfg(windows)]
pub fn list(apps: bool) -> Result<()> {
    if !capture_windows::per_app_supported() {
        println!("Per-app listening needs Windows 11. Only --all works here.");
    }
    println!("{:>7}  {:7}  EXE", "PID", "PLAYING");
    let yes = |playing: bool| if playing { "yes" } else { "" };
    if apps {
        for t in PlatformSource::new().list_targets()? {
            if let Target::WinExe { exe_name } = &t.target {
                println!("{:>7}  {:7}  {exe_name}", t.pid.unwrap_or(0), yes(t.is_playing));
            }
        }
    } else {
        for s in capture_windows::list_sessions()? {
            println!("{:>7}  {:7}  {}", s.pid, yes(s.is_active), s.exe_name);
        }
    }
    Ok(())
}

fn app_target(app: &str) -> Target {
    #[cfg(target_os = "macos")]
    return Target::MacBundle { bundle_id: app.to_string() };
    #[cfg(windows)]
    return Target::WinExe { exe_name: app.to_string() };
}

fn start(source: &mut PlatformSource, args: &TargetArgs, slot: Arc<LevelSlot>) -> Result<()> {
    #[cfg(target_os = "macos")]
    if let (None, Some(pid)) = (&args.app, args.pid) {
        source.start_pid(pid, slot)?;
        return Ok(());
    }
    match &args.app {
        Some(app) => source.start(&app_target(app), slot),
        None => source.start(&Target::AllAudio, slot),
    }
}

pub fn meter(args: TargetArgs, secs: Option<f32>) -> Result<()> {
    const BAR: usize = 40;
    const FLOOR_DB: f32 = -80.0;

    let slot = Arc::new(LevelSlot::new());
    let mut source = PlatformSource::new();
    start(&mut source, &args, slot.clone())?;
    println!("    RMS    PEAK  (dBFS)   BUFFERS/s");

    let t0 = Instant::now();
    let mut last_seq = 0;
    while secs.is_none_or(|s| t0.elapsed().as_secs_f32() < s) {
        sleep(Duration::from_millis(100));
        let (level, seq) = slot.take();
        let rms = to_dbfs(level.rms);
        let filled = ((rms - FLOOR_DB) / -FLOOR_DB * BAR as f32).clamp(0.0, BAR as f32) as usize;
        println!(
            "{rms:7.1} {:7.1}  {:4}  |{}{}|",
            to_dbfs(level.peak),
            (seq - last_seq) * 10,
            "#".repeat(filled),
            " ".repeat(BAR - filled),
        );
        last_seq = seq;
    }
    Ok(())
}

pub fn run(args: TargetArgs, mut settings: Settings, secs: Option<f32>) -> Result<()> {
    #[cfg(target_os = "macos")]
    if args.pid.is_some() {
        anyhow::bail!("run takes --app or --all, not --pid");
    }
    settings.target = match &args.app {
        Some(app) => app_target(app),
        None => Target::AllAudio,
    };

    let blink1 = Arc::new(Blink1Manager::new()?);
    let sink = blink1.clone();
    let engine = Engine::start(
        Box::new(PlatformSource::new()),
        settings,
        Box::new(move |out| {
            log::debug!("led {:?} fade {} ms", out.rgb, out.fade_ms);
            sink.send(crate::led_command(out));
        }),
    );

    let t0 = Instant::now();
    let mut last = None;
    while secs.is_none_or(|s| t0.elapsed().as_secs_f32() < s) {
        sleep(Duration::from_millis(50));
        let st = engine.status();
        let line = if let Some(e) = &st.error {
            format!("CAPTURE ERROR: {e}")
        } else if st.waiting_for_target {
            "waiting for the app to start".to_string()
        } else if st.flashing {
            "SOUND: flashing".to_string()
        } else if st.capturing {
            "listening".to_string()
        } else {
            "starting".to_string()
        };
        let now = (line, blink1.device_count());
        if last.as_ref() != Some(&now) {
            let devices = match now.1 {
                0 => "No blink(1) found, plug one in".to_string(),
                n => format!("{n} blink(1) connected"),
            };
            println!(
                "[{:7.2}s] {:30} {:6.1} dBFS   {devices}",
                t0.elapsed().as_secs_f32(),
                now.0,
                st.level_db
            );
            last = Some(now);
        }
    }
    Ok(())
}
