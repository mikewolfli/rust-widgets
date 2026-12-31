// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Integration tests for the Wayland backend.
//!
//! These tests verify the host-facing capabilities that survived BLUE15: platform
//! creation and the runtime loop, the native session and its degrade path, window
//! lifecycle state, clipboard roundtrip, the in-process menu model, the injectable
//! widget-trigger queue, drag and drop, IME and accessibility names.
//!
//! Tests for the deleted `create_*` control creators are gone with their subject.
//! They asserted that a `create_button`-style call returned a non-zero id, which is
//! exactly the behaviour BLUE15 removed: the library paints every `WidgetKind`, and
//! those methods now fall through to the `Platform` defaults that return `0`.

#[cfg(alloc_frugal)]
use crate::compat::{String, ToString, Vec};
use crate::platform::wayland::WaylandPlatform;
use crate::platform::Platform;

#[cfg(not(alloc_frugal))]
#[test]
fn keyboard_focus_translates_host_windows_to_widget_windows() {
    use super::platform_impl::WaylandSessionState;
    use std::os::unix::net::UnixStream;
    use wayland_client::protocol::{wl_keyboard, wl_seat::WlSeat, wl_surface::WlSurface};
    use wayland_client::{Connection, Dispatch};

    let first = crate::widget::runtime::register(Box::new(crate::widget::Window::new(
        "first".to_string(),
        crate::core::Rect::new(0, 0, 100, 80),
    )))
    .expect("first window");
    let second = crate::widget::runtime::register(Box::new(crate::widget::Window::new(
        "second".to_string(),
        crate::core::Rect::new(0, 0, 100, 80),
    )))
    .expect("second window");
    assert!(crate::widget::runtime::set_host_window(first, 7));
    assert!(crate::widget::runtime::set_host_window(second, 8));
    let (client, _server) = UnixStream::pair().expect("private protocol socket");
    let conn = Connection::from_socket(client).expect("Wayland connection");
    let queue = conn.new_event_queue::<WaylandSessionState>();
    let qh = queue.handle();
    let registry = conn.display().get_registry(&qh, ());
    let seat = registry.bind::<WlSeat, _, _>(1, 1, &qh, ());
    let keyboard = seat.get_keyboard(&qh, ());
    let first_surface = registry.bind::<WlSurface, _, _>(2, 1, &qh, ());
    let second_surface = registry.bind::<WlSurface, _, _>(3, 1, &qh, ());
    let unmapped_surface = registry.bind::<WlSurface, _, _>(4, 1, &qh, ());
    let mut state = WaylandSessionState::new(
        super::clipboard::WaylandClipboard::new(),
        super::ime::WaylandIme::new(),
    );
    state.keyboard = Some(keyboard.clone());
    state.surfaces.insert(7, first_surface.clone());
    state.surfaces.insert(8, second_surface.clone());
    assert_ne!(first, 7);
    assert_ne!(first, 8);
    state.surfaces.insert(first, unmapped_surface.clone());
    let mut send = |event| {
        <WaylandSessionState as Dispatch<wl_keyboard::WlKeyboard, ()>>::event(
            &mut state,
            &keyboard,
            event,
            &(),
            &conn,
            &qh,
        );
    };
    send(wl_keyboard::Event::Enter { serial: 1, surface: first_surface.clone(), keys: vec![] });
    assert_eq!(crate::platform::window_control::active_window_id(), Some(first));
    send(wl_keyboard::Event::Leave { serial: 2, surface: first_surface });
    assert_eq!(crate::platform::window_control::active_window_id(), None);
    send(wl_keyboard::Event::Enter { serial: 3, surface: second_surface.clone(), keys: vec![] });
    assert_eq!(crate::platform::window_control::active_window_id(), Some(second));
    send(wl_keyboard::Event::Leave { serial: 4, surface: second_surface });
    assert_eq!(crate::platform::window_control::active_window_id(), None);
    send(wl_keyboard::Event::Enter { serial: 5, surface: unmapped_surface, keys: vec![] });
    assert_eq!(crate::platform::window_control::active_window_id(), None);
    assert!(crate::widget::runtime::unregister(first));
    assert!(crate::widget::runtime::unregister(second));
}

#[test]
fn dpi_scale_rejects_non_finite_environment_values() {
    const CHILD: &str = "RW_TEST_WAYLAND_DPI_NONFINITE_CHILD";
    if let Some(expected) = std::env::var_os(CHILD) {
        let expected = expected.to_string_lossy().parse::<f32>().expect("expected scale");
        let scale = WaylandPlatform::new().dpi_scale_factor();
        assert!(scale.is_finite() && scale > 0.0, "invalid DPI scale: {scale}");
        assert_eq!(scale, expected);
        return;
    }

    for (variable, value, expected) in [
        ("GDK_SCALE", "inf", "1"),
        ("QT_SCALE_FACTOR", "inf", "1"),
        ("RUST_WIDGETS_DPI_SCALE", "inf", "1"),
        ("GDK_SCALE", "1.5", "1.5"),
        ("QT_SCALE_FACTOR", "1.5", "1.5"),
        ("RUST_WIDGETS_DPI_SCALE", "1.5", "1.5"),
    ] {
        let status = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "platform::wayland::tests::dpi_scale_rejects_non_finite_environment_values",
                "--nocapture",
            ])
            .env(CHILD, expected)
            .env_remove("GDK_SCALE")
            .env_remove("QT_SCALE_FACTOR")
            .env_remove("RUST_WIDGETS_DPI_SCALE")
            .env(variable, value)
            .status()
            .expect("run isolated DPI test");
        assert!(status.success(), "{variable}={value} produced an unexpected scale");
    }
}

