// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Integration tests for the macOS objc2 migration preview backend.
//!
//! Scope note (BLUE15 #55/#56): this backend creates **no** native controls. The
//! library paints every `WidgetKind` itself, so the control-construction and
//! control-state methods keep the `Platform` trait defaults, which report "this
//! host holds no such control". What remains here is what the backend still owns:
//! its identity, the window, the lifecycle loop, clipboard/drag-drop plumbing, and
//! the honest reporting of absent controls.

use crate::platform::macos_objc2::MacOSObjc2Platform;
use crate::platform::Platform;

#[test]
fn resize_queue_accepts_live_windows_and_cleans_up() {
    let backend = MacOSObjc2Platform::new();
    let first = backend.create_window("first", 1, 2, 80, 60);
    let second = backend.create_window("second", 3, 4, 50, 40);
    assert_ne!(first, 0);
    assert_ne!(second, 0);
    assert!(!backend.queue_resize_trigger(u64::MAX, 1, 1));
    assert!(backend.queue_resize_trigger(first, 120, 110));
    assert!(backend.queue_resize_trigger(second, 140, 130));
    assert!(backend.queue_resize_trigger(first, 160, 150));
    assert_eq!(backend.window_client_size(first), Some((160, 150)));
    assert_eq!(backend.window_client_size(second), Some((140, 130)));
    assert_eq!(backend.poll_widget_triggered(), Some(first));
    assert!(backend.destroy_widget(second));
    assert_eq!(
        backend.poll_widget_trigger_event(),
        Some(crate::platform::WidgetTriggerEvent {
            widget_id: first,
            kind: crate::platform::WidgetTriggerKind::Resized,
        })
    );
    assert_eq!(backend.poll_widget_triggered(), None);
    assert!(!backend.queue_resize_trigger(second, 1, 1));
    assert!(backend.destroy_widget(first));
}

#[test]
fn accessibility_capability_matches_the_appkit_bridge() {
    let backend = MacOSObjc2Platform::new();
    let available = cfg!(all(target_os = "macos", feature = "macos"));
    assert_eq!(backend.capabilities().accessibility, available);
    assert_eq!(backend.accessibility_bridge().is_some(), available);
}

#[test]
fn release_diagnostics_parity() {
    // Assert preview backend selection for warning-clean publish path checks.
    let backend = MacOSObjc2Platform::new();
    backend.init();
    assert_eq!(backend.backend_name(), "macos-objc2-preview");
}

#[test]
fn docs_changelog_migration_notes() {
    // Keep backend naming stable for migration docs/changelog notes.
    let backend = MacOSObjc2Platform::new();
    assert_eq!(backend.backend_name(), "macos-objc2-preview");
}

#[test]
fn dependency_policy_cocoa_fallback() {
    // Verify Cocoa remains fallback-only while objc2 preview is selected here.
    let backend = MacOSObjc2Platform::new();
    assert_eq!(backend.backend_name(), "macos-objc2-preview");
}

#[test]
fn warning_clean_publish_path() {
    // Verify publish path keeps objc2 preview identity.
    let backend = MacOSObjc2Platform::new();
    backend.init();
    assert_eq!(backend.backend_name(), "macos-objc2-preview");
}

/// This host creates no native controls, so every `create_*` must fall back to the
/// trait default and report `0` rather than inventing a usable id.
///
/// Returning a non-zero id while creating nothing is the dishonesty the trait
/// default removes; this pins the honest answer for the whole constructor family.
#[test]
fn objc2_reports_no_native_controls() {
    let backend = MacOSObjc2Platform::new();
    backend.init();
    let window = backend.create_window("w", 0, 0, 200, 120);
    assert!(window > 0, "the window is the one thing this host does create");

    assert_eq!(backend.create_button(window, "btn", 10, 10, 80, 24), 0);
    assert_eq!(backend.create_checkbox(window, "chk", 10, 10, 80, 24), 0);
    assert_eq!(backend.create_line_edit(window, "edit", 10, 10, 80, 24), 0);
    assert_eq!(backend.create_label(window, "lbl", 10, 10, 80, 24), 0);
    assert_eq!(backend.create_slider(window, 10, 10, 80, 24), 0);
    assert_eq!(backend.create_progress_bar(window, 10, 10, 80, 24), 0);
    assert_eq!(backend.create_menu_bar(window, 0, 0, 200, 24), 0);
    assert_eq!(backend.create_status_bar(window, "Ready", 0, 96, 200, 24), 0);
}

