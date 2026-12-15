// SPDX-FileCopyrightText: 2026 Tod Kurt / todbot for ThingM Corporation
// SPDX-License-Identifier: GPL-3.0-or-later

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    println!("cargo:rerun-if-changed=shim");

    // process taps need 14.2, the app targets 14.4
    std::env::set_var("MACOSX_DEPLOYMENT_TARGET", "14.4");
    cc::Build::new()
        .file("shim/sf_tap.m")
        .flag("-fobjc-arc")
        .flag("-Wno-unused-parameter")
        .compile("sf_tap");

    for fw in ["CoreAudio", "Foundation", "Accelerate", "AppKit"] {
        println!("cargo:rustc-link-lib=framework={fw}");
    }
}