/// With a live compositor on `WAYLAND_DISPLAY`, creating a window must take the
/// *native* path: connect to the compositor, bind `wl_compositor` and
/// `xdg_wm_base`, and create a real `xdg_toplevel` surface.
///
/// This is the automated half of the "Wayland compositor interaction" gap: a
/// state-only backend never populates `native_session`, so asserting that it is
/// `Some` after `create_window` proves the protocol path actually ran rather
/// than silently falling back.
///
/// Run explicitly against an isolated compositor, for example with
/// `tools/run_wayland_compositor_tests.sh`.
#[cfg(all(feature = "wayland-native", unix_desktop))]
#[test]
#[ignore = "requires an isolated Wayland compositor with output and shared memory"]
fn native_session_binds_live_compositor() {
    use crate::core::PlatformFamily;
    use crate::platform::Platform as _;

    assert!(compositor_advertised(), "an isolated WAYLAND_DISPLAY is required");

    let backend = WaylandPlatform::new();
    backend.init();
    assert_eq!(backend.family(), PlatformFamily::Desktop);

    let window = backend.create_window("NativeProbe", 0, 0, 320, 200);
    assert!(window > 0, "window should be created");

    // The state handle alone does not prove the native path; the session does.
    let guard = backend.native_session.lock().expect("native_session mutex poisoned");
    let session = guard.as_ref().expect(
        "native_session must be Some after create_window with a live compositor \
         (state-only fallback would leave it None)",
    );

    // Both globals must have been bound during the registry roundtrip.
    assert!(
        session.state.compositor.is_some(),
        "wl_compositor must be bound from the live compositor"
    );
    assert!(
        session.state.xdg_wm_base.is_some(),
        "xdg_wm_base must be bound from the live compositor"
    );
    let has_seat = session.state.seat.is_some();
    let has_ime_manager = session.state.text_input_manager.is_some();
    let has_clipboard_manager = session.state.data_device_manager.is_some();
    let caps = backend.capabilities();
    #[cfg(not(alloc_frugal))]
    assert_eq!(caps.ime, has_seat && has_ime_manager);
    #[cfg(alloc_frugal)]
    assert!(!caps.ime, "mini has no host IME handler registered");
    assert_eq!(caps.clipboard, has_seat && has_clipboard_manager);
    let displays = backend.displays();
    assert_eq!(displays.len(), 1, "live compositor must report its tracked output");
    let display = &displays[0];
    assert!(display.bounds.width > 0 && display.bounds.height > 0);
    assert_eq!(backend.display_of_window(window), Some(display.id));
    assert!(backend.display_info(display.id).is_some());
    assert_ne!(backend.display_generation(), 0);

    eprintln!(
        "bound live compositor: wl_compositor=yes xdg_wm_base=yes dpi_scale={} \
         seat={has_seat} ime_manager={has_ime_manager} clipboard_manager={has_clipboard_manager}",
        session.state.output.lock().expect("output lock").dpi_scale,
    );
}

/// Whether the environment names a compositor socket.
#[cfg(all(feature = "wayland-native", unix_desktop))]
fn compositor_advertised() -> bool {
    matches!(std::env::var("WAYLAND_DISPLAY"), Ok(v) if !v.is_empty())
}

/// Without a compositor the backend must degrade to state-only and leave
/// `native_session` empty — this is the negative control for the test above.
#[cfg(all(feature = "wayland-native", unix_desktop))]
#[test]
fn native_session_stays_empty_without_compositor() {
    use crate::platform::Platform as _;

    const CHILD: &str = "RW_TEST_WAYLAND_NO_COMPOSITOR_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "platform::wayland::tests::native_session_stays_empty_without_compositor",
            ])
            .env(CHILD, "1")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET")
            .env_remove("XDG_RUNTIME_DIR")
            .output()
            .expect("run isolated no-compositor test");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("1 passed; 0 failed"),
            "isolated no-compositor test failed:\n{stdout}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }

    let backend = WaylandPlatform::new();
    backend.init();
    let window = backend.create_window("Fallback", 0, 0, 200, 120);
    assert!(window > 0, "state-only window should still be created");

    let guard = backend.native_session.lock().expect("native_session mutex poisoned");
    assert!(guard.is_none(), "native_session must stay empty when there is no compositor");
}

