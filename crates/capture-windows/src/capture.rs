// SPDX-FileCopyrightText: 2026 Tod Kurt / todbot for ThingM Corporation
// SPDX-License-Identifier: GPL-3.0-or-later
//! The capture thread: owns every COM object, reads loopback packets and
//! writes their level into the LevelSlot.

use crate::procs::{root_pids, ComGuard};
use crate::{fire_change, SharedChange};
use anyhow::{anyhow, bail, Context, Result};
use soundflash_core::LevelSlot;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows::core::{implement, IUnknown, Interface, Ref, GUID, HRESULT};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    eConsole, eRender, ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation,
    IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Impl,
    IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK, AUDIOCLIENT_ACTIVATION_PARAMS,
    AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
    AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
    VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::System::Threading::{
    CreateEventW, OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
};

const WAVE_FORMAT_PCM: u16 = 1;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: GUID =
    GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
const AUDCLNT_BUFFERFLAGS_SILENT: u32 = 2;

/// WASAPI buffer, in 100 ns units.
const BUFFER_HNS: i64 = 2_000_000;
const POLL: Duration = Duration::from_millis(10);
const EVENT_WAIT_MS: u32 = 50;
const WATCH_EVERY: Duration = Duration::from_secs(1);
const ACTIVATE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Debug)]
pub(crate) enum What {
    AllAudio,
    Process {
        /// Top process of one instance; its children are included.
        pid: u32,
        exe: Arc<str>,
        /// Every instance's top pid when capture began. A change means
        /// an instance started or quit.
        roots: Arc<[u32]>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Sample {
    F32,
    I16,
}

pub(crate) struct Capture {
    stop: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Capture {
    /// Returns once the stream is running, or with the reason it couldn't.
    pub(crate) fn start(what: What, slot: Arc<LevelSlot>, change: SharedChange) -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let running = Arc::new(AtomicBool::new(true));
        let (ready_tx, ready_rx) = mpsc::channel();
        let (t_stop, t_running) = (stop.clone(), running.clone());

        let thread = thread::Builder::new()
            .name("soundflash-capture".into())
            .spawn(move || {
                let result = run(what, &slot, &t_stop, &ready_tx);
                t_running.store(false, Ordering::Relaxed);
                match result {
                    // still starting: start() reports it
                    Err(e) if ready_tx.send(Err(anyhow!("{e:#}"))).is_ok() => {}
                    Err(e) => {
                        log::warn!("capture ended: {e:#}");
                        fire_change(&change);
                    }
                    Ok(Ended::Stopped) => {}
                    Ok(Ended::NeedsRearm) => fire_change(&change),
                }
            })
            .context("spawn capture thread")?;

        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self { stop, running, thread: Some(thread) }),
            Ok(Err(e)) => Err(e),
            Err(_) => bail!("capture thread died during startup"),
        }
    }

