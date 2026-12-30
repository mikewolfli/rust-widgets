// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Platform integration tests — capability negotiation, widget creation round-trips,
//! event injection, clipboard, IME, and drag-drop flows.
//!
//! All tests use `StubPlatform` (in-memory state backend) so they run on any host
//! without native platform dependencies.

use crate::core::{ObjectId, PlatformFamily};
use crate::platform::{Platform, StubPlatform, WidgetTriggerEvent, WidgetTriggerKind};

/// Harmony preview selects the Harmony backend on non-Android, non-embedded builds.
#[cfg(all(feature = "harmony", not(embedded_surface), not(target_os = "android")))]
#[test]
fn runtime_selects_harmony_backend_when_feature_enabled() {
    let platform = crate::platform::get_platform();
    assert_eq!(platform.backend_name(), "harmony-state-backend");
    assert_eq!(platform.family(), PlatformFamily::Desktop);
}

#[cfg(all(feature = "harmony", not(embedded_surface), target_os = "android"))]
#[test]
fn runtime_selects_android_backend_with_harmony_feature() {
    let platform = crate::platform::get_platform();
    assert_eq!(platform.backend_name(), "android-state-backend");
    assert_eq!(platform.family(), PlatformFamily::Mobile);
}

/// Every build must resolve a *real* backend, and only one.
///
/// `create_native_platform` is defined eleven times, once per target/feature
/// combination, and they must stay mutually exclusive. Overlap is a compile error
/// (`E0428`), but the opposite failure — a combination that matches **no** arm —
/// would fall through to `unknown-runtime-stub`, which looks like a working build
/// until the first control does nothing. This test names that failure.
///
/// Measured behaviour (so the assertion below is not an overclaim): a build with a
/// device profile resolves to that platform's real backend, and a build with **no**
/// device profile still resolves to a real one on a supported target
/// (`linux-state-backend` on Linux, for example) because the per-target arm does not
/// depend on the profile. The unknown stub is therefore reached only on a target this
/// crate has no backend for, which the CI target matrix does not cover. The assertion
/// is scoped to device builds because that is where a missing arm would be a silent
/// regression rather than an expected fallback.
#[test]
fn the_selected_backend_is_real_and_not_the_unknown_stub() {
    let name = crate::platform::backend_name();
    assert!(!name.is_empty(), "a backend must name itself");

    let has_device_profile = cfg!(device_profile);
    if has_device_profile {
        assert_ne!(
            name, "unknown-runtime-stub",
            "a device build resolved no backend at all: one of the \
             `create_native_platform` arms is missing its condition"
        );
    }
}

/// A build with the Harmony feature must not select the unknown-runtime stub.
#[cfg(feature = "harmony")]
#[test]
fn runtime_does_not_fall_back_to_unknown_stub_with_harmony() {
    let name = crate::platform::backend_name();
    assert_ne!(name, "unknown-runtime-stub");
}
#[test]
fn consistency_menu_trigger_roundtrip() {
    let platform = StubPlatform::new("test-desktop", PlatformFamily::Desktop);
    let window = platform.create_window("w", 0, 0, 100, 100);
    assert!(platform.inject_menu_trigger(window));
    assert_eq!(platform.poll_menu_triggered(), Some(window));
}
#[test]
fn consistency_typed_widget_trigger_roundtrip() {
    let platform = StubPlatform::new("test-desktop", PlatformFamily::Desktop);
    let window = platform.create_window("w", 0, 0, 100, 100);
    platform.register_widget(window, "btn", 0, 0, 80, 30);
    assert!(platform.inject_widget_trigger_event(window, WidgetTriggerKind::Clicked));
    assert_eq!(
        platform.poll_widget_trigger_event(),
        Some(WidgetTriggerEvent { widget_id: window, kind: WidgetTriggerKind::Clicked })
    );
}
#[test]
fn consistency_compat_poll_widget_triggered_is_single_delivery_shim() {
    let platform = StubPlatform::new("test-desktop", PlatformFamily::Desktop);
    let window = platform.create_window("w", 0, 0, 100, 100);
    assert!(platform.inject_widget_trigger_event(window, WidgetTriggerKind::Clicked));
    assert_eq!(platform.poll_widget_triggered(), Some(window));
    assert_eq!(platform.poll_widget_triggered(), None);
    assert_eq!(platform.poll_widget_trigger_event(), None);
}

#[cfg(all(not(alloc_frugal), not(apple_uikit)))]
fn trigger_test_platforms() -> Vec<(&'static str, Box<dyn Platform>, bool)> {
    vec![
        ("stub", Box::new(StubPlatform::new("wake-test", PlatformFamily::Desktop)), false),
        #[cfg(feature = "mobile-api")]
        ("mobile", Box::new(crate::platform::mobile::AndroidMobilePlatform::new()), true),
        ("ios-state", Box::new(crate::platform::ios::IosMobilePlatform::new()), true),
    ]
}

#[cfg(all(not(alloc_frugal), not(apple_uikit)))]
#[test]
fn injected_triggers_wake_state_backend_host_loops() {
    let mut missing = Vec::new();
    for (name, platform, has_menu_model) in trigger_test_platforms() {
        let window = platform.create_window("wake", 0, 0, 10, 10);
        assert_ne!(window, 0, "{name}");
        let before = crate::platform::frame_wait::generation();
        assert!(platform.inject_widget_trigger_event(window, WidgetTriggerKind::Clicked), "{name}");
        if crate::platform::frame_wait::generation() == before {
            missing.push(format!("{name}: widget trigger"));
        }
        assert_eq!(platform.poll_widget_triggered(), Some(window));

        let item = if has_menu_model {
            let bar = platform.create_menu_bar(window, 0, 0, 10, 10);
            let menu = platform.create_menu(bar, "Menu", 0, 0, 10, 10);
            platform.menu_add_item(menu, "Item", None)
        } else {
            window
        };
        assert_ne!(item, 0, "{name}");
        let before = crate::platform::frame_wait::generation();
        assert!(platform.inject_menu_trigger(item), "{name}");
        if crate::platform::frame_wait::generation() == before {
            missing.push(format!("{name}: menu trigger"));
        }
        assert_eq!(platform.poll_menu_triggered(), Some(item));
    }
    assert!(missing.is_empty(), "queued triggers did not wake the host: {missing:?}");
}