/// The event loop must observe `quit()` promptly even with no compositor: the
/// fd-based loop falls back to a bounded idle wait when there is no native
/// session, so `run()` cannot hang. This guards the quit-latency contract.
#[test]
fn run_exits_promptly_on_quit_without_compositor() {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    let backend = Arc::new(WaylandPlatform::new());
    backend.init();

    let runner = Arc::clone(&backend);
    let handle = std::thread::spawn(move || runner.run());

    // Let the loop enter its wait state, then quit from this thread.
    std::thread::sleep(Duration::from_millis(50));
    let started = Instant::now();
    backend.quit();

    // The loop re-checks the flag at least once per idle timeout, so joining
    // must complete well within a generous bound.
    let mut finished = false;
    for _ in 0..100 {
        if handle.is_finished() {
            finished = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let elapsed = started.elapsed();
    if !finished {
        // Avoid a hung test process if the contract regressed.
        panic!("run() did not exit within 2s of quit() (elapsed {elapsed:?})");
    }
    handle.join().expect("event loop thread panicked");
    assert!(elapsed < Duration::from_millis(500), "quit() took too long: {elapsed:?}");
}

#[test]
fn platform_creates_and_runs() {
    let backend = WaylandPlatform::new();
    backend.init();
    assert_eq!(backend.backend_name(), "wayland");

    // The window is the one host capability this backend owns.
    let window = backend.create_window("TestWindow", 50, 50, 400, 300);
    assert!(window > 0, "Window should be created");
}

/// The three controls the library paints are *not* created by the host, so the
/// `Platform` defaults answer for them. This pins the post-BLUE15 contract for the
/// Wayland backend: the advertised capabilities and the control creators must agree.
#[test]
fn host_creates_no_controls() {
    let backend = WaylandPlatform::new();
    backend.init();
    let caps = backend.capabilities();
    assert!(!caps.native_menu, "the Wayland menu is an in-process tree, not a compositor menu");

    // # Every flag must agree with the method behind it
    //
    // A capability flag is a promise about a named method, and a promise nothing checks is how
    // `ime: true` came to sit beside an `ime_bridge()` that returns `None`. The assertions below
    // are that check.
    //
    // # Why the `dpi_scaling` assertion is *not* `caps.dpi_scaling == (dpi_scale_factor() != 1.0)`
    //
    // It used to be, and that relation is wrong: a backend with a **real** DPI override
    // legitimately reports `1.0` whenever the host is genuinely unscaled (no `GDK_SCALE`, a
    // 100% display), so the equality fails on exactly the machines where the backend is most
    // correct. What the flag promises is "I have an implementation that measures this", not
    // "the measurement is currently non-neutral" — the trait's own docs draw the same line.
    //
    // The true assertion is therefore that the value is a **plausible measurement**: within the
    // supported range and not the fabricated sentinel a `0.0`/`NaN` would be. `ime`/
    // `accessibility` keep the `!= None` form below, because "no bridge" and "a bridge" really
    // are the two distinguishable states there — a bridge has no neutral value.
    let scale = backend.dpi_scale_factor();
    assert!(
        scale.is_finite() && scale > 0.0,
        "`dpi_scaling` promises a measurement, and {scale} is not one"
    );
    assert!(
        caps.dpi_scaling,
        "this backend overrides `dpi_scale_factor()`, so the flag reports a real query rather \
         than the trait's fabricated 1.0"
    );
    // The bridge exists on every build of this module, but the capability is true only when the
    // compositor actually advertised `zwp_text_input_manager_v3` (a fresh platform has no
    // session, so nothing is bound). The flag is the availability of the protocol, not the
    // existence of the Rust object.
    assert!(
        backend.ime_bridge().is_some(),
        "the platform always offers an IME bridge object for the capability check"
    );
    assert!(!caps.ime, "no text-input protocol is bound before a session exists");
    assert_eq!(
        caps.accessibility,
        backend.accessibility_bridge().is_some(),
        "`accessibility` must match whether `accessibility_bridge()` answers"
    );

    let window = backend.create_window("NoControls", 0, 0, 400, 300);
    assert!(window > 0, "Window should be created");

    // A valid parent is supplied, so only the removed override can explain a 0.
    assert_eq!(backend.create_button(window, "Click", 10, 10, 80, 24), 0);
    assert_eq!(backend.create_label(window, "Hello", 10, 40, 80, 24), 0);
    assert_eq!(backend.create_checkbox(window, "Check", 10, 70, 80, 24), 0);
    assert_eq!(backend.create_line_edit(window, "edit", 10, 100, 160, 24), 0);
    assert_eq!(backend.create_combo_box(window, 10, 220, 140, 24), 0);
    assert_eq!(backend.create_list_box(window, 10, 250, 140, 80), 0);
    assert_eq!(backend.create_spin_box(window, 10, 10, 80, 24), 0);
    assert_eq!(backend.create_message_box(window, "Title", "Body", 10, 10, 300, 150), 0);
}

#[test]
fn clipboard_and_ime_capabilities_track_a_live_protocol() {
    let backend = WaylandPlatform::new();
    let caps = backend.capabilities();
    // A fresh platform has no connection, so neither protocol object exists; the rich backend is
    // still handed out so a host can use the in-process fallback.
    assert!(!caps.clipboard, "no wl_data_device before a session exists");
    assert!(backend.clipboard_backend().is_some(), "the rich backend object is always available");
    assert!(backend.set_clipboard_text("local only"));
    assert_eq!(backend.get_clipboard_text(), "local only");
    assert!(!backend.capabilities().clipboard, "local text is not a host clipboard");
    assert!(!caps.ime, "no text-input object before a compositor advertises one");
    let bridge = backend.ime_bridge().expect("the focus bridge remains available");
    bridge.focus_in(42);
    assert!(!bridge.is_active(), "focus alone cannot establish an IME connection");
    assert!(!backend.capabilities().ime, "focus alone cannot advertise the IME protocol");
    bridge.focus_out(42);
    assert!(!bridge.is_active());
}

#[test]
fn dead_protocol_connection_revokes_clipboard_and_ime_capabilities() {
    use std::os::unix::net::UnixStream;
    use wayland_client::protocol::{wl_data_device_manager::WlDataDeviceManager, wl_seat::WlSeat};
    use wayland_client::Connection;
    use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_manager_v3::ZwpTextInputManagerV3;

    let attach = |backend: &WaylandPlatform| {
        let (client, server) = UnixStream::pair().expect("private protocol socket");
        let conn = Connection::from_socket(client).expect("Wayland connection");
        let queue = conn.new_event_queue::<super::platform_impl::WaylandSessionState>();
        let qh = queue.handle();
        let registry = conn.display().get_registry(&qh, ());
        let seat = registry.bind::<WlSeat, _, _>(1, 1, &qh, ());
        let manager = registry.bind::<ZwpTextInputManagerV3, _, _>(2, 1, &qh, ());
        let text_input = manager.get_text_input(&seat, &qh, ());
        let data_manager = registry.bind::<WlDataDeviceManager, _, _>(3, 3, &qh, ());
        let device = data_manager.get_data_device(&seat, &qh, ());
        backend.ime.attach_channel(manager, text_input, conn.clone());
        backend.clipboard.attach_channel(data_manager, device, qh, conn.clone());
        (conn, server, queue)
    };

    for detect_by_read in [false, true] {
        let backend = WaylandPlatform::new();
        #[cfg(alloc_frugal)]
        backend.set_ime_event_handler(Some(std::sync::Arc::new(|_, _| true)));
        let (conn, server, queue) = attach(&backend);
        backend.ime_bridge().unwrap().focus_in(42);
        backend.ime.set_active(true);
        assert!(backend.ime.available());
        assert!(backend.capabilities().ime);
        assert!(backend.capabilities().clipboard);
        assert!(backend.ime_bridge().unwrap().is_active());

        server.shutdown(std::net::Shutdown::Both).expect("shut down private protocol socket");
        if detect_by_read {
            let guard = queue.prepare_read().expect("prepare socket read");
            drop(server);
            assert!(guard.read().is_err(), "the disconnected socket must be observed");
        } else {
            drop(server);
            let _registry = conn.display().get_registry(&queue.handle(), ());
            assert!(conn.flush().is_err(), "the disconnected socket must be observed");
        }
        assert!(conn.backend().last_error().is_some());
        let caps = backend.capabilities();
        assert_eq!(
            (caps.ime, caps.clipboard, backend.ime_bridge().unwrap().is_active()),
            (false, false, false),
            "a detected dead connection cannot support IME, clipboard, or active input"
        );
        assert!(backend.set_clipboard_text("local after disconnect"));
        assert_eq!(backend.get_clipboard_text(), "local after disconnect");

        let (_new_conn, _new_server, _new_queue) = attach(&backend);
        assert!(backend.ime.available());
        assert!(backend.capabilities().ime);
        assert!(backend.capabilities().clipboard);
        assert!(!backend.ime_bridge().unwrap().is_active());
    }
}

#[test]
fn removed_protocol_globals_revoke_capabilities_and_can_be_rebound() {
    use std::cell::RefCell;
    use std::os::unix::net::UnixStream;
    use wayland_client::protocol::wl_registry::{Event, WlRegistry};
    use wayland_client::{Connection, Dispatch};

    let (client, _server) = UnixStream::pair().expect("private protocol socket");
    let conn = Connection::from_socket(client).expect("Wayland connection");
    let queue = conn.new_event_queue::<super::platform_impl::WaylandSessionState>();
    let qh = queue.handle();
    let registry = conn.display().get_registry(&qh, ());
    let backend = WaylandPlatform::new();
    #[cfg(alloc_frugal)]
    backend.set_ime_event_handler(Some(std::sync::Arc::new(|_, _| true)));
    let ime_ready = || {
        let available = backend.ime.available();
        assert_eq!(backend.capabilities().ime, available);
        available
    };
    let state = RefCell::new(super::platform_impl::WaylandSessionState::new(
        backend.clipboard.clone(),
        backend.ime.clone(),
    ));
    let send = |event| {
        <super::platform_impl::WaylandSessionState as Dispatch<WlRegistry, ()>>::event(
            &mut state.borrow_mut(),
            &registry,
            event,
            &(),
            &conn,
            &qh,
        );
    };
    let global = |name, interface: &str| Event::Global {
        name,
        interface: interface.to_string(),
        version: 1,
    };

    send(global(1, "wl_seat"));
    send(global(2, "zwp_text_input_manager_v3"));
    send(global(3, "wl_data_device_manager"));
    assert!(ime_ready() && backend.capabilities().clipboard);
    backend.ime_bridge().unwrap().focus_in(42);
    send(Event::GlobalRemove { name: 99 });
    assert!(ime_ready() && backend.capabilities().clipboard);
    let old_text_input = state.borrow().text_input.clone().expect("text input");
    send(global(7, "zwp_text_input_manager_v3"));
    send(Event::GlobalRemove { name: 2 });
    assert!(ime_ready() && backend.capabilities().clipboard);
    let surface =
        registry.bind::<wayland_client::protocol::wl_surface::WlSurface, _, _>(100, 1, &qh, ());
    <super::platform_impl::WaylandSessionState as Dispatch<
        wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3::ZwpTextInputV3,
        (),
    >>::event(
        &mut state.borrow_mut(),
        &old_text_input,
        wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3::Event::Enter { surface },
        &(),
        &conn,
        &qh,
    );
    assert!(!backend.ime_bridge().unwrap().is_active(), "old input must not activate new channel");
    send(Event::GlobalRemove { name: 7 });
    assert!(!ime_ready() && backend.capabilities().clipboard);
    send(global(4, "zwp_text_input_manager_v3"));
    assert!(ime_ready() && backend.capabilities().clipboard);
    let old_device = state.borrow().data_device.clone().expect("data device");
    send(global(8, "wl_data_device_manager"));
    send(Event::GlobalRemove { name: 3 });
    assert!(ime_ready() && backend.capabilities().clipboard);
    send(Event::GlobalRemove { name: 8 });
    assert!(ime_ready() && !backend.capabilities().clipboard);
    send(global(5, "wl_data_device_manager"));
    assert!(ime_ready() && backend.capabilities().clipboard);
    assert!(backend.set_clipboard_text("new selection"));
    <super::platform_impl::WaylandSessionState as Dispatch<
        wayland_client::protocol::wl_data_device::WlDataDevice,
        (),
    >>::event(
        &mut state.borrow_mut(),
        &old_device,
        wayland_client::protocol::wl_data_device::Event::Selection { id: None },
        &(),
        &conn,
        &qh,
    );
    assert_eq!(backend.get_clipboard_text(), "new selection");
    let old_seat = state.borrow().seat.clone().expect("seat");
    send(global(9, "wl_seat"));
    send(Event::GlobalRemove { name: 1 });
    assert!(ime_ready() && backend.capabilities().clipboard);
    send(Event::GlobalRemove { name: 9 });
    assert!(!ime_ready() && !backend.capabilities().clipboard);
    send(global(6, "wl_seat"));
    assert!(ime_ready() && backend.capabilities().clipboard);
    <super::platform_impl::WaylandSessionState as Dispatch<
        wayland_client::protocol::wl_seat::WlSeat,
        (),
    >>::event(
        &mut state.borrow_mut(),
        &old_seat,
        wayland_client::protocol::wl_seat::Event::Capabilities {
            capabilities: wayland_client::WEnum::Value(
                wayland_client::protocol::wl_seat::Capability::Keyboard,
            ),
        },
        &(),
        &conn,
        &qh,
    );
    assert!(state.borrow().keyboard.is_none(), "old seat must not configure the new seat");
}

#[cfg(target_os = "linux")]
#[test]
fn quitting_wayland_run_stops_its_event_loop_thread() {
    const CHILD: &str = "RW_TEST_WAYLAND_RUN_THREAD_CLEANUP";
    if std::env::var_os(CHILD).is_none() {
        let status = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "platform::wayland::tests::quitting_wayland_run_stops_its_event_loop_thread",
            ])
            .env(CHILD, "1")
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .status()
            .expect("run isolated test");
        assert!(status.success(), "isolated cleanup test failed");
        return;
    }

    fn thread_count() -> usize {
        std::fs::read_dir("/proc/self/task").expect("task list").count()
    }

    fn wait_for_threads(expected: usize, timeout: std::time::Duration) -> usize {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            let count = thread_count();
            if count <= expected || std::time::Instant::now() >= deadline {
                return count;
            }
            std::thread::yield_now();
        }
    }

    let before = thread_count();
    for _ in 0..3 {
        let backend = std::sync::Arc::new(WaylandPlatform::new());
        let running_backend = backend.clone();
        let thread = std::thread::spawn(move || running_backend.run());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while !backend.runtime.running.load(std::sync::atomic::Ordering::SeqCst) {
            assert!(std::time::Instant::now() < deadline, "Wayland run did not start");
            std::thread::yield_now();
        }
        assert!(backend.quit());
        thread.join().expect("Wayland run thread");
    }
    // A joined thread can briefly remain visible in /proc while the kernel removes its task.
    let after = wait_for_threads(before, std::time::Duration::from_secs(2));
    assert_eq!(after, before, "Wayland run leaked an event loop thread");

    let (release, wait) = std::sync::mpsc::channel();
    let extra = std::thread::spawn(move || wait.recv().expect("release test thread"));
    let after = wait_for_threads(before, std::time::Duration::from_millis(20));
    release.send(()).expect("release test thread");
    extra.join().expect("test thread");
    assert!(after > before, "a live extra thread must not pass the cleanup check");
    assert_eq!(wait_for_threads(before, std::time::Duration::from_secs(2)), before);
}

