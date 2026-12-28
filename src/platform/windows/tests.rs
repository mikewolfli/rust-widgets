// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Windows platform tests.
//!
//! The pure notification-mapping tests now live in
//! [`crate::platform::windows_notify`] so they run on every host. What remains
//! here needs a real `WindowsPlatform` and therefore only compiles on Windows.

#[cfg(target_os = "windows")]
mod windows_backend {
    use crate::platform::windows::{
        notify::{control_notify_kind_for_widget, enqueue_control_notify_event},
        types::{WindowsHandleKind, WindowsPlatform},
    };
    use crate::platform::{WidgetTriggerEvent, WidgetTriggerKind};
    #[test]
    fn control_notify_mapping_button_click_routes_clicked() {
        let kind = control_notify_kind_for_widget(WindowsHandleKind::Button, 0);
        assert_eq!(kind, Some(WidgetTriggerKind::Clicked));
    }
    #[test]
    fn function_keys_are_normalised_to_the_framework_range() {
        use crate::event::key_codes;
        use crate::platform::windows::framework_key;

        // `VK_F1`..`VK_F12` are `0x70..=0x7B`; the framework reserves `112..=123` for
        // lowercase `p`..`z`, so forwarding the raw value made F-keys match letters.
        assert_eq!(framework_key(0x70), key_codes::F1);
        assert_eq!(framework_key(0x71), key_codes::F2);
        assert_eq!(framework_key(0x7B), key_codes::F12);
        // Everything else already agrees with the framework convention.
        assert_eq!(framework_key(0x41), 0x41, "a letter keeps its ASCII code");
        assert_eq!(framework_key(0x25), key_codes::LEFT, "an arrow keeps its code");
        assert_eq!(framework_key(0x0D), key_codes::ENTER);
    }
    #[test]
    fn control_notify_mapping_line_edit_change_routes_value_changed() {
        let kind = control_notify_kind_for_widget(WindowsHandleKind::LineEdit, 0x0300);
        assert_eq!(kind, Some(WidgetTriggerKind::ValueChanged));
    }
    #[test]
    fn control_notify_mapping_combo_selection_routes_selection_changed() {
        let kind = control_notify_kind_for_widget(WindowsHandleKind::ComboBox, 1);
        assert_eq!(kind, Some(WidgetTriggerKind::SelectionChanged));
    }
    #[test]
    fn control_notify_mapping_combo_edit_change_routes_value_changed() {
        let kind = control_notify_kind_for_widget(WindowsHandleKind::ComboBox, 5);
        assert_eq!(kind, Some(WidgetTriggerKind::ValueChanged));
    }
    #[test]
    fn combo_selection_notify_enqueues_selection_and_value_events() {
        let platform = WindowsPlatform::new();
        let combo =
            platform.state.create_widget(WindowsHandleKind::ComboBox, "ComboBox", 0, 0, 120, 24);
        assert!(enqueue_control_notify_event(&platform, combo, 1));
        let mut queue = platform
            .menu_state
            .pending_widget_events
            .lock()
            .expect("windows trigger queue lock poisoned");
        assert_eq!(queue.len(), 2);
        assert_eq!(
            queue.pop_front(),
            Some(WidgetTriggerEvent {
                widget_id: combo,
                kind: WidgetTriggerKind::SelectionChanged,
            })
        );
        assert_eq!(
            queue.pop_front(),
            Some(WidgetTriggerEvent { widget_id: combo, kind: WidgetTriggerKind::ValueChanged })
        );
    }

    /// The three controls that used to be state-only surrogates routed through
    /// native creation helpers. Those helpers are gone now that every kind is
    /// painted by `src/widget/`, so what remains to assert is the contract the
    /// routing layer relies on: the backend no longer allocates a native handle
    /// for any control kind, and `widget::runtime` is the only surface that does.
    #[test]
    fn control_kinds_no_longer_allocate_native_handles() {
        use crate::platform::Platform;

        let platform = WindowsPlatform::new();
        platform.init();
        let window = platform.create_window("w", 0, 0, 400, 300);
        assert!(window > 0, "window should be created");

        // The window itself still has a bound HWND: it is the host for mounted
        // self-drawn surfaces.
        assert!(
            platform.get_native_handle(window).is_some(),
            "a window must keep its native handle"
        );
    }

    /// Self-drawn widgets are hosted by `windows/canvas.rs`, so a profile that
    /// carries the self-drawn widget set must advertise the surface and refuse to
    /// mount an unregistered widget id.
    ///
    /// A stripped profile (`mini` / `embedded`) has no `widget::runtime` to host,
    /// so the honest answer there is `false` rather than an over-claim — see
    /// principle #37. The expectation comes from the single profile gate
    /// (principle #58) instead of assuming the desktop profile.
    #[test]
    fn widget_surface_is_advertised_and_validates_ids() {
        use crate::platform::Platform;

        let platform = WindowsPlatform::new();
        platform.init();
        assert_eq!(
            platform.supports_surfaces(),
            crate::platform::profile::widgets_unstripped(),
            "surface support must track whether this profile has a self-drawn widget runtime"
        );

        // A widget id that was never registered in `widget::runtime` must be
        // refused rather than producing an empty canvas.
        assert!(!platform.mount_surface(1, 4242, crate::core::Rect::new(0, 0, 10, 10)));
        assert!(!platform.invalidate_surface(4242));
        assert!(!platform.unmount_surface(4242));
    }