#[cfg(all(not(alloc_frugal), not(apple_uikit)))]
#[test]
fn state_backend_trigger_queues_preserve_order_and_purge_destroyed_items() {
    for (name, platform, has_menu_model) in trigger_test_platforms() {
        let first = platform.create_window("first", 0, 0, 10, 10);
        let second = platform.create_window("second", 0, 0, 10, 10);
        assert_ne!(first, 0, "{name}");
        assert_ne!(second, 0, "{name}");
        assert!(!platform.inject_widget_trigger_event(ObjectId::MAX, WidgetTriggerKind::Clicked));
        assert!(platform.inject_widget_trigger_event(first, WidgetTriggerKind::Clicked));
        assert!(platform.inject_widget_trigger_event(second, WidgetTriggerKind::SelectionChanged));
        assert!(platform.inject_widget_trigger_event(first, WidgetTriggerKind::ValueChanged));
        assert_eq!(platform.poll_widget_triggered(), Some(first), "{name}");
        assert_eq!(
            platform.poll_widget_trigger_event(),
            Some(WidgetTriggerEvent {
                widget_id: second,
                kind: WidgetTriggerKind::SelectionChanged
            }),
            "{name}"
        );
        assert_eq!(
            platform.poll_widget_trigger_event(),
            Some(WidgetTriggerEvent { widget_id: first, kind: WidgetTriggerKind::ValueChanged }),
            "{name}"
        );
        assert_eq!(platform.poll_widget_triggered(), None, "{name}");
        assert!(platform.inject_widget_trigger_event(second, WidgetTriggerKind::Clicked));
        assert!(platform.inject_widget_trigger_event(first, WidgetTriggerKind::Clicked));
        assert!(platform.destroy_widget(second));
        assert!(!platform.inject_widget_trigger_event(second, WidgetTriggerKind::Clicked));
        assert_eq!(platform.poll_widget_triggered(), Some(first), "{name}");
        assert_eq!(platform.poll_widget_trigger_event(), None, "{name}");

        let (item1, item2) = if has_menu_model {
            let bar = platform.create_menu_bar(first, 0, 0, 10, 10);
            let menu = platform.create_menu(bar, "Menu", 0, 0, 10, 10);
            assert_ne!(bar, 0, "{name}");
            assert_ne!(menu, 0, "{name}");
            assert!(!platform.inject_menu_trigger(first), "{name}");
            (platform.menu_add_item(menu, "one", None), platform.menu_add_item(menu, "two", None))
        } else {
            (first, platform.create_window("menu", 0, 0, 10, 10))
        };
        assert_ne!(item1, 0, "{name}");
        assert_ne!(item2, 0, "{name}");
        assert!(!platform.inject_menu_trigger(ObjectId::MAX), "{name}");
        assert!(platform.inject_menu_trigger(item1), "{name}");
        assert!(platform.inject_menu_trigger(item2), "{name}");
        assert!(platform.inject_menu_trigger(item1), "{name}");
        assert_eq!(platform.poll_menu_triggered(), Some(item1), "{name}");
        assert!(platform.destroy_widget(item2), "{name}");
        assert!(!platform.inject_menu_trigger(item2), "{name}");
        assert_eq!(platform.poll_menu_triggered(), Some(item1), "{name}");
        assert_eq!(platform.poll_menu_triggered(), None, "{name}");
    }
}

#[cfg(all(not(alloc_frugal), not(apple_uikit)))]
#[test]
fn state_backend_destroy_racing_trigger_injection_leaves_no_orphan() {
    use std::sync::Barrier;

    for (name, platform, has_menu_model) in trigger_test_platforms() {
        let parent = platform.create_window("race", 0, 0, 10, 10);
        assert_ne!(parent, 0, "{name}");
        let menu = if has_menu_model {
            let bar = platform.create_menu_bar(parent, 0, 0, 10, 10);
            let menu = platform.create_menu(bar, "Menu", 0, 0, 10, 10);
            assert_ne!(menu, 0, "{name}");
            menu
        } else {
            0
        };
        for _ in 0..200 {
            let item = if has_menu_model {
                platform.menu_add_item(menu, "item", None)
            } else {
                platform.create_window("item", 0, 0, 10, 10)
            };
            assert_ne!(item, 0, "{name}");
            let barrier = Barrier::new(2);
            let platform = platform.as_ref();
            std::thread::scope(|scope| {
                let injector = scope.spawn(|| {
                    barrier.wait();
                    platform.inject_widget_trigger_event(item, WidgetTriggerKind::Clicked);
                    platform.inject_menu_trigger(item);
                });
                let destroyer = scope.spawn(|| {
                    barrier.wait();
                    assert!(platform.destroy_widget(item));
                });
                injector.join().expect("inject thread");
                destroyer.join().expect("destroy thread");
            });
            assert_eq!(platform.poll_widget_trigger_event(), None, "{name}");
            assert_eq!(platform.poll_menu_triggered(), None, "{name}");
        }
    }
}

#[test]
fn consistency_list_box_data_path_roundtrip() {
    let platform = StubPlatform::new("test-desktop", PlatformFamily::Desktop);
    let list_box = platform.create_window("list", 0, 0, 120, 80);
    assert!(platform.set_widget_selected_index(list_box, Some(1)));
    assert_eq!(platform.widget_selected_index(list_box), Some(1));
    assert!(platform.set_widget_selected_index(list_box, None));
    assert_eq!(platform.widget_selected_index(list_box), None);
}
#[test]
fn consistency_combo_box_data_and_event_path_roundtrip() {
    let platform = StubPlatform::new("test-desktop", PlatformFamily::Desktop);
    let combo = platform.create_window("combo", 0, 0, 120, 24);
    assert!(platform.set_widget_selected_index(combo, Some(1)));
    assert_eq!(platform.widget_selected_index(combo), Some(1));
    assert!(platform.inject_widget_trigger_event(combo, WidgetTriggerKind::SelectionChanged));
    assert_eq!(
        platform.poll_widget_trigger_event(),
        Some(WidgetTriggerEvent { widget_id: combo, kind: WidgetTriggerKind::SelectionChanged })
    );
}
#[test]
fn consistency_capability_contract_by_profile() {
    let desktop = StubPlatform::new("test-desktop", PlatformFamily::Desktop);
    let embedded = StubPlatform::new("test-embedded", PlatformFamily::Embedded);
    assert!(desktop.hosted_capability_contract().is_some());
    assert!(desktop.embedded_capability_contract().is_none());
    assert!(embedded.hosted_capability_contract().is_none());
    assert!(embedded.embedded_capability_contract().is_some());
}
/// A host owns exactly one primitive: the window. Every control is painted by
/// the library, so it registers through the drawing bridge instead — and the
/// registered id must be readable through the same accessors a host-allocated
/// window uses, otherwise the two creation paths would have different semantics.
#[test]
fn embedded_profile_self_drawn_controls_are_registered_with_the_host() {
    let platform = StubPlatform::new("test-embedded", PlatformFamily::Embedded);
    platform.register_widget(0x1001, "b", 0, 0, 80, 24);
    platform.register_widget(0x1002, "c", 0, 0, 80, 24);
    assert_eq!(platform.get_widget_text(0x1001), "b");
    assert!(platform.is_widget_visible(0x1002));
    assert!(platform.is_widget_enabled(0x1002));
    assert_eq!(platform.widget_count(), 2);
    assert!(platform.destroy_widget(0x1001));
    assert_eq!(platform.widget_count(), 1);
}
/// Menus, tool bars and status bars have no OS object on a host that paints
/// everything itself, so the backend must report the gap rather than invent an
/// id (principle #37). These assertions previously pinned the *embedded* profile
/// as the special case; after BLUE15 the refusal is uniform across all profiles.
#[test]
fn host_controls_are_explicitly_unsupported_on_every_profile() {
    for family in [PlatformFamily::Desktop, PlatformFamily::Embedded] {
        let platform = StubPlatform::new("test", family);
        let window = platform.create_window("w", 0, 0, 200, 120);
        assert_eq!(platform.create_menu_bar(window, 0, 0, 200, 24), 0);
        assert_eq!(platform.create_menu(window, "File", 0, 0, 80, 24), 0);
        assert_eq!(platform.menu_add_item(window, "Open", None), 0);
        assert_eq!(platform.create_tool_bar(window, 0, 24, 200, 24), 0);
        assert_eq!(platform.create_status_bar(window, "ready", 0, 96, 200, 24), 0);
        assert_eq!(platform.create_button(window, "b", 0, 0, 80, 24), 0);
        assert!(!platform.attach_menu_bar_to_window(window, window));
        assert!(!platform.inject_menu_trigger(ObjectId::MAX));
    }
}
#[test]
fn embedded_profile_selection_state_roundtrip() {
    let platform = StubPlatform::new("test-embedded", PlatformFamily::Embedded);
    let combo = platform.create_window("combo", 0, 0, 120, 24);
    assert_ne!(combo, 0);
    assert!(platform.set_widget_selected_index(combo, Some(1)));
    assert_eq!(platform.widget_selected_index(combo), Some(1));
    assert!(platform.inject_widget_trigger_event(combo, WidgetTriggerKind::SelectionChanged));
    assert_eq!(
        platform.poll_widget_trigger_event(),
        Some(WidgetTriggerEvent { widget_id: combo, kind: WidgetTriggerKind::SelectionChanged })
    );
    let list = platform.create_window("list", 0, 30, 120, 80);
    assert_ne!(list, 0);
    assert!(platform.set_widget_selected_index(list, Some(0)));
    assert_eq!(platform.widget_selected_index(list), Some(0));
    assert!(platform.inject_widget_trigger_event(list, WidgetTriggerKind::SelectionChanged));
    assert_eq!(
        platform.poll_widget_trigger_event(),
        Some(WidgetTriggerEvent { widget_id: list, kind: WidgetTriggerKind::SelectionChanged })
    );
}