#[test]
fn seat_capability_removal_releases_and_recreates_input_objects() {
    use std::os::unix::net::UnixStream;
    use wayland_client::protocol::wl_seat::{Capability, Event, WlSeat};
    use wayland_client::{Connection, Dispatch, Proxy, WEnum};

    let (client, _server) = UnixStream::pair().expect("private protocol socket");
    let conn = Connection::from_socket(client).expect("Wayland connection");
    let queue = conn.new_event_queue::<super::platform_impl::WaylandSessionState>();
    let qh = queue.handle();
    let registry = conn.display().get_registry(&qh, ());
    let seat = registry.bind::<WlSeat, _, _>(1, 7, &qh, ());
    let backend = WaylandPlatform::new();
    let mut state = super::platform_impl::WaylandSessionState::new(
        backend.clipboard.clone(),
        backend.ime.clone(),
    );
    state.seat = Some(seat.clone());
    let send = |state: &mut super::platform_impl::WaylandSessionState, capabilities| {
        <super::platform_impl::WaylandSessionState as Dispatch<WlSeat, ()>>::event(
            state,
            &seat,
            Event::Capabilities { capabilities: WEnum::Value(capabilities) },
            &(),
            &conn,
            &qh,
        );
    };

    send(&mut state, Capability::Keyboard | Capability::Pointer);
    let old_keyboard = state.keyboard.clone().expect("keyboard");
    let old_pointer = state.pointer.clone().expect("pointer");
    send(&mut state, Capability::Keyboard);
    assert_eq!(state.keyboard.as_ref().unwrap().id(), old_keyboard.id());
    assert!(state.pointer.is_none());
    assert!(!old_pointer.is_alive());
    send(&mut state, Capability::empty());
    assert!(state.keyboard.is_none() && state.pointer.is_none());
    assert!(!old_keyboard.is_alive() && !old_pointer.is_alive());
    send(&mut state, Capability::Keyboard | Capability::Pointer);
    assert_ne!(state.keyboard.as_ref().unwrap().id(), old_keyboard.id());
    assert_ne!(state.pointer.as_ref().unwrap().id(), old_pointer.id());
}

