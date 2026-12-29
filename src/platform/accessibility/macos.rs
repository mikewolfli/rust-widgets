// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! macOS NSAccessibility protocol bridge.
//!
//! Exposes widget information to VoiceOver and other assistive technologies
//! on macOS via NSAccessibilityPostNotification.
//!
//! Widget handles (native NSView/NSControl pointers) must be registered with
//! the bridge for notifications to reach the correct accessibility element.
//!
//! ## NSAccessibility protocol helpers (cfg-gated)
//!
//! The `ns_accessibility_role()` and `ns_accessibility_subrole()` functions
//! map [`super::A11yRole`] to their corresponding `NSAccessibilityRole`
//! string constants for NSAccessibility protocol conformance.

// The `cocoa` 0.24 bindings are deprecated in favour of `objc2`, and every deprecated item this
// module names comes from them. That is a deliberate state, not drift: this is the **legacy**
// macOS backend, kept beside `platform/macos_objc2` so a host can choose either (see
// `docs/plans/platform_optional_backends.md`). Migrating these call sites one by one would
// recreate the objc2 backend a second time (principle #101), so the deprecation notices are
// silenced for this module only — never crate-wide, where they still guard new code.
#![allow(deprecated)]
use super::{A11yState, AccessibilityBridge};
use crate::compat::{lock, HashMap, MiniToString, Mutex, String};
use crate::core::ObjectId;
use cocoa::base::{id, nil};
use cocoa::foundation::{NSAutoreleasePool, NSString};

#[link(name = "AppKit", kind = "framework")]
extern "C" {
    /// void NSAccessibilityPostNotification(id element, NSString *notification);
    fn NSAccessibilityPostNotification(element: id, notification: id);
    static NSAccessibilityTitleChangedNotification: id;
    static NSAccessibilityValueChangedNotification: id;
    static NSAccessibilityFocusedUIElementChangedNotification: id;
}

/// macOS NSAccessibility bridge implementation.
pub struct MacOSAccessibilityBridge {
    names: Mutex<HashMap<ObjectId, String>>,
    /// Full accessibility state per widget (D09-A11Y-02), mirrored from `submit_node_state`.
    nodes: Mutex<HashMap<ObjectId, A11yState>>,
    /// Mapping from widget ObjectId to native NSView/NSControl pointer (as *mut c_void).
    native_handles: Mutex<HashMap<ObjectId, usize>>,
}

#[derive(Clone, Copy)]
enum Notification {
    Title,
    Value,
    Focus,
}

fn notification_name(notification: Notification) -> id {
    // SAFETY: AppKit exports immutable NSString constants valid for the process lifetime.
    unsafe {
        match notification {
            Notification::Title => NSAccessibilityTitleChangedNotification,
            Notification::Value => NSAccessibilityValueChangedNotification,
            Notification::Focus => NSAccessibilityFocusedUIElementChangedNotification,
        }
    }
}

/// Create an autoreleased `NSString` from a Rust string.
///
/// `NSString::init_str` returns a +1-retained object; left unmanaged it leaks
/// on every accessibility notification. `autorelease` hands ownership to the
/// enclosing autorelease pool so the string is reclaimed after the current run
/// loop turn — the correct lifetime for a value that is only read during the
/// `NSAccessibilityPostNotification` call that follows.
///
/// SAFETY: must be called on a thread with an active autorelease pool (the
/// AppKit main thread always has one). Callers below invoke it on the same
/// thread that owns the accessibility elements.
///
/// # Safety
/// Must be called on the main thread with an active autorelease pool.
unsafe fn autoreleased_nsstring(s: &str) -> id {
    NSString::alloc(nil).init_str(s).autorelease()
}

impl MacOSAccessibilityBridge {
    /// Create an empty bridge with no names or native handles registered.
    pub fn new() -> Self {
        Self {
            names: Mutex::new(HashMap::new()),
            nodes: Mutex::new(HashMap::new()),
            native_handles: Mutex::new(HashMap::new()),
        }
    }

    /// Register a native Cocoa handle, or remove the registration if it is null.
    pub fn register_handle(&self, id: ObjectId, ptr: usize) {
        let mut handles = lock(&self.native_handles);
        if ptr == 0 {
            handles.remove(&id);
        } else {
            handles.insert(id, ptr);
        }
    }

