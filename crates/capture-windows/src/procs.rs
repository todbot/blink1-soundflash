// SPDX-FileCopyrightText: 2026 Tod Kurt / todbot for ThingM Corporation
// SPDX-License-Identifier: GPL-3.0-or-later
//! Process and audio-session lookups.

use anyhow::Result;
use std::collections::HashMap;
use windows::core::Interface;
use windows::Win32::Foundation::{CloseHandle, RPC_E_CHANGED_MODE};
use windows::Win32::Media::Audio::{
    eConsole, eRender, AudioSessionStateActive, IAudioSessionControl2, IAudioSessionManager2,
    IMMDeviceEnumerator, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};

/// COM for the calling thread, balanced on drop.
pub(crate) struct ComGuard {
    uninit: bool,
}

impl ComGuard {
    pub(crate) fn new() -> Result<Self> {
        // SAFETY: plain COM init; S_FALSE (already initialized) is ok too.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        // The thread already has COM in apartment mode (Tauri's command
        // threads do). That works for us too, and isn't ours to undo.
        if hr == RPC_E_CHANGED_MODE {
            return Ok(ComGuard { uninit: false });
        }
        hr.ok()?;
        Ok(ComGuard { uninit: true })
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.uninit {
            // SAFETY: pairs with the successful CoInitializeEx in new().
            unsafe { CoUninitialize() };
        }
    }
}

pub(crate) struct Proc {
    pub pid: u32,
    pub parent: u32,
    pub exe: String,
}

pub(crate) fn processes() -> Vec<Proc> {
    let mut out = Vec::new();
    // SAFETY: the snapshot handle is closed below; entry is sized as the
    // API requires.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snap, &mut entry).is_ok();
        while more {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            out.push(Proc {
                pid: entry.th32ProcessID,
                parent: entry.th32ParentProcessID,
                exe: String::from_utf16_lossy(&entry.szExeFile[..len]),
            });
            more = Process32NextW(snap, &mut entry).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

/// The processes to capture for an exe name, sorted. Process loopback
/// takes one pid and includes its children, so these are the top process
/// of each running instance: browsers and Electron apps run many
/// processes of one exe, and only a child-less choice would miss most.
pub(crate) fn root_pids(exe_name: &str) -> Vec<u32> {
    let procs = processes();
    let is_app = |p: &&Proc| p.exe.eq_ignore_ascii_case(exe_name);
    let app: Vec<&Proc> = procs.iter().filter(is_app).collect();
    let mut roots: Vec<u32> = app
        .iter()
        .filter(|p| !app.iter().any(|q| q.pid == p.parent && q.pid != p.pid))
        .map(|p| p.pid)
        .collect();
    roots.sort_unstable();
    roots
}

/// True for this process and anything it started (the WebView2 helpers
/// of a Tauri app).
pub(crate) fn is_ours(pid: u32, procs: &[Proc]) -> bool {
    let me = std::process::id();
    let mut cur = pid;
    for _ in 0..64 {
        if cur == me {
            return true;
        }
        match procs.iter().find(|p| p.pid == cur) {
            Some(p) if p.parent != 0 && p.parent != cur => cur = p.parent,
            _ => return false,
        }
    }
    false
}

pub fn is_exe_running(exe_name: &str) -> bool {
    processes().iter().any(|p| p.exe.eq_ignore_ascii_case(exe_name))
}

/// One app's audio session on the default output device.
#[derive(Debug, Clone)]
pub struct AudioSession {
    pub pid: u32,
    pub exe_name: String,
    pub is_active: bool,
}

impl AudioSession {
    pub fn display_name(&self) -> String {
        let name = &self.exe_name;
        match name.len().checked_sub(4) {
            Some(cut) if name[cut..].eq_ignore_ascii_case(".exe") => name[..cut].to_string(),
            _ => name.clone(),
        }
    }
}

pub fn list_sessions() -> Result<Vec<AudioSession>> {
    let _com = ComGuard::new()?;
    let exe_of: HashMap<u32, String> = processes().into_iter().map(|p| (p.pid, p.exe)).collect();
    let mut out = Vec::new();
    // SAFETY: COM is initialized on this thread for the whole block.
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
        let sessions = manager.GetSessionEnumerator()?;
        for i in 0..sessions.GetCount()? {
            let control = sessions.GetSession(i)?;
            let control2: IAudioSessionControl2 = control.cast()?;
            // pid 0 is the system sounds session
            let Ok(pid) = control2.GetProcessId() else { continue };
            let Some(exe_name) = exe_of.get(&pid).filter(|_| pid != 0) else { continue };
            out.push(AudioSession {
                pid,
                exe_name: exe_name.clone(),
                is_active: control.GetState().is_ok_and(|s| s == AudioSessionStateActive),
            });
        }
    }
    Ok(out)
}

/// GetVersionEx lies to apps without a manifest; RtlGetVersion doesn't.
pub(crate) fn windows_build() -> u32 {
    #[repr(C)]
    struct OsVersionInfo {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        csd: [u16; 128],
    }
    #[link(name = "ntdll")]
    extern "system" {
        fn RtlGetVersion(info: *mut OsVersionInfo) -> i32;
    }
    let mut info = OsVersionInfo {
        size: std::mem::size_of::<OsVersionInfo>() as u32,
        major: 0,
        minor: 0,
        build: 0,
        platform: 0,
        csd: [0; 128],
    };
    // SAFETY: info is a correctly sized OSVERSIONINFOW.
    unsafe { RtlGetVersion(&mut info) };
    info.build
}