#[test]
fn pre_present_notify_for_an_unknown_window_is_a_no_op() {
    // No session, no surface: the request must not panic or start a loop of its own.
    let backend = WaylandPlatform::new();
    backend.pre_present_notify(0xDEAD_BEEF);
}

/// The window is a real state record, so the ordinary widget operations still
/// round-trip on it.
#[test]
fn window_lifecycle() {
    let backend = WaylandPlatform::new();
    backend.init();

    let window = backend.create_window("Lifecycle", 0, 0, 200, 120);
    assert!(window > 0, "Window should be created");

    backend.set_widget_text(window, "UpdatedTitle");
    assert_eq!(backend.get_widget_text(window), "UpdatedTitle");

    backend.show_widget(window);
    assert!(backend.is_widget_visible(window), "Window should be visible");

    backend.hide_widget(window);
    assert!(!backend.is_widget_visible(window), "Window should be hidden");

    backend.set_widget_enabled(window, false);
    assert!(!backend.is_widget_enabled(window), "Window should be disabled");

    backend.set_widget_geometry(window, 20, 20, 320, 240);

    backend.set_widget_accessibility_name(window, "MainWindow");
    assert_eq!(backend.get_widget_accessibility_name(window), "MainWindow");

    assert!(backend.destroy_widget(window), "Window should be destroyed");
    assert!(!backend.destroy_widget(window), "A destroyed window cannot be destroyed twice");
}

