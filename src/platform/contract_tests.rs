// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Cross-backend contract-consistency tests for the host surface.
//!
//! # What changed and why
//!
//! These tests used to pin the *native-control* contract: that `create_button`
//! returns a usable id, that a slider's value round-trips through
//! `set_widget_value`, that destroying a control frees a real handle. That contract
//! no longer exists — every control is painted by the library, and the `Platform`
//! trait's control methods are now optional with defaults that report
//! **"this host creates no such control"** (BLUE15 Phase B-1).
//!
//! Keeping the old assertions would have meant either (a) leaving 15 permanently
//! red tests, or (b) restoring a shadow implementation to satisfy them. The second
//! is the duplication this refactor removed, so the tests are rewritten around the
//! contract that *is* true now:
//!
//!   1. A host that does not create controls **says so** — `0` for an id, `false`
//!      for a boolean, `None` for an optional — instead of fabricating a value.
//!   2. Nothing panics when a control operation is requested on such a host.
//!   3. The capabilities a host *must* provide (a window, DPI, clipboard, IME) keep
//!      working, so the degradation is confined to controls.
//!   4. Destroying an unknown id is a safe `false`, and no id is ever reused.
//!
//! Point 1 is the important one: the failure this guards against is a backend that
//! *pretends* to support a control and then silently does nothing, which would make
//! an application's calls unobservable failures.
//!
//! # Why each test gets its own host
//!
//! [`host`] builds a **private** instance of the backend this build resolves to instead of using
//! the process-global one. The global backend is a `OnceLock` shared by every test in the binary,
//! and a host whose model is one window (`harmony`, `android`, `wasm`) answers `0` to a second live
//! `create_window` rather than aliasing the first (BLUE28 B28.43). Sharing it therefore made these
//! tests report "this host cannot open a window" whenever a sibling test — including one in
//! `control_backend::custom`, which mounts a window widget through the host — already had one open.
//! A private instance is the same backend type with an empty window table, so the assertions below
//! keep their strength while no longer depending on what else ran first.
//!
//! [`Platform::supports_multiple_windows`] is still consulted by the one test that genuinely needs
//! more than one live window.

use crate::platform::types::WindowStateFlag;
use crate::platform::Platform;

/// A private instance of the backend this host resolves to, initialised.
///
/// The point is the backend *type* the resolution selects, not the process singleton, so a fresh
/// instance tests exactly the same code. See the module docs for the failure that made this
/// necessary.
fn host() -> Box<dyn Platform> {
    let platform = crate::platform::runtime::fresh_native_platform();
    platform.init();
    platform
}

/// The kinds whose control methods a host may legitimately not implement.
///
/// Each entry is (label, call). Every one must return the "not supported" value
/// rather than panicking, and must not be mistaken for success.
fn requested_controls(platform: &dyn Platform) -> Vec<(&'static str, u64)> {
    vec![
        ("button", Platform::create_button(platform, 1, "b", 0, 0, 40, 20)),
        ("checkbox", Platform::create_checkbox(platform, 1, "c", 0, 0, 40, 20)),
        ("line_edit", Platform::create_line_edit(platform, 1, "t", 0, 0, 40, 20)),
        ("label", Platform::create_label(platform, 1, "l", 0, 0, 40, 20)),
        ("slider", Platform::create_slider(platform, 1, 0, 0, 40, 20)),
        ("progress_bar", Platform::create_progress_bar(platform, 1, 0, 0, 40, 20)),
        ("combo_box", Platform::create_combo_box(platform, 1, 0, 0, 40, 20)),
        ("list_box", Platform::create_list_box(platform, 1, 0, 0, 40, 20)),
        ("panel", Platform::create_panel(platform, 1, 0, 0, 40, 20)),
        ("scroll_area", Platform::create_scroll_area(platform, 1, 0, 0, 40, 20)),
        ("tab_widget", Platform::create_tab_widget(platform, 1, 0, 0, 40, 20)),
        ("calendar", Platform::create_calendar(platform, 1, 0, 0, 40, 20)),
    ]
}

