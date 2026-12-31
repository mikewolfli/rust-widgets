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
//! The no-display contract runs in a separate process without display variables.
//! Native GTK scenarios require an explicitly selected isolated display test.

#[cfg(all(unix_desktop, feature = "gtk-native", alloc_frugal))]
use crate::compat::ToString;
use crate::platform::linux::LinuxPlatform;
use crate::platform::Platform;

/// Initialize GTK on the current thread.
///
/// Returns `false` when no display is reachable or GTK belongs to a different
/// thread. GTK must not be initialized from more than one thread.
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

#[cfg(all(unix_desktop, feature = "gtk-native"))]
fn require_gtk_x11() {
    use gtk::glib::prelude::ObjectExt;

    assert!(ensure_gtk(), "GTK test requires an initialized display");
    let display = gtk::gdk::Display::default().expect("GTK display");
    assert_eq!(display.type_().name(), "GdkX11Display", "test requires an X11 display");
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
    // The AT-SPI bridge is opt-in (`linux-a11y`) and, when compiled, exists only while the
    // session registry answers — the capability flag is the same fact, so the test must not
    // claim a bridge exists on a Linux profile that did not enable the feature.
    assert_eq!(
        <LinuxPlatform as Platform>::accessibility_bridge(&backend).is_some(),
        cfg!(all(unix_desktop, feature = "linux-a11y"))
            && <LinuxPlatform as Platform>::capabilities(&backend).accessibility,
        "the AT-SPI bridge is available exactly when the feature is enabled and the registry answers"
    );
}

#[cfg(all(unix_desktop, feature = "gtk-native"))]
#[test]
#[ignore = "requires GTK without an available display"]
fn gtk_state_backend_without_display() {
    assert!(!ensure_gtk(), "this test requires an unavailable GTK display");
    let backend = LinuxPlatform::new();
    backend.init();
    assert_eq!(backend.backend_name(), "gtk");
    assert!(!backend.capabilities().ime, "without a display GTK cannot provide an input context");
    let window = backend.create_window("fallback", 0, 0, 200, 120);
    assert!(window > 0, "a state-only window id is still returned");
    assert_eq!(Platform::get_native_handle(&backend, window), None);
    backend.run();
    assert!(!backend.runtime.running.load(std::sync::atomic::Ordering::SeqCst));
    #[cfg(not(alloc_frugal))]
    assert!(!backend.runtime.started.load(std::sync::atomic::Ordering::SeqCst));
    assert!(backend.set_widget_text(window, "Renamed"));
    assert!(backend.destroy_widget(window), "a state-only window must be destroyable");
    assert!(!backend.destroy_widget(window), "a destroyed state-only window must not exist twice");
    assert!(backend.capabilities().file_dialog);
    for purpose in [
        crate::platform::PathPurpose::OpenFile,
        crate::platform::PathPurpose::SaveFile,
        crate::platform::PathPurpose::SelectDirectory,
    ] {
        assert_eq!(
            backend.choose_path(purpose, "unavailable"),
            Err(crate::platform::PathPickerError::Unavailable)
        );
    }
}

#[cfg(all(unix_desktop, feature = "gtk-native"))]
#[test]
fn gtk_backend_lifecycle() {
    let output = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .args([
            "--exact",
            "platform::linux::tests::gtk_state_backend_without_display",
            "--ignored",
            "--nocapture",
        ])
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("WAYLAND_SOCKET")
        .env_remove("BROADWAY_DISPLAY")
        .env_remove("DBUS_SESSION_BUS_ADDRESS")
        .env("GDK_BACKEND", "x11")
        .output()
        .expect("run isolated GTK no-display test");
    assert!(
        output.status.success()
            && std::string::String::from_utf8_lossy(&output.stdout)
                .contains("test result: ok. 1 passed; 0 failed;"),
        "isolated GTK no-display test failed or did not run: status={}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        std::string::String::from_utf8_lossy(&output.stdout),
        std::string::String::from_utf8_lossy(&output.stderr)
    );
}