/// Exercises the local clipboard contract without connecting to a compositor.
#[test]
fn clipboard_roundtrip() {
    const CHILD: &str = "RW_TEST_WAYLAND_LOCAL_CLIPBOARD_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args(["--exact", "platform::wayland::tests::clipboard_roundtrip", "--nocapture"])
            .env(CHILD, "1")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET")
            .env_remove("XDG_RUNTIME_DIR")
            .output()
            .expect("run isolated local clipboard test");
        assert!(
            output.status.success()
                && String::from_utf8_lossy(&output.stdout)
                    .contains("test result: ok. 1 passed; 0 failed;"),
            "isolated local clipboard test failed: status={}\nstdout:\n{}\nstderr:\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }

    let backend = WaylandPlatform::new();
    backend.init();

    // Create a window so the backend is fully initialised.
    let _window = backend.create_window("ClipTest", 0, 0, 200, 120);

    // Clipboard set/get roundtrip.
    assert!(backend.set_clipboard_text("wayland_clip_test"), "Should set clipboard text");
    assert_eq!(backend.get_clipboard_text(), "wayland_clip_test", "Clipboard text should match");

    // Overwrite with new content.
    assert!(backend.set_clipboard_text("updated_clip"), "Should overwrite clipboard");
    assert_eq!(backend.get_clipboard_text(), "updated_clip", "Updated clipboard text should match");

    // Empty string.
    assert!(backend.set_clipboard_text(""), "Should set empty clipboard");
    assert_eq!(backend.get_clipboard_text(), "", "Empty clipboard should match");
    assert_eq!(backend.clipboard_text().as_deref(), Some(""));

    assert!(backend.set_clipboard_text("stale"));
    let clipboard = backend.clipboard_backend().expect("clipboard backend");
    assert!(clipboard
        .set_contents(crate::platform::clipboard::ClipboardContent::Rtf(b"{\\rtf1}".to_vec())));
    assert_eq!(backend.get_clipboard_text(), "", "RTF must not restore previous text");
    assert_eq!(backend.clipboard_text(), None, "RTF alone is not plain text");
    assert!(clipboard.set_contents(crate::platform::clipboard::ClipboardContent::Html {
        html: "<b>markup</b>".into(),
        plain: "".into(),
    }));
    assert_eq!(backend.clipboard_text().as_deref(), Some(""));
}

/// PLAT-12 end-to-end: an **external** selection (set by `wl-copy` after this process owns a
/// focused window) must be readable on the very first paste.
///
/// Requires `RW_WL_COPY` and a live compositor with a seat.
#[test]
#[ignore = "requires an isolated Wayland compositor and RW_WL_COPY"]
fn first_paste_reads_an_external_source() {
    let wl_copy = std::env::var("RW_WL_COPY").expect("RW_WL_COPY must name wl-copy");
    use std::io::Write as _;
    use std::process::{Command, Stdio};

    let expected = format!("external-paste-{}", std::process::id());
    let backend = WaylandPlatform::new();
    backend.init();
    let window = backend.create_window("ExternalClipTest", 0, 0, 200, 120);
    assert!(window > 0, "the external-clipboard probe needs a live compositor window");
    backend.show_widget(window);

    // Pump the backend's native loop so the window is mapped and focused, then let an **external**
    // process take the selection and read it on this thread.
    let first = std::thread::scope(|scope| {
        scope.spawn(|| backend.run());
        std::thread::sleep(std::time::Duration::from_millis(250));

        let mut child = Command::new(&wl_copy)
            .arg("--foreground")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn wl-copy");
        child
            .stdin
            .take()
            .expect("wl-copy stdin")
            .write_all(expected.as_bytes())
            .expect("write the external clipboard payload");
        std::thread::sleep(std::time::Duration::from_millis(150));

        let value = backend.get_clipboard_text();
        let _ = child.kill();
        let _ = child.wait();
        backend.quit();
        value
    });
    assert_eq!(first, expected, "the first paste after an external copy must not be empty");
}

#[test]
#[ignore = "requires an isolated Wayland compositor and RW_WL_PASTE"]
fn a_write_before_the_first_serial_reaches_an_external_client() {
    let wl_paste = std::env::var("RW_WL_PASTE").expect("RW_WL_PASTE must name wl-paste");
    let expected = format!("deferred-copy-{}", std::process::id());
    let backend = WaylandPlatform::new();
    backend.set_clipboard_text(&expected);
    backend.init();
    let window = backend.create_window("DeferredCopyTest", 0, 0, 200, 120);
    assert!(window > 0);
    backend.show_widget(window);

    let output = std::thread::scope(|scope| {
        scope.spawn(|| backend.run());
        std::thread::sleep(std::time::Duration::from_millis(250));
        let output = std::process::Command::new(wl_paste)
            .arg("--no-newline")
            .output()
            .expect("run wl-paste");
        backend.quit();
        output
    });
    assert!(output.status.success(), "wl-paste failed: {:?}", output);
    assert_eq!(output.stdout, expected.as_bytes());
    assert!(backend.destroy_widget(window));
}

#[test]
#[ignore = "requires an isolated Wayland compositor and RW_WL_COPY"]
fn external_rtf_preserves_its_structured_type() {
    let wl_copy = std::env::var("RW_WL_COPY").expect("RW_WL_COPY must name wl-copy");
    use std::io::Write as _;
    use std::process::{Command, Stdio};

    let backend = WaylandPlatform::new();
    backend.init();
    let window = backend.create_window("ExternalRtfTest", 0, 0, 200, 120);
    assert!(window > 0);
    backend.show_widget(window);
    let clipboard = backend.clipboard_backend().expect("Wayland clipboard");
    let results = std::thread::scope(|scope| {
        scope.spawn(|| backend.run());
        std::thread::sleep(std::time::Duration::from_millis(250));
        let mut results = Vec::new();
        for mime in ["text/rtf", "application/rtf"] {
            let mut child = Command::new(&wl_copy)
                .args(["--foreground", "--type", mime])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("spawn wl-copy");
            child.stdin.take().expect("wl-copy stdin").write_all(b"{\\rtf1 test}").expect("write");
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
            while !clipboard.has_format(mime) && std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let mut content = clipboard.get_contents();
            while content.is_none() && std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(10));
                content = clipboard.get_contents();
            }
            let plain_offered = clipboard.has_format("text/plain");
            let plain = backend.get_clipboard_text();
            results.push((mime, clipboard.has_format(mime), content, plain_offered, plain));
            let _ = child.kill();
            let _ = child.wait();
        }
        backend.quit();
        results
    });
    for (mime, offered, content, plain_offered, plain) in results {
        assert!(offered, "{mime} was not advertised");
        assert_eq!(
            content,
            Some(crate::platform::clipboard::ClipboardContent::Rtf(b"{\\rtf1 test}".to_vec())),
            "{mime} must produce structured RTF"
        );
        if plain_offered {
            assert_eq!(plain, "{\\rtf1 test}", "{mime} must retain the offered plain text");
        }
    }
    assert!(backend.destroy_widget(window));
}

