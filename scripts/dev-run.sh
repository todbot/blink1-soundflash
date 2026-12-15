#!/bin/sh
# SPDX-FileCopyrightText: 2026 Tod Kurt / todbot for ThingM Corporation
# SPDX-License-Identifier: GPL-3.0-or-later
# Run soundflash-cli as its own app:  scripts/dev-run.sh meter --all
#
# Started from a terminal, macOS holds the terminal app responsible for
# audio capture, never prompts, and the tap reads silence. Launched via
# `open` as a bundle, the CLI gets its own permission prompt.
#
# Signed with the ThingM Developer ID so the permission grant survives
# rebuilds. Without that identity it falls back to ad-hoc signing, and
# macOS may ask again after each rebuild. SOUNDFLASH_SIGN_ID overrides.
set -e
cd "$(dirname "$0")/.."
cargo build -q -p soundflash-cli

APP=target/debug/soundflash-dev.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS"
cp target/debug/soundflash-cli "$APP/Contents/MacOS/"
cp crates/soundflash-cli/Info.plist "$APP/Contents/Info.plist"
plutil -insert CFBundleExecutable -string soundflash-cli "$APP/Contents/Info.plist"
plutil -insert CFBundlePackageType -string APPL "$APP/Contents/Info.plist"
plutil -insert LSUIElement -bool true "$APP/Contents/Info.plist"
SIGN_ID="${SOUNDFLASH_SIGN_ID:-Developer ID Application: ThingM Corporation (25Z4SKT2U5)}"
codesign --force --sign "$SIGN_ID" "$APP" 2>/dev/null ||
    codesign --force --sign - "$APP" 2>/dev/null

OUT=$(mktemp -t soundflash)
tail -f "$OUT" &
TAIL=$!
cleanup() {
    pkill -f "$APP/Contents/MacOS/soundflash-cli" || true
    kill $TAIL 2>/dev/null || true
    rm -f "$OUT"
}
trap cleanup EXIT
trap 'exit 130' INT TERM
open -W -n --env "RUST_LOG=${RUST_LOG:-info}" --stdout "$OUT" --stderr "$OUT" "$APP" --args "$@"
sleep 0.2
