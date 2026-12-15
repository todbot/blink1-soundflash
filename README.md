# blink1-soundflash

Flash your blink(1) when an app on your computer makes sound.

Made for Deaf users of Video Relay Service apps (Sorenson ntouch, Convo,
ZP, ...): when the app "rings" for an incoming call, every attached
blink(1) flashes.

Status: early development, macOS only so far (14.4 or later). The tray
app runs and flashes on sound. Windows comes later.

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
