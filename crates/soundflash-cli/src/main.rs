//! Dev harness for blink1-soundflash.

use anyhow::{bail, Result};
use blink1_hid::{Blink1Manager, LedCommand};
use clap::{Parser, Subcommand};
use soundflash_core::{FlashConfig, FlashController, LedOut, Pattern, Rgb, Settings};
use std::thread::sleep;
use std::time::{Duration, Instant};

#[cfg(target_os = "macos")]
mod mac;

#[derive(Parser)]
#[command(version, about = "blink1-soundflash dev harness")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Flash all attached blink(1)s, no audio involved
    Blink {
        /// Color as RRGGBB
        #[arg(long, default_value = "ffffff")]
        rgb: Rgb,
        /// Number of pattern cycles (seconds, for solid)
        #[arg(long, default_value_t = 5)]
        count: u32,
        /// strobe, pulse or solid
        #[arg(long, default_value = "strobe")]
        pattern: Pattern,
    },
    /// List processes known to the audio system
    #[cfg(target_os = "macos")]
    List {
        /// Only running apps, as the tray app's picker shows them
        #[arg(long)]
        apps: bool,
    },
    /// Print the audio level of an app, or of all audio
    #[cfg(target_os = "macos")]
    Meter {
        #[command(flatten)]
        target: TargetArgs,
        /// Stop after this many seconds (default: run until Ctrl-C)
        #[arg(long)]
        secs: Option<f32>,
    },
    /// Flash the blink(1)s while an app, or anything, makes sound
    #[cfg(target_os = "macos")]
    Run {
        #[command(flatten)]
        target: TargetArgs,
        /// Level in dBFS above which sound counts
        #[arg(long, default_value_t = -45.0, allow_negative_numbers = true)]
        threshold: f32,
        /// Ignore sounds shorter than this
        #[arg(long, default_value_t = Settings::default().min_on_ms)]
        min_on_ms: u32,
        /// Keep flashing through silences shorter than this
        #[arg(long, default_value_t = Settings::default().hold_ms)]
        hold_ms: u32,
        #[arg(long, default_value = "ffffff")]
        rgb: Rgb,
        #[arg(long, default_value = "strobe")]
        pattern: Pattern,
        /// Stop after this many seconds (default: run until Ctrl-C)
        #[arg(long)]
        secs: Option<f32>,
    },
}

#[cfg(target_os = "macos")]
#[derive(clap::Args)]
#[group(required = true, multiple = false)]
struct TargetArgs {
    /// App bundle ID, e.g. com.apple.Music
    #[arg(long)]
    bundle: Option<String>,
    /// All system audio
    #[arg(long)]
    all: bool,
    /// One process by pid (dev aid, for tools without a bundle ID)
    #[arg(long)]
    pid: Option<i32>,
}

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    match Cli::parse().cmd {
        Cmd::Blink { rgb, count, pattern } => blink(rgb, count, pattern),
        #[cfg(target_os = "macos")]
        Cmd::List { apps } => mac::list(apps),
        #[cfg(target_os = "macos")]
        Cmd::Meter { target, secs } => mac::meter(target, secs),
        #[cfg(target_os = "macos")]
        Cmd::Run { target, threshold, min_on_ms, hold_ms, rgb, pattern, secs } => {
            let settings = Settings {
                threshold_db: threshold,
                min_on_ms,
                hold_ms,
                color: rgb,
                pattern,
                ..Default::default()
            };
            mac::run(target, settings, secs)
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

fn blink(color: Rgb, count: u32, pattern: Pattern) -> Result<()> {
    let blink1 = Blink1Manager::new()?;
    let n = blink1.device_count();
    if n == 0 {
        bail!("No blink(1) found. Plug one in.");
    }
    println!("{n} blink(1) device(s) connected");

    let cfg = FlashConfig { pattern, color, ..Default::default() };
    let mut flash = FlashController::new(cfg);
    let cycle = pattern.cycle().unwrap_or(Duration::from_secs(1));
    let t0 = Instant::now();
    flash.test_flash(Duration::ZERO, cycle * count);

    while flash.is_active() {
        if let Some(out) = flash.tick(t0.elapsed()) {
            blink1.send(led_command(out));
        }
        sleep(Duration::from_millis(5));
    }
    // let the final fade-out finish before the process exits
    sleep(Duration::from_millis(300));
    blink1.send(LedCommand::OFF);
    Ok(())
}
