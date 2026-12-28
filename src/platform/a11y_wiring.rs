// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! A11y wiring: connects `FocusManager` to the platform's `AccessibilityBridge`.

#[cfg(not(alloc_frugal))]
use crate::event::focus::FocusManager;

#[cfg(not(alloc_frugal))]
pub(crate) fn snapshot_bridge(
    platform: &dyn crate::platform::Platform,
) -> Option<&dyn crate::platform::accessibility::AccessibilityBridge> {
    #[cfg(all(unix_desktop, feature = "linux-a11y"))]
    if platform.as_any().is::<crate::platform::linux::LinuxPlatform>() {
        // Keep local snapshots current even while the public native capability is unavailable.
        return Some(crate::platform::linux::platform_impl::linux_accessibility_bridge());
    }
    platform.accessibility_bridge()
}

/// Wire a `FocusManager` to the platform's `AccessibilityBridge` if available.
///
/// When the platform has an accessibility bridge, this connects focus gains
/// to `notify_focus_changed` so screen readers can track focus.
/// On Linux, wiring remains installed while the native service is unavailable.
#[cfg(not(alloc_frugal))]
pub fn wire_focus_manager_to_a11y(fm: &mut FocusManager) {
    let platform = crate::platform::runtime::get_platform();
    if snapshot_bridge(platform).is_some() {
        fm.set_a11y_focus_transition_callback(Box::new(move |_, new| {
            if let (Some(id), Some(bridge)) = (new, platform.accessibility_bridge()) {
                bridge.notify_focus_changed(id);
            }
        }));
    }
}

#[cfg(all(test, not(alloc_frugal)))]
mod tests {
    use crate::event::focus::FocusManager;

    #[test]
    fn wire_focus_manager_to_a11y_no_panic_when_no_bridge() {
        // Verifies that wiring doesn't panic when no platform is initialized
        // (no bridge available -> should be a no-op).
        let mut fm = FocusManager::new();
        super::wire_focus_manager_to_a11y(&mut fm);
        // No assertion needed — the function should not panic
        assert!(fm.focused_widget().is_none());
    }
}