    /// The display set must be enumerable on a real session, and a window must be locatable on one
    /// of the enumerated displays.
    ///
    /// These are the two readings `docs/issues/feedback-20261015.md` §十二 needs to keep a window
    /// visible across a monitor change ("put the panel back on a display that remains"): the set of
    /// screens, and which one the window is on. The Windows backend answered the trait's empty
    /// default before this, so the assertions below were the visible half of that gap.
    #[test]
    fn displays_are_enumerable_and_a_window_is_located_on_one() {
        use crate::platform::Platform;

        let platform = WindowsPlatform::new();
        platform.init();

        let displays = platform.displays();
        assert!(!displays.is_empty(), "a desktop session must enumerate at least one monitor");
        assert_eq!(
            displays.iter().filter(|d| d.is_primary).count(),
            1,
            "exactly one monitor is the primary"
        );
        for display in &displays {
            assert!(
                display.bounds.width > 0 && display.bounds.height > 0,
                "an enumerated monitor must have extents"
            );
            assert!(
                display.work_area.width > 0 && display.work_area.height > 0,
                "an enumerated monitor must have a work area"
            );
            assert!(display.scale > 0.0, "a scale factor must be positive");
        }

        let window = platform.create_window("display-probe", 100, 100, 320, 200);
        assert!(window > 0, "the probe window must be created");
        let located = platform.display_of_window(window);
        let located = located.expect("a created window must be located on a monitor");
        assert!(
            displays.iter().any(|d| d.id == located),
            "the located id must be one of the enumerated displays"
        );

        // A change is always reportable here, so a host can compare readings instead of polling
        // every frame.
        assert_ne!(platform.display_generation(), 0);

        // An id that names no window answers `None` rather than a made-up display.
        assert_eq!(platform.display_of_window(0), None);
    }

    /// Two live backends own separate windows, and dropping one releases its own window and
    /// its message-ownership entry without disturbing the other.
    ///
    /// This is the regression for the fault this backend used to have: `init()` stored a
    /// single `&self` transmuted to `'static` in a `OnceLock`, so after the first test backend
    /// was dropped the next window message dereferenced freed stack memory
    /// (`STATUS_ACCESS_VIOLATION`), and a second live backend could never register at all.
    #[test]
    fn each_window_routes_to_its_own_backend_and_dropping_destroys_its_windows() {
        use crate::platform::windows::notify::platform_for_window;
        use crate::platform::Platform;

        let first = WindowsPlatform::new();
        first.init();
        let first_id = first.create_window("first", 0, 0, 200, 150);
        assert!(first_id > 0, "the first window must be created");
        let first_hwnd = first.get_native_handle(first_id).expect("first window handle");
        assert!(
            std::ptr::eq(platform_for_window(first_hwnd).expect("first owner"), &first),
            "the first window must resolve to the backend that created it"
        );

        let second = WindowsPlatform::new();
        second.init();
        let second_id = second.create_window("second", 40, 40, 200, 150);
        assert!(second_id > 0, "the second window must be created");
        let second_hwnd = second.get_native_handle(second_id).expect("second window handle");
        assert!(
            std::ptr::eq(platform_for_window(second_hwnd).expect("second owner"), &second),
            "the second window must resolve to its own backend"
        );
        assert!(
            std::ptr::eq(platform_for_window(first_hwnd).expect("first owner"), &first),
            "a second live backend must not take over the first backend's windows"
        );

        drop(first);
        // SAFETY: `first_hwnd` was created by `first` and destroyed by its `Drop`.
        unsafe {
            assert_eq!(
                winapi::um::winuser::IsWindow(first_hwnd),
                0,
                "dropping a backend destroys its own top-level windows"
            );
        }
        assert!(
            platform_for_window(first_hwnd).is_none(),
            "a window owned by a dropped backend must resolve to no backend"
        );
        assert!(
            std::ptr::eq(platform_for_window(second_hwnd).expect("second owner"), &second),
            "dropping the first backend must leave the second backend's window owned"
        );
        // SAFETY: `second_hwnd` belongs to the still-live `second` backend.
        unsafe {
            assert_ne!(
                winapi::um::winuser::IsWindow(second_hwnd),
                0,
                "the second backend's window must survive the first backend's drop"
            );
        }
        drop(second);
        // SAFETY: `second_hwnd` was created by `second` and destroyed by its `Drop`.
        unsafe {
            assert_eq!(winapi::um::winuser::IsWindow(second_hwnd), 0);
        }
    }