/// A host that does not create controls must report that, not fabricate values.
///
/// The default implementations return `0` / `false` / `None`. A backend that
/// overrides one of these and returns a *fake* success is the regression this
/// catches: the app would believe a control exists, and nothing would ever appear.
#[test]
fn unsupported_controls_report_absence_rather_than_faking_success() {
    let host = host();
    let platform = host.as_ref();

    for (label, id) in requested_controls(platform) {
        // Whatever a backend returns, it must be internally consistent: an id of 0
        // means "no control", and then the control's state must be absent too.
        if id == 0 {
            assert!(
                Platform::get_widget_text(platform, id).is_empty(),
                "{}: {label} creation reported no control, so its text must be empty",
                platform.backend_name()
            );
            // The predicates answer `false` for "not enabled / not visible". A
            // backend that returned `true` here would claim a control it did not
            // create, which is the fake-success failure this guards.
            assert!(
                !Platform::is_widget_enabled(platform, id),
                "{}: {label} creation reported no control, so it cannot be enabled",
                platform.backend_name()
            );
            assert!(
                !Platform::is_widget_visible(platform, id),
                "{}: {label} creation reported no control, so it cannot be visible",
                platform.backend_name()
            );
            assert!(
                !Platform::destroy_widget(platform, id),
                "{}: {label} creation reported no control, so there is nothing to destroy",
                platform.backend_name()
            );
        } else {
            // A backend with a real primitive must supply real state for it.
            assert!(
                Platform::is_widget_enabled(platform, id),
                "{}: {label} reports id {id}, so it must report as enabled",
                platform.backend_name()
            );
        }
    }
}

/// Requesting a control on a host without primitives must never panic.
///
/// A panic here would take down an application that merely asked for a widget,
/// which is strictly worse than the widget not appearing.
#[test]
fn requesting_unsupported_controls_never_panics() {
    let host = host();
    let platform = host.as_ref();

    for (_, id) in requested_controls(platform) {
        Platform::show_widget(platform, id);
        Platform::hide_widget(platform, id);
        Platform::set_widget_geometry(platform, id, 1, 2, 3, 4);
        Platform::set_widget_text(platform, id, "x");
        Platform::set_widget_enabled(platform, id, true);
        Platform::set_widget_visible(platform, id, true);
        let _ = Platform::get_widget_text(platform, id);
        let _ = Platform::is_widget_enabled(platform, id);
        let _ = Platform::is_widget_visible(platform, id);
    }
}

/// An unknown id must be answered honestly and safely.
///
/// The predicates answer `false` — "not enabled", "not visible" — which for an
/// id that addresses nothing is the truthful answer, and must never panic. The
/// mutators must be safe no-ops for the same reason.
#[test]
fn unknown_ids_are_reported_as_absent_not_as_state() {
    let host = host();
    let platform = host.as_ref();

    let unknown = 987_654_321u64;
    assert!(Platform::get_widget_text(platform, unknown).is_empty());
    assert!(!Platform::is_widget_enabled(platform, unknown));
    assert!(!Platform::is_widget_visible(platform, unknown));
    assert!(!Platform::destroy_widget(platform, unknown));

    // The mutators must be safe no-ops rather than panics, and the five that used to answer
    // `()` must now *report* the no-op instead of hiding it (P-203).
    assert!(!Platform::set_widget_text(platform, unknown, "x"));
    assert!(!Platform::set_widget_geometry(platform, unknown, 0, 0, 10, 10));
    assert!(!Platform::set_widget_visible(platform, unknown, true));
    assert!(!Platform::show_widget(platform, unknown));
    assert!(!Platform::hide_widget(platform, unknown));
    Platform::set_widget_enabled(platform, unknown, true);
}

/// Destroying a control must not make its id reusable.
///
/// An id that comes back after destruction would silently alias a different
/// control in any code holding the old handle.
#[test]
fn destroyed_ids_are_not_reused() {
    let host = host();
    let platform = host.as_ref();

    let window = Platform::create_window(platform, "w", 0, 0, 320, 240);
    assert_ne!(window, 0, "{} must create a window", platform.backend_name());

    let first = Platform::create_label(platform, window, "one", 0, 0, 80, 20);
    if first == 0 {
        // This host has no controls; there is no id to reuse, and saying so is the
        // whole contract. The window assertions above still had to hold.
        return;
    }
    assert!(Platform::destroy_widget(platform, first));

    let second = Platform::create_label(platform, window, "two", 0, 0, 80, 20);
    assert_ne!(second, first, "a destroyed id must not be handed out again");
}

