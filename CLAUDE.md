# blink1-soundflash

Tray app that flashes every attached blink(1) while a chosen app (or all
system audio) is making sound. Built for Deaf users of Video Relay Service
apps, so they can see an incoming call "ring".

The full spec is `../blink1-soundflash-PLAN-rust-tauri.md`. It defines 8
milestones. Stop after each one and report what works, what doesn't, and
anything surprising.

## Hard rules

- All user feedback is visual. Never rely on sound to show anything.
- Audio callbacks are real-time: no allocation, locks, logging, or
  panics. They only write to a `LevelSlot`.
- `soundflash-core` has no OS deps. Detector and flash logic take time
  as an argument (no internal clock) so tests are deterministic.
- `blink1-hid` does not depend on `soundflash-core`. It may be published
  on its own later.
- Only the HID thread in `Blink1Manager` talks to devices.
- No virtual audio drivers. Never change the user's sound setup.

## Layout

- `crates/soundflash-core` — LevelSlot, SoundDetector, FlashController,
  Settings, AudioLevelSource trait, Engine
- `crates/blink1-hid` — blink(1) packets and `Blink1Manager` (hidapi)
- `crates/capture-macos` — Core Audio process tap via ObjC shim
- `crates/soundflash-cli` — dev harness: `blink`, `list`, `meter`, `run`
- `app/` — Tauri v2 tray app, vanilla TS + Vite. Rust in
  `app/src-tauri/src`: `main.rs` (state, status loop), `tray.rs`,
  `commands.rs`, `platform.rs` (every macOS / Windows difference)
- `scripts/dev-run.sh` — run the CLI as its own app (see TCC below)
- `scripts/gen-icons.py` — placeholder tray + app icons
- `crates/capture-windows` — WASAPI loopback: endpoint (all audio) and
  process loopback (per app). One thread per capture owns all COM.

The app is a workspace member but not a default member, because it
needs `app/dist` to compile. Plain `cargo test` covers the crates;
`--workspace` adds the app.

## Commands

```
cargo test
cargo clippy --workspace --all-targets      # needs app/dist
cargo run -p soundflash-cli -- blink --rgb ffffff --count 5 \
    --pattern strobe
cargo run -p soundflash-cli -- list [--apps]
scripts/dev-run.sh meter --all --secs 10
scripts/dev-run.sh run --bundle <bundle id>

cd app && npm install                        # once
cd app && cargo tauri build --bundles app    # signed .app, release
cd app && npm run tauri -- build             # app + dmg, what CI runs
open target/release/bundle/macos/blink1-soundflash.app
```

`cargo tauri dev` starts the app from the terminal, so it hears only
silence (TCC, below). Test audio with a built bundle started by `open`.
`open --env RUST_LOG=debug --stdout <file> --stderr <file> <app>` gets
the log. Opening the app a second time shows the popover.

Windows type-check of the crates from the Mac needs the rustup toolchain
ahead of Homebrew's on PATH (Homebrew rust has no Windows std):

```
PATH="$(dirname "$(rustup which rustc)"):$PATH" \
    cargo check --target x86_64-pc-windows-msvc
```

## macOS audio-capture permission (TCC)

- Run from a terminal, the terminal app is the responsible process:
  no prompt, no error, the tap just reads silence (-100 dB).
- `scripts/dev-run.sh <cli args>` wraps the CLI in a bundle and starts it
  with `open`, so it gets its own prompt and real audio. Always use it
  for `meter` / `run`. It does not pass on the CLI's exit code.
- Ad-hoc signing changes per build, so macOS may re-prompt after a
  rebuild. `SOUNDFLASH_SIGN_ID=<identity>` gives a stable signature.

## Capture facts (measured, macOS 27.2)

- The aggregate device holds only the tap (no output sub-device, unlike
  AudioCap) so a headset/USB mic can't leak into the level. Adding the
  output sub-device was tried: it changes nothing below.