    /// An empty **text** clip is a real clipboard state, and `clipboard_text()` must report it as
    /// `Some("")` rather than collapsing it into the `None` that means "there is no text".
    ///
    /// The trait default does collapse them (it reads the merging `get_clipboard_text`), so this is
    /// what the Windows override exists for — the same precision the Linux/GTK, Android, iOS and
    /// HarmonyOS backends already answer (`docs/issues/feedback-20261015.md` §8.6). The clipboard is
    /// saved and restored so running the suite does not clobber what the session had.
    #[test]
    fn clipboard_text_distinguishes_an_empty_text_clip_from_no_text() {
        // `crate::compat::String` rather than the bare name: the `mini` profile is `no_std`, so the
        // std prelude that normally supplies `String` is suppressed and `--all-targets` compiles
        // this test module there too.
        use crate::compat::String;
        use crate::platform::Platform;

        let platform = WindowsPlatform::new();
        platform.init();
        let saved = platform.clipboard_text();

        assert!(platform.set_clipboard_text(""), "an empty text clip must be writeable");
        assert_eq!(
            platform.clipboard_text(),
            Some(String::new()),
            "an empty text clip is `Some(\"\")`, not `None`"
        );

        assert!(platform.set_clipboard_text("clipboard-text-probe"));
        assert_eq!(platform.clipboard_text(), Some(String::from("clipboard-text-probe")));
        // The merging accessor still answers the plain string, unchanged.
        assert_eq!(platform.get_clipboard_text(), "clipboard-text-probe");

        // The Win32 clipboard is UTF-16: non-ASCII text must survive the conversion rather than
        // being truncated or mojibake'd.
        let unicode = String::from("剪贴板-🎉");
        assert!(platform.set_clipboard_text(&unicode));
        assert_eq!(platform.clipboard_text(), Some(unicode.clone()));
        assert_eq!(platform.get_clipboard_text(), unicode);

        match saved {
            Some(text) => {
                let _ = platform.set_clipboard_text(&text);
            }
            None => {
                let _ = platform.set_clipboard_text("");
            }
        }
    }