/// The capabilities a host **must** provide keep working.
///
/// This is the counterpart to the tests above: control support may degrade, but
/// the window, DPI and IME surface may not, because the library's own painting
/// depends on them.
#[test]
fn required_host_capabilities_remain_available() {
    let host = host();
    let platform = host.as_ref();

    assert!(!platform.backend_name().is_empty(), "a backend must name itself");
    assert!(platform.dpi_scale_factor() > 0.0, "DPI must be a positive scale factor");

    let window = Platform::create_window(platform, "w", 0, 0, 320, 240);
    assert_ne!(window, 0, "every host must be able to create a window");

    // The host must answer whether it can carry a painting surface at all; that is
    // the capability the library actually depends on.
    let _ = Platform::supports_surfaces(platform);
}

/// A window is not a control: window state must be refused for anything else.
#[test]
fn window_state_is_not_applied_to_non_windows() {
    let host = host();
    let platform = host.as_ref();

    let window = Platform::create_window(platform, "w", 0, 0, 320, 240);
    assert_ne!(window, 0);

    // A made-up id is not a window, so its window state must be absent.
    let not_a_window = 987_654_321u64;
    assert_eq!(
        Platform::is_window_in_state(platform, not_a_window, WindowStateFlag::Resizable),
        None,
        "an unknown id must not report window state"
    );
    assert!(
        !Platform::set_window_min_size(platform, not_a_window, 10, 10),
        "a non-window must not accept a minimum size"
    );
}

/// An id space that mixes windows and controls must stay consistent across churn.
#[test]
fn id_allocation_stays_consistent_across_churn() {
    let host = host();
    let platform = host.as_ref();

    let mut seen = std::collections::HashSet::new();
    for round in 0..8 {
        let window = Platform::create_window(platform, "w", 0, 0, 200, 150);
        assert_ne!(window, 0, "round {round}: window creation must succeed");
        assert!(seen.insert(window), "round {round}: a live id was reused");
        assert!(Platform::destroy_widget(platform, window));
        assert!(!Platform::destroy_widget(platform, window), "destroy must be idempotent");
    }
}

#[test]
fn stub_window_surface_lifecycle_releases_pending_work() {
    use crate::core::{PlatformFamily, Rect};
    use crate::platform::stub::StubPlatform;

    let host = StubPlatform::new("contract-stub", PlatformFamily::Embedded);
    let platform: &dyn Platform = &host;
    let rect = Rect::new(0, 0, 40, 20);
    let resized = Rect::new(3, 5, 80, 60);
    let unknown = 987_654_321;

    assert!(platform.supports_surfaces());
    let window = platform.create_window("contract", 0, 0, 320, 240);
    assert_ne!(window, 0);
    assert!(!platform.mount_surface(window, unknown, rect));
    assert!(!platform.resize_surface(window, resized));
    assert!(!platform.unmount_surface(window));
    assert!(!platform.invalidate_surface(unknown));

    assert!(platform.mount_surface(window, window, rect));
    assert!(platform.resize_surface(window, resized));
    assert!(platform.invalidate_surface(window));
    assert!(platform.invalidate_surface(window));
    assert_eq!(platform.take_pending_repaint(), Some(window));
    assert_eq!(platform.take_pending_repaint(), None);

    assert!(platform.invalidate_surface(window));
    assert!(platform.unmount_surface(window));
    assert_eq!(platform.take_pending_repaint(), None);
    assert!(!platform.unmount_surface(window));
    assert!(!platform.resize_surface(window, rect));

    assert!(platform.invalidate_surface(window));
    assert!(platform.destroy_widget(window));
    assert_eq!(platform.take_pending_repaint(), None);
    assert!(!platform.destroy_widget(window));
    assert!(!platform.invalidate_surface(window));
    assert!(!platform.mount_surface(window, window, rect));
}

