// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Checks the accessibility role and label of mounted AppKit canvases.
//!
//! Run with `RW_GUI_PROBE_OK=1 cargo run --no-default-features --features
//! desktop,raw-window-handle --example macos_accessibility_probe`; add `macos` for objc2.

#[cfg(all(
    target_os = "macos",
    full_widgets,
    feature = "cocoa-legacy",
    feature = "raw-window-handle"
))]
#[path = "common/gui_probe.rs"]
mod gui_probe;

#[cfg(all(
    target_os = "macos",
    full_widgets,
    feature = "cocoa-legacy",
    feature = "raw-window-handle"
))]
fn main() {
    use cocoa::base::{BOOL, YES};
    use objc::{class, msg_send, sel, sel_impl};
    use raw_window_handle::RawWindowHandle;
    use rust_widgets::core::Rect;
    use rust_widgets::widget::capability::{widget_property_set, CapabilityValue};
    use rust_widgets::widget::WidgetFactory;
    use std::ffi::CStr;

    if !gui_probe::gui_probe_allowed() {
        std::process::exit(2);
    }
    rust_widgets::init();
    let platform = rust_widgets::platform::get_platform();
    assert!(platform.capabilities().accessibility);
    let window = rust_widgets::create_window("accessibility probe", 60, 60, 320, 200);
    assert_ne!(window, 0);
    let parent = rust_widgets::widget::runtime::host_window_for(window).expect("host window");
    let rect = Rect::new(0, 0, 120, 40);
    let Some(RawWindowHandle::AppKit(window_handle)) = platform.raw_window_handle(parent) else {
        panic!("window has no AppKit handle");
    };
    for (kind, name, expected_role, expected_subrole) in [
        ("button", "Probe button", "AXButton", None),
        ("checkbox", "Probe checkbox", "AXCheckBox", None),
        ("switch", "Switch", "AXButton", Some("AXSwitch")),
    ] {
        let widget = WidgetFactory::shared().create(kind, rect, name).expect("create widget");
        let id = rust_widgets::widget::runtime::register(widget).expect("register widget");
        assert!(rust_widgets::widget::runtime::set_surface_window(id, window));
        assert!(platform.mount_surface(parent, id, rect));
        let Some(RawWindowHandle::AppKit(handle)) = platform.raw_window_handle(id) else {
            panic!("mounted surface has no AppKit handle");
        };
        assert_ne!(handle.ns_view, window_handle.ns_view);
        assert_eq!(platform.get_native_handle(id), Some(handle.ns_view.as_ptr() as usize));
        let bridge = platform.accessibility_bridge().expect("accessibility bridge");
        bridge.notify_name_changed(id);
        bridge.notify_value_changed(id);
        bridge.notify_state_changed(id);
        bridge.notify_focus_changed(id);
        let view = handle.ns_view.as_ptr() as *mut objc::runtime::Object;
        // SAFETY: the mounted view is live on the AppKit main thread until the unmount below.
        unsafe {
            let is_element: BOOL = msg_send![view, isAccessibilityElement];
            let role: *mut objc::runtime::Object = msg_send![view, accessibilityRole];
            let subrole: *mut objc::runtime::Object = msg_send![view, accessibilitySubrole];
            let label: *mut objc::runtime::Object = msg_send![view, accessibilityLabel];
            let string = |value: *mut objc::runtime::Object| {
                if value.is_null() {
                    return None;
                }
                let bytes: *const std::ffi::c_char = msg_send![value, UTF8String];
                if bytes.is_null() {
                    return None;
                }
                CStr::from_ptr(bytes).to_str().ok().map(str::to_owned)
            };
            assert_eq!(is_element, YES, "mounted {kind} is not an accessibility element");
            assert_eq!(string(role).as_deref(), Some(expected_role));
            assert_eq!(string(subrole).as_deref(), expected_subrole);
            assert_eq!(string(label).as_deref(), Some(name));
            rust_widgets::widget::runtime::with_widget_mut(id, |widget| {
                widget.set_tooltip("Updated label".to_string());
            })
            .expect("mounted widget");
            let updated: *mut objc::runtime::Object = msg_send![view, accessibilityLabel];
            assert_eq!(string(updated).as_deref(), Some("Updated label"));
            if kind == "checkbox" || kind == "switch" {
                for checked in [false, true, false] {
                    rust_widgets::widget::runtime::with_widget_mut(id, |widget| {
                        widget_property_set(widget, "checked", CapabilityValue::Bool(checked))
                            .expect("checked property");
                    })
                    .expect("mounted widget");
                    let value: *mut objc::runtime::Object = msg_send![view, accessibilityValue];
                    assert!(!value.is_null(), "{kind} has no accessibility value");
                    let is_number: BOOL = msg_send![value, isKindOfClass: class!(NSNumber)];
                    assert_eq!(is_number, YES, "{kind} accessibility value is not a number");
                    let actual: i32 = msg_send![value, intValue];
                    assert_eq!(actual, i32::from(checked), "{kind} accessibility value");
                }
                if kind == "checkbox" {
                    rust_widgets::widget::runtime::with_widget_mut(id, |widget| {
                        widget_property_set(
                            widget,
                            "tristate_enabled",
                            CapabilityValue::Bool(true),
                        )
                        .expect("tristate property");
                        widget_property_set(
                            widget,
                            "state",
                            CapabilityValue::String("partially_checked".to_string()),
                        )
                        .expect("state property");
                    })
                    .expect("mounted widget");
                    let value: *mut objc::runtime::Object = msg_send![view, accessibilityValue];
                    assert!(!value.is_null(), "checkbox has no mixed accessibility value");
                    let is_number: BOOL = msg_send![value, isKindOfClass: class!(NSNumber)];
                    assert_eq!(is_number, YES, "checkbox mixed value is not a number");
                    let actual: i32 = msg_send![value, intValue];
                    assert_eq!(actual, -1, "checkbox mixed accessibility value");
                }
            } else {
                let value: *mut objc::runtime::Object = msg_send![view, accessibilityValue];
                assert!(value.is_null(), "{kind} must not report a checked value");
            }
        }
        assert!(platform.unmount_surface(id));
        assert_eq!(platform.get_native_handle(id), None);
        platform.accessibility_bridge().expect("accessibility bridge").notify_name_changed(id);
        assert!(rust_widgets::widget::runtime::unregister(id));
    }
    println!("macos_accessibility_probe: PASS backend={}", platform.backend_name());
}

#[cfg(not(all(
    target_os = "macos",
    full_widgets,
    feature = "cocoa-legacy",
    feature = "raw-window-handle"
)))]
fn main() {
    eprintln!("macos_accessibility_probe: requires macOS, a full profile, and raw-window-handle");
    std::process::exit(2);
}
