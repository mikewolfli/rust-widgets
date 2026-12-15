// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

fn main() {
    println!("cargo:rustc-check-cfg=cfg(device_profile)");
    let profile = ["desktop", "tablet", "mobile"]
        .iter()
        .any(|name| std::env::var(format!("CARGO_FEATURE_{}", name.to_uppercase())).is_ok());
    if profile {
        println!("cargo:rustc-cfg=device_profile");
        // The plotting package supports only the three device profiles; every one of
        // them ships the unstripped/full widget set and never the alloc-frugal profile.
        // These mirror the parent build.rs aliases so migrated `#[cfg(widgets_unstripped)]`
        // / `#[cfg(full_widgets)]` items keep the meaning they had in the core crate.
        println!("cargo:rustc-cfg=widgets_unstripped");
        println!("cargo:rustc-cfg=full_widgets");
    }
    println!("cargo:rerun-if-changed=build.rs");
}