// ═══════════════════════════════════════════════════════════════════════════════
// Platform isolation contract (principle #35–#37)
//
// OS facts must be answered by the backend through semantic `Platform` methods,
// never sniffed by a middle layer. These tests pin the default behavior so a
// backend cannot silently start fabricating values.
// ═══════════════════════════════════════════════════════════════════════════════

/// A backend with no OS to interrogate must say "unknown", not invent a number.
/// A fabricated figure would make the adaptive layers size caches against a lie.
#[test]
fn stub_reports_unknown_platform_facts_honestly() {
    let platform = StubPlatform::new("test-desktop", PlatformFamily::Desktop);
    assert_eq!(platform.total_memory_mb(), None);
    assert_eq!(platform.process_memory_utilization(), None);
    assert_eq!(platform.process_cpu_utilization(), None);
}

/// `is_on_battery` defaults to `false` on backends that cannot tell. That is the
/// safe direction: a wrong `true` would strip animations from a plugged-in host.
#[test]
fn battery_unknown_defaults_to_mains_power() {
    let platform = StubPlatform::new("test-desktop", PlatformFamily::Desktop);
    assert!(!platform.is_on_battery());
}

/// Display facts default to the honest absence on a backend that does not enumerate them.
///
/// `displays()` must not invent a screen to look helpful — a host that reconciles windows
/// against a fabricated `1280x800` would "keep a window visible" on a display that does not
/// exist (principle #37, and the request in `docs/issues/feedback-20261015.md` §十二 whose
/// whole point is a *real* reading). `display_generation` returning `0` is the same statement:
/// "this backend does not report display changes" rather than a value to compare.
#[test]
fn display_facts_default_to_the_honest_absence() {
    let platform = StubPlatform::new("test-desktop", PlatformFamily::Desktop);
    assert!(platform.displays().is_empty());
    assert_eq!(platform.display_of_window(0), None);
    assert_eq!(platform.display_generation(), 0);
}

/// Safe-area and system-appearance facts are also absent rather than fabricated.
///
/// `None` from `safe_area_insets` is *not* "the insets are zero": the caller that substitutes
/// [`SafeAreaInsets::default`](crate::platform::SafeAreaInsets) would paint a 44/34 notch on a
/// desktop window. The difference is only representable if the default stays `None`, so this pins
/// it. `system_theme` follows the same rule — a fabricated `Some(false)` would make the style
/// layer report a light preference the user never chose.
#[test]
fn window_insets_and_system_theme_default_to_unmeasured() {
    let platform = StubPlatform::new("test-desktop", PlatformFamily::Desktop);
    assert_eq!(platform.safe_area_insets(0), None);
    assert_eq!(platform.system_theme(), None);
}

/// A desktop backend knows its safe area is zero, so it must say `Some(zeros)`.
///
/// `None` would make the widget layer fall back to the portrait-phone default (44/34) on a
/// window that has no system UI over it. Windows, GTK/X11 and Wayland report zero for the same
/// reason winit's backends do: panels and docks live outside the client area.
#[cfg(unix_desktop)]
#[test]
fn a_desktop_backend_reports_zero_insets_rather_than_unknown() {
    let platform = crate::platform::linux::LinuxPlatform::new();
    assert_eq!(
        platform.safe_area_insets(0),
        Some(crate::platform::types::SafeAreaInsets { top: 0, bottom: 0, left: 0, right: 0 }),
        "a desktop client area has no system-UI overlay; that is a measurement, not an absence"
    );
}

/// A backend with no spooler must refuse the job rather than report success, so
/// the caller can surface the failure instead of pretending it printed.
#[test]
fn stub_without_spooler_refuses_print_job() {
    let platform = StubPlatform::new("test-desktop", PlatformFamily::Desktop);
    assert!(!platform.has_print_support());
    let result = platform.spawn_print_job(std::path::Path::new("/tmp/does-not-matter.txt"));
    assert!(result.is_err(), "a backend with no spooler must report the gap, not fake success");
}

/// Control routing resolves every kind through the global policy table, with no
/// per-backend membership question.
///
/// This replaces a test that asserted `Platform::native_widget_kinds()` defaulted to
/// empty. The method is gone — `control_backend/routing.rs` records that there is one
/// painting mechanism now, so the question it answered no longer has two answers, and
/// it had zero production callers. What remains worth pinning is the property that
/// makes routing deterministic: every kind, including the kinds Win32 would once have
/// claimed as native primitives, resolves the same way.
#[test]
fn routing_resolves_every_kind_through_the_single_policy() {
    use crate::control_backend::route_preference_for_widget_kind;
    for kind in [
        crate::widget::WidgetKind::ListBox,
        crate::widget::WidgetKind::ScrollArea,
        crate::widget::WidgetKind::SpinBox,
        crate::widget::WidgetKind::Button,
    ] {
        assert_eq!(
            route_preference_for_widget_kind(kind),
            crate::control_backend::ControlRoutePreference::CustomRequired,
            "{kind:?} must route through the single painting backend"
        );
    }
}