    pub(crate) fn is_running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

enum Ended {
    Stopped,
    /// Target exited or the default output device changed.
    NeedsRearm,
}

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: we own this handle and close it once.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn run(
    what: What,
    slot: &LevelSlot,
    stop: &AtomicBool,
    ready: &Sender<Result<()>>,
) -> Result<Ended> {
    let _com = ComGuard::new()?;
    // SAFETY: COM is initialized on this thread, which owns every
    // interface below until it returns.
    unsafe {
        let (client, sample, channels, event) = match &what {
            What::AllAudio => open_endpoint()?,
            What::Process { pid, .. } => open_process(*pid)?,
        };
        let capture: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        let _ = ready.send(Ok(()));

        let process = match &what {
            What::Process { pid, .. } => {
                OpenProcess(PROCESS_SYNCHRONIZE, false, *pid).ok().map(OwnedHandle)
            }
            What::AllAudio => None,
        };
        let device_id = default_device_id().ok();
        let mut next_watch = Instant::now() + WATCH_EVERY;

        let ended = loop {
            if stop.load(Ordering::Relaxed) {
                break Ended::Stopped;
            }
            match &event {
                Some(ev) => {
                    WaitForSingleObject(ev.0, EVENT_WAIT_MS);
                }
                None => thread::sleep(POLL),
            }
            drain(&capture, slot, sample, channels)?;

            if Instant::now() >= next_watch {
                next_watch = Instant::now() + WATCH_EVERY;
                let exited = process
                    .as_ref()
                    .is_some_and(|p| WaitForSingleObject(p.0, 0) == WAIT_OBJECT_0);
                let changed = match &what {
                    What::AllAudio => default_device_id().ok() != device_id,
                    What::Process { exe, roots, .. } => root_pids(exe)[..] != roots[..],
                };
                if exited || changed {
                    break Ended::NeedsRearm;
                }
            }
        };
        let _ = client.Stop();
        Ok(ended)
    }
}

unsafe fn drain(
    capture: &IAudioCaptureClient,
    slot: &LevelSlot,
    sample: Sample,
    channels: usize,
) -> Result<()> {
    while capture.GetNextPacketSize()? > 0 {
        let mut data: *mut u8 = std::ptr::null_mut();
        let mut frames = 0u32;
        let mut flags = 0u32;
        capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
        let n = frames as usize * channels;
        let (rms, peak) = if flags & AUDCLNT_BUFFERFLAGS_SILENT != 0 || data.is_null() || n == 0 {
            (0.0, 0.0)
        } else {
            match sample {
                Sample::F32 => level(std::slice::from_raw_parts(data as *const f32, n).iter().copied()),
                // +-1 is the dither Windows adds when converting silence
                Sample::I16 => level(
                    std::slice::from_raw_parts(data as *const i16, n)
                        .iter()
                        .map(|&s| if s.unsigned_abs() <= 1 { 0.0 } else { s as f32 / 32768.0 }),
                ),
            }
        };
        slot.store(rms, peak);
        capture.ReleaseBuffer(frames)?;
    }
    Ok(())
}

fn level(samples: impl ExactSizeIterator<Item = f32>) -> (f32, f32) {
    let n = samples.len().max(1) as f32;
    let (sumsq, peak) = samples.fold((0.0f32, 0.0f32), |(sumsq, peak), s| {
        (sumsq + s * s, peak.max(s.abs()))
    });
    ((sumsq / n).sqrt(), peak)
}

type Opened = (IAudioClient, Sample, usize, Option<OwnedHandle>);

/// Loopback of everything played on the default output device.
unsafe fn open_endpoint() -> Result<Opened> {
    let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
    let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
    let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
    let format = client.GetMixFormat()?;
    let described = describe(format);
    let init = client.Initialize(
        AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_LOOPBACK,
        BUFFER_HNS,
        0,
        format,
        None,
    );
    CoTaskMemFree(Some(format as *const _));
    init?;
    let (sample, channels) = described?;
    Ok((client, sample, channels, None))
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct ActivateDone(Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for ActivateDone_Impl {
    fn ActivateCompleted(
        &self,
        _operation: Ref<'_, IActivateAudioInterfaceAsyncOperation>,
    ) -> windows::core::Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

/// A PROPVARIANT holding a VT_BLOB. windows-rs's PROPVARIANT is opaque and
/// has no blob constructor, so lay it out by hand.
#[repr(C)]
struct BlobVariant {
    vt: u16,
    reserved: [u16; 3],
    size: u32,
    data: *const u8,
}
const VT_BLOB: u16 = 65;

/// Loopback of one process and its children.
unsafe fn open_process(pid: u32) -> Result<Opened> {
    let params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    let variant = BlobVariant {
        vt: VT_BLOB,
        reserved: [0; 3],
        size: std::mem::size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
        data: &params as *const _ as *const u8,
    };

    let (tx, rx) = mpsc::channel();
    let handler: IActivateAudioInterfaceCompletionHandler = ActivateDone(tx).into();
    let operation = ActivateAudioInterfaceAsync(
        VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
        &IAudioClient::IID,
        Some(&variant as *const BlobVariant as *const PROPVARIANT),
        &handler,
    )?;
    rx.recv_timeout(ACTIVATE_TIMEOUT)
        .map_err(|_| anyhow!("process loopback activation timed out"))?;

    let mut hr = HRESULT(0);
    let mut unknown: Option<IUnknown> = None;
    operation.GetActivateResult(&mut hr, &mut unknown)?;
    hr.ok().context("process loopback activation")?;
    let client: IAudioClient = unknown.context("no audio client")?.cast()?;

    // The process loopback device has no mix format; ask for a fixed one
    // and let Windows convert.
    let format = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM,
        nChannels: 2,
        nSamplesPerSec: 44100,
        nAvgBytesPerSec: 44100 * 4,
        nBlockAlign: 4,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    client.Initialize(
        AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_LOOPBACK
            | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
            | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
        BUFFER_HNS,
        0,
        &format,
        None,
    )?;
    let event = OwnedHandle(CreateEventW(None, false, false, None)?);
    client.SetEventHandle(event.0)?;
    Ok((client, Sample::I16, 2, Some(event)))
}

unsafe fn describe(format: *const WAVEFORMATEX) -> Result<(Sample, usize)> {
    let f = std::ptr::read_unaligned(format);
    let (tag, bits, channels) = (f.wFormatTag, f.wBitsPerSample, f.nChannels as usize);
    let float = match tag {
        WAVE_FORMAT_IEEE_FLOAT => true,
        WAVE_FORMAT_PCM => false,
        WAVE_FORMAT_EXTENSIBLE => {
            let ext = std::ptr::read_unaligned(format as *const WAVEFORMATEXTENSIBLE);
            let sub = ext.SubFormat;
            sub == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
        }
        _ => bail!("unsupported audio format tag {tag:#x}"),
    };
    match (float, bits) {
        (true, 32) => Ok((Sample::F32, channels)),
        (false, 16) => Ok((Sample::I16, channels)),
        _ => bail!("unsupported audio format: float={float} bits={bits}"),
    }
}

unsafe fn default_device_id() -> Result<String> {
    let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
    let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
    let id = device.GetId()?;
    let text = id.to_string().unwrap_or_default();
    CoTaskMemFree(Some(id.0 as *const _));
    Ok(text)
}