    /// Remove a native handle registration.
    pub fn unregister_handle(&self, id: ObjectId) {
        lock(&self.native_handles).remove(&id);
    }

    fn native_handle(&self, id: ObjectId) -> Option<usize> {
        lock(&self.native_handles).get(&id).copied()
    }

    /// Post an NSAccessibility notification on the native element for the given widget.
    fn post_notification(&self, id: ObjectId, notification: Notification) -> bool {
        let Some(ptr) = self.native_handle(id) else { return false };
        // SAFETY: `ptr` is an object pointer this backend stored from a live native
        // accessibility element; the `id` transmute is the standard pointer-width
        // reinterpretation (usize -> object pointer), and the AppKit notification
        // call only reads the element. Wrapped in `catch_unwind` for safety across
        // the FFI boundary.
        let result = std::panic::catch_unwind(|| unsafe {
            let element: id = std::mem::transmute(ptr);
            let ns_name = notification_name(notification);
            // C function from AppKit: NSAccessibilityPostNotification
            NSAccessibilityPostNotification(element, ns_name);
            true
        });
        result.unwrap_or(false)
    }
}

crate::impl_default_via_new!(MacOSAccessibilityBridge);

impl AccessibilityBridge for MacOSAccessibilityBridge {
    fn set_accessibility_name(&self, id: ObjectId, name: &str) {
        lock(&self.names).insert(id, name.to_string());
    }

    fn accessibility_name(&self, id: ObjectId) -> Option<String> {
        lock(&self.names).get(&id).cloned()
    }

    /// Stores the full node state (D09-A11Y-02) alongside the name, so a VoiceOver client can be
    /// handed a control's role, value and checked state rather than only its name.
    fn submit_node_state(&self, id: ObjectId, state: &A11yState) {
        lock(&self.names).insert(id, state.label.clone());
        lock(&self.nodes).insert(id, state.clone());
    }

    fn node_state(&self, id: ObjectId) -> Option<A11yState> {
        lock(&self.nodes).get(&id).cloned()
    }

    /// Removes the name, state and native handle entries on unmount.
    fn unregister_node(&self, id: ObjectId) {
        lock(&self.names).remove(&id);
        lock(&self.nodes).remove(&id);
        self.unregister_handle(id);
    }

    fn node_count(&self) -> usize {
        lock(&self.nodes).len()
    }

    fn notify_name_changed(&self, id: ObjectId) {
        self.post_notification(id, Notification::Title);
    }

    fn notify_value_changed(&self, id: ObjectId) {
        self.post_notification(id, Notification::Value);
    }

    fn notify_state_changed(&self, id: ObjectId) {
        // A state change (enabled/checked/value-of-state) must be reported as a
        // value change, not a focus change — VoiceOver actions state transitions
        // and focus moves differently. Posting the focus constant here (as the
        // code once did) makes assistive output wrong; the Windows backend
        // already distinguishes EVENT_OBJECT_STATECHANGE from EVENT_OBJECT_FOCUS.
        self.post_notification(id, Notification::Value);
    }

    fn notify_focus_changed(&self, id: ObjectId) {
        self.post_notification(id, Notification::Focus);
    }
}

// ─── NSAccessibility protocol helpers ───────────────────────────────────