/// Exercises the GTK-backed backend against a real display from one thread.
#[cfg(all(unix_desktop, feature = "gtk-native"))]
#[test]
#[ignore = "requires an isolated initialized GTK display"]
fn gtk_dpi_scale_tracks_live_monitor() {
    use gtk::prelude::*;

    assert!(ensure_gtk(), "GTK DPI test requires an initialized display");
    let display = gtk::gdk::Display::default().expect("GTK display");
    let pointer_monitor =
        display.default_seat().and_then(|seat| seat.pointer()).and_then(|pointer| {
            let (_, x, y) = pointer.position();
            display.monitor_at_point(x, y)
        });
    let monitor = pointer_monitor.or_else(|| display.primary_monitor()).expect("GTK monitor");
    let integer = std::env::var("GDK_SCALE")
        .expect("test requires GDK_SCALE")
        .parse::<i32>()
        .expect("integer GDK_SCALE");
    assert_eq!(monitor.scale_factor(), integer);
    let fractional = std::env::var("GDK_DPI_SCALE")
        .expect("test requires GDK_DPI_SCALE")
        .parse::<f32>()
        .expect("numeric GDK_DPI_SCALE");
    assert!(fractional.is_finite() && fractional > 0.0);
    let expected = monitor.scale_factor() as f32 * fractional;
    let backend = LinuxPlatform::new();
    assert!(backend.capabilities().dpi_scaling);
    assert_eq!(backend.dpi_scale_factor(), expected);
    eprintln!("GTK monitor scale={integer} fractional={fractional} measured={expected}");
}

/// A live GTK loop starts on its toolkit thread, accepts a worker's `quit()`, returns, and starts
/// again after the request was consumed by the loop's own frame tick.
///
/// P3-01's exit wiring on this backend: `quit()` from a worker cannot call `gtk_main_quit`, so it
/// records a request, and the frame tick performs the stop on the thread GTK allows. `run()` then
/// returns with the session ended and the loop state cleared, and a second `run()` is accepted.
#[cfg(all(unix_desktop, feature = "gtk-native", not(alloc_frugal)))]
#[test]
#[ignore = "requires an isolated initialized GTK display"]
fn gtk_live_loop_stops_from_a_worker_and_restarts() {
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    let _serial = crate::platform::stop::TEST_SEAM_SERIAL
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    assert!(ensure_gtk(), "GTK live loop test requires an initialized display");
    crate::platform::stop::take();
    let platform: &'static LinuxPlatform =
        std::boxed::Box::leak(std::boxed::Box::new(LinuxPlatform::new()));
    platform.init();
    assert_eq!(platform.backend_name(), "gtk");
    crate::platform::with_platform(platform, || {
        for round in 0..2 {
            let worker_platform = platform;
            let worker = std::thread::spawn(move || {
                let deadline = Instant::now() + Duration::from_secs(10);
                while !worker_platform.runtime.running.load(Ordering::SeqCst) {
                    assert!(Instant::now() < deadline, "GTK loop did not start");
                    std::thread::sleep(Duration::from_millis(5));
                }
                assert!(worker_platform.quit(), "a worker quit must be accepted");
            });
            platform.run();
            worker.join().expect("the worker must not panic");
            assert!(
                !platform.runtime.running.load(Ordering::SeqCst),
                "round {round}: run() must return with the loop stopped"
            );
            assert!(
                !crate::platform::stop::is_requested(),
                "round {round}: the loop must consume its stop request"
            );
        }
        assert!(platform.runtime.started.load(Ordering::SeqCst), "a GTK loop must have run");
    });
}