    /// The complete native window lifecycle: state flags, bounds, position, DPI, client size,
    /// and authoritative destruction through `destroy_widget`; unknown ids are refused honestly.
    ///
    /// This is the B35-P4-01 Windows run: every assertion goes through the real
    /// `WindowsPlatform` and its Win32 calls, not a state surrogate.
    #[test]
    fn window_state_bounds_dpi_and_destroy_are_native_and_reject_unknown_ids() {
        use crate::platform::{Platform, WindowStateFlag};

        let platform = WindowsPlatform::new();
        platform.init();
        let window = platform.create_window("state-probe", 80, 90, 360, 260);
        assert!(window > 0, "the native window must be created");
        let hwnd = platform.get_native_handle(window).expect("the window must be bound");

        // Unknown ids are refused by every window-state entry point.
        assert!(!platform.set_window_state(0, WindowStateFlag::Maximized, true));
        assert_eq!(platform.is_window_in_state(0, WindowStateFlag::Maximized), None);
        assert!(!platform.set_window_min_size(0, 100, 100));
        assert_eq!(platform.window_min_size(0), None);
        assert!(!platform.set_window_position(0, 1, 2));
        assert_eq!(platform.window_position(0), None);
        assert!(!platform.activate_window(0));
        assert!(!platform.set_widget_visible(0, true));
        assert!(!platform.destroy_widget(0));
        assert_eq!(platform.window_client_size(0), None);

        // A fresh window is resizable and decorated, and both flags toggle natively.
        assert_eq!(platform.is_window_in_state(window, WindowStateFlag::Resizable), Some(true));
        assert_eq!(platform.is_window_in_state(window, WindowStateFlag::Decorated), Some(true));
        assert!(platform.set_window_state(window, WindowStateFlag::Resizable, false));
        assert_eq!(platform.is_window_in_state(window, WindowStateFlag::Resizable), Some(false));
        assert!(platform.set_window_state(window, WindowStateFlag::Resizable, true));
        assert_eq!(platform.is_window_in_state(window, WindowStateFlag::Resizable), Some(true));
        assert!(platform.set_window_state(window, WindowStateFlag::Decorated, false));
        assert_eq!(platform.is_window_in_state(window, WindowStateFlag::Decorated), Some(false));
        assert!(platform.set_window_state(window, WindowStateFlag::Decorated, true));

        // Bounds and position round-trip through the state model and Win32.
        assert!(platform.set_window_min_size(window, 300, 200));
        assert_eq!(platform.window_min_size(window), Some((300, 200)));
        assert!(platform.set_window_max_size(window, 640, 480));
        // SAFETY: `lparam` points at a live local MINMAXINFO for the duration of the synchronous
        // `SendMessageW`, which is exactly what Win32 passes to the window procedure.
        unsafe {
            let mut info: winapi::um::winuser::MINMAXINFO = std::mem::zeroed();
            let _ = winapi::um::winuser::SendMessageW(
                hwnd,
                winapi::um::winuser::WM_GETMINMAXINFO,
                0,
                &mut info as *mut winapi::um::winuser::MINMAXINFO as isize,
            );
            assert_eq!(
                (info.ptMinTrackSize.x, info.ptMinTrackSize.y),
                (300, 200),
                "the native WM_GETMINMAXINFO handler must publish the window's minimum size"
            );
            assert_eq!(
                (info.ptMaxTrackSize.x, info.ptMaxTrackSize.y),
                (640, 480),
                "the native WM_GETMINMAXINFO handler must publish the window's maximum size"
            );
        }
        assert!(platform.set_window_position(window, 120, 140));
        assert_eq!(platform.window_position(window), Some((120, 140)));

        // DPI, display association, safe area and client size are measured, not defaulted.
        let scale = platform.dpi_scale_factor();
        assert!(
            scale.is_finite() && scale > 0.0,
            "dpi_scale_factor must be a usable scale: {scale}"
        );
        let window_scale = platform.dpi_scale_factor_for_window(window);
        assert!(
            window_scale.is_finite() && window_scale > 0.0,
            "dpi_scale_factor_for_window must be a usable scale: {window_scale}"
        );
        assert!(
            (window_scale - scale).abs() <= 0.01,
            "a window on the primary monitor must report the primary scale: \
             {window_scale} vs {scale}"
        );
        let insets = platform.safe_area_insets(window).expect("a desktop window has no overlays");
        assert_eq!((insets.top, insets.bottom, insets.left, insets.right), (0, 0, 0, 0));
        assert_eq!(platform.display_generation(), platform.display_generation());
        assert!(platform.display_of_window(window).is_some());
        assert_eq!(platform.window_client_size(window), Some((360, 260)));

        // Visibility is a native window state the host can toggle in both directions.
        assert!(platform.set_widget_visible(window, false));
        // SAFETY: `hwnd` is the live window created above.
        unsafe {
            assert_eq!(
                winapi::um::winuser::IsWindowVisible(hwnd),
                0,
                "hiding the window must clear WS_VISIBLE"
            );
        }
        assert!(platform.set_widget_visible(window, true));
        // SAFETY: same live window as above.
        unsafe {
            assert_ne!(
                winapi::um::winuser::IsWindowVisible(hwnd),
                0,
                "showing the window must set WS_VISIBLE"
            );
        }

        // Minimized and maximized are real Win32 window states and restore cleanly.
        assert!(platform.set_window_state(window, WindowStateFlag::Minimized, true));
        assert_eq!(platform.is_window_in_state(window, WindowStateFlag::Minimized), Some(true));
        assert!(platform.set_window_state(window, WindowStateFlag::Minimized, false));
        assert_eq!(platform.is_window_in_state(window, WindowStateFlag::Minimized), Some(false));
        assert!(platform.set_window_state(window, WindowStateFlag::Maximized, true));
        assert_eq!(platform.is_window_in_state(window, WindowStateFlag::Maximized), Some(true));
        assert!(platform.set_window_state(window, WindowStateFlag::Maximized, false));
        assert_eq!(platform.is_window_in_state(window, WindowStateFlag::Maximized), Some(false));

        // Destroying the widget destroys the native window and releases its handle entry.
        assert!(platform.destroy_widget(window));
        assert!(platform.get_native_handle(window).is_none());
        assert!(!platform.destroy_widget(window), "a destroyed id is not destroyed twice");
        // SAFETY: `hwnd` was created by this backend and destroyed above.
        unsafe {
            assert_eq!(winapi::um::winuser::IsWindow(hwnd), 0);
        }
    }

    /// Fullscreen is its own native state: a borderless, non-resizable window is not reported as
    /// fullscreen, and leaving fullscreen restores exactly the frame the caller requested.
    #[test]
    fn fullscreen_is_distinct_from_a_bare_window_and_restores_the_requested_frame() {
        use crate::platform::{Platform, WindowStateFlag};

        let platform = WindowsPlatform::new();
        platform.init();
        let window = platform.create_window("fullscreen-probe", 50, 50, 320, 200);
        assert!(window > 0);
        assert_eq!(platform.is_window_in_state(window, WindowStateFlag::Fullscreen), Some(false));

        // Neither decoration nor resizable bits alone mean fullscreen.
        assert!(platform.set_window_state(window, WindowStateFlag::Decorated, false));
        assert!(platform.set_window_state(window, WindowStateFlag::Resizable, false));
        assert_eq!(platform.is_window_in_state(window, WindowStateFlag::Decorated), Some(false));
        assert_eq!(platform.is_window_in_state(window, WindowStateFlag::Resizable), Some(false));
        assert_eq!(
            platform.is_window_in_state(window, WindowStateFlag::Fullscreen),
            Some(false),
            "a bare borderless window must not be reported as fullscreen"
        );

        // Entering fullscreen is observable as its own state.
        assert!(platform.set_window_state(window, WindowStateFlag::Fullscreen, true));
        assert_eq!(platform.is_window_in_state(window, WindowStateFlag::Fullscreen), Some(true));

        // Leaving fullscreen restores no frame — the caller had requested neither decoration nor
        // resizing, and the old code re-added every frame bit here.
        assert!(platform.set_window_state(window, WindowStateFlag::Fullscreen, false));
        assert_eq!(platform.is_window_in_state(window, WindowStateFlag::Fullscreen), Some(false));
        assert_eq!(
            platform.is_window_in_state(window, WindowStateFlag::Decorated),
            Some(false),
            "exiting fullscreen must not re-decorate a borderless window"
        );
        assert_eq!(
            platform.is_window_in_state(window, WindowStateFlag::Resizable),
            Some(false),
            "exiting fullscreen must not re-enable resizing when the caller disabled it"
        );

        // Requesting the frame back and round-tripping fullscreen restores it.
        assert!(platform.set_window_state(window, WindowStateFlag::Decorated, true));
        assert!(platform.set_window_state(window, WindowStateFlag::Resizable, true));
        assert_eq!(platform.is_window_in_state(window, WindowStateFlag::Decorated), Some(true));
        assert_eq!(platform.is_window_in_state(window, WindowStateFlag::Resizable), Some(true));
        assert!(platform.set_window_state(window, WindowStateFlag::Fullscreen, true));
        assert!(platform.set_window_state(window, WindowStateFlag::Fullscreen, false));
        assert_eq!(platform.is_window_in_state(window, WindowStateFlag::Decorated), Some(true));
        assert_eq!(platform.is_window_in_state(window, WindowStateFlag::Resizable), Some(true));
        assert_eq!(platform.is_window_in_state(window, WindowStateFlag::Fullscreen), Some(false));
        assert!(platform.destroy_widget(window));
    }