/// Guards the spooler probe against an exit-code false negative.
///
/// CUPS `lp` rejects `--version` with status 1 while still printing usage, so a
/// check keyed on `status.success()` reported "no spooler" on machines that had
/// one. Presence is proven by the command being spawnable, and this test pins
/// that `lp` (which ships on every macOS and most Linux installs) is detected
/// when it exists on `PATH`.
#[cfg(any(target_os = "macos", unix_desktop))]
#[test]
fn unix_print_probe_detects_cups_client_despite_nonzero_version_exit() {
    let lp_exists = std::process::Command::new("lp").arg("--help").output().is_ok();
    let lpr_exists = std::process::Command::new("lpr").arg("--help").output().is_ok();
    if lp_exists || lpr_exists {
        // The probe runs on a worker thread so a UI thread never waits for a spooler (G-603),
        // so the answer arrives shortly after the question. Poll for it within a bound wide
        // enough for two child processes to start, and fail only when it never arrives.
        let mut detected = false;
        for _ in 0..300 {
            if crate::platform::types::unix_print_clients_available() {
                detected = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(detected, "a spooler client exists on PATH but was reported missing");
    }
}

/// A backend with no engine must say so, so a caller can present the simulated
/// navigation path for what it is instead of implying a rendered page.
///
/// This replaced an assertion that the old `create_web_engine()` returned `None`. The
/// trait method was removed by BLUE20 layer 5 (ruling W1) because its `None` conflated
/// "no engine exists" with "the engine could not be constructed", and a capability
/// question is what a caller can actually act on. The default is the honest answer, so
/// a backend that declares nothing declares no engine.
#[test]
fn stub_reports_no_web_engine_capability() {
    let platform = StubPlatform::new("test-desktop", PlatformFamily::Desktop);
    assert!(
        !platform.supports_web_engine(),
        "a backend that implements nothing must not claim a rendering engine"
    );
}

/// Shortcut notation is asked of the backend rather than decided by `cfg!` in the
/// shortcut layer. The stub inherits the build-target default, and on an Apple
/// host that must be the AppKit symbol style.
#[test]
fn shortcut_style_follows_the_backend_not_a_middle_layer_cfg() {
    use crate::shortcut::PlatformShortcutStyle;
    let platform = StubPlatform::new("test-desktop", PlatformFamily::Desktop);
    let expected = if cfg!(any(target_os = "macos", apple_uikit)) {
        PlatformShortcutStyle::Mac
    } else {
        PlatformShortcutStyle::Desktop
    };
    assert_eq!(platform.shortcut_style(), expected);
}

/// The format used for menu labels must agree with the backend's declared style,
/// so `Shortcut::primary` renders `⌘Z` or `Ctrl+Z` as the host expects.
#[test]
fn format_shortcut_uses_the_backend_style() {
    use crate::shortcut::{format_shortcut_for_platform, Key, Shortcut};
    let platform = StubPlatform::new("test-desktop", PlatformFamily::Desktop);
    let shortcut = Shortcut::primary(Key::Z);
    assert_eq!(
        platform.format_shortcut(&shortcut),
        format_shortcut_for_platform(&shortcut, platform.shortcut_style()),
    );
}

/// Every interactive backend is reported interactive, and every state-only backend is not.
///
/// # What this pins, and how the earlier versions failed
///
/// [`crate::platform::runtime_gui_mode_for`] used to decide interactivity from the backend's
/// **name**. That is a label the backend chooses for itself, and the mapping hit both of its
/// failure modes:
///
/// 1. **A dead arm.** `"harmony-desktop"` stayed listed after the backend renamed itself, and it
///    was masked because the same arm *also* carried the new name.
/// 2. **A new false answer.** One fix required `capabilities().dpi_scaling` as evidence — and the
///    same round had correctly set macOS's `dpi_scaling` to `false` (it never overrides
///    `dpi_scale_factor`). So the real `cocoa` backend, which *does* open AppKit windows and *is*
///    what the shipped `desktop` profile selects on macOS, answered `PreviewOrStub`. A `desktop`
///    build would have told every macOS user "no window will appear".
///
/// The lesson is in the table below: correctness has to be checked at the **predicate**, where two
/// individually-right changes can disagree, not only in the change itself. The original test only
/// covered a synthetic `cocoa`-named struct, so the real backend — `#[cfg]`-gated to a host the
/// suite does not run on — was never exercised.
///
/// # Why the evidence is a type (P-204)
///
/// `dpi_scaling` answers "can this backend ask the display its scale factor", which is not the
/// question. "Is a native window path compiled in" is a fact about the build. For the two backends
/// the runtime constructs (macOS through `SelectedMacOSPlatform`, Windows directly) the **type**
/// existing is that fact, so a name can no longer assert it. `gtk` and `wayland` stay on `cfg!`
/// because their `backend_name()` is the same in a toolkit-less build.
///
/// The bottom of this test therefore asserts the two directions of that rule: a double that only
/// *claims* a native backend's name is a preview, and the real constructed backend is interactive.
#[test]
fn every_backend_is_reported_at_the_mode_it_actually_has() {
    use crate::platform::{runtime_gui_mode_for, RuntimeGuiMode};

    /// A backend with `name` and no behaviour at all. Only `backend_name` is configurable, which is
    /// exactly the point: a name alone must never buy an interactivity claim.
    struct Named(&'static str);

    impl Platform for Named {
        fn as_any(&self) -> &dyn core::any::Any {
            self
        }
        fn backend_name(&self) -> &'static str {
            self.0
        }
        fn family(&self) -> PlatformFamily {
            PlatformFamily::Desktop
        }
        fn init(&self) {}
        fn run(&self) {}
        fn quit(&self) -> bool {
            true
        }
        fn create_window(&self, _t: &str, _x: i32, _y: i32, _w: u32, _h: u32) -> ObjectId {
            0
        }
    }

    // A name is not evidence. These two used to be the positive arms; a state-only backend that
    // copied a native backend's label would have been promised a window it cannot open, which is
    // the silent failure this function exists to prevent.
    for name in ["cocoa", "WindowsPlatform"] {
        assert_eq!(
            runtime_gui_mode_for(&Named(name)),
            RuntimeGuiMode::PreviewOrStub,
            "{name} is a label a double can report; only the backend's own type proves its native \
             window path is compiled into this build"
        );
    }

    // `gtk` and `wayland` are conditional on the build, so their expectation is too. These are the
    // only two arms left that read a name, and their build fact is what decides the answer.
    let expected_gtk = if cfg!(all(unix_desktop, feature = "gtk-native")) {
        RuntimeGuiMode::NativeInteractive
    } else {
        RuntimeGuiMode::PreviewOrStub
    };
    assert_eq!(runtime_gui_mode_for(&Named("gtk")), expected_gtk);
    let expected_wayland = if cfg!(all(unix_desktop, feature = "wayland-native")) {
        RuntimeGuiMode::NativeInteractive
    } else {
        RuntimeGuiMode::PreviewOrStub
    };
    assert_eq!(runtime_gui_mode_for(&Named("wayland")), expected_wayland);

    // Every state-only backend, including the two macOS fallbacks the old code never listed and
    // the harmony name the old arm had gone stale on. A state backend creates no window, so a
    // `NativeInteractive` here is a false promise.
    for name in [
        "macos-objc2-preview",
        "macos-fallback-stub",
        "unknown-runtime-stub",
        "harmony-state-backend",
        "android-state-backend",
        "android-mobile",
        "ios-state-backend",
        "wasm-state-backend",
        "portable",
        "recording-test-backend",
        // The renamed-away spelling must not be treated as interactive on the strength of the
        // word "desktop" in it — it is not a backend at all any more.
        "harmony-desktop",
    ] {
        assert_eq!(
            runtime_gui_mode_for(&Named(name)),
            RuntimeGuiMode::PreviewOrStub,
            "{name} creates no native window, so claiming it will open one is the silent \
             failure this function exists to prevent"
        );
    }

    // And the real constructible backends agree with their own row: the strongest available check
    // that the predicate has not drifted from what the crate actually ships. Each arm is gated
    // exactly like the predicate's own downcast, and naming the same type the runtime constructs
    // means these fail to compile if the two ever diverge.
    let stub = StubPlatform::new("portable", PlatformFamily::Embedded);
    assert_eq!(runtime_gui_mode_for(&stub), RuntimeGuiMode::PreviewOrStub);

    #[cfg(all(
        target_os = "macos",
        any(feature = "macos", feature = "cocoa-legacy"),
        not(feature = "harmony")
    ))]
    {
        let selected = crate::platform::macos::macos_bridge::SelectedMacOSPlatform::new();
        assert_eq!(
            runtime_gui_mode_for(&selected),
            RuntimeGuiMode::NativeInteractive,
            "the backend create_native_platform constructs on macOS bootstraps NSApplication and \
             pumps its run loop, so it must be reported interactive"
        );
    }

    #[cfg(all(target_os = "windows", not(feature = "harmony")))]
    {
        let platform = crate::platform::windows::WindowsPlatform::new();
        assert_eq!(runtime_gui_mode_for(&platform), RuntimeGuiMode::NativeInteractive);
    }
}