/// The hosted mini GTK loop stops when a worker asks and starts again afterwards.
///
/// mini uses a `glib::MainLoop` rather than `gtk::main()`; its `quit()` swaps the running flag and
/// queues the loop's own `quit()` on the default context. This asserts that `run()` returns, the
/// loop slot is released and a second loop is accepted.
#[cfg(all(unix_desktop, feature = "gtk-native", alloc_frugal))]
#[test]
#[ignore = "requires an isolated initialized GTK display"]
fn gtk_mini_live_loop_stops_from_a_worker() {
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    assert!(ensure_gtk(), "GTK mini loop test requires an initialized display");
    let platform: &'static LinuxPlatform =
        std::boxed::Box::leak(std::boxed::Box::new(LinuxPlatform::new()));
    platform.init();
    for round in 0..2 {
        let worker_platform = platform;
        let worker = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(10);
            while !worker_platform.runtime.running.load(Ordering::SeqCst) {
                assert!(Instant::now() < deadline, "mini GTK loop did not start");
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(worker_platform.quit(), "a worker quit must be accepted");
        });
        platform.run();
        worker.join().expect("the worker must not panic");
        assert!(
            !platform.runtime.running.load(Ordering::SeqCst),
            "round {round}: run() must return with the mini loop stopped"
        );
    }
}

#[cfg(all(unix_desktop, feature = "gtk-native"))]
#[test]
#[ignore = "requires an isolated initialized GTK display"]
fn gtk_native_backend_lifecycle() {
    assert!(ensure_gtk(), "GTK native test requires an initialized display");
    exercise_gtk_native_backend();
}

#[cfg(all(unix_desktop, feature = "gtk-native"))]
#[test]
#[ignore = "requires an isolated GTK X11 display with a clipboard seat"]
fn gtk_native_clipboard_format_requests() {
    use crate::platform::clipboard::{ClipboardContent, RichClipboardBackend};

    require_gtk_x11();
    assert!(super::gdk_clipboard::available(), "clipboard seat is required");

    let offered = "application/x-rust-widgets-format-test";
    let missing = "application/x-rust-widgets-format-missing";
    assert!(super::gdk_clipboard::set_typed(offered, b"value"));
    assert!(super::gdk_clipboard::has_format(offered));
    assert_eq!(super::gdk_clipboard::typed(offered).as_deref(), Some(&b"value"[..]));
    assert!(!super::gdk_clipboard::has_format(missing));
    assert_eq!(super::gdk_clipboard::typed(missing), None);
    assert!(!super::gdk_clipboard::has_format("text/html"));
    assert_eq!(super::gdk_clipboard::html(), None);

    assert!(super::gdk_clipboard::set_typed(offered, b""));
    assert!(super::gdk_clipboard::has_format(offered));
    assert_eq!(super::gdk_clipboard::typed(offered), Some(crate::compat::Vec::new()));

    assert!(super::gdk_clipboard::set_html("", "plain"));
    assert!(super::gdk_clipboard::has_format("text/html"));
    assert_eq!(super::gdk_clipboard::html().as_deref(), Some(""));

    assert!(super::gdk_clipboard::set_typed("text/html", &[0xff]));
    assert!(super::gdk_clipboard::has_format("text/html"));
    assert_eq!(super::gdk_clipboard::html(), None);
    let clipboard = super::gdk_clipboard::GdkClipboard::new();
    assert_eq!(clipboard.get_contents(), None, "invalid rich content must not fall back");

    assert!(super::gdk_clipboard::set_typed("text/html", b"<b>html only</b>"));
    assert_eq!(
        clipboard.get_contents(),
        Some(ClipboardContent::Html { html: "<b>html only</b>".into(), plain: "".into() })
    );

    let display = gtk::gdk::Display::default().expect("GTK display");
    let native_clipboard = gtk::Clipboard::default(&display).expect("display clipboard");
    let html_target = gtk::gdk::Atom::intern("text/html");
    let targets = [
        gtk::TargetEntry::new("text/html", gtk::TargetFlags::empty(), 1),
        gtk::TargetEntry::new("UTF8_STRING", gtk::TargetFlags::empty(), 2),
    ];
    assert!(native_clipboard.set_with_data(&targets, move |_clipboard, selection, info| {
        if info == 1 {
            selection.set(&html_target, 8, b"<b>html</b>");
        }
    }));
    assert_eq!(clipboard.get_contents(), None, "failed advertised text must not become empty");

    assert!(super::gdk_clipboard::set_html("<b>empty text</b>", ""));
    assert_eq!(
        clipboard.get_contents(),
        Some(ClipboardContent::Html { html: "<b>empty text</b>".into(), plain: "".into() })
    );

    let rtf = b"{\\rtf1 test}".to_vec();
    assert!(clipboard.set_contents(ClipboardContent::Rtf(rtf.clone())));
    for mime in ["text/rtf", "application/rtf"] {
        assert!(clipboard.has_format(mime));
        assert_eq!(clipboard.get_contents_for_type(mime), Some(rtf.clone()));
    }
    assert_eq!(clipboard.get_contents(), Some(ClipboardContent::Rtf(rtf.clone())));
    assert!(super::gdk_clipboard::set_typed("application/rtf", &rtf));
    assert_eq!(clipboard.get_contents(), Some(ClipboardContent::Rtf(rtf)));

    assert!(super::gdk_clipboard::set_text(""));
    assert_eq!(super::gdk_clipboard::text().as_deref(), Some(""));
    assert_eq!(
        clipboard.get_contents(),
        Some(ClipboardContent::Text(crate::compat::String::new()))
    );
    let display = gtk::gdk::Display::default().expect("GTK display");
    gtk::Clipboard::default(&display).expect("display clipboard").clear();
    assert_eq!(super::gdk_clipboard::text(), None);
    assert_eq!(clipboard.get_contents(), None);
}