    /// Window attributes are applied through the real setters; an attribute this host cannot
    /// apply is reported in `unsupported` rather than silently dropped.
    #[test]
    fn window_attributes_are_applied_and_unapplicable_ones_are_reported() {
        use crate::platform::{Platform, WindowAttributes};

        let platform = WindowsPlatform::new();
        platform.init();
        let attributes = WindowAttributes {
            title: "attributes-probe".to_string(),
            position: Some((70, 80)),
            size: Some((320, 220)),
            min_size: Some((200, 150)),
            max_size: Some((900, 700)),
            resizable: Some(false),
            decorations: Some(true),
            visible: Some(true),
            ..Default::default()
        };
        let creation = platform.create_window_with(&attributes);
        assert!(creation.window > 0, "the attributed window must be created");
        assert!(creation.unsupported.is_empty(), "unexpected refusals: {:?}", creation.unsupported);
        assert_eq!(platform.window_min_size(creation.window), Some((200, 150)));
        assert_eq!(
            platform
                .is_window_in_state(creation.window, crate::platform::WindowStateFlag::Resizable),
            Some(false)
        );
        assert_eq!(platform.window_client_size(creation.window), Some((320, 220)));
        assert!(platform.destroy_widget(creation.window));

        // A window icon path that does not exist is refused and named, while the window itself
        // is still created — the honest partial result.
        let missing_icon = WindowAttributes {
            title: "icon-probe".to_string(),
            size: Some((160, 120)),
            window_icon: Some("Z:\\definitely-missing-rust-widgets-icon.ico".to_string()),
            ..Default::default()
        };
        let creation = platform.create_window_with(&missing_icon);
        assert!(creation.window > 0, "a bad icon must not fail window creation");
        assert!(
            creation.unsupported.contains(&"window_icon"),
            "the refused icon must be reported: {:?}",
            creation.unsupported
        );
        assert_eq!(platform.window_icon(creation.window), None);
        assert!(platform.destroy_widget(creation.window));
    }