/// Every backend that **declares** `typed_widget_trigger` must actually deliver a trigger.
///
/// # The defect this pins
///
/// `PlatformCapabilities::typed_widget_trigger` was `true` on every backend — it is the one flag
/// the trait default already sets, on the reasoning that the library implements it rather than the
/// host. The reasoning is right about *why* the capability can exist and wrong about whether a
/// given backend **wired it up**: the implementation is two one-line delegations to the shared
/// `BackendState` queue, and six backends wrote them while `linux`, `macos`, `macos_objc2` and
/// `wasm` did not. Each of those four answered the trait defaults (`None` / `false`) while
/// claiming the flag.
///
/// It is host-visible, not theoretical: `NativeControlBackend` forwards both methods straight to
/// `get_platform()` (`control_backend/native.rs`), so on a GTK/cocoa/objc2 desktop build an
/// injected trigger was accepted by the API and then silently dropped.
///
/// # Why this is asserted over the *real* backends and not just the stub
///
/// `consistency_typed_widget_trigger_roundtrip` already covers `StubPlatform`, and it passed
/// throughout — because the stub is one of the six that delegate. A test that only exercises the
/// backend which happens to be correct is exactly how four others kept the flag without the
/// methods, so this one builds each backend this host can construct and asks **them**.
///
/// # What it asserts, in order
///
/// The flag, then the round-trip, then that the two FIFO views share one queue. The middle step is
/// the one that would have failed: `inject` returning `false` is a refusal, so a backend missing
/// the delegation fails on `assert!` rather than silently passing on a `None` comparison.
#[test]
fn a_declared_typed_trigger_capability_is_backed_by_the_queue_that_delivers_it() {
    use crate::platform::PlatformCapabilities;

    /// `name` is only for the failure message; the backend is the subject.
    fn assert_delivers(name: &str, platform: &dyn Platform) {
        let caps: PlatformCapabilities = platform.capabilities();
        if !caps.typed_widget_trigger {
            // Under-claiming is honest and out of scope: the backend is saying it has no queue.
            return;
        }
        let window = platform.create_window("trigger-probe", 0, 0, 100, 100);
        assert_ne!(window, 0, "{name}: could not create the trigger probe window");
        assert!(
            platform.inject_widget_trigger_event(window, WidgetTriggerKind::Clicked),
            "{name}: declares `typed_widget_trigger: true` but `inject_widget_trigger_event` \
             refused a window it just created, so the flag promises a queue this backend does \
             not delegate to"
        );
        assert_eq!(
            platform.poll_widget_trigger_event(),
            Some(WidgetTriggerEvent { widget_id: window, kind: WidgetTriggerKind::Clicked }),
            "{name}: the injected event must come back out of the typed view"
        );
        assert_eq!(
            platform.poll_widget_triggered(),
            None,
            "{name}: and both views must be one queue, so the typed poll already consumed it"
        );
        assert!(platform.destroy_widget(window), "{name}: failed to destroy the probe window");
    }

    // The always-constructible one, so the assertions themselves are never vacuous.
    assert_delivers("stub", &StubPlatform::new("trigger-stub", PlatformFamily::Desktop));
    #[cfg(feature = "mobile-api")]
    assert_delivers("mobile", &crate::platform::mobile::AndroidMobilePlatform::new());

    // The real backend this host compiles in, if any. Each arm repeats the module's own gate,
    // because a backend that is not compiled in cannot be constructed and must not be pretended.
    #[cfg(unix_desktop)]
    assert_delivers("linux", &crate::platform::linux::LinuxPlatform::new());
    #[cfg(all(unix_desktop, feature = "wayland-native"))]
    assert_delivers("wayland", &crate::platform::wayland::WaylandPlatform::new());
    #[cfg(all(target_os = "macos", feature = "cocoa-legacy"))]
    assert_delivers("cocoa", &crate::platform::macos::MacOSPlatform::default());
    #[cfg(any(feature = "macos", feature = "cocoa-legacy"))]
    assert_delivers("macos-objc2", &crate::platform::macos_objc2::MacOSObjc2Platform::default());
    #[cfg(target_os = "windows")]
    assert_delivers("windows", &crate::platform::windows::WindowsPlatform::new());
    #[cfg(feature = "wasm")]
    assert_delivers("wasm", &crate::platform::wasm::WasmPlatform::default());
    #[cfg(feature = "harmony")]
    assert_delivers("harmony", &crate::platform::harmony::HarmonyPlatform::new());
    #[cfg(target_os = "android")]
    assert_delivers("android", &crate::platform::android::AndroidPlatform::new());
    assert_delivers("ios", &crate::platform::ios::IosMobilePlatform::new());
}

/// A backend's capability flags must agree with the methods those flags promise.
///
/// # Why the earlier flag fixes needed this and did not have it
///
/// Six backends were corrected by hand across two rounds, each time by a reader noticing that a
/// flag's method was missing. Nothing prevented the next one, and the two closest calls are
/// instructive because both were *individually correct changes*:
///
/// * `macos`'s `dpi_scaling` was corrected to `false` (right — it never overrides
///   `dpi_scale_factor`), and `runtime_gui_mode_for` was reading that flag as evidence of "can open
///   a window" — so the real, window-opening cocoa backend started answering `PreviewOrStub`.
/// * `wayland` kept `ime: true` and `accessibility: true` for longer than any other backend, masked
///   by the fact that it *did* override `dpi_scale_factor` — one honest flag beside two dishonest
///   ones reads as a backend that checked.
///
/// Both are the same failure: a flag and its method are two statements about one fact, and only
/// the method is checked by the compiler. This test states the relation for every backend this host
/// can construct, so a flag cannot drift from its method without a failure naming the pair.
///
/// # Why the direction is one-way
///
/// The assertions are `flag implies method`. They deliberately do **not** assert the converse: a
/// backend that implements a method and reports `false` is *under*-claiming, which the trait's own
/// documentation calls the direction a default must err. Asserting both would make the honest
/// default idiom unrepresentable and would fail a backend for being cautious.
#[test]
fn capability_flags_agree_with_the_methods_they_promise() {
    use crate::platform::PlatformCapabilities;

    fn assert_agrees(name: &str, platform: &dyn Platform) {
        let caps: PlatformCapabilities = platform.capabilities();
        if caps.ime {
            assert!(
                platform.ime_bridge().is_some(),
                "{name}: claims `ime: true` but `ime_bridge()` answers None, so the flag \
                 promises an input-method client that does not exist"
            );
        }
        if caps.accessibility {
            assert!(
                platform.accessibility_bridge().is_some(),
                "{name}: claims `accessibility: true` but `accessibility_bridge()` answers None"
            );
        }
        if caps.clipboard {
            // `clipboard` is the one flag whose promise is a *backend* rather than a bridge, and
            // it is the flag a host reads before offering a paste action. A backend that reports
            // it while `clipboard_backend()` answers `None` would leave the host with no clipboard
            // to call — the same false-claim shape the two checks above exist for. (The reverse
            // direction stays unchecked here, per this test's rule: a backend that answers `None`
            // while reporting `false` is under-claiming, which is the honest side to err on.)
            assert!(
                platform.clipboard_backend().is_some(),
                "{name}: claims `clipboard: true` but `clipboard_backend()` answers None, so the \
                 flag promises a host clipboard this backend cannot hand out"
            );
        }
        if caps.dpi_scaling {
            // Not asserted for `dpi_scaling: true` — plenty of honest backends report the flag
            // while `dpi_scale_factor()` happens to be `1.0` on this host (an unscaled display is
            // still a scaled-capable backend). What is *not* honest is `true` with no override at
            // all, which is a compile-time fact the source gate checks
            // (`check_capability_flags_match_their_methods.sh`); here the runtime value is only
            // required to be a usable number rather than a NaN or a negative scale.
            let scale = platform.dpi_scale_factor();
            assert!(
                scale.is_finite() && scale > 0.0,
                "{name}: claims `dpi_scaling: true` but reports a scale of {scale}, which no \
                 layout can use"
            );
        }
    }

    assert_agrees("stub", &StubPlatform::new("flags-stub", PlatformFamily::Desktop));

    #[cfg(unix_desktop)]
    assert_agrees("linux", &crate::platform::linux::LinuxPlatform::new());
    #[cfg(all(unix_desktop, feature = "wayland-native"))]
    assert_agrees("wayland", &crate::platform::wayland::WaylandPlatform::new());
    #[cfg(all(target_os = "macos", feature = "cocoa-legacy"))]
    assert_agrees("cocoa", &crate::platform::macos::MacOSPlatform::default());
    #[cfg(any(feature = "macos", feature = "cocoa-legacy"))]
    assert_agrees("macos-objc2", &crate::platform::macos_objc2::MacOSObjc2Platform::default());
    #[cfg(target_os = "windows")]
    assert_agrees("windows", &crate::platform::windows::WindowsPlatform::new());
    #[cfg(feature = "wasm")]
    assert_agrees("wasm", &crate::platform::wasm::WasmPlatform::default());
    #[cfg(feature = "harmony")]
    assert_agrees("harmony", &crate::platform::harmony::HarmonyPlatform::new());
    #[cfg(target_os = "android")]
    assert_agrees("android", &crate::platform::android::AndroidPlatform::new());
    assert_agrees("ios", &crate::platform::ios::IosMobilePlatform::new());
}