fn assert_ime_capability_has_bridge(platform: &dyn Platform) {
    if platform.capabilities().ime {
        assert!(platform.ime_bridge().is_some(), "IME capability claims a missing bridge");
    }
}

fn assert_unsupported_path_picker(platform: &dyn Platform) {
    use crate::platform::{PathFilter, PathPickerError, PathPurpose};

    assert!(!platform.capabilities().file_dialog, "{}", platform.backend_name());
    let filters = [PathFilter { description: "Text".into(), extensions: vec!["txt".into()] }];
    for purpose in [PathPurpose::OpenFile, PathPurpose::SaveFile, PathPurpose::SelectDirectory] {
        assert_eq!(
            platform.choose_path_with_filters(purpose, "contract", &filters),
            Err(PathPickerError::Unsupported),
            "{}",
            platform.backend_name()
        );
    }
    for purpose in [PathPurpose::OpenFile, PathPurpose::SaveFile, PathPurpose::SelectDirectory] {
        assert!(!platform.request_path(purpose, "contract"), "{}", platform.backend_name());
    }
    assert_eq!(platform.take_path_choice(), None, "{}", platform.backend_name());
}

fn assert_unsupported_external_handler(platform: &dyn Platform) {
    assert!(!platform.capabilities().open_external, "{}", platform.backend_name());
    assert!(!platform.has_external_handler(), "{}", platform.backend_name());
    assert_eq!(
        platform.open_external("https://example.invalid"),
        Err(crate::platform::OpenError::Unsupported),
        "{}",
        platform.backend_name()
    );
}

fn assert_unavailable_system_fonts(platform: &dyn Platform) {
    assert!(!platform.capabilities().system_fonts, "{}", platform.backend_name());
    assert!(platform.system_fonts().is_empty(), "{}", platform.backend_name());
}

#[test]
fn stub_host_capabilities_do_not_claim_local_services_as_native() {
    use crate::core::PlatformFamily;
    use crate::platform::stub::StubPlatform;

    let host = StubPlatform::new("capability-stub", PlatformFamily::Embedded);
    let platform: &dyn Platform = &host;
    let caps = platform.capabilities();
    assert_ime_capability_has_bridge(platform);
    assert!(!caps.accessibility);
    assert!(platform.accessibility_bridge().is_none());
    assert!(!caps.clipboard);
    assert!(platform.clipboard_backend().is_none());
    assert!(platform.set_clipboard_text("local clipboard"));
    assert_eq!(platform.get_clipboard_text(), "local clipboard");
    assert_unsupported_external_handler(platform);
    assert_unsupported_path_picker(platform);
    assert_unavailable_system_fonts(platform);
    let window = platform.create_window("capability", 0, 0, 100, 100);
    assert_ne!(window, 0);
    assert!(!caps.native_menu);
    assert_eq!(platform.create_menu_bar(window, 0, 0, 100, 20), 0);
    assert!(!platform.attach_menu_bar_to_window(window, 0));
    assert!(caps.typed_widget_trigger);
    assert!(
        platform.inject_widget_trigger_event(window, crate::platform::WidgetTriggerKind::Clicked)
    );
    assert_eq!(
        platform.poll_widget_trigger_event(),
        Some(crate::platform::WidgetTriggerEvent {
            widget_id: window,
            kind: crate::platform::WidgetTriggerKind::Clicked,
        })
    );
    assert_eq!(platform.poll_widget_triggered(), None);
    assert!(platform.destroy_widget(window));
}

