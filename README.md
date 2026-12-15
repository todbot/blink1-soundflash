# blink1-soundflash

Flash your blink(1) when an app on your computer makes sound.

Made for Deaf users of Video Relay Service apps (Sorenson ntouch, Convo,
ZP, ...): when the app "rings" for an incoming call, every attached
blink(1) flashes.

Status: early development, macOS only so far. Windows comes later.

Everything the app tells you, it tells you on screen. It never uses
sound to signal anything.

## What you need

- A Mac with macOS 14.4 or later
- A blink(1), plugged into a USB port
- Your VRS app, installed and signed in

## Install

1. Open the `blink1-soundflash` disk image (`.dmg`).
2. Drag `blink1-soundflash` onto the `Applications` folder.
3. Open `blink1-soundflash` from `Applications`.

A small blink(1) icon appears in the menu bar at the top right of the
screen. There is no Dock icon and no window. That icon is the app.

## First time: allow it to listen

The first time it runs, macOS shows a box asking whether
`blink1-soundflash` may record system audio. Click **Allow**.

The app only measures how loud the sound is. It does not record, save
or send anything.

If you clicked "Don't Allow" by mistake:

1. Click the menu bar icon. A warning has a button,
   **Open Privacy Settings**. Click it.
2. Scroll down to **System Audio Recording Only**.
3. Turn on `blink1-soundflash`.
4. Quit `blink1-soundflash` and open it again.

## Set it up

1. Click the blink(1) icon in the menu bar. A small panel opens.
2. Turn on **Keep this panel open**, so it stays put while you use
   your VRS app. You can drag the panel by its title.
3. Under **Listen to**, pick your VRS app. If it is not in the list,
   open the VRS app first, or click **Choose app...** and pick it from
   `Applications`.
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
9. Turn on **Launch at login** if you want it to start with your Mac.

Turn **Keep this panel open** off again and click anywhere else to
close the panel. The app keeps running.

If picking your VRS app does not work (the bar never moves when it
rings), pick **All system audio** instead. Then any sound your Mac
makes will flash the blink(1).

System alert sounds (the short beep many apps share) do not belong to
any one app. Only **All system audio** catches those.

## What the menu bar icon means

| Icon | Meaning |
|---|---|
| blink(1) drawing | Listening |
| Blinking solid blink(1) shape | Sound detected, blink(1) is flashing |
| Faded blink(1) | Turned off |
| blink(1) with a ! triangle | Needs attention: open the panel |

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

## Build the app (macOS)

Needs Rust stable, Node, and the Tauri CLI (`cargo install tauri-cli`).

```
cd app
npm install
cargo tauri build --bundles app
open ../target/release/bundle/macos/blink1-soundflash.app
```

The build signs with the ThingM Developer ID named in
`app/src-tauri/tauri.conf.json`.

The app lives in the menu bar. The first time it listens, macOS asks for
permission to record system audio. Click the menu bar icon to pick the
app to listen to and to set the level that counts as a ring.

## Tests

```
cargo test
```

## Command-line test tool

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
scripts/dev-run.sh meter --bundle com.apple.Music
scripts/dev-run.sh run --all
```

Use `scripts/dev-run.sh` for anything that listens to audio. macOS only
asks for the "record system audio" permission when the tool runs as its
own app; started straight from a terminal it hears silence.

## Layout

- `crates/soundflash-core` — sound detector, flash patterns, settings
- `crates/blink1-hid` — blink(1) USB HID driver
- `crates/capture-macos` — macOS audio capture (Core Audio process taps)
- `crates/soundflash-cli` — command-line test tool
- `app/` — the menu bar app (Tauri)

## License

GPL-3.0-or-later. See `LICENSE`.