#[cfg(all(unix_desktop, feature = "gtk-native"))]
#[test]
#[ignore = "requires an isolated GTK X11 display with a clipboard seat"]
fn gtk_native_clipboard_external_rtf() {
    use crate::platform::clipboard::{ClipboardContent, RichClipboardBackend};
    use std::time::{Duration, Instant};

    const CHILD: &str = "RW_TEST_GTK_EXTERNAL_RTF";
    if let Some(token) = std::env::var_os(CHILD) {
        require_gtk_x11();
        let display = gtk::gdk::Display::default().expect("GTK display");
        let clipboard = gtk::Clipboard::default(&display).expect("display clipboard");
        let target = gtk::gdk::Atom::intern("application/rtf");
        let targets = [gtk::TargetEntry::new("application/rtf", gtk::TargetFlags::empty(), 1)];
        let payload = std::format!("{{\\rtf1 external-{}}}", token.to_string_lossy());
        assert!(clipboard.set_with_data(&targets, move |_clipboard, selection, _info| {
            selection.set(&target, 8, payload.as_bytes());
        }));
        let main_loop = gtk::glib::MainLoop::new(None, false);
        let deadline_loop = main_loop.clone();
        gtk::glib::timeout_add_local_once(Duration::from_secs(12), move || deadline_loop.quit());
        main_loop.run();
        return;
    }

    struct ChildGuard(std::process::Child);
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            match self.0.try_wait() {
                Ok(Some(_)) => {}
                Ok(None) => {
                    if let Err(error) = self.0.kill() {
                        eprintln!("failed to stop GTK clipboard source: {error}");
                    }
                    if let Err(error) = self.0.wait() {
                        eprintln!("failed to reap GTK clipboard source: {error}");
                    }
                }
                Err(error) => eprintln!("failed to check GTK clipboard source: {error}"),
            }
        }
    }

    require_gtk_x11();
    assert!(super::gdk_clipboard::available(), "clipboard seat is required");
    let token = std::process::id().to_string();
    let expected = std::format!("{{\\rtf1 external-{token}}}").into_bytes();
    let mut child = ChildGuard(
        std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "platform::linux::tests::gtk_native_clipboard_external_rtf",
                "--ignored",
                "--nocapture",
            ])
            .env(CHILD, token)
            .spawn()
            .expect("start independent GTK clipboard source"),
    );
    let clipboard = super::gdk_clipboard::GdkClipboard::new();
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        if clipboard.get_contents() == Some(ClipboardContent::Rtf(expected.clone())) {
            break;
        }
        assert!(
            child.0.try_wait().expect("check clipboard source").is_none(),
            "clipboard source exited before its RTF was received"
        );
        assert!(Instant::now() < deadline, "external RTF was not received");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(clipboard.has_format("application/rtf"));
    assert_eq!(clipboard.get_contents_for_type("application/rtf"), Some(expected));
}

