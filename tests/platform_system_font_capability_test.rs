// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

#![cfg(unix_desktop)]

use rust_widgets::platform::Platform;

fn assert_font_capability(platform: &dyn Platform) {
    let advertised = platform.capabilities().system_fonts;
    assert_eq!(advertised, !cfg!(feature = "mini"), "{}", platform.backend_name());
    if !advertised {
        assert!(platform.system_fonts().is_empty(), "{}", platform.backend_name());
    }
}

#[test]
fn linux_font_capability_matches_the_compiled_enumerator() {
    assert_font_capability(&rust_widgets::platform::linux::LinuxPlatform::new());
}

#[cfg(feature = "wayland-native")]
#[test]
fn wayland_font_capability_matches_the_compiled_enumerator() {
    assert_font_capability(&rust_widgets::platform::wayland::WaylandPlatform::new());
}

#[cfg(not(feature = "mini"))]
#[test]
fn linux_font_enumerator_reports_available_families() {
    let output = std::process::Command::new("fc-list").args(["--format", "%{family}\n"]).output();
    let fonts = rust_widgets::platform::linux::LinuxPlatform::new().system_fonts();
    match output {
        Ok(output) => {
            let families = String::from_utf8_lossy(&output.stdout);
            let has_family = families
                .lines()
                .any(|line| !line.split(',').next().unwrap_or("").trim().is_empty());
            if has_family {
                assert!(!fonts.is_empty(), "fontconfig reported families but the backend did not");
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            assert!(fonts.is_empty(), "a missing fontconfig client cannot enumerate fonts");
        }
        Err(error) => panic!("could not run fc-list: {error}"),
    }
    assert!(fonts.iter().all(|font| !font.family.is_empty()));
    eprintln!("backend enumerated {} font families", fonts.len());

    #[cfg(feature = "wayland-native")]
    assert_eq!(fonts, rust_widgets::platform::wayland::WaylandPlatform::new().system_fonts());
}