#[cfg(all(unix_desktop, not(feature = "gtk-native"), not(feature = "linux-a11y")))]
#[test]
fn linux_capabilities_do_not_claim_disabled_native_ime_or_accessibility() {
    let platform = crate::platform::linux::LinuxPlatform::new();
    let caps = platform.capabilities();
    assert_eq!(
        (caps.ime, caps.accessibility),
        (false, false),
        "state-only IME and accessibility are not host integrations"
    );
    assert!(platform.ime_bridge().is_none());
    assert!(platform.accessibility_bridge().is_none());
}

// The staged-loop tests below are the only users of these helpers; the gate is theirs, so a
// profile that cannot stage them (a stripped or non-native device profile) does not compile dead
// scaffolding.
#[cfg(not(any(
    alloc_frugal,
    embedded_surface,
    feature = "tablet",
    feature = "mobile",
    feature = "harmony",
    target_env = "ohos"
)))]
use crate::compat::atomic::{AtomicBool, Ordering};

/// A loop that ticks until it is asked to stop.
#[cfg(not(any(
    alloc_frugal,
    embedded_surface,
    feature = "tablet",
    feature = "mobile",
    feature = "harmony",
    target_env = "ohos"
)))]
struct LoopingPlatform {
    /// Set by the loop thread once its first frame has been driven.
    ticking: AtomicBool,
    /// The loop's own exit condition, as every polling backend here has.
    running: AtomicBool,
}

#[cfg(not(any(
    alloc_frugal,
    embedded_surface,
    feature = "tablet",
    feature = "mobile",
    feature = "harmony",
    target_env = "ohos"
)))]
impl LoopingPlatform {
    const fn new() -> Self {
        Self { ticking: AtomicBool::new(false), running: AtomicBool::new(false) }
    }
}

#[cfg(not(any(
    alloc_frugal,
    embedded_surface,
    feature = "tablet",
    feature = "mobile",
    feature = "harmony",
    target_env = "ohos"
)))]
impl Platform for LoopingPlatform {
    fn as_any(&self) -> &dyn core::any::Any {
        self
    }
    fn backend_name(&self) -> &'static str {
        "looping-test-backend"
    }
    fn family(&self) -> PlatformFamily {
        PlatformFamily::Desktop
    }
    fn init(&self) {}
    fn run(&self) {
        let Some(session) = crate::platform::main_thread::begin_session(&self.running) else {
            panic!("test loop is already running");
        };
        while self.running.load(Ordering::SeqCst) {
            if !session.is_current() {
                break;
            }
            // One frame, on the loop's own thread — which is where the stop request is read.
            crate::drive_frame(1);
            self.ticking.store(true, Ordering::SeqCst);
            std::thread::yield_now();
        }
    }
    fn quit(&self) -> bool {
        crate::platform::main_thread::end_session(&self.running);
        true
    }
    fn create_window(&self, _t: &str, _x: i32, _y: i32, _w: u32, _h: u32) -> ObjectId {
        0
    }
}

/// A backend whose `quit` refuses off-thread, like a main-thread-only toolkit.
///
/// The cross-thread stop test stages the "request recorded, loop's own frame performs the stop"
/// seam. It used to rely on the host's default backend refusing an off-thread `quit`, which is
/// true for AppKit/GTK but not for Windows: `WindowsPlatform::quit` clears its own loop flag and
/// wakes the pump from any thread and therefore answers `true`, so the request was never recorded
/// and this staged loop never stopped. Installing an explicit refusing backend on the watcher
/// thread tests the seam itself on every desktop host.
#[cfg(not(any(
    alloc_frugal,
    embedded_surface,
    feature = "tablet",
    feature = "mobile",
    feature = "harmony",
    target_env = "ohos"
)))]
struct MainThreadOnlyQuitPlatform;

#[cfg(not(any(
    alloc_frugal,
    embedded_surface,
    feature = "tablet",
    feature = "mobile",
    feature = "harmony",
    target_env = "ohos"
)))]
impl Platform for MainThreadOnlyQuitPlatform {
    fn as_any(&self) -> &dyn core::any::Any {
        self
    }
    fn backend_name(&self) -> &'static str {
        "main-thread-only-quit-test"
    }
    fn family(&self) -> PlatformFamily {
        PlatformFamily::Desktop
    }
    fn init(&self) {}
    fn run(&self) {}
    fn quit(&self) -> bool {
        false
    }
    fn create_window(&self, _t: &str, _x: i32, _y: i32, _w: u32, _h: u32) -> ObjectId {
        0
    }
}