#[cfg(all(unix_desktop, feature = "gtk-native"))]
#[test]
#[ignore = "requires an isolated initialized GTK display"]
fn gtk_native_path_picker_cancels() {
    use gtk::prelude::*;

    assert!(ensure_gtk(), "GTK native test requires an initialized display");
    let backend = LinuxPlatform::new();
    assert!(backend.capabilities().file_dialog);
    for purpose in [
        crate::platform::PathPurpose::OpenFile,
        crate::platform::PathPurpose::SaveFile,
        crate::platform::PathPurpose::SelectDirectory,
    ] {
        gtk::glib::idle_add_local_once(|| {
            for window in gtk::Window::list_toplevels() {
                if let Ok(dialog) = window.downcast::<gtk::FileChooserDialog>() {
                    if dialog.title().as_deref() == Some("P1-03 picker") {
                        dialog.response(gtk::ResponseType::Cancel);
                        return;
                    }
                }
            }
        });
        assert_eq!(backend.choose_path(purpose, "P1-03 picker"), Ok(None));
    }
}

#[cfg(all(unix_desktop, feature = "gtk-native"))]
#[test]
#[ignore = "requires an isolated initialized GTK display and private picker directory"]
fn gtk_native_path_picker_returns_selected_paths() {
    use gtk::prelude::*;
    use std::time::{Duration, Instant};

    assert!(ensure_gtk(), "GTK native test requires an initialized display");
    let directory = std::path::PathBuf::from(
        std::env::var_os("RW_TEST_GTK_PICKER_DIR").expect("private picker directory"),
    );
    assert!(directory.is_dir(), "private picker directory must exist");
    let input = directory.join("picker input.txt");
    std::fs::write(&input, b"picker test").expect("create picker input");
    let output = directory.join("picker output.txt");
    let backend = LinuxPlatform::new();
    assert!(backend.capabilities().file_dialog);
    for (purpose, expected, save) in [
        (crate::platform::PathPurpose::OpenFile, input, false),
        (crate::platform::PathPurpose::SaveFile, output, true),
        (crate::platform::PathPurpose::SelectDirectory, directory.clone(), false),
    ] {
        let target = expected.clone();
        let mut selected = false;
        let deadline = Instant::now() + Duration::from_secs(10);
        gtk::glib::timeout_add_local(Duration::from_millis(50), move || {
            for window in gtk::Window::list_toplevels() {
                if let Ok(dialog) = window.downcast::<gtk::FileChooserDialog>() {
                    if dialog.title().as_deref() != Some("P1-03 selection") {
                        continue;
                    }
                    if !selected {
                        if save {
                            assert!(dialog.set_current_folder(target.parent().expect("parent")));
                            dialog.set_current_name(
                                target.file_name().expect("filename").to_str().expect("UTF-8"),
                            );
                        } else {
                            assert!(dialog.set_filename(&target));
                        }
                        selected = true;
                    }
                    if dialog.filename().as_deref() == Some(target.as_path()) {
                        dialog.response(gtk::ResponseType::Accept);
                        return gtk::glib::ControlFlow::Break;
                    }
                    if Instant::now() >= deadline {
                        dialog.response(gtk::ResponseType::Cancel);
                        return gtk::glib::ControlFlow::Break;
                    }
                }
            }
            gtk::glib::ControlFlow::Continue
        });
        assert_eq!(backend.choose_path(purpose, "P1-03 selection"), Ok(Some(expected)));
    }
}

