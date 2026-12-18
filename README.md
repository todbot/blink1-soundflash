# <img src="./app/src-tauri/icons/128x128.png" width=50 align="top"> blink1-soundflash

Flash your blink(1) when an app on your computer makes sound.

Made primarily for Deaf users of Video Relay Service apps (Sorenson ntouch, Convo,
ZP, ...): 
when the app "rings" for an incoming call, every attached blink(1) flashes.

Status: beta, for macOS and Windows. Get the latest version from the
[Releases page](https://github.com/todbot/blink1-soundflash/releases/latest).


<p>
  <img src="docs/img/panel-listening.png" width="255"
       alt="The panel while listening: the app list, the sound level
            bar with its blue marker, and the flash settings">
  <img src="docs/img/panel-sound.png" width="255"
       alt="The panel while the app rings: SOUND DETECTED, and the green
            bar is past the blue marker">
</p>

Left: listening. Right: the VRS app is ringing. The pictures are from
a Mac. The panel looks the same on Windows.

## Table of Contents

* [What you need](#what-you-need)
* [Install](#install)
  * [Mac](#mac)
  * [Windows](#windows)
* [First time on a Mac: allow it to listen](#first-time-on-a-mac-allow-it-to-listen)
* [Set it up](#set-it-up)
* [What the icon means](#what-the-icon-means)
* [If something is wrong](#if-something-is-wrong)
* [New versions](#new-versions)
* [Uninstall](#uninstall)
  * [Mac](#mac-1)
  * [Windows](#windows-1)
* [Development](#development)
  * [Build on a Mac](#build-on-a-mac)
  * [Build on Windows](#build-on-windows)
  * [Releases](#releases)
  * [Tests](#tests)
  * [Command\-line test tool](#command-line-test-tool)
  * [Layout](#layout)
* [License](#license)
* [Credits and references](#credits-and-references)

## What you need

- A Mac with Apple silicon and macOS 14.4 or later, or a PC with
  Windows 11. Windows 10 works too, but it can only listen to all
  sound, not to one app.
- A [blink(1)](https://blink1.thingm.com), plugged into a USB port
- Your VRS app, installed and signed in, or any app that makes sound

## Install

### Mac

1. Download the `.dmg` file from the
   [Releases page](https://github.com/todbot/blink1-soundflash/releases/latest)
   and open it.
2. Drag `blink1-soundflash` onto the `Applications` folder.
3. Open `blink1-soundflash` from `Applications`.

A small blink(1) icon appears in the menu bar at the top right of the
screen. There is no Dock icon and no window. That icon is the app.

### Windows

1. Download the `-setup.exe` file from the
   [Releases page](https://github.com/todbot/blink1-soundflash/releases/latest)
   and open it. It is signed by ThingM Corporation.
2. Click through the installer.
3. Open `blink1-soundflash` from the Start menu.

A small blink(1) icon appears in the notification area, at the bottom
right of the screen next to the clock. If you do not see it, click the
small `^` arrow there. You can drag the icon out of that box onto the
taskbar so it always shows. There is no window. That icon is the app.

Windows does not ask for any permission. Skip the next section.

## First time on a Mac: allow it to listen

The first time it runs, macOS shows a box asking whether
`blink1-soundflash` may record system audio. Click **Allow**.

The app only measures how loud the sound is. It does not record, save
or send anything.

If you clicked "Don't Allow" by mistake, the panel shows this warning:

<img src="docs/img/panel-permission.png" width="326"
     alt="Yellow warning in the panel: sound is playing but
          blink1-soundflash can't hear it, with an Open Privacy
          Settings button">

To fix it:

1. Click the menu bar icon. A warning has a button,
   **Open Privacy Settings**. Click it.
2. Scroll down to **System Audio Recording Only**.
3. Turn on `blink1-soundflash`.
4. Quit `blink1-soundflash` and open it again.

## Set it up

On Windows, read "menu bar" as "notification area".

1. Click the blink(1) icon in the menu bar. A small panel opens.
2. Turn on **Keep this panel open**, so it stays put while you use
   your VRS app. You can drag the panel by its title.
3. Under **Listen to**, pick your VRS app. If it is not in the list,
   open the VRS app first, or click **Choose app...** and pick it from
   `Applications` (on Windows: pick its `.exe` file). On Windows the
   list only shows programs that have already made a sound.
4. Under **Flash**, click **Test**. Your blink(1) should flash for two seconds.
5. Make a test call to yourself, so the VRS app rings.
6. Watch the green bar under **Sound level**. It jumps to the right
   while the app rings.
7. Drag the blue marker so it sits a little to the left of where the
   bar reaches during a ring. Sound to the right of the marker makes
   the blink(1) flash.
8. Under **Flash**, pick the pattern and color. **Repeats** sets how
   many flashes a short sound gives. A long sound, like a ringing
   call, keeps flashing until it stops, whatever number you pick.
9. Turn on **Launch at login** if you want it to start with your
   computer.

Turn **Keep this panel open** off again and click anywhere else to
close the panel. The app keeps running.

If picking your VRS app does not work (the bar never moves when it
rings), pick **All system audio** instead. Then any sound your
computer makes will flash the blink(1).

System alert sounds (the short beep many apps share) do not belong to
any one app. Only **All system audio** catches those.

## What the icon means

The pictures show the Mac icons. The Windows icons have the same
shapes, in color.

| Icon | Meaning |
|---|---|
| ![blink(1) drawing](docs/img/tray-listening.png) | Listening |
| ![solid blink(1) shape](docs/img/tray-sound.png) | Sound detected. Blinks while the blink(1) flashes |
| ![faded blink(1)](docs/img/tray-idle.png) | Turned off |
| ![blink(1) with a warning triangle](docs/img/tray-warning.png) | Needs attention: open the panel |

The triangle usually means no blink(1) is plugged in, or the app is
not allowed to listen.

## If something is wrong

- **"No blink(1) found"**: unplug the blink(1) and plug it in again.
- **The flashing looks wrong or changes color**: quit Blink1Control2.
  It also controls the blink(1), and the two apps fight.
- **It flashes for sounds that are not a ring**: drag the blue marker
  to the right, or pick your VRS app instead of "All system audio".
- **It missed one short beep right after starting**: the very first
  sound after the app starts can be missed if it is shorter than about
  half a second. A ring is long enough.
- **It keeps flashing for a few seconds after the ring stops**: that is
  on purpose. It bridges the quiet gaps between rings.
- **It flashes more slowly after a minute**: also on purpose, so a
  stuck sound does not strobe forever.

## New versions

The bottom of the panel shows the version you have. Once a day the app
asks GitHub whether a newer one is out. If so, the panel says
"Version ... is available" with a **Download** button. The button
opens the Releases page in your browser. Install the new version over
the old one. Your settings are kept.

That check is the only time the app uses the network.

## Uninstall

On both, your settings are a small file that stays behind. Step 4
removes it. Skip that step if you plan to install again.

### Mac

1. Click the menu bar icon. If **Launch at login** is on, turn it off.
2. Click **Quit**.
3. Drag `blink1-soundflash` from `Applications` to the Trash.
4. To remove your settings: in Finder choose **Go > Go to Folder...**,
   type `~/Library/Application Support` and delete the folder
   `com.thingm.blink1-soundflash`.

macOS keeps `blink1-soundflash` in its list under **Privacy &
Security > Screen & System Audio Recording**. It does no harm there.
You can select it and click the minus button to remove it.

### Windows

1. Click the icon in the notification area. If **Launch at login** is
   on, turn it off.
2. Click **Quit**.
3. Open **Settings > Apps > Installed apps**, find
   `blink1-soundflash`, click the `...` button and choose
   **Uninstall**. On Windows 10 it is **Settings > Apps > Apps &
   features**.
4. To remove your settings: the uninstaller has a box, **Delete the
   application data**. Check it.

## Development

For people building the app from source. To just use it, see
[Install](#install).

### Build on a Mac

Needs Rust stable, Node, and the Tauri CLI (`cargo install tauri-cli`).

```
cd app
npm install
cargo tauri build --bundles app
open ../target/release/bundle/macos/blink1-soundflash.app
```

The build signs with the ThingM Developer ID named in
`app/src-tauri/tauri.conf.json`.

### Build on Windows

Needs Rust stable (MSVC), Node, and WebView2 (part of Windows 11).

```
cd app
npm install
npm run tauri -- build
```

The installer lands in `target\release\bundle\nsis\`. A local build
is not signed. The GitHub Actions build signs it.

### Releases

Publishing a GitHub release runs `.github/workflows/build-macos.yml`
and `build-windows.yml`. They build, sign and attach the `.dmg` and the
`-setup.exe` to that release. The version comes from
`app/src-tauri/tauri.conf.json`; keep it the same in `Cargo.toml` and
`app/package.json`, and tag the release `v` plus that version.

### Tests

```
cargo test
```

### Command-line test tool

Plug in a blink(1), then:

```
cargo run -p soundflash-cli -- blink --rgb ffffff --count 5 \
    --pattern strobe
```

Patterns: `strobe`, `pulse`, `solid`.

On macOS, see which apps the audio system knows and watch a level meter:

```
cargo run -p soundflash-cli -- list
scripts/dev-run.sh meter --all
scripts/dev-run.sh meter --app com.apple.Music
scripts/dev-run.sh run --all
```

Use `scripts/dev-run.sh` for anything that listens to audio. macOS only
asks for the "record system audio" permission when the tool runs as its
own app; started straight from a terminal it hears silence.

On Windows the same commands run directly, and the app is named by its
exe:

```
cargo run -p soundflash-cli -- list
cargo run -p soundflash-cli -- meter --app ntouch.exe
cargo run -p soundflash-cli -- run --all
```

### Layout

- `crates/soundflash-core` — sound detector, flash patterns, settings
- `crates/blink1-hid` — blink(1) USB HID driver
- `crates/capture-macos` — macOS audio capture (Core Audio process taps)
- `crates/capture-windows` — Windows audio capture (WASAPI loopback)
- `crates/soundflash-cli` — command-line test tool
- `app/` — the menu bar app (Tauri)

## License

GPL-3.0-or-later. See `LICENSE`.

## Credits and references

- [AudioCap](https://github.com/insidegui/AudioCap) by Guilherme
  Rambo — the model for the macOS capture: process tap, private
  aggregate device, IOProc, and the permission flow
- Apple's Core Audio tap documentation — `CATapDescription`,
  `AudioHardwareCreateProcessTap`
- Microsoft's
  [ApplicationLoopback](https://github.com/microsoft/Windows-classic-samples/tree/main/Samples/ApplicationLoopback)
  sample — the model for per-app capture on Windows
- [blink(1) HID commands](https://github.com/todbot/blink1/blob/main/docs/blink1-hid-commands.md)
  — the USB protocol
- [Blink1Control2](https://github.com/todbot/Blink1Control2) — the
  blink(1) drawing in the icons, and the signing setup in the CI
  builds
- [USB_Probester](https://github.com/todbot/USB_Probester) — the shape
  of the Tauri CI workflows
- [Tauri](https://tauri.app) and its tray-icon, positioner, autostart,
  dialog, single-instance and opener plugins — the app shell
- [hidapi](https://github.com/libusb/hidapi) via the
  [hidapi](https://crates.io/crates/hidapi) crate — USB HID access
- [windows-rs](https://github.com/microsoft/windows-rs) — Windows API
  bindings
- Written with the assistance of [Claude Code](https://claude.com/claude-code)