/// Serializes the tests that drive a real loop against the process-global seams.
///
/// [`crate::platform::stop`]'s request flag and [`crate::platform::main_thread`]'s queue are
/// process-wide by design, so two loops running at once drain each other's requests and queued
/// work — one test's `quit`/`schedule_on_main` can stop or run inside the other's loop, which is a
/// cross-test race rather than a defect in either seam. The guard is owned by `platform::stop`
/// (see [`crate::platform::stop::TEST_SEAM_SERIAL`]) so that the stop flag's own unit tests take
/// the **same** lock; a per-module guard left them able to leave a pending request behind, which
/// ended this test's loop at its first frame.
#[cfg(not(any(
    alloc_frugal,
    embedded_surface,
    feature = "tablet",
    feature = "mobile",
    feature = "harmony",
    target_env = "ohos"
)))]
fn loop_seam_serial_guard() -> std::sync::MutexGuard<'static, ()> {
    crate::platform::stop::TEST_SEAM_SERIAL.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(not(any(
    alloc_frugal,
    embedded_surface,
    feature = "tablet",
    feature = "mobile",
    feature = "harmony",
    target_env = "ohos"
)))]
#[test]
fn a_refused_stop_keeps_the_request_and_queued_work() {
    let _serial = loop_seam_serial_guard();
    crate::platform::main_thread::clear_on_loop_thread();
    crate::platform::stop::take();
    let running = AtomicBool::new(false);
    let session = crate::platform::main_thread::begin_session(&running).expect("session starts");
    let ran = std::sync::Arc::new(AtomicBool::new(false));
    let flag = std::sync::Arc::clone(&ran);
    crate::platform::main_thread::schedule_in(std::time::Duration::ZERO, move || {
        flag.store(true, Ordering::SeqCst);
    });
    crate::platform::stop::request();
    static REFUSING: MainThreadOnlyQuitPlatform = MainThreadOnlyQuitPlatform;
    crate::platform::with_platform(&REFUSING, crate::platform::stop::honour_request_on_loop_thread);
    assert!(crate::platform::stop::is_requested(), "refusal must keep the request");
    assert!(running.load(Ordering::SeqCst), "refusal must keep the session running");
    crate::platform::main_thread::run_due_on_loop_thread();
    assert!(ran.load(Ordering::SeqCst), "refusal must not cancel queued work");
    crate::platform::stop::take();
    drop(session);
}

/// A stop request from a thread that does not own the loop must end the session.
///
/// # The shape this stages
///
/// A host that is not the loop's driver — a smoke test, CI, a scripted demo — runs `run()` on one
/// thread and decides on another that the session has gone on long enough. No toolkit accepts a
/// stop from that second thread, so before [`crate::platform::stop`] the request could only be
/// *reported* as undeliverable (which is what the round that added the `bool` to `quit` did) and
/// the host's only remaining exit was `std::process::exit`, indistinguishable from a killed
/// process.
///
/// # Why the loop is a double rather than a real backend
///
/// The mechanism under test *is* the loop's own frame tick: the request is read by the thread that
/// owns the loop. A real backend stages that only on the host that has it (and the stub's `run`
/// returns immediately, so it has no loop at all), which would make this test either
/// host-dependent or an assertion about a loop that does not exist. The double is the minimum a
/// backend needs for the request to have a reader: a loop that drives frames and stops when asked.
/// The real-toolkit run is `examples/probe_cross_thread_quit.rs`, which stages the same shape on a
/// live GTK session.
///
/// # Why this is staged only in a profile with a native-toolkit default backend
///
/// The seam here is `quit()` → the **process-default** backend cannot perform the stop off-thread →
/// the request is recorded → the loop's own frame tick reads it. Only a native-toolkit backend
/// answers `false` at that middle step. A state backend (and `StubPlatform`) answers `true` —
/// correctly, because the loop *it* drives is its own — so no request is recorded and the staged
/// loop is never signalled. Rather than sniff a backend name, the profiles that resolve to a
/// state/stub default are named: `mini` (`alloc_frugal`), `embedded` (`embedded_surface`),
/// `tablet` and `mobile` build no native shell, and `harmony` (or an OpenHarmony target) installs
/// `HarmonyPlatform` on **every** host — its state backend stops its own loop from any thread, so
/// it answers `true` at that middle step exactly like the two profiles above. Without the
/// `harmony` exclusion this test ran under `--features full` on a desktop host, `crate::platform::
/// quit()` stopped the *harmony* backend instead of the staged one, and the staged loop spun
/// forever — which then stole the process-wide trigger queue from `widget::runtime`'s frame tests.
/// `desktop` stages it, and so does `examples/probe_cross_thread_quit.rs` on a live GTK session.
#[cfg(not(any(
    alloc_frugal,
    embedded_surface,
    feature = "tablet",
    feature = "mobile",
    feature = "harmony",
    target_env = "ohos"
)))]
#[test]
fn a_request_from_another_thread_ends_a_running_loop() {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    // Held for the whole test: see [`loop_seam_serial_guard`].
    let _serial = loop_seam_serial_guard();

    static LOOP_PLATFORM: LoopingPlatform = LoopingPlatform::new();
    static OFF_THREAD_REFUSING: MainThreadOnlyQuitPlatform = MainThreadOnlyQuitPlatform;

    let loop_thread = std::thread::spawn(|| {
        crate::platform::with_platform(&LOOP_PLATFORM, || crate::platform::get_platform().run())
    });

    // The request has a reader only once the loop has ticked. Waiting on the *loop's own* flag
    // rather than the process-wide one is what keeps this deterministic: another test in this
    // binary may have run a loop already, and that must not let this one skip its own wait.
    let deadline = Instant::now() + Duration::from_secs(10);
    while !LOOP_PLATFORM.ticking.load(Ordering::SeqCst) {
        assert!(
            Instant::now() < deadline,
            "the loop never reached its first frame, so nothing could read a request"
        );
        std::thread::sleep(Duration::from_millis(1));
    }

    // The request, from *this* thread — not the loop's. The refusing backend stages a
    // main-thread-only toolkit explicitly: Windows' default backend really can stop its loop
    // from any thread and answers `true`, which would bypass the request this test exercises.
    assert!(
        crate::platform::with_platform(&OFF_THREAD_REFUSING, crate::platform::quit),
        "a running loop reads the request at its next frame, so this must answer `true`; \
         answering `false` tells a host its session will not end, and it will kill the process"
    );

    // ... and the loop must really end, not merely be asked to. `join` has no deadline, so a
    // thread that returns is reported through a channel and *that* wait is the bounded one.
    let (returned_tx, returned_rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = loop_thread.join();
        let _ = returned_tx.send(());
    });
    assert!(
        returned_rx.recv_timeout(Duration::from_secs(10)).is_ok(),
        "the loop was asked to stop and did not return, which is the defect this test exists for"
    );
    assert!(
        !LOOP_PLATFORM.running.load(Ordering::SeqCst),
        "the loop returned but its exit condition is still set, so something else ended it"
    );
}