#[test]
fn local_clipboards_do_not_advertise_host_services() {
    fn assert_local(platform: &dyn Platform, has_rich_backend: bool) {
        let name = platform.backend_name();
        assert!(!platform.capabilities().clipboard, "{name}");
        assert_eq!(platform.clipboard_backend().is_some(), has_rich_backend, "{name}");
        for text in ["first", "组合 🦀", ""] {
            assert!(platform.set_clipboard_text(text), "{name}");
            assert_eq!(platform.get_clipboard_text(), text, "{name}");
            assert_eq!(
                platform.clipboard_text().as_deref(),
                if text.is_empty() { None } else { Some(text) },
                "{name}"
            );
            assert!(!platform.capabilities().clipboard, "{name}");
        }
    }

    #[cfg(not(all(apple_uikit, feature = "ios-uikit-ffi")))]
    assert_local(&crate::platform::ios::IosMobilePlatform::new(), false);
    #[cfg(all(any(target_env = "ohos", feature = "harmony"), not(target_env = "ohos")))]
    assert_local(&crate::platform::harmony::HarmonyPlatform::new(), false);
    #[cfg(all(unix_desktop, not(feature = "gtk-native")))]
    assert_local(&crate::platform::linux::LinuxPlatform::new(), false);
    #[cfg(all(unix_desktop, feature = "wayland-native"))]
    assert_local(&crate::platform::wayland::WaylandPlatform::new(), true);
    #[cfg(all(feature = "wasm", not(wasm_browser)))]
    assert_local(&crate::platform::wasm::WasmPlatform::default(), false);
    #[cfg(all(
        any(feature = "macos", feature = "cocoa-legacy"),
        not(all(target_os = "macos", feature = "macos"))
    ))]
    assert_local(&crate::platform::macos_objc2::MacOSObjc2Platform::default(), false);
}

#[test]
fn unavailable_host_services_report_absence() {
    let ios = crate::platform::ios::IosMobilePlatform::new();
    assert_unsupported_external_handler(&ios);
    #[cfg(not(all(apple_uikit, feature = "ios-uikit-ffi")))]
    assert_unavailable_system_fonts(&ios);

    #[cfg(any(target_env = "ohos", feature = "harmony"))]
    {
        let harmony = crate::platform::harmony::HarmonyPlatform::new();
        assert_unsupported_external_handler(&harmony);
        assert_unavailable_system_fonts(&harmony);
    }

    #[cfg(feature = "wasm")]
    {
        let wasm = crate::platform::wasm::WasmPlatform::default();
        #[cfg(not(wasm_browser))]
        assert_unsupported_external_handler(&wasm);
        assert_unavailable_system_fonts(&wasm);
    }

    #[cfg(any(feature = "macos", feature = "cocoa-legacy"))]
    {
        let objc2 = crate::platform::macos_objc2::MacOSObjc2Platform::default();
        assert_unsupported_external_handler(&objc2);
        #[cfg(not(all(target_os = "macos", feature = "macos")))]
        assert_unavailable_system_fonts(&objc2);
    }
}

#[cfg(unix_desktop)]
#[test]
fn external_handler_rejects_invalid_targets_before_spawning() {
    fn assert_rejects(platform: &dyn Platform) {
        assert!(platform.capabilities().open_external, "{}", platform.backend_name());
        for target in ["", "-", "--help"] {
            assert_eq!(
                platform.open_external(target),
                Err(crate::platform::OpenError::InvalidTarget),
                "{}: {target:?}",
                platform.backend_name()
            );
        }
    }

    assert_rejects(&crate::platform::linux::LinuxPlatform::new());
    #[cfg(feature = "wayland-native")]
    assert_rejects(&crate::platform::wayland::WaylandPlatform::new());
}

