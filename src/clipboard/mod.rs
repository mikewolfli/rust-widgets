// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Clipboard and drag-drop managers.
//!
//! # Reachability
//!
//! **State:** Production callers: `src/bindings/binding_impl/c_abi.rs:892` (`rw_set_clipboard_text` / `rw_get_clipboard_text` route here).
mod clipboard_manager;
mod drag_drop_manager;
mod guard;
pub use clipboard_manager::ClipboardManager;
pub use drag_drop_manager::DragDropManager;
pub use guard::clipboard_test_guard;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compat::MiniToString;
    use crate::core::PlatformFamily;
    use crate::platform::{DropEvent, Platform, StubPlatform};
    #[test]
    fn clipboard_roundtrip() {
        let stub = StubPlatform::new("test-desktop", PlatformFamily::Desktop);
        assert!(ClipboardManager::set_text_with(&stub, "hello"));
        assert_eq!(ClipboardManager::text_with(&stub), "hello".to_string());
    }
    #[test]
    fn drop_event_queue_roundtrip() {
        let stub = StubPlatform::new("test-desktop", PlatformFamily::Desktop);
        let source = stub.create_window("source", 0, 0, 10, 10);
        let target = stub.create_window("target", 10, 10, 10, 10);
        let event = DropEvent {
            source_widget_id: source,
            target_widget_id: target,
            mime: "text/plain".to_string(),
            payload: b"payload".to_vec(),
            // `mini` has no `files` field: it is `not(alloc_frugal)`-only because the
            // allocation-frugal profile cannot carry a `Vec<PathBuf>` of dropped paths.
            #[cfg(not(alloc_frugal))]
            files: crate::compat::Vec::new(),
            action: crate::platform::DropAction::Copy,
            position: None,
        };
        assert!(DragDropManager::inject_drop_event_with(&stub, event.clone()));
        let queued = DragDropManager::poll_drop_event_with(&stub);
        assert!(queued.is_some());
        assert_eq!(queued.unwrap(), event);
        assert!(DragDropManager::poll_drop_event_with(&stub).is_none());
    }

    #[test]
    fn the_clipboard_holds_the_latest_text_across_writes() {
        let _guard = clipboard_test_guard();
        let stub = StubPlatform::new("test-desktop", PlatformFamily::Desktop);
        assert!(ClipboardManager::set_text_with(&stub, ""));
        assert_eq!(ClipboardManager::text_with(&stub), crate::compat::String::new());
        assert!(ClipboardManager::set_text_with(&stub, "first"));
        assert!(ClipboardManager::set_text_with(&stub, "second"));
        assert_eq!(ClipboardManager::text_with(&stub), "second".to_string());
    }

    #[test]
    fn multibyte_clipboard_text_round_trips() {
        let _guard = clipboard_test_guard();
        let stub = StubPlatform::new("test-desktop", PlatformFamily::Desktop);
        let text = "中文 → naïve";
        assert!(ClipboardManager::set_text_with(&stub, text));
        assert_eq!(ClipboardManager::text_with(&stub), text.to_string());
    }

    #[test]
    fn a_drag_needs_an_existing_source_widget() {
        let stub = StubPlatform::new("test-desktop", PlatformFamily::Desktop);
        let source = stub.create_window("source", 0, 0, 10, 10);
        assert!(DragDropManager::begin_drag_with(&stub, source, "text/plain", b"x"));
        // An unknown id is refused, so a drag cannot name a window that does not exist.
        assert!(!DragDropManager::begin_drag_with(&stub, source + 10_000, "text/plain", b"x"));
        // The accepted drag is queued as a pending drop for the host to resolve.
        let queued = DragDropManager::poll_drop_event_with(&stub).expect("queued drag");
        assert_eq!(queued.source_widget_id, source);
    }
}
