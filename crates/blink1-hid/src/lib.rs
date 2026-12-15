// SPDX-FileCopyrightText: 2026 Tod Kurt / todbot for ThingM Corporation
// SPDX-License-Identifier: GPL-3.0-or-later
//! Drive every attached blink(1) over USB HID.

use hidapi::{HidApi, HidDevice};
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub use hidapi::HidError;

pub const VID: u16 = 0x27B8;
pub const PID: u16 = 0x01ED;
pub const REPORT_ID: u8 = 0x01;
pub const REPORT_LEN: usize = 9;

/// hidapi has no hot-plug callback, so poll.
const RESCAN: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LedCommand {
    FadeTo { rgb: [u8; 3], ms: u32 },
    Set { rgb: [u8; 3] },
}

impl LedCommand {
    pub const OFF: LedCommand = LedCommand::Set { rgb: [0, 0, 0] };

    pub fn packet(self) -> [u8; REPORT_LEN] {
        match self {
            LedCommand::FadeTo { rgb, ms } => fade_packet(rgb, ms, 0),
            LedCommand::Set { rgb } => set_packet(rgb),
        }
    }
}

/// 'c' fade to RGB. Fade time is sent in 10 ms units, big-endian.
/// `ledn` 0 = all LEDs, 1 = top, 2 = bottom.
pub fn fade_packet(rgb: [u8; 3], ms: u32, ledn: u8) -> [u8; REPORT_LEN] {
    let t = (ms / 10).min(u16::MAX as u32) as u16;
    let [th, tl] = t.to_be_bytes();
    [REPORT_ID, b'c', rgb[0], rgb[1], rgb[2], th, tl, ledn, 0]
}

/// 'n' set RGB now.
pub fn set_packet(rgb: [u8; 3]) -> [u8; REPORT_LEN] {
    [REPORT_ID, b'n', rgb[0], rgb[1], rgb[2], 0, 0, 0, 0]
}

/// Owns the HID thread. Every command goes to all open devices.
pub struct Blink1Manager {
    tx: Option<Sender<LedCommand>>,
    count: Arc<AtomicUsize>,
    thread: Option<JoinHandle<()>>,
}

impl Blink1Manager {
    /// Returns after the first device scan, so `device_count()` is valid.
    pub fn new() -> Result<Self, HidError> {
        let (tx, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let count = Arc::new(AtomicUsize::new(0));
        let thread_count = count.clone();

        let thread = thread::Builder::new()
            .name("blink1-hid".into())
            .spawn(move || {
                let mut hid = match Hid::open(thread_count) {
                    Ok(hid) => hid,
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                };
                hid.scan();
                let _ = ready_tx.send(Ok(()));
                hid.run(rx);
            })
            .expect("spawn blink1-hid thread");

        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self { tx: Some(tx), count, thread: Some(thread) }),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(HidError::HidApiError {
                message: "blink1-hid thread died during startup".into(),
            }),
        }
    }

    pub fn send(&self, cmd: LedCommand) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(cmd);
        }
    }

    pub fn device_count(&self) -> usize {
        self.count.load(Ordering::Relaxed)
    }
}

impl Drop for Blink1Manager {
    /// Queued commands are still written before the thread exits.
    fn drop(&mut self) {
        self.tx = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Hid {
    api: HidApi,
    devices: HashMap<CString, HidDevice>,
    count: Arc<AtomicUsize>,
}

impl Hid {
    fn open(count: Arc<AtomicUsize>) -> Result<Self, HidError> {
        let api = HidApi::new()?;
        // let Blink1Control2, blink1-tool etc. open the same devices
        #[cfg(target_os = "macos")]
        api.set_open_exclusive(false);
        Ok(Self { api, devices: HashMap::new(), count })
    }

    fn run(&mut self, rx: Receiver<LedCommand>) {
        let mut next_scan = Instant::now() + RESCAN;
        loop {
            let wait = next_scan.saturating_duration_since(Instant::now());
            match rx.recv_timeout(wait) {
                Ok(cmd) => self.write(cmd),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if Instant::now() >= next_scan {
                self.scan();
                next_scan = Instant::now() + RESCAN;
            }
        }
    }

    fn write(&mut self, cmd: LedCommand) {
        let pkt = cmd.packet();
        self.devices.retain(|path, dev| match dev.send_feature_report(&pkt) {
            Ok(()) => true,
            Err(e) => {
                log::warn!("blink(1) {path:?} write failed, dropping: {e}");
                false
            }
        });
        self.publish_count();
    }

    fn scan(&mut self) {
        if let Err(e) = self.api.refresh_devices() {
            log::warn!("HID refresh failed: {e}");
            return;
        }
        let present: Vec<CString> = self
            .api
            .device_list()
            .filter(|d| d.vendor_id() == VID && d.product_id() == PID)
            .map(|d| d.path().to_owned())
            .collect();

        self.devices.retain(|path, _| present.contains(path));
        for path in present {
            if self.devices.contains_key(&path) {
                continue;
            }
            match self.api.open_path(&path) {
                Ok(dev) => {
                    log::info!("blink(1) opened: {path:?}");
                    self.devices.insert(path, dev);
                }
                Err(e) => log::warn!("blink(1) {path:?} open failed: {e}"),
            }
        }
        self.publish_count();
    }

    fn publish_count(&self) {
        self.count.store(self.devices.len(), Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fade_packet_bytes() {
        assert_eq!(
            fade_packet([0xFF, 0x80, 0x01], 300, 0),
            [0x01, b'c', 0xFF, 0x80, 0x01, 0x00, 30, 0, 0]
        );
        // 5000 ms = 500 units = 0x01F4, LED 2
        assert_eq!(
            fade_packet([1, 2, 3], 5000, 2),
            [0x01, b'c', 1, 2, 3, 0x01, 0xF4, 2, 0]
        );
    }

    #[test]
    fn fade_time_saturates() {
        let pkt = fade_packet([0, 0, 0], u32::MAX, 0);
        assert_eq!(&pkt[5..7], &[0xFF, 0xFF]);
    }

    #[test]
    fn set_packet_bytes() {
        assert_eq!(
            set_packet([0x10, 0x20, 0x30]),
            [0x01, b'n', 0x10, 0x20, 0x30, 0, 0, 0, 0]
        );
    }

    #[test]
    fn command_packets() {
        assert_eq!(LedCommand::OFF.packet(), set_packet([0, 0, 0]));
        assert_eq!(
            LedCommand::FadeTo { rgb: [9, 8, 7], ms: 200 }.packet(),
            fade_packet([9, 8, 7], 200, 0)
        );
    }
}