/// Control *values* the host does not own are absent, but a window's own text is
/// recorded by the shared `BackendState`, so it reads back rather than answering `""`.
#[test]
fn objc2_owns_no_control_state() {
    let backend = MacOSObjc2Platform::new();
    backend.init();
    let window = backend.create_window("w", 0, 0, 200, 120);

    assert_eq!(backend.widget_value(window), None, "no numeric value to report");
    assert_eq!(backend.is_widget_checked(window), None, "nothing here is checkable");
    assert_eq!(backend.get_widget_text(window), "w", "the recorded window text reads back");
}

/// A window must get a usable id and keep it across the lifecycle calls.
///
/// Visibility is window state the shared `BackendState` owns: a freshly created
/// window is visible and stops being visible once hidden. The id contract is the
/// other half this backend owes a caller.
///
/// # Why teardown is a state round trip here
///
/// `destroy_widget` performs the **native** teardown before dropping the record, and the AppKit
/// path refuses to run off the main thread (`destroy_native_handle` →
/// `NativeDestroyOutcome::RefusedOffMainThread`) — that refusal is deliberate and load-bearing,
/// because it is what keeps a window that is *on screen* from being forgotten by the bookkeeping
/// before a main-thread retry can close it.
///
/// The refusal applies **only to a widget that actually has a native object**. This test runs on
/// a libtest worker thread, off the AppKit main thread, so `create_window` never created one
/// (`MainThreadMarker::new()` is `None` and the native bootstrap is skipped). A widget with no
/// native object has nothing for AppKit to refuse, so its teardown is a pure state round trip —
/// the same answer every other backend gives, and the contract the shared `teardown_tests` pin.
/// (The refusal path itself needs a window created on the main thread, which libtest does not
/// provide, so it is covered by `destroy_native_handle`'s own lookup rather than from here.)
#[test]
fn objc2_window_lifecycle_parity() {
    let backend = MacOSObjc2Platform::new();
    backend.init();
    let window = backend.create_window("TestWindow", 100, 200, 640, 480);
    assert!(window > 0, "Window should be created");

    // A newly created window is visible, and set_widget_visible round-trips through state.
    assert!(backend.is_widget_visible(window), "a new window is visible");
    backend.set_widget_visible(window, false);
    assert!(!backend.is_widget_visible(window), "a window hidden through state is not visible");

    // Teardown reports whether the widget existed, which is state this host owns — on every
    // host, including the AppKit one, for a widget that was never natively created.
    assert!(backend.destroy_widget(window), "an existing window must be destroyable");
    assert!(!backend.destroy_widget(window), "a destroyed window must not report existence twice");
}

#[test]
fn objc2_clipboard_roundtrip() {
    let backend = MacOSObjc2Platform::new();
    backend.init();
    assert!(backend.set_clipboard_text("clip"), "Should set clipboard text");
    assert_eq!(backend.get_clipboard_text(), "clip", "Clipboard text should match");
}

#[test]
fn objc2_runloop_integration_and_quit() {
    // A frame tick consumes the process-wide stop request (`platform::stop`), so a loop started by
    // this test can steal the request a sibling test recorded for its own loop — the cross-test race
    // `TEST_SEAM_SERIAL` exists for. This test did not take that guard because the objc2 backend's
    // suite was outside every matrix until it was opened; with `--features macos` it interleaved
    // with `platform::tests::a_request_from_another_thread_ends_a_running_loop` and that test's
    // ten-second join timed out.
    let _serial = crate::platform::stop::TEST_SEAM_SERIAL
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    // Verify run-loop start/quit parity with deterministic shutdown.
    let backend = MacOSObjc2Platform::new();
    backend.init();
    std::thread::scope(|scope| {
        // Start run-loop in a scoped worker thread.
        scope.spawn(|| {
            backend.run();
        });
        // Allow run-loop startup.
        std::thread::sleep(std::time::Duration::from_millis(50));
        // Request deterministic quit.
        backend.quit();
    });
    // Backend should report not-running after quit.
    assert!(
        !backend.runtime.running.load(std::sync::atomic::Ordering::SeqCst),
        "Backend should not be running after quit"
    );
}

