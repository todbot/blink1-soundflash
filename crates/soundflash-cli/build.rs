// SPDX-FileCopyrightText: 2026 Tod Kurt / todbot for ThingM Corporation
// SPDX-License-Identifier: GPL-3.0-or-later

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    // A bare binary has no Info.plist for TCC to read the audio-capture
    // usage string from, so embed one in the executable.
    let plist = format!("{}/Info.plist", env!("CARGO_MANIFEST_DIR"));
    println!("cargo:rerun-if-changed={plist}");
    println!("cargo:rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{plist}");
}