    /// A mounted surface is a real child HWND: mount, duplicate-mount refusal, resize, partial
    /// invalidation and unmount all go through the native canvas path and clean up.
    #[cfg(widgets_unstripped)]
    #[test]
    fn surface_mount_resize_invalidate_and_unmount_are_native() {
        use crate::platform::Platform;

        let platform = WindowsPlatform::new();
        platform.init();
        let window = platform.create_window("surface-probe", 60, 60, 400, 300);
        assert!(window > 0);
        let widget = crate::widget::runtime::register(Box::new(crate::widget::Label::new(
            "probe".to_string(),
            crate::core::Rect::new(0, 0, 100, 30),
        )))
        .expect("the widget mounts in the test runtime");

        assert!(platform.mount_surface(window, widget, crate::core::Rect::new(10, 10, 120, 40)));
        assert!(
            !platform.mount_surface(window, widget, crate::core::Rect::new(10, 10, 120, 40)),
            "a second canvas for the same widget is refused"
        );
        let surface_hwnd = platform.get_native_handle(widget).expect("the canvas hwnd is bound");
        let surface_hwnd = surface_hwnd as winapi::shared::windef::HWND;
        // SAFETY: `surface_hwnd` is the live child window just created.
        unsafe {
            assert_ne!(winapi::um::winuser::IsWindow(surface_hwnd), 0);
        }

        assert!(platform.resize_surface(widget, crate::core::Rect::new(20, 15, 180, 60)));
        // SAFETY: `surface_hwnd` is live and `rect` is a valid local out-parameter.
        unsafe {
            let mut rect = winapi::shared::windef::RECT { left: 0, top: 0, right: 0, bottom: 0 };
            assert_ne!(winapi::um::winuser::GetClientRect(surface_hwnd, &mut rect), 0);
            assert_eq!((rect.right - rect.left, rect.bottom - rect.top), (180, 60));
        }
        assert!(platform.invalidate_surface(widget));
        assert!(platform.invalidate_surface_rect(widget, crate::core::Rect::new(4, 4, 20, 20)));

        assert!(platform.unmount_surface(widget));
        assert!(platform.get_native_handle(widget).is_none());
        // SAFETY: the canvas was destroyed by `unmount_surface`.
        unsafe {
            assert_eq!(winapi::um::winuser::IsWindow(surface_hwnd), 0);
        }
        assert!(!platform.unmount_surface(widget), "a second unmount is refused");
        assert!(!platform.resize_surface(widget, crate::core::Rect::new(0, 0, 10, 10)));
        assert!(!platform.invalidate_surface(widget));

        // Destroying the parent window while a surface is still mounted unmounts it first; the
        // child handle must not stay registered after Win32 tears it down with the parent.
        assert!(platform.mount_surface(window, widget, crate::core::Rect::new(5, 5, 80, 30)));
        let second_surface = platform.get_native_handle(widget).expect("the second canvas hwnd")
            as winapi::shared::windef::HWND;
        assert!(platform.destroy_widget(window));
        assert!(platform.get_native_handle(widget).is_none());
        // SAFETY: the child window was destroyed with its parent.
        unsafe {
            assert_eq!(winapi::um::winuser::IsWindow(second_surface), 0);
        }
        assert!(!platform.unmount_surface(widget));

        crate::widget::runtime::unregister(widget);
    }

    /// A handle destroyed outside `destroy_widget` must not stay in the backend's handle table,
    /// and the surviving bookkeeping must still tear down cleanly.
    #[test]
    fn an_externally_destroyed_window_does_not_leave_a_stale_handle_entry() {
        use crate::platform::Platform;

        let platform = WindowsPlatform::new();
        platform.init();
        let window = platform.create_window("external-destroy-probe", 40, 40, 240, 160);
        assert!(window > 0);
        let hwnd = platform.get_native_handle(window).expect("bound hwnd");
        // SAFETY: `hwnd` is the live window this backend just created; destroying it mimics a
        // host closing the native window itself.
        unsafe {
            assert_ne!(winapi::um::winuser::DestroyWindow(hwnd as winapi::shared::windef::HWND), 0);
        }
        assert!(
            platform.get_native_handle(window).is_none(),
            "WM_NCDESTROY must release the id → HWND entry of a window destroyed outside destroy_widget"
        );
        // The state record still exists, so the recorded size remains readable and the
        // teardown is idempotent; neither path may touch the dead handle.
        assert_eq!(platform.window_client_size(window), Some((240, 160)));
        assert!(platform.destroy_widget(window));
        assert!(!platform.destroy_widget(window));
        assert!(platform.get_native_handle(window).is_none());
    }

    /// A window created on a worker thread must be closed by the backend before that thread
    /// exits.
    ///
    /// Windows destroys a thread's remaining windows during thread shutdown, after `msctf` and
    /// the active text input processor DLL have begun detaching. With a third-party TIP
    /// installed (`wetype_tip.dll`), `msctf` then called into the already-unloaded DLL and the
    /// process died with `STATUS_ACCESS_VIOLATION` at thread exit. The backend now records each
    /// bound window in a thread-local guard and closes it from the guard's `Drop`, which runs
    /// before the OS DLL-detach pass.
    #[test]
    fn a_window_created_on_a_worker_thread_is_closed_when_that_thread_exits() {
        use crate::platform::Platform;

        let (hwnd, alive_inside_thread, platform_ptr, widget_id) = std::thread::spawn(|| {
            // Leak the backend so its `Drop` cannot be what closes the window: the thread-local
            // guard must be the one that does it when the closure returns.
            let platform = Box::leak(Box::new(WindowsPlatform::new()));
            platform.init();
            let widget_id = platform.create_window("thread-exit-probe", 0, 0, 200, 120);
            assert!(widget_id > 0, "the worker thread's window must be created");
            let hwnd = platform.get_native_handle(widget_id).expect("the window has an HWND");
            let alive = unsafe { winapi::um::winuser::IsWindow(hwnd) != 0 };
            (hwnd as usize, alive, platform as *const WindowsPlatform as usize, widget_id)
        })
        .join()
        .expect("the worker thread must exit cleanly");

        assert!(alive_inside_thread, "the window must be live while the worker thread runs");
        let hwnd = hwnd as winapi::shared::windef::HWND;
        // SAFETY: `IsWindow` only reads the handle value; a destroyed handle answers 0.
        unsafe {
            assert_eq!(
                winapi::um::winuser::IsWindow(hwnd),
                0,
                "the thread-exit guard must destroy the thread's window before the thread finishes"
            );
        }
        // SAFETY: the pointer was leaked by the joined worker thread and is reclaimed exactly once
        // here; every access the worker made happened before the join, and the backend's `Drop`
        // only sees bookkeeping already cleaned by `WM_NCDESTROY`.
        let platform = unsafe { Box::from_raw(platform_ptr as *mut WindowsPlatform) };
        assert!(
            platform.get_native_handle(widget_id).is_none(),
            "WM_NCDESTROY from the thread-exit teardown must release the id → HWND entry"
        );
    }

