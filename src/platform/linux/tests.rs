// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Integration tests for the Linux (GTK) backend.
//!
//! Scope note (BLUE15 #55/#56): this backend creates **no** native controls. The
//! library paints every `WidgetKind` itself, so the control-construction and
//! control-state methods keep the `Platform` trait defaults, which report "this
//! host holds no such control". What remains here is what the backend still owns:
//! the window, the GTK lifecycle, clipboard, accessibility forwarding, and the
//! honest reporting of absent controls.
//!
//! # GTK threading constraint
//!
//! GTK 3 allows `gtk::init()` to succeed on exactly one thread per process and
//! aborts the process if a second thread tries to initialize it. The Rust test
//! harness runs each `#[test]` on its own worker thread, so running one GTK test
//! per function would either fail or segfault. All GTK-backed scenarios are
//! therefore exercised from a single `#[test]` function so GTK is initialized
//! once; the state-only assertions remain in separate tests because they never
//! touch GTK.
//!
//! When no display is available `gtk::init()` fails, and the combined test
//! falls back to asserting the honest state-backend contract instead of
//! pretending the native GTK path ran.

use crate::platform::linux::LinuxPlatform;
use crate::platform::Platform;

/// Initialize GTK on the current thread.
///
/// Returns `false` when no display is reachable, which selects the state-only
/// fallback path in the combined GTK test. Also returns `false` when GTK already
/// belongs to a **different** thread: `gtk::init()` aborts the process in that
/// case, and under the test harness (one worker thread per `#[test]`) that is a
/// reachable state. Reporting `false` then selects the same honest fallback, so the
/// test asserts the state-backend contract instead of crashing.
#[cfg(all(unix_desktop, feature = "gtk-native"))]
fn ensure_gtk() -> bool {
    use std::sync::{Mutex, OnceLock};

    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    let lock = LOCK.get_or_init(|| Mutex::new(()));
    let _guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());

    if gtk::is_initialized_main_thread() {
        return true;
    }
    if gtk::is_initialized() {
        return false;
    }
    gtk::init().is_ok()
}

/// The backend must expose the honest identity for the build it was compiled in.
///
/// Without `gtk-native` it never opens a native window, so reporting "gtk" would
/// be a lie; with it, the real toolkit is what drives the window.
#[cfg(not(all(unix_desktop, feature = "gtk-native")))]
#[test]
fn state_backend_reports_honest_name() {
    let backend = LinuxPlatform::new();
    backend.init();
    assert_eq!(backend.backend_name(), "linux-state-backend");
}

/// A window is the one thing this backend still constructs, and it must come back
/// with an id that survives the lifecycle calls.
#[cfg(not(all(unix_desktop, feature = "gtk-native")))]
#[test]
fn state_backend_window_lifecycle() {
    let backend = LinuxPlatform::new();
    backend.init();

    let window = backend.create_window("TestWindow", 50, 50, 400, 300);
    assert!(window > 0, "Window should be created");
    assert!(backend.destroy_widget(window), "an existing window must be destroyable");
    assert!(!backend.destroy_widget(window), "a destroyed window must not exist twice");
}

/// This host creates no native controls, so every `create_*` must fall back to the
/// trait default and report `0` rather than inventing a usable id.
///
/// Returning a non-zero id while creating nothing is the dishonesty the trait
/// default removes; this pins the honest answer for the whole constructor family.
#[cfg(not(all(unix_desktop, feature = "gtk-native")))]
#[test]
fn state_backend_reports_no_native_controls() {
    let backend = LinuxPlatform::new();
    backend.init();
    let window = backend.create_window("w", 0, 0, 400, 300);
    assert!(window > 0);

    // Round-2 containers.
    assert_eq!(backend.create_group_box(window, "g", 0, 0, 10, 10), 0);
    assert_eq!(backend.create_frame(window, 0, 0, 10, 10), 0);
    assert_eq!(backend.create_tab_widget(window, 0, 0, 10, 10), 0);
    assert_eq!(backend.create_splitter(window, 0, 0, 10, 10), 0);
    // Round-3 controls.
    assert_eq!(backend.create_toggle_button(window, "t", 0, 0, 10, 10), 0);
    assert_eq!(backend.create_calendar(window, 0, 0, 10, 10), 0);
    assert_eq!(backend.create_scroll_bar(window, 0, 0, 10, 10), 0);
    assert_eq!(backend.create_double_spin_box(window, 0, 0, 10, 10), 0);
    assert_eq!(backend.create_font_combo_box(window, 0, 0, 10, 10), 0);
    // Round-4 dialogs / popups / context menu.
    assert_eq!(backend.create_context_menu(window, 0, 0, 10, 10), 0);
    assert_eq!(backend.create_popup_window(window, "p", 0, 0, 10, 10), 0);
    assert_eq!(backend.create_dialog(window, "d", 0, 0, 10, 10), 0);
    assert_eq!(backend.create_input_dialog(window, 0, 0, 10, 10), 0);
    assert_eq!(backend.create_progress_dialog(window, 0, 0, 10, 10), 0);
    assert_eq!(backend.create_directory_dialog(window, "t", 0, 0, 10, 10), 0);
    // Round-5 pickers / busy indicator.
    assert_eq!(backend.create_date_picker(window, 0, 0, 10, 10), 0);
    assert_eq!(backend.create_time_picker(window, 0, 0, 10, 10), 0);
    assert_eq!(backend.create_date_time_picker(window, 0, 0, 10, 10), 0);
    assert_eq!(backend.create_activity_indicator(window, 0, 0, 10, 10), 0);
}