- A tap delivers no buffers at all while nothing it covers is playing
  (per-app and global alike). The engine treats "no new buffer" as
  silence.
- Cold start: the very first sound after a tap starts is missed if it
  is short (system beep, 0.5 s). Later sounds are caught, even after
  20 s of silence, though their first few ms can be clipped.
- Buffers arrive about 100/s, the engine ticks at 50 Hz, so `LevelSlot`
  keeps the loudest buffer between reads (`take`). A latest-value slot
  missed short beeps.
- Asking for a larger IO buffer (2048 frames) cut the rate to ~23/s
  but did not lower CPU. Removed.
- `afplay -v 0.05` (-26 dB) reads about -46 dBFS RMS. Whether the
  tap is pre or post system volume / mute is not yet checked.

## Windows

- Dev box: Parallels VM "Windows 11 Arm64" (native Rust, Node, tauri-cli,
  WebView2). No shared folder: source is copied in by serving a tarball
  on the Parallels host address (10.211.55.2) and `curl` in the VM, into
  `C:\Users\tod\soundflash-dev`. `prlctl exec ... --current-user` runs
  commands; it blocks until every child exits, so start the app with
  PowerShell `Start-Process`. `prlctl capture` grabs the VM screen.
- Plain `cargo build` of the app is a *dev* build that loads the UI from
  the Vite dev server (blank w/o it). Use `cargo tauri build --debug
  --no-bundle` to test.
- Per-app = process loopback of the *top* process of each running
  instance of the exe (children included), one capture each, all writing
  the same LevelSlot. Re-arms when the set of instances changes.
- A tap delivers no packets while nothing plays, as on macOS. Silence
  from 16-bit process loopback is +-1 LSB dither; treated as 0.
- No permission needed, so no "can't hear" warning there.
- COM: Tauri command threads are already apartment-threaded, so
  `ComGuard` accepts RPC_E_CHANGED_MODE.
- The app's own loopback shows as a playing audio session; the picker
  filters out our own process tree.
- Tray icons are color PNGs (`tray-win-*.png`): no template images, and
  the taskbar may be dark or light.
- Popover: `Position::TrayCenter` means *above* the icon (falls back to
  below when no room), so it serves both OSes. `TrayBottomCenter` hung
  the window below the taskbar, off screen (Tod saw this).
- The app picker lists apps with an audio session, so an app that has
  not made sound yet is missing: use "Choose app...".

## Update check

The panel footer shows the version. The frontend fetches GitHub's
`releases/latest` at start and daily, and shows a Download button
(opens the Releases page) when the tag is newer. No self-update: the
Tauri updater plugin would need its own signing key and update
artifacts in CI. Pre-releases are not seen by `releases/latest`.

## Deviations from the spec doc

- Settings are a plain `settings.json` in the app config dir, written by
  `main.rs`. No tauri-plugin-store.
- The app picker lists running regular apps (NSWorkspace), not Core Audio
  processes, which are mostly helpers and daemons.
- Re-arm on process-list change only when the tapped app's own pid set
  changed. The list changes whenever any app starts or stops audio.
- Wake from sleep is detected by a late engine tick, not NSWorkspace, so
  it works w/o a main run loop.
- Default `min_on_ms` is 0, not 80: the meter crossing the marker must
  flash, and the system beep is over before 80 ms of loud. Tod found
  `tput bel` moved the bar but did not flash.
- "Keep this panel open" (not persisted) stops hide-on-blur, so the
  meter can be watched while using another app. Tod asked for it.
- Tray and app icons are built from the Blink1Control2 blink(1) drawing
  (`app/art/blink1.png`) by `scripts/gen-icons.py`.
- `flash_count` (Tod asked; "at least N" chosen over "exactly N" and
  "N, pause, repeat"): strobe / pulse only. A sound that has gone quiet
  by the Nth flash gets exactly N, ignoring the hold. One still
  sounding at the Nth flash runs to the detector's Stopped, hold tail
  included. 0 = until Stopped. The engine starts flashing whenever the
  detector is Sounding and the flash is idle, not only on Started.