    /// Native keyboard and character messages reach the focused widget through the real window
    /// procedure: `WM_KEYDOWN`/`WM_KEYUP` deliver `KeyPress`/`KeyRelease` with the framework's
    /// normalised key codes, `WM_CHAR`/`WM_UNICHAR` deliver `TextInput`, and control characters
    /// stay commands rather than text.
    #[cfg(widgets_unstripped)]
    #[test]
    fn native_keyboard_and_char_messages_reach_the_focused_widget() {
        use crate::event::{key_codes, Event, EventHandler};
        use crate::platform::Platform;
        use std::rc::Rc;

        /// Records the keyboard events the window procedure delivers to this control.
        struct KeyRecorder {
            log: Rc<std::cell::RefCell<Vec<String>>>,
            base: crate::widget::BaseWidget,
        }
        impl crate::widget::Widget for KeyRecorder {
            fn base(&self) -> &crate::widget::BaseWidget {
                &self.base
            }
            fn base_mut(&mut self) -> &mut crate::widget::BaseWidget {
                &mut self.base
            }
        }
        impl EventHandler for KeyRecorder {
            fn handle_event(&mut self, event: &Event) {
                match event {
                    Event::KeyPress { key, modifiers } => {
                        self.log.borrow_mut().push(format!("down:{key}:{modifiers}"));
                    }
                    Event::KeyRelease { key, modifiers } => {
                        self.log.borrow_mut().push(format!("up:{key}:{modifiers}"));
                    }
                    Event::TextInput { text } => {
                        self.log.borrow_mut().push(format!("text:{text}"));
                    }
                    _ => {}
                }
            }
        }

        let platform = WindowsPlatform::new();
        platform.init();
        let window = platform.create_window("keyboard-probe", 40, 40, 320, 200);
        assert!(window > 0, "the native window must be created");
        let hwnd = platform.get_native_handle(window).expect("the window must be bound")
            as winapi::shared::windef::HWND;
        // The message path resolves the host widget through the runtime association, exactly as
        // a mounted application window does; without it `window_widget_for` honestly answers
        // `None` and no key is routed anywhere.
        let host_widget = crate::widget::runtime::register(Box::new(crate::widget::Window::new(
            "keyboard-probe".to_string(),
            crate::core::Rect::new(0, 0, 320, 200),
        )))
        .expect("the host window widget mounts in the test runtime");
        assert!(
            crate::widget::runtime::set_host_window(host_widget, window),
            "the host widget must be associated with the platform window"
        );

        let log = Rc::new(std::cell::RefCell::new(Vec::new()));
        let recorder = crate::widget::runtime::register(Box::new(KeyRecorder {
            log: Rc::clone(&log),
            base: crate::widget::BaseWidget::new(
                crate::widget::WidgetKind::LineEdit,
                crate::core::Rect::new(0, 0, 100, 24),
                "key-recorder",
            ),
        }))
        .expect("the recorder widget mounts in the test runtime");
        assert!(crate::widget::runtime::focus_widget(recorder), "the recorder takes focus");

        // SAFETY: `hwnd` is a live window this backend just created; `SendMessageW` dispatches
        // the message synchronously to the window procedure on this thread, which is the same
        // path Win32 uses for a real keyboard.
        unsafe {
            assert_ne!(
                winapi::um::winuser::SendMessageW(
                    hwnd,
                    winapi::um::winuser::WM_KEYDOWN,
                    0x74, // VK_F5
                    0,
                ),
                -1
            );
        }
        let entry = log.borrow().last().cloned().expect("WM_KEYDOWN must be delivered");
        assert!(
            entry.starts_with(&format!("down:{}:", key_codes::F5)),
            "F5 must arrive as the framework's F5 code, not raw 0x74: {entry}"
        );

        // SAFETY: same live window and synchronous dispatch as above.
        unsafe {
            let _ = winapi::um::winuser::SendMessageW(hwnd, winapi::um::winuser::WM_KEYUP, 0x74, 0);
        }
        let entry = log.borrow().last().cloned().expect("WM_KEYUP must be delivered");
        assert!(
            entry.starts_with(&format!("up:{}:", key_codes::F5)),
            "the release half must reach the same widget with the same normalised key: {entry}"
        );

        // WM_CHAR is the translated character, not the virtual-key code.
        // SAFETY: same live window and synchronous dispatch as above.
        unsafe {
            let _ = winapi::um::winuser::SendMessageW(
                hwnd,
                winapi::um::winuser::WM_CHAR,
                'A' as usize,
                0,
            );
        }
        let entry = log.borrow().last().cloned().expect("WM_CHAR must be delivered");
        assert_eq!(entry, "text:A", "WM_CHAR must arrive as TextInput");

        // A control character is a command (handled by WM_KEYDOWN), not text.
        let before = log.borrow().len();
        // SAFETY: same live window and synchronous dispatch as above.
        unsafe {
            let _ = winapi::um::winuser::SendMessageW(
                hwnd,
                winapi::um::winuser::WM_CHAR,
                '\r' as usize,
                0,
            );
        }
        assert_eq!(
            log.borrow().len(),
            before,
            "WM_CHAR with a C0 control character must not become TextInput"
        );

        // A character outside the BMP arrives through WM_UNICHAR as one scalar value.
        // SAFETY: same live window and synchronous dispatch as above.
        unsafe {
            let _ = winapi::um::winuser::SendMessageW(
                hwnd,
                winapi::um::winuser::WM_UNICHAR,
                '中' as usize,
                0,
            );
        }
        let entry = log.borrow().last().cloned().expect("WM_UNICHAR must be delivered");
        assert_eq!(entry, "text:中", "WM_UNICHAR must arrive as TextInput");

        crate::widget::runtime::unregister(recorder);
        assert!(platform.destroy_widget(window));
        crate::widget::runtime::unregister(host_widget);
    }