#[test]
#[ignore = "requires an isolated Wayland compositor and RW_WL_COPY"]
fn an_external_selection_does_not_expose_a_stale_local_format() {
    let wl_copy = std::env::var("RW_WL_COPY").expect("RW_WL_COPY must name wl-copy");
    use std::io::Write as _;
    use std::process::{Command, Stdio};

    let backend = WaylandPlatform::new();
    backend.init();
    let window = backend.create_window("ClipboardSelectionTest", 0, 0, 200, 120);
    assert!(window > 0);
    backend.show_widget(window);
    let clipboard = backend.clipboard_backend().expect("Wayland clipboard");
    let old_type = "application/vnd.rust-widgets-old";
    let new_type = "application/vnd.rust-widgets-new";
    assert!(clipboard.set_contents_with_type(old_type, b"old"));

    let (
        observed_new,
        observed_old,
        old_data,
        new_data,
        generation_before,
        generation_after,
        cleared,
        contents_after_clear,
        text_after_clear,
    ) = std::thread::scope(|scope| {
        scope.spawn(|| backend.run());
        std::thread::sleep(std::time::Duration::from_millis(250));
        let mut child = Command::new(&wl_copy)
            .args(["--foreground", "--type", new_type])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn wl-copy");
        child.stdin.take().expect("wl-copy stdin").write_all(b"new").expect("write selection");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while !clipboard.has_format(new_type) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let observed_new = clipboard.has_format(new_type);
        let observed_old = clipboard.has_format(old_type);
        let old_data = clipboard.get_contents_for_type(old_type);
        let generation_before = backend.clipboard.generation();
        let new_data = clipboard.get_contents_for_type(new_type);
        let generation_after = backend.clipboard.generation();
        let _ = child.kill();
        let _ = child.wait();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while clipboard.has_format(new_type) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let cleared = !clipboard.has_format(new_type);
        let contents_after_clear = clipboard.get_contents();
        let text_after_clear = backend.get_clipboard_text();
        backend.quit();
        (
            observed_new,
            observed_old,
            old_data,
            new_data,
            generation_before,
            generation_after,
            cleared,
            contents_after_clear,
            text_after_clear,
        )
    });
    assert!(backend.destroy_widget(window));
    assert!(observed_new, "external selection was not received");
    assert!(!observed_old, "the old local format is not in the external selection");
    assert_eq!(old_data, None, "a missing external format must not return stale local data");
    assert_eq!(
        new_data.as_deref(),
        Some(b"new".as_slice()),
        "generation before/after read: {generation_before}/{generation_after}"
    );
    assert!(cleared, "the external selection was not cleared");
    assert_eq!(contents_after_clear, None, "clearing must not restore the old local contents");
    assert_eq!(text_after_clear, "", "clearing must not restore the old local text");
}

#[test]
fn menu_system() {
    let backend = WaylandPlatform::new();
    backend.init();

    let window = backend.create_window("MenuTest", 0, 0, 400, 300);
    let menu_bar = backend.create_menu_bar(window, 0, 0, 400, 24);
    assert!(menu_bar > 0, "MenuBar should be created");

    let file_menu = backend.create_menu(menu_bar, "File", 0, 24, 100, 24);
    assert!(file_menu > 0, "File menu should be created");

    let new_item = backend.menu_add_item(file_menu, "New", Some("Ctrl+N"));
    assert!(new_item > 0, "New menu item should be created");

    let open_item = backend.menu_add_item(file_menu, "Open", Some("Ctrl+O"));
    assert!(open_item > 0, "Open menu item should be created");

    let quit_item = backend.menu_add_item(file_menu, "Quit", Some("Ctrl+Q"));
    assert!(quit_item > 0, "Quit menu item should be created");

    assert!(
        backend.attach_menu_bar_to_window(window, menu_bar),
        "Should attach menu bar to window"
    );

    // Inject and poll menu trigger.
    assert!(backend.inject_menu_trigger(open_item), "Should inject menu trigger");
    assert_eq!(backend.poll_menu_triggered(), Some(open_item), "Should poll open item");

    // Second trigger.
    assert!(backend.inject_menu_trigger(quit_item), "Should inject quit trigger");
    assert_eq!(backend.poll_menu_triggered(), Some(quit_item), "Should poll quit item");
}