/// Control state belongs to the widget, so the trait defaults report absence
/// rather than a value invented by this backend.
#[cfg(not(all(unix_desktop, feature = "gtk-native")))]
#[test]
fn state_backend_owns_no_control_state() {
    let backend = LinuxPlatform::new();
    backend.init();
    let window = backend.create_window("w", 0, 0, 400, 300);

    assert_eq!(backend.widget_value(window), None, "no numeric value to report");
    assert_eq!(backend.is_widget_checked(window), None, "nothing here is checkable");
    assert!(!backend.is_widget_visible(window), "the host holds no control visibility");
}

/// The AT-SPI, clipboard and drop plumbing stay behind this backend even without
/// GTK, because those are Linux subsystems rather than GTK widgets.
#[cfg(not(all(unix_desktop, feature = "gtk-native")))]
#[test]
fn state_backend_linux_subsystems_still_forward() {
    let backend = LinuxPlatform::new();
    backend.init();

    // The clipboard keeps an in-process mirror when no display is reachable.
    assert!(backend.set_clipboard_text("linux_clip_test"));
    assert_eq!(backend.get_clipboard_text(), "linux_clip_test");

    // Accessibility forwarding works without GTK: the AT-SPI bridge is a
    // Linux-only (not gtk-gated) component.
    let window = backend.create_window("w", 0, 0, 400, 300);
    if let Some(bridge) = <LinuxPlatform as Platform>::accessibility_bridge(&backend) {
        let _ = bridge.accessibility_name(window);
    }
    assert_eq!(
        <LinuxPlatform as Platform>::accessibility_bridge(&backend).is_some(),
        cfg!(unix_desktop),
        "the AT-SPI bridge is available exactly on Linux"
    );
}