- Default `hold_ms` is 4500, not 1500: it must outlast the 4 s gap of a
  2 s on / 4 s off ring. Tod's call.
- hidapi uses its pure-Rust `windows-native` backend on Windows.

## Known limits

- A bundle target taps the audio processes that belong to the app: its
  own bundle ID, `<id>.*` helpers, and processes whose *responsible*
  pid is the app (Safari's `com.apple.WebKit.GPU`, child processes).
  That last link uses `responsibility_get_pid_responsible_for_pid`,
  an undocumented libsystem call. The rule lives only in
  `process_belongs_to()` in sf_tap.m.
- System alert sounds (NSBeep, the terminal bell) are played by
  `systemsoundserverd` for every app and can't be tied to one. Only
  "All system audio" hears them.
- Anything started from a terminal belongs to the terminal app.
- Idle CPU is about 2% (release), over the 1% goal. It is wake-ups
  (50 Hz engine tick), not work.
- `npm install`: Tod's npm rejects packages published in the last two
  weeks or so, so keep version ranges loose.

## Status

- M1 to M3 done on macOS. `run --all` and `run --bundle` flash a real
  blink(1) on the Mac, incl. app not running at start, quit, relaunch.
- M4 mostly done: the app builds signed (ThingM Developer ID, hardened
  runtime), arms capture, flashes on sound. Claude could not see the
  popover, so the UI itself is unreviewed until Tod looks at it.
- M5 partly done:
  - `cargo tauri build` makes a signed `.dmg` (arm64 only). Not
    notarized: Claude is not allowed to read the Apple password from
    Tod's notes. Tauri notarizes by itself when APPLE_ID,
    APPLE_PASSWORD and APPLE_TEAM_ID are set.
  - Missing-permission warning: tested (run the bundle's binary
    straight from a terminal to get a silent tap).
  - Blink1Control2 warning (`com.thingm.blink1control2`): written, not
    tested, the app is not installed on this Mac.
  - End-user guide in README, text only. It still needs screenshots.
- Confirmed by Tod: two blink(1)s, the Blink1Control2 warning,
  per-app listening for Safari and Firefox.
- Not yet tested: output device switch, sleep / wake, mute / volume,
  multi-channel devices, choose-app dialog, launch at login, a real
  VRS app.
- CI: `.github/workflows/build-macos.yml` (Apple silicon only, Tod's
  call). Runs on a published release or by hand; tests, signs, builds
  the `.dmg`, uploads it as an artifact. Notarizing and attaching to a
  release are automatic for a release, opt-in by hand. Written but
  never run: it needs a push first. Modelled on USB_Probester's.
- Later (Tod: not now): add a CI step that notarizes and staples the
  `.dmg` itself. Today only the app inside is notarized (Tauri's
  default); Gatekeeper rates the bare `.dmg` "Unnotarized Developer ID".
- README images in `docs/img/` are not real screenshots: Claude has no
  Screen Recording permission. The panel images are the built frontend
  (`app/dist`) with a mocked `window.__TAURI_INTERNALS__` and sample
  data, rendered by headless Firefox, so controls look like Firefox's,
  not the app's WebKit. The tray images are the real icon PNGs on a
  light tile. Missing: the macOS permission prompt and the menu bar.
  Replace with real screenshots when Tod takes some.
- Windows: capture (all audio + per app) works in the VM via the CLI;
  45 tests pass there; the tray app builds, runs and reacts to sound;
  `cargo tauri build` makes an NSIS installer (arm64 in the VM).
  Tod confirmed (2026-12-15) the app detects audio from Firefox
  playing YouTube in the VM.
  Not yet done or seen: "Choose app...", autostart, Windows 10
  (all-audio only).
  CI build works signed (run 49600949928, signature Valid); Tod
  installed that x64 installer in the arm64 VM and it flashed a real
  blink(1).