/// Map an [`super::A11yRole`] to the corresponding `NSAccessibilityRole`
/// string constant used by the NSAccessibility protocol.
///
/// Reference: <https://developer.apple.com/documentation/appkit/nsaccessibilityrole>
#[cfg(target_os = "macos")]
pub fn ns_accessibility_role(role: &super::A11yRole) -> &'static str {
    match role {
        super::A11yRole::Button | super::A11yRole::Switch => "AXButton",
        super::A11yRole::Label | super::A11yRole::Heading | super::A11yRole::Paragraph => {
            "AXStaticText"
        }
        super::A11yRole::TextField => "AXTextField",
        super::A11yRole::CheckBox => "AXCheckBox",
        super::A11yRole::RadioButton => "AXRadioButton",
        super::A11yRole::Slider => "AXSlider",
        super::A11yRole::ProgressBar => "AXProgressIndicator",
        super::A11yRole::List => "AXList",
        super::A11yRole::Table => "AXTable",
        super::A11yRole::Image => "AXImage",
        super::A11yRole::Link => "AXLink",
        super::A11yRole::Group => "AXGroup",
        super::A11yRole::Window | super::A11yRole::Dialog | super::A11yRole::Alert => "AXWindow",
        super::A11yRole::Menu => "AXMenu",
        super::A11yRole::MenuItem => "AXMenuItem",
        super::A11yRole::Tab => "AXTabGroup",
        super::A11yRole::ComboBox => "AXComboBox",
        super::A11yRole::SpinButton => "AXIncrementor",
        super::A11yRole::StatusBar => "AXGroup",
        super::A11yRole::ToolTip => "AXHelpTag",
        super::A11yRole::Tree => "AXOutline",
        super::A11yRole::Unknown => "AXUnknown",
    }
}

/// Map an [`super::A11yRole`] to an optional `NSAccessibilitySubrole`
/// string constant for more precise element classification.
///
/// Reference: <https://developer.apple.com/documentation/appkit/nsaccessibilitysubrole>
#[cfg(target_os = "macos")]
pub fn ns_accessibility_subrole(role: &super::A11yRole) -> Option<&'static str> {
    match role {
        super::A11yRole::Switch => Some("AXSwitch"),
        _ => None,
    }
}