/// Exercise the full GTK-backed Linux backend from one thread.
///
/// Covers: window creation and teardown, the honest control contract, clipboard
/// round-trip through the real GDK display clipboard, and accessibility
/// forwarding.
#[cfg(all(unix_desktop, feature = "gtk-native"))]
#[test]
fn gtk_native_backend_lifecycle() {
    if !ensure_gtk() {
        let reason = if gtk::is_initialized() {
            "GTK was initialized on another thread"
        } else {
            "no usable GTK display"
        };
        assert!(
            std::env::var_os("RW_REQUIRE_GTK_NATIVE").is_none(),
            "native GTK was required, but initialization failed: {reason}"
        );
        eprintln!("SKIP(host-limited): gtk_native_backend_lifecycle ({reason})");

        // Honest fallback: GTK is not usable from this thread (no display, or the
        // toolkit already belongs to another thread). The backend still reports the
        // build it was compiled for — `backend_name()` is a compile-time fact, not a
        // statement that GTK initialized — so assert that build identity plus the
        // state-only behaviour that is actually observable here.
        let backend = LinuxPlatform::new();
        backend.init();
        assert_eq!(
            backend.backend_name(),
            "gtk",
            "the name reflects the compiled backend, which is the gtk build"
        );
        // No native window could be built, so the registry holds a state-only id.
        let window = backend.create_window("fallback", 0, 0, 200, 120);
        assert!(window > 0, "a state-only window id is still returned");
        assert_eq!(
            Platform::get_native_handle(&backend, window),
            None,
            "no native handle exists when GTK could not be initialized"
        );
        // A text write is still a record write here; the point is that the title path does not
        // reach for GTK off the toolkit's thread (P-205).
        assert!(backend.set_widget_text(window, "Renamed"));
        return;
    }

    eprintln!("RUN: gtk_native_backend_lifecycle (native GTK)");
    let backend = LinuxPlatform::new();
    backend.init();
    assert_eq!(backend.backend_name(), "gtk");

    // ── Window ──
    let window = backend.create_window("TestWindow", 50, 50, 400, 300);
    assert!(window > 0, "Window should be created");

    // ── Window title (P-205) ──
    //
    // `WindowHandle::set_title` routes through `set_widget_text`, so the GTK toplevel's title must
    // change with the record. Before this override the write updated only the in-process record
    // and the title bar kept the string passed to `create_window` for the window's whole life.
    assert!(backend.set_widget_text(window, "Renamed"), "an existing window accepts a text write");
    {
        use crate::core::MutexExt;
        use gtk::prelude::*;
        let native = backend.native.lock_guard();
        let title = native.windows.get(&window).and_then(|window| window.title());
        assert_eq!(
            title.as_deref(),
            Some("Renamed"),
            "the native title bar must follow the state write, not only the record"
        );
    }

    // ── DPI follows the pointer's monitor (P-207) ──
    //
    // The reported scale must be GDK's scale for the monitor a new window would open on — the one
    // under the pointer, or the primary when the pointer is outside every monitor — rather than
    // the first monitor in the enumeration, which is what the code read while its doc said
    // otherwise.
    if let Some(display) = gtk::gdk::Display::default() {
        use gtk::prelude::*;
        let pointer_monitor =
            display.default_seat().and_then(|seat| seat.pointer()).and_then(|pointer| {
                let (_, x, y) = pointer.position();
                display.monitor_at_point(x, y)
            });
        if let Some(monitor) = pointer_monitor.or_else(|| display.primary_monitor()) {
            // The same environment factor `dpi_scale_factor` layers on top of GDK's integer scale.
            let fractional = std::env::var("GDK_DPI_SCALE")
                .ok()
                .and_then(|value| value.trim().parse::<f32>().ok())
                .filter(|value| *value > 0.0)
                .unwrap_or(1.0);
            assert_eq!(
                backend.dpi_scale_factor(),
                monitor.scale_factor() as f32 * fractional,
                "the scale must be the pointer's monitor (or the primary), not monitor 0"
            );
        }
    }

    // ── Invalidation ──
    //
    // A window's ordinary children have no GTK widget of their own; the window's tree
    // painter draws them. `invalidate_surface` must therefore resolve the window id to
    // that paint area. Before this was fixed it only consulted `canvases`, so it answered
    // `false` for a window it plainly owned and a resize left the old frame on screen.
    assert!(
        backend.invalidate_surface(window),
        "a window id must resolve to the area that paints its tree"
    );
    // The rectangle path converts into widget-local coordinates and therefore needs a
    // realised allocation. Show the window and let GTK allocate it before asking.
    backend.set_widget_visible(window, true);
    while gtk::events_pending() {
        gtk::main_iteration_do(false);
    }
    assert!(
        backend.invalidate_surface_rect(window, crate::core::Rect::new(0, 0, 10, 10)),
        "a rectangle inside the window must be invalidated"
    );
    assert!(
        !backend.invalidate_surface(0xDEAD_BEEF),
        "an id this backend never created must be refused"
    );

    // The app layer holds the **widget-registry** id while the paint areas are keyed by
    // the platform id; the association is what makes a library repaint request reach the
    // window. Exercise that translation directly, without depending on which control
    // backend the rest of the test process happens to install.
    #[cfg(widgets_unstripped)]
    {
        let widget_id = crate::widget::runtime::register(Box::new(crate::widget::Window::new(
            crate::compat::String::from("probe"),
            crate::core::Rect::new(0, 0, 400, 300),
        )))
        .expect("the widget registry must accept a window on this thread");
        assert!(
            crate::widget::runtime::set_host_window(widget_id, window),
            "a mounted window can be associated with the platform object that hosts it"
        );
        assert!(
            backend.invalidate_surface(widget_id),
            "the registry id must translate to the host window's paint area"
        );
        crate::widget::runtime::unregister(widget_id);
    }

    // ── Honest control contract ──
    // The library paints every control itself, so this host must report that it
    // creates none rather than handing back a state-only id that nothing backs.
    assert_eq!(backend.create_button(window, "Click", 10, 10, 80, 24), 0);
    assert_eq!(backend.create_label(window, "Hello", 10, 40, 80, 24), 0);
    assert_eq!(backend.create_checkbox(window, "Check", 10, 70, 80, 24), 0);
    assert_eq!(backend.create_line_edit(window, "edit", 10, 100, 160, 24), 0);
    assert_eq!(backend.create_slider(window, 10, 160, 200, 24), 0);

    // ── Clipboard (native GTK/GDK path) ──
    assert!(backend.set_clipboard_text("linux_clip_test"));
    assert_eq!(backend.get_clipboard_text(), "linux_clip_test");
    assert!(backend.set_clipboard_text(""));
    assert_eq!(backend.get_clipboard_text(), "");

    // Prove the value reached the real GDK display clipboard and not only the
    // in-process mirror: read it back through an independent Clipboard handle.
    backend.set_clipboard_text("native-clipboard-proof");
    if let Some(display) = gtk::gdk::Display::default() {
        if let Some(clipboard) = gtk::Clipboard::default(&display) {
            let native = clipboard.wait_for_text().map(|s| s.to_string());
            assert_eq!(
                native.as_deref(),
                Some("native-clipboard-proof"),
                "clipboard text must be visible through the native GDK clipboard"
            );
        }
    }

    // ── Accessibility (AT-SPI bridge is authoritative) ──
    if let Some(bridge) =
        <crate::platform::linux::LinuxPlatform as Platform>::accessibility_bridge(&backend)
    {
        let _ = bridge.accessibility_name(window);
    }

    // ── Window teardown ──
    assert!(backend.destroy_widget(window), "the window must be destroyable");
    assert!(!backend.destroy_widget(window), "a destroyed window must not exist twice");
}