#[cfg(all(unix_desktop, feature = "gtk-native"))]
#[test]
#[ignore = "requires an isolated GTK display without a seat"]
fn gtk_clipboard_without_seat_reports_unavailable() {
    assert!(ensure_gtk(), "GTK test requires an initialized display");
    let display = gtk::gdk::Display::default().expect("GTK display");
    assert!(display.default_seat().is_none(), "test requires a display without a seat");
    let backend = LinuxPlatform::new();
    assert!(!backend.capabilities().clipboard);
    assert!(!backend.capabilities().ime, "without a seat GTK cannot provide an input context");
    assert!(backend.clipboard_backend().is_none());
    assert!(!super::gdk_clipboard::set_text("unavailable"));
    assert_eq!(super::gdk_clipboard::text(), None);
    assert!(backend.set_clipboard_text("process-local"));
    assert_eq!(backend.get_clipboard_text(), "process-local");
    assert!(!backend.capabilities().clipboard);
}

#[cfg(all(unix_desktop, feature = "gtk-native"))]
#[test]
#[ignore = "requires an isolated initialized GTK display"]
fn gtk_native_window_damage() {
    use gtk::prelude::*;

    assert!(ensure_gtk(), "GTK test requires an initialized display");
    let backend = LinuxPlatform::new();
    backend.init();
    let window = backend.create_window("damage", 50, 50, 400, 300);
    assert_ne!(window, 0);
    let draws = std::rc::Rc::new(std::cell::Cell::new(0));
    let observed = draws.clone();
    backend.native.with(|native| {
        native.window_painters.get(&window).expect("window painter").connect_draw(move |_, _| {
            observed.set(observed.get() + 1);
            gtk::glib::Propagation::Proceed
        });
    });
    assert_window_damage(&backend, window);
    let wait_for_draw = |previous| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while draws.get() <= previous {
            assert!(std::time::Instant::now() < deadline, "accepted invalidation did not draw");
            gtk::glib::MainContext::default().iteration(false);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    };
    wait_for_draw(0);
    let previous = draws.get();
    assert!(backend.invalidate_surface(window));
    wait_for_draw(previous);
    let previous = draws.get();
    assert!(backend.invalidate_surface_rect(window, crate::core::Rect::new(0, 0, 10, 10)));
    wait_for_draw(previous);
    std::thread::scope(|scope| {
        let backend = &backend;
        scope
            .spawn(move || {
                assert!(!backend.invalidate_surface(window));
                assert!(
                    !backend.invalidate_surface_rect(window, crate::core::Rect::new(0, 0, 10, 10))
                );
            })
            .join()
            .expect("worker invalidation must refuse without touching GTK");
    });
    #[cfg(not(widgets_unstripped))]
    assert!(!backend.supports_surfaces(), "window repaint must not advertise surface mounting");
    assert!(backend.destroy_widget(window));
    assert!(!backend.invalidate_surface(window));
    assert!(!backend.invalidate_surface_rect(window, crate::core::Rect::new(0, 0, 10, 10)));
}

#[cfg(all(unix_desktop, feature = "gtk-native"))]
fn assert_window_damage(backend: &LinuxPlatform, window: u64) {
    assert!(
        backend.invalidate_surface(window),
        "a window id must resolve to the area that paints its tree"
    );
    assert!(backend.set_widget_visible(window, true));
    while gtk::events_pending() {
        gtk::main_iteration_do(false);
    }
    assert!(
        backend.invalidate_surface_rect(window, crate::core::Rect::new(0, 0, 10, 10)),
        "a rectangle inside the window must be invalidated"
    );
    assert!(!backend.invalidate_surface_rect(window, crate::core::Rect::new(-20, -20, 10, 10)));
    assert!(
        !backend.invalidate_surface(0xDEAD_BEEF),
        "an id this backend never created must be refused"
    );
}