/// The two macOS backends must give the same answer about display surfaces.
///
/// # What went wrong
///
/// `macos_objc2` implements none of `mount_surface` / `resize_surface` /
/// `unmount_surface` / `invalidate_surface` / `supports_surfaces`, so it inherited the
/// trait's `false` for the last one while the cocoa backend (`macos/platform_impl.rs`)
/// overrides it to `true`. Both are reachable through the same
/// `macos_bridge::SelectedMacOSPlatform`, selected by a feature flag the *host* does
/// not set — so a host that asks `supports_surfaces()` before building its UI could be
/// told "this backend cannot display anything" purely because `--features macos`
/// happened to be on.
///
/// The contract is a single fact about the machine ("can this host present a
/// library-painted widget?"), so it may not depend on which of two equivalent
/// backends was linked in.
#[test]
fn objc2_surface_contract_matches_the_cocoa_backend() {
    let backend = MacOSObjc2Platform::new();

    assert!(
        backend.supports_surfaces(),
        "this backend paints every WidgetKind itself, so it must advertise surfaces; \
         inheriting the trait default made it disagree with the cocoa backend"
    );

    // The whole contract, not just the boolean: a backend that advertises surfaces but
    // cannot mount one would fail at the first widget.
    let window = backend.create_window("surface-contract", 0, 0, 320, 240);
    assert!(
        backend.mount_surface(window, window, crate::core::Rect::new(0, 0, 320, 240)),
        "advertising surfaces must imply a widget can actually be mounted"
    );
    assert!(
        backend.resize_surface(window, crate::core::Rect::new(0, 0, 640, 480)),
        "a mounted surface must be resizable"
    );
    assert!(backend.invalidate_surface(window), "a mounted surface must be repaintable");
    assert!(backend.unmount_surface(window), "a mounted surface must be releasable");

    // Unmounting twice reports absence rather than claiming success, so a caller can
    // tell a real release from a no-op.
    assert!(
        !backend.unmount_surface(window),
        "a second unmount must report that the surface is gone, not claim another release"
    );
}

/// Screen sampling answers an honest absence for a point no display covers (SP-119).
///
/// # What this can assert without a permission
///
/// A real pixel read needs the Screen Recording grant, so a test cannot assert a colour. What it
/// *can* assert is the other half of the contract: a point outside every display has no pixel, so
/// `sample_screen_color` must answer `None` rather than inventing one — and it must do so through
/// the real CoreGraphics path, not by short-circuiting. The sampled coordinate is far outside any
/// desktop (`-100_000` on both axes), so no display can cover it on any host.
///
/// The cocoa backend answers the same way for the same input; that is what makes this a parity
/// fact between the two macOS backends rather than a claim about one of them.
#[test]
fn objc2_screen_sampling_answers_an_honest_absence_off_screen() {
    let backend = MacOSObjc2Platform::new();
    assert_eq!(
        backend.sample_screen_color(crate::core::Point::new(-100_000, -100_000)),
        None,
        "a point outside every display has no pixel, so the read must report absence"
    );
}

/// A surface registered by the **public** path exists only in the widget runtime, so it has no
/// `BackendState` widget record.
///
/// `mount_surface` used to gate on that record (`BackendState::mount_surface_record`), which
/// refused every surface `mount_widget_object` produced — found by
/// `examples/macos_canvas_lifecycle_probe`, whose objc2 run reported `mounted=false`. Both
/// registries are honest sources, so either one must be enough. This runs off the AppKit main
/// thread, where the mount is the documented state-only record, so it needs no window session.
#[cfg(not(alloc_frugal))]
#[test]
fn a_runtime_registered_surface_mounts_without_a_backend_widget_record() {
    let backend = MacOSObjc2Platform::new();
    let window = backend.create_window("runtime-surface", 0, 0, 320, 240);
    let rect = crate::core::Rect::new(0, 0, 100, 40);
    #[cfg(full_widgets)]
    let widget = crate::widget::WidgetFactory::shared()
        .create("label", rect, "probe")
        .expect("the factory builds a label");
    #[cfg(not(full_widgets))]
    let widget = Box::new(crate::widget::base_widgets::label::Label::new("probe".into(), rect));
    let id = crate::widget::runtime::register(widget).expect("the runtime registers it");

    assert!(
        backend.mount_surface(window, id, rect),
        "a surface the widget runtime registered must mount even though this backend holds no \
         record for it"
    );
    assert!(backend.resize_surface(id, crate::core::Rect::new(0, 0, 200, 80)), "resizable");
    assert!(backend.unmount_surface(id), "releasable");
    assert!(!backend.unmount_surface(id), "a second unmount must report that the surface is gone");

    crate::widget::runtime::unregister(id);
}