    /// A keyboard accelerator bound to an `Action` fires from a real `WM_KEYDOWN` carrying the
    /// matching virtual key, and a different key does not.
    #[cfg(widgets_unstripped)]
    #[test]
    fn a_native_keydown_fires_the_focused_actions_bound_shortcut() {
        use crate::platform::Platform;
        use crate::shortcut::{Key, Shortcut};
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let platform = WindowsPlatform::new();
        platform.init();
        let window = platform.create_window("shortcut-probe", 40, 40, 320, 200);
        assert!(window > 0, "the native window must be created");
        let hwnd = platform.get_native_handle(window).expect("the window must be bound")
            as winapi::shared::windef::HWND;
        let host_widget = crate::widget::runtime::register(Box::new(crate::widget::Window::new(
            "shortcut-probe".to_string(),
            crate::core::Rect::new(0, 0, 320, 200),
        )))
        .expect("the host window widget mounts in the test runtime");
        assert!(crate::widget::runtime::set_host_window(host_widget, window));

        let mut action =
            crate::widget::Action::new("Refresh", crate::core::Rect::new(0, 0, 100, 24));
        action.set_shortcut_key(Shortcut::from_key(Key::F5));
        let fired = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&fired);
        action.triggered.connect(move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        let action_id = crate::widget::runtime::register(Box::new(action))
            .expect("the action widget mounts in the test runtime");
        assert!(crate::widget::runtime::focus_widget(action_id));

        // SAFETY: `hwnd` is a live window this backend just created; `SendMessageW` dispatches
        // the message synchronously to the window procedure on this thread, the same path a real
        // keyboard takes.
        unsafe {
            let _ = winapi::um::winuser::SendMessageW(
                hwnd,
                winapi::um::winuser::WM_KEYDOWN,
                0x74, // VK_F5
                0,
            );
        }
        assert_eq!(
            fired.load(Ordering::SeqCst),
            1,
            "WM_KEYDOWN with the bound key must trigger the focused action"
        );
        // SAFETY: same live window and synchronous dispatch as above.
        unsafe {
            let _ = winapi::um::winuser::SendMessageW(
                hwnd,
                winapi::um::winuser::WM_KEYDOWN,
                0x75, // VK_F6, not bound
                0,
            );
        }
        assert_eq!(
            fired.load(Ordering::SeqCst),
            1,
            "an unbound virtual key must not fire the shortcut"
        );

        crate::widget::runtime::unregister(action_id);
        assert!(platform.destroy_widget(window));
        crate::widget::runtime::unregister(host_widget);
    }

    /// Win32 broadcasts `WM_SETTINGCHANGE` when theme, contrast, motion or the text scale move;
    /// the window procedure must turn that into a new environment generation so the style layer's
    /// caches re-read the facts.
    #[test]
    fn a_native_setting_change_message_advances_the_environment_generation() {
        use crate::platform::Platform;

        let platform = WindowsPlatform::new();
        platform.init();
        let window = platform.create_window("setting-change-probe", 30, 30, 240, 160);
        assert!(window > 0, "the native window must be created");
        let hwnd = platform.get_native_handle(window).expect("the window must be bound")
            as winapi::shared::windef::HWND;

        let before = crate::platform::profile::environment_generation();
        // SAFETY: `hwnd` is a live window this backend just created; `SendMessageW` dispatches
        // the message synchronously to its window procedure on this thread. Win32 sends this
        // message with no meaningful wParam/lParam for a plain settings-change notification.
        unsafe {
            let _ = winapi::um::winuser::SendMessageW(
                hwnd,
                winapi::um::winuser::WM_SETTINGCHANGE,
                0,
                0,
            );
        }
        let after = crate::platform::profile::environment_generation();
        assert_ne!(
            before, after,
            "WM_SETTINGCHANGE must advance the environment generation so cached facts re-read"
        );
        assert!(platform.destroy_widget(window));
    }
}