/// Work handed over from another thread must run on the loop's own thread.
///
/// The feedback's second suggestion for ending a session from a non-driver host: instead of asking
/// the loop to stop, a host arranges *what* happens on the loop, at a time of its choosing — the
/// same shape a smoke test's "quit in 500 ms" has, and the shape a status-line refresh needs.
///
/// What is asserted is the two things a host cannot check for itself: the callback ran on the
/// thread that owns the loop (a toolkit may only be touched there), and the call reported that a
/// loop would run it. The delay is a lower bound by contract, so the test asserts "not before"
/// rather than a precise instant.
///
/// Gated with [`a_request_from_another_thread_ends_a_running_loop`]: it stages the same
/// \"process-default backend records the request\" step.
#[cfg(not(any(
    alloc_frugal,
    embedded_surface,
    feature = "tablet",
    feature = "mobile",
    feature = "harmony",
    target_env = "ohos"
)))]
#[test]
fn work_scheduled_from_another_thread_runs_on_the_loops_thread() {
    use std::sync::atomic::AtomicU64;
    use std::time::{Duration, Instant};

    // Held for the whole test: see [`loop_seam_serial_guard`].
    let _serial = loop_seam_serial_guard();

    static LOOP_PLATFORM: LoopingPlatform = LoopingPlatform::new();
    /// Set by the callback, with the elapsed time it observed when it ran.
    static RAN_ON: AtomicU64 = AtomicU64::new(0);
    static RAN: AtomicBool = AtomicBool::new(false);
    /// Set by the loop thread, so the callback's own thread can be compared with it.
    static LOOP_THREAD: AtomicU64 = AtomicU64::new(0);

    const DELAY_MS: u64 = 120;

    let loop_thread = std::thread::spawn(|| {
        crate::platform::with_platform(&LOOP_PLATFORM, || {
            // Recorded from the loop's own thread, before any frame: what the callback compares
            // itself against.
            LOOP_THREAD.store(thread_id_as_u64(), Ordering::SeqCst);
            crate::platform::get_platform().run();
        })
    });

    // Wait for the first frame, so the queue has a reader (and so "not before the delay" is a
    // statement about a loop that is really running).
    let deadline = Instant::now() + Duration::from_secs(10);
    while !LOOP_PLATFORM.ticking.load(Ordering::SeqCst) {
        assert!(Instant::now() < deadline, "the loop never reached its first frame");
        std::thread::sleep(Duration::from_millis(1));
    }

    let scheduled = crate::schedule_on_main(Duration::from_millis(DELAY_MS), || {
        RAN_ON.store(thread_id_as_u64(), Ordering::SeqCst);
        RAN.store(true, Ordering::SeqCst);
        // The callback asks the loop to stop, which is the whole point of being on its thread:
        // `quit` performs the backend's own stop from here.
        let _ = crate::platform::get_platform().quit();
    });
    assert!(
        scheduled,
        "a running loop reads the queue at its next frame, so this must answer `true`"
    );

    let asked_at = Instant::now();
    let (returned_tx, returned_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = loop_thread.join();
        let _ = returned_tx.send(());
    });
    assert!(
        returned_rx.recv_timeout(Duration::from_secs(10)).is_ok(),
        "the loop must return once the scheduled callback stopped it"
    );
    let after = asked_at.elapsed();

    assert!(RAN.load(Ordering::SeqCst), "the scheduled work never ran");
    assert_eq!(
        RAN_ON.load(Ordering::SeqCst),
        LOOP_THREAD.load(Ordering::SeqCst),
        "the work ran on a thread that does not own the loop, so a toolkit call inside it would \
         be a cross-thread call"
    );
    assert!(
        after >= Duration::from_millis(DELAY_MS),
        "the work ran before its deadline ({after:?} < {DELAY_MS} ms)"
    );
    assert!(
        !LOOP_PLATFORM.running.load(Ordering::SeqCst),
        "the loop is still marked as running, so the callback did not stop it"
    );
}

/// The running thread's id as a number, for comparison across threads in the tests above.
///
/// `ThreadId` itself is not comparable across allocations by value in a `static`, and the tests
/// above only need "same thread or not".
#[cfg(not(any(
    alloc_frugal,
    embedded_surface,
    feature = "tablet",
    feature = "mobile",
    feature = "harmony",
    target_env = "ohos"
)))]
fn thread_id_as_u64() -> u64 {
    // `ThreadId`'s `Debug` form is the only stable accessor (`as_u64` is unstable), and it is
    // unique per thread for the process's lifetime, which is all this comparison needs.
    format!("{:?}", std::thread::current().id())
        .rsplit_once('(')
        .and_then(|(_, tail)| tail.trim_end_matches(')').parse().ok())
        .unwrap_or(0)
}

/// A backend that offers the synchronous picker but has no filter control.
///
/// The point of the type is the missing `choose_path_with_filters` override: it must inherit the
/// trait default, which is the pass-through surface P-203 asked for. Everything it does not test
/// is forwarded to `StubPlatform`, so the four required methods have real bodies rather than
/// placeholders.
struct PickerWithoutFilters {
    inner: StubPlatform,
}

impl PickerWithoutFilters {
    fn new() -> Self {
        Self { inner: StubPlatform::new("picker-without-filters", PlatformFamily::Desktop) }
    }
}

impl Platform for PickerWithoutFilters {
    fn backend_name(&self) -> &'static str {
        self.inner.backend_name()
    }
    fn family(&self) -> PlatformFamily {
        self.inner.family()
    }
    fn init(&self) {
        self.inner.init();
    }
    fn run(&self) {
        self.inner.run();
    }
    fn quit(&self) -> bool {
        self.inner.quit()
    }
    fn create_window(&self, title: &str, x: i32, y: i32, width: u32, height: u32) -> ObjectId {
        self.inner.create_window(title, x, y, width, height)
    }
    fn choose_path(
        &self,
        purpose: crate::platform::PathPurpose,
        title: &str,
    ) -> Result<Option<std::path::PathBuf>, crate::platform::PathPickerError> {
        assert!(
            matches!(purpose, crate::platform::PathPurpose::OpenFile),
            "the delegation must carry the purpose through unchanged"
        );
        assert_eq!(title, "choose", "the delegation must carry the title through unchanged");
        Ok(Some(std::path::PathBuf::from("/tmp/chosen.txt")))
    }
}

/// The filter-aware call must reach a backend's own picker even when it cannot express filters.
///
/// This is the contract that makes the new surface additive: a backend that never opted in keeps
/// answering through `choose_path`, so adding filters to the call cannot turn a working picker into
/// an `Unsupported`. An empty filter list is the same request, not an error case.
#[test]
fn the_filter_variant_delegates_to_choose_path_by_default() {
    use crate::compat::{String, Vec};
    use crate::platform::{PathFilter, PathPurpose};

    let backend = PickerWithoutFilters::new();
    let filters = [PathFilter {
        description: String::from("Images"),
        extensions: Vec::from([String::from("png"), String::from("jpg")]),
    }];
    assert_eq!(
        backend.choose_path_with_filters(PathPurpose::OpenFile, "choose", &filters),
        Ok(Some(std::path::PathBuf::from("/tmp/chosen.txt"))),
        "the default must forward to the backend's own picker, not answer Unsupported"
    );
    assert_eq!(
        backend.choose_path_with_filters(PathPurpose::OpenFile, "choose", &[]),
        Ok(Some(std::path::PathBuf::from("/tmp/chosen.txt"))),
        "an empty filter list is the same request as choose_path"
    );
}

/// A backend with no picker keeps reporting `Unsupported` through the filter-aware call.
///
/// The second half of the delegation contract: a filter list does not make a missing picker
/// appear, so the flag/method agreement [`PlatformCapabilities::file_dialog`] documents still
/// holds for the new entry point.
#[test]
fn the_filter_variant_reports_unsupported_when_there_is_no_picker() {
    use crate::platform::{PathPickerError, PathPurpose};

    let stub = StubPlatform::new("no-picker", PlatformFamily::Desktop);
    assert_eq!(
        stub.choose_path_with_filters(PathPurpose::OpenFile, "choose", &[]),
        Err(PathPickerError::Unsupported)
    );
}

/// The screen-sampling contract answers "cannot read this pixel" by default (SP-119).
///
/// A backend that never bound a sampling API must say so, so an eyedropper falls back to its own
/// painted surface instead of being handed a colour that no pixel on screen has. The stub backend
/// stands in for such a backend here: it has no screen at all.
#[test]
fn screen_sampling_reports_an_honest_absence_by_default() {
    let stub = StubPlatform::new("no-screen", PlatformFamily::Desktop);
    assert_eq!(
        stub.global_pointer_position(),
        None,
        "a backend with no global pointer must not invent a position"
    );
    assert_eq!(
        stub.sample_screen_color(crate::core::Point::new(3, 4)),
        None,
        "a backend that cannot sample must answer None, not black"
    );
}