#[test]
fn widget_trigger_events() {
    use crate::platform::WidgetTriggerKind;

    let backend = WaylandPlatform::new();
    backend.init();

    let window = backend.create_window("TriggerTest", 0, 0, 200, 120);

    assert!(
        backend.inject_widget_trigger_event(window, WidgetTriggerKind::Clicked),
        "Should inject click event"
    );

    let event = backend.poll_widget_trigger_event();
    assert!(event.is_some(), "Should poll trigger event");
    assert_eq!(event.unwrap().widget_id, window);
    assert_eq!(event.unwrap().kind, WidgetTriggerKind::Clicked, "Should match Clicked kind");
    assert_eq!(backend.poll_widget_triggered(), None, "The queue must be drained");
}

#[test]
fn invalid_parent_and_kind_validation() {
    let backend = WaylandPlatform::new();
    backend.init();

    let window = backend.create_window("Validation", 0, 0, 400, 300);
    assert!(window > 0);

    let bogus = 9999;

    // A menu must hang off a menu bar (or another menu), not a window.
    assert_eq!(backend.create_menu(window, "File", 0, 0, 10, 10), 0);

    let menu_bar = backend.create_menu_bar(window, 0, 0, 400, 24);
    assert!(menu_bar > 0);
    let menu = backend.create_menu(menu_bar, "File", 0, 0, 10, 10);
    assert!(menu > 0, "menu under a menu bar must succeed");

    // Menu item requires a menu parent.
    assert_eq!(backend.menu_add_item(window, "Bad", None), 0);
    let item = backend.menu_add_item(menu, "Open", None);
    assert!(item > 0);

    // Only a menu item may be injected as a menu trigger.
    assert!(!backend.inject_menu_trigger(window));
    assert!(!backend.inject_menu_trigger(menu_bar));
    assert!(backend.inject_menu_trigger(item));

    // attach_menu_bar_to_window validates both ids and their kinds.
    assert!(!backend.attach_menu_bar_to_window(bogus, menu_bar));
    assert!(!backend.attach_menu_bar_to_window(window, bogus));
    assert!(!backend.attach_menu_bar_to_window(window, item));
    assert!(backend.attach_menu_bar_to_window(window, menu_bar));

    // inject_widget_trigger_event rejects unknown ids.
    use crate::platform::WidgetTriggerKind;
    assert!(!backend.inject_widget_trigger_event(bogus, WidgetTriggerKind::Clicked));
    assert!(backend.inject_widget_trigger_event(window, WidgetTriggerKind::Clicked));

    // Destroying a menu bar detaches it from its window.
    assert!(backend.destroy_widget(menu_bar));
    assert_eq!(backend.create_menu(window, "File", 0, 0, 10, 10), 0);
}

#[test]
fn drag_and_drop() {
    let backend = WaylandPlatform::new();
    backend.init();

    let window = backend.create_window("DragTest", 0, 0, 400, 300);
    assert_ne!(window, 0, "drag source window creation failed");

    // Begin drag from the window; the library paints the drag source's feedback.
    assert!(backend.begin_drag(window, "text/plain", b"drag payload"), "Should begin drag");

    // Poll drop event.
    let drop = backend.poll_drop_event();
    assert!(drop.is_some(), "Should poll drop event");
    let drop = drop.unwrap();
    assert_eq!(drop.source_widget_id, window);
    assert_eq!(drop.mime, "text/plain");
    assert_eq!(drop.payload, b"drag payload");
}

#[test]
fn ime_and_accessibility_stores_are_not_capabilities() {
    let backend = WaylandPlatform::new();
    backend.init();

    let window = backend.create_window("IMETest", 0, 0, 400, 300);
    assert_ne!(window, 0);
    let capabilities_before = backend.capabilities();

    // The IME flag is a per-widget flag the input path consults, so it round-trips
    // on the window even though the host creates no text field for it.
    assert!(backend.set_widget_ime_enabled(window, true), "Should enable IME");
    assert!(backend.is_widget_ime_enabled(window), "IME should be enabled");

    assert!(backend.set_widget_ime_enabled(window, false), "Should disable IME");
    assert!(!backend.is_widget_ime_enabled(window), "IME should be disabled");

    // Accessibility name roundtrip.
    assert!(
        backend.set_widget_accessibility_name(window, "InputField"),
        "Should set accessibility name"
    );
    assert_eq!(
        backend.get_widget_accessibility_name(window),
        "InputField",
        "Accessibility name should match"
    );

    // # What this test does *not* show, stated so it is not read as the opposite
    //
    // These round-trips are `BackendState` fields — a flag store. They prove the storage works;
    // they say nothing about whether the *capability* exists, and treating them as evidence was
    // how `ime: true`/`accessibility: true` stayed in `capabilities()` while both
    // `ime_bridge()` and `accessibility_bridge()` returned the trait default `None`. A widget can
    // have "IME enabled" in this store with no input-method client behind it, and an
    // "accessibility name" with no accessibility tree to publish it to.
    //
    // The two assertions below pin that distinction, because it is the whole reason this test
    // exists in this shape rather than as a capability check.
    let caps = backend.capabilities();
    assert!(!backend.is_widget_ime_enabled(window));
    assert_eq!(caps.ime, capabilities_before.ime, "widget state must not change IME capability");
    assert_eq!(
        caps.accessibility, capabilities_before.accessibility,
        "widget metadata must not change accessibility capability"
    );
}