#[cfg(all(unix_desktop, feature = "gtk-native"))]
fn exercise_gtk_native_backend() {
    let backend = LinuxPlatform::new();
    backend.init();
    assert_eq!(backend.backend_name(), "gtk");
    std::thread::scope(|scope| {
        scope.spawn(|| backend.run()).join().expect("off-thread GTK run must not panic");
    });
    assert!(!backend.runtime.running.load(std::sync::atomic::Ordering::SeqCst));
    #[cfg(not(alloc_frugal))]
    assert!(!backend.runtime.started.load(std::sync::atomic::Ordering::SeqCst));

    // ── Window ──
    let window = backend.create_window("TestWindow", 50, 50, 400, 300);
    assert!(window > 0, "Window should be created");
    #[cfg(not(alloc_frugal))]
    assert!(backend.capabilities().ime, "GTK IME is ready on a display with a seat");
    #[cfg(alloc_frugal)]
    {
        // The mini host must register an event delivery handler before IME is claimed, and only
        // on a display with a seat (`mini_ime_handler_alone_does_not_claim_*`).
        assert!(
            !backend.capabilities().ime,
            "mini GTK IME must not claim readiness before the host registers delivery"
        );
        backend.set_ime_event_handler(Some(std::sync::Arc::new(|_, _| true)));
        assert!(backend.capabilities().ime, "registered delivery on a seat is ready");
        backend.set_ime_event_handler(None);
        assert!(!backend.capabilities().ime, "removing delivery revokes IME readiness");
    }

    // ── Window title (P-205) ──
    //
    // `WindowHandle::set_title` routes through `set_widget_text`, so the GTK toplevel's title must
    // change with the record. Before this override the write updated only the in-process record
    // and the title bar kept the string passed to `create_window` for the window's whole life.
    assert!(backend.set_widget_text(window, "Renamed"), "an existing window accepts a text write");
    {
        use gtk::prelude::*;
        let title = backend
            .native
            .with(|native| native.windows.get(&window).and_then(|window| window.title()));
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
        let displays = backend.displays();
        assert!(!displays.is_empty(), "native GTK display must expose a monitor");
        for monitor in &displays {
            assert!(backend.display_info(monitor.id).is_some());
        }
        for invalid in [display.n_monitors() as u64, 1_u64 << 32, u64::MAX] {
            assert!(
                backend.display_info(crate::platform::DisplayId::new(invalid)).is_none(),
                "unknown display id {invalid} must not alias an existing monitor"
            );
        }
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
    assert_window_damage(&backend, window);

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

    #[cfg(widgets_unstripped)]
    {
        use gtk::prelude::*;
        let surface = crate::widget::runtime::register(Box::new(crate::widget::Window::new(
            crate::compat::String::from("surface-probe"),
            crate::core::Rect::new(100, 70, 80, 40),
        )))
        .expect("the widget registry must accept a surface on this thread");
        assert!(backend.mount_surface(window, surface, crate::core::Rect::new(100, 70, 80, 40)));
        assert!(crate::widget::runtime::set_surface_window(surface, window));
        let area = backend.native.with(|native| native.canvases.get(&surface).unwrap().clone());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while (area.allocated_width() < 80 || area.allocated_height() < 40)
            && std::time::Instant::now() < deadline
        {
            while gtk::events_pending() {
                gtk::main_iteration_do(false);
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(area.allocated_width() >= 80 && area.allocated_height() >= 40);
        assert!(backend.invalidate_surface_rect(surface, crate::core::Rect::new(100, 70, 10, 10)));
        assert!(!backend.invalidate_surface_rect(surface, crate::core::Rect::new(0, 0, 10, 10)));
        let child = crate::widget::runtime::register(Box::new(crate::widget::Label::new(
            crate::compat::String::from("child"),
            crate::core::Rect::new(100, 70, 10, 10),
        )))
        .expect("the widget registry must accept a child on this thread");
        assert!(crate::widget::runtime::with_widget_mut(child, |widget| {
            widget.set_parent(Some(surface))
        })
        .is_some());
        assert!(backend.invalidate_surface_rect(child, crate::core::Rect::new(100, 70, 10, 10)));
        assert!(!backend.invalidate_surface_rect(child, crate::core::Rect::new(0, 0, 10, 10)));
        assert!(!backend.mount_surface(window, surface, crate::core::Rect::new(100, 70, 80, 40)));
        crate::widget::runtime::unregister(child);
        assert!(backend.unmount_surface(surface));
        crate::widget::runtime::unregister(surface);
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
    assert!(
        super::gdk_clipboard::available(),
        "native clipboard test requires a GTK display with a seat"
    );
    assert!(backend.set_clipboard_text("linux_clip_test"));
    assert_eq!(backend.get_clipboard_text(), "linux_clip_test");
    assert!(backend.set_clipboard_text(""));
    assert_eq!(backend.get_clipboard_text(), "");

    // Prove the value reached the real GDK display clipboard and not only the
    // in-process mirror: read it back through an independent Clipboard handle.
    backend.set_clipboard_text("native-clipboard-proof");
    let display = gtk::gdk::Display::default().expect("initialized GTK display");
    let clipboard = gtk::Clipboard::default(&display).expect("display clipboard");
    let native = clipboard.wait_for_text().map(|s| s.to_string());
    assert_eq!(
        native.as_deref(),
        Some("native-clipboard-proof"),
        "clipboard text must be visible through the native GDK clipboard"
    );
    clipboard.clear();
    assert_eq!(backend.clipboard_text(), None);
    assert_eq!(
        backend.get_clipboard_text(),
        "",
        "an empty host clipboard must not reveal the previous local mirror"
    );

    // ── Accessibility (AT-SPI bridge is authoritative) ──
    if let Some(bridge) =
        <crate::platform::linux::LinuxPlatform as Platform>::accessibility_bridge(&backend)
    {
        let _ = bridge.accessibility_name(window);
    }

    // ── Window teardown ──
    #[cfg(widgets_unstripped)]
    let remaining_surface = {
        let surface = crate::widget::runtime::register(Box::new(crate::widget::Window::new(
            crate::compat::String::from("remaining-surface"),
            crate::core::Rect::new(10, 10, 50, 30),
        )))
        .expect("the widget registry must accept a surface on this thread");
        assert!(backend.mount_surface(window, surface, crate::core::Rect::new(10, 10, 50, 30)));
        surface
    };
    assert!(backend.destroy_widget(window), "the window must be destroyable");
    assert!(!backend.destroy_widget(window), "a destroyed window must not exist twice");
    #[cfg(widgets_unstripped)]
    {
        backend.native.with(|native| {
            assert!(!native.canvases.contains_key(&remaining_surface));
            assert!(!native.canvas_ime_contexts.contains_key(&remaining_surface));
        });
        crate::widget::runtime::unregister(remaining_surface);
    }
}
#[cfg(all(unix_desktop, feature = "gtk-native"))]
#[test]
fn dpi_scale_rejects_non_finite_environment_values() {
    const CHILD: &str = "RW_TEST_GTK_DPI_NONFINITE_CHILD";
    if let Some(expected) = std::env::var_os(CHILD) {
        let expected = expected.to_string_lossy().parse::<f32>().expect("expected scale");
        let scale = LinuxPlatform::new().dpi_scale_factor();
        assert!(scale.is_finite() && scale > 0.0, "invalid DPI scale: {scale}");
        assert_eq!(scale, expected);
        return;
    }

    for (fractional, expected) in [("inf", "2"), ("3.4e38", "2"), ("0.75", "1.5")] {
        let status = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "platform::linux::tests::dpi_scale_rejects_non_finite_environment_values",
                "--nocapture",
            ])
            .env(CHILD, expected)
            .env("GDK_SCALE", "2")
            .env("GDK_DPI_SCALE", fractional)
            .status()
            .expect("run isolated DPI test");
        assert!(status.success(), "GDK_DPI_SCALE={fractional} produced an unexpected scale");
    }
}