/// Convenience function to post any NSAccessibility notification string.
#[cfg(target_os = "macos")]
pub fn post_ns_accessibility_notification(element_ptr: usize, notification: &str) {
    // SAFETY: `element_ptr` is an object pointer this crate created; the `id`
    // transmute is the standard usize -> object-pointer reinterpretation, and
    // `NSAccessibilityPostNotification` only reads the element it is given.
    unsafe {
        let element: id = std::mem::transmute(element_ptr);
        let ns_name = autoreleased_nsstring(notification);
        NSAccessibilityPostNotification(element, ns_name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_names_match_appkit_constants() {
        use objc::{msg_send, sel, sel_impl};
        use std::ffi::CStr;

        // SAFETY: AppKit constants are live immutable NSStrings for the process lifetime.
        unsafe {
            let pool = NSAutoreleasePool::new(nil);
            for (notification, expected) in [
                (Notification::Title, "AXTitleChanged"),
                (Notification::Value, "AXValueChanged"),
                (Notification::Focus, "AXFocusedUIElementChanged"),
            ] {
                let bytes: *const std::ffi::c_char =
                    msg_send![notification_name(notification), UTF8String];
                assert!(!bytes.is_null());
                assert_eq!(CStr::from_ptr(bytes).to_str().unwrap(), expected);
            }
            pool.drain();
        }
    }

    #[test]
    fn test_role_mapping() {
        use crate::platform::accessibility::A11yRole;

        assert_eq!(ns_accessibility_role(&A11yRole::Button), "AXButton");
        assert_eq!(ns_accessibility_role(&A11yRole::TextField), "AXTextField");
        assert_eq!(ns_accessibility_role(&A11yRole::CheckBox), "AXCheckBox");
        assert_eq!(ns_accessibility_role(&A11yRole::Window), "AXWindow");
        assert_eq!(ns_accessibility_role(&A11yRole::Dialog), "AXWindow");
        assert_eq!(ns_accessibility_role(&A11yRole::Tab), "AXTabGroup");
        assert_eq!(ns_accessibility_role(&A11yRole::Switch), "AXButton");
        assert_eq!(ns_accessibility_role(&A11yRole::ToolTip), "AXHelpTag");
        assert_eq!(ns_accessibility_role(&A11yRole::Unknown), "AXUnknown");
    }

    #[test]
    fn test_subrole_mapping() {
        assert_eq!(
            ns_accessibility_subrole(&crate::platform::accessibility::A11yRole::Switch),
            Some("AXSwitch")
        );
        assert_eq!(
            ns_accessibility_subrole(&crate::platform::accessibility::A11yRole::ToolTip),
            None
        );
        assert_eq!(
            ns_accessibility_subrole(&crate::platform::accessibility::A11yRole::Button),
            None
        );
    }

    #[test]
    fn test_bridge_send_sync() {
        fn assert_send<T: Send>() {}
        fn assert_sync<T: Sync>() {}
        assert_send::<MacOSAccessibilityBridge>();
        assert_sync::<MacOSAccessibilityBridge>();
    }

    /// D09-A11Y-02: the full state is stored and read back, not only the label.
    #[test]
    fn submitted_state_is_stored_in_full_not_only_the_label() {
        use crate::platform::accessibility::{A11yRole, A11yState};
        let bridge = MacOSAccessibilityBridge::new();
        let full = A11yState {
            role: A11yRole::CheckBox,
            label: "Dark mode".to_string(),
            description: "Toggle the theme".to_string(),
            enabled: true,
            checked: Some(true),
            children: vec![8, 9],
            ..A11yState::default()
        };
        bridge.submit_node_state(4, &full);
        assert_eq!(bridge.node_state(4), Some(full), "every field round-trips");
        assert_eq!(bridge.accessibility_name(4).as_deref(), Some("Dark mode"));
    }

    /// D09-A11Y-03: unmount removes both the name and the state entry.
    #[test]
    fn unmount_removes_entries_so_counts_return_to_baseline() {
        use crate::platform::accessibility::{A11yRole, A11yState};
        let bridge = MacOSAccessibilityBridge::new();
        let id = 12u64;
        bridge.submit_node_state(
            id,
            &A11yState { role: A11yRole::Button, label: "Go".to_string(), ..A11yState::default() },
        );
        assert_eq!(bridge.node_count(), 1);
        assert!(bridge.accessibility_name(id).is_some());

        bridge.unregister_node(id);
        assert_eq!(bridge.node_count(), 0, "the node is gone");
        assert!(bridge.accessibility_name(id).is_none(), "and the name is gone");
        assert!(bridge.node_state(id).is_none(), "and the state is gone");
    }

    #[test]
    fn zero_and_unregistered_nodes_do_not_keep_native_handles() {
        let bridge = MacOSAccessibilityBridge::new();
        let id = 13;
        bridge.register_handle(id, 0x1000);
        bridge.register_handle(id, 0);
        assert!(!crate::compat::lock(&bridge.native_handles).contains_key(&id));

        bridge.register_handle(id, 0x1000);
        bridge.unregister_node(id);
        assert!(!crate::compat::lock(&bridge.native_handles).contains_key(&id));
    }

    #[cfg(not(alloc_frugal))]
    #[test]
    fn native_handle_updates_recover_a_poisoned_lock() {
        let bridge = MacOSAccessibilityBridge::new();
        let _ = std::panic::catch_unwind(|| {
            let _guard = crate::compat::lock(&bridge.native_handles);
            panic!("poison native handle lock");
        });

        bridge.register_handle(14, 0x1000);
        assert_eq!(bridge.native_handle(14), Some(0x1000));
        bridge.unregister_handle(14);
        assert_eq!(bridge.native_handle(14), None);
    }

    #[cfg(not(alloc_frugal))]
    #[test]
    fn node_state_and_name_recover_poisoned_locks() {
        let bridge = MacOSAccessibilityBridge::new();
        let _ = std::panic::catch_unwind(|| {
            let _guard = crate::compat::lock(&bridge.names);
            panic!("poison accessibility name lock");
        });
        let _ = std::panic::catch_unwind(|| {
            let _guard = crate::compat::lock(&bridge.nodes);
            panic!("poison accessibility node lock");
        });

        let state = A11yState { label: "Button".to_string(), ..A11yState::default() };
        bridge.submit_node_state(15, &state);
        assert_eq!(bridge.accessibility_name(15).as_deref(), Some("Button"));
        assert_eq!(bridge.node_state(15), Some(state));
        assert_eq!(bridge.node_count(), 1);
        bridge.set_accessibility_name(15, "Updated");
        assert_eq!(bridge.accessibility_name(15).as_deref(), Some("Updated"));
        bridge.unregister_node(15);
        assert!(bridge.accessibility_name(15).is_none());
        assert!(bridge.node_state(15).is_none());
        assert_eq!(bridge.node_count(), 0);
    }
}