#[cfg(all(unix_desktop, not(target_env = "ohos")))]
#[test]
fn external_handler_handoff_and_missing_program_are_isolated() {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;
    use std::time::{Duration, Instant};

    const CHILD: &str = "RW_PLATFORM_EXTERNAL_CONTRACT_CHILD";
    const RECEIPT: &str = "RW_PLATFORM_EXTERNAL_CONTRACT_RECEIPT";
    const TARGET: &str = "https://example.invalid/a path?value=1";

    if let Some(mode) = std::env::var_os(CHILD) {
        let platform = crate::platform::linux::LinuxPlatform::new();
        #[cfg(feature = "wayland-native")]
        let wayland = crate::platform::wayland::WaylandPlatform::new();
        let platforms: &[&dyn Platform] = &[
            &platform,
            #[cfg(feature = "wayland-native")]
            &wayland,
        ];
        for backend in platforms {
            assert!(backend.capabilities().open_external);
            if mode == "missing" {
                assert!(!backend.has_external_handler());
                assert_eq!(
                    backend.open_external(TARGET),
                    Err(crate::platform::OpenError::NoHandler)
                );
            } else {
                assert_eq!(mode, "present");
                assert!(backend.has_external_handler());
                let receipt = std::env::var_os(RECEIPT).expect("receipt path");
                let receipt = std::path::Path::new(&receipt);
                assert_eq!(backend.open_external(TARGET), Ok(()));
                let deadline = Instant::now() + Duration::from_secs(3);
                loop {
                    let received = match std::fs::read_to_string(receipt) {
                        Ok(contents) => contents == TARGET,
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
                        Err(error) => panic!("read handler receipt: {error}"),
                    };
                    if received {
                        break;
                    }
                    assert!(Instant::now() < deadline, "handler did not receive the exact target");
                    std::thread::sleep(Duration::from_millis(10));
                }
                std::fs::remove_file(receipt).expect("remove handler receipt");
            }
        }
        return;
    }

    let temp = tempfile::tempdir().expect("isolated handler directory");
    let present = temp.path().join("present");
    let missing = temp.path().join("missing");
    std::fs::create_dir(&present).expect("create handler directory");
    std::fs::create_dir(&missing).expect("create empty directory");
    let handler = present.join("xdg-open");
    std::fs::write(
        &handler,
        "#!/bin/sh\nprintf '%s' \"$1\" > \"$RW_PLATFORM_EXTERNAL_CONTRACT_RECEIPT\"\n",
    )
    .expect("write isolated handler");
    std::fs::set_permissions(&handler, std::fs::Permissions::from_mode(0o700))
        .expect("make isolated handler executable");

    for (mode, path) in [("present", present), ("missing", missing)] {
        let output = Command::new(std::env::current_exe().expect("test executable"))
            .args([
                "--exact",
                "platform::contract_tests::external_handler_handoff_and_missing_program_are_isolated",
                "--nocapture",
            ])
            .env(CHILD, mode)
            .env(RECEIPT, temp.path().join("receipt"))
            .env("PATH", path)
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .output()
            .expect("run isolated handler contract");
        assert!(
            output.status.success(),
            "{mode} handler contract failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn unavailable_path_pickers_reject_synchronous_and_asynchronous_requests() {
    assert_unsupported_path_picker(&crate::platform::ios::IosMobilePlatform::new());

    #[cfg(all(unix_desktop, not(feature = "gtk-native")))]
    assert_unsupported_path_picker(&crate::platform::linux::LinuxPlatform::new());
    #[cfg(any(target_env = "ohos", feature = "harmony"))]
    assert_unsupported_path_picker(&crate::platform::harmony::HarmonyPlatform::new());
    #[cfg(all(unix_desktop, feature = "wayland-native"))]
    assert_unsupported_path_picker(&crate::platform::wayland::WaylandPlatform::new());
    #[cfg(feature = "wasm")]
    assert_unsupported_path_picker(&crate::platform::wasm::WasmPlatform::default());
    #[cfg(any(feature = "macos", feature = "cocoa-legacy"))]
    assert_unsupported_path_picker(&crate::platform::macos_objc2::MacOSObjc2Platform::default());
}

#[test]
#[should_panic(expected = "IME capability claims a missing bridge")]
fn ime_contract_rejects_an_injected_false_claim() {
    use crate::core::{ObjectId, PlatformFamily};
    use crate::platform::stub::StubPlatform;
    use crate::platform::PlatformCapabilities;

    struct FalseClaim(StubPlatform);

    impl Platform for FalseClaim {
        fn backend_name(&self) -> &'static str {
            self.0.backend_name()
        }
        fn family(&self) -> PlatformFamily {
            self.0.family()
        }
        fn init(&self) {
            self.0.init();
        }
        fn run(&self) {
            self.0.run();
        }
        fn quit(&self) -> bool {
            self.0.quit()
        }
        fn create_window(&self, title: &str, x: i32, y: i32, width: u32, height: u32) -> ObjectId {
            self.0.create_window(title, x, y, width, height)
        }
        fn capabilities(&self) -> PlatformCapabilities {
            let mut caps = self.0.capabilities();
            caps.ime = true;
            caps
        }
    }

    assert_ime_capability_has_bridge(&FalseClaim(StubPlatform::new(
        "false-claim",
        PlatformFamily::Embedded,
    )));
}
