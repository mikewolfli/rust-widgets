// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

use super::*;
use crate::control_backend::trait_def::ControlBackend;
use crate::control_backend::types::ControlBackendKind;
#[cfg(not(alloc_frugal))]
use crate::platform::WidgetTriggerEvent;
use crate::platform::WidgetTriggerKind;
#[cfg(not(alloc_frugal))]
use crate::widget::WidgetKind;

#[test]
fn custom_paint_control_backend_new_creates_valid_instance() {
    let backend = CustomPaintControlBackend::new();
    assert_eq!(backend.backend_name(), "custom-paint-control-backend");
    assert_eq!(backend.kind(), ControlBackendKind::Custom);
}

#[test]
fn custom_paint_control_backend_default() {
    let backend = CustomPaintControlBackend::default();
    assert_eq!(backend.backend_name(), "custom-paint-control-backend");
    assert_eq!(backend.kind(), ControlBackendKind::Custom);
}

#[test]
fn create_window_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let id = backend.create_window("Test Window", 0, 0, 800, 600);
    assert_ne!(id, 0, "custom backend must allocate non-zero widget IDs");
}

#[test]
fn create_window_sets_text() {
    let backend = CustomPaintControlBackend::new();
    let id = backend.create_window("Hello Window", 10, 20, 640, 480);
    let text = backend.get_widget_text(id);
    assert_eq!(text, "Hello Window");
}

#[test]
fn create_window_is_enabled_and_visible() {
    let backend = CustomPaintControlBackend::new();
    let id = backend.create_window("Test", 0, 0, 100, 100);
    assert!(backend.is_widget_enabled(id));
    assert!(backend.is_widget_visible(id));
}

#[test]
fn create_button_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 400, 300);
    let id = backend.create_button(parent, "Click", 10, 20, 100, 30);
    assert_ne!(id, 0);
}

#[test]
fn create_button_sets_text() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 400, 300);
    let id = backend.create_button(parent, "Submit", 50, 50, 80, 25);
    let text = backend.get_widget_text(id);
    assert_eq!(text, "Submit");
}

#[test]
fn create_button_is_enabled_and_visible() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 400, 300);
    let id = backend.create_button(parent, "OK", 0, 0, 80, 25);
    assert!(backend.is_widget_enabled(id));
    assert!(backend.is_widget_visible(id));
}

#[test]
fn create_label_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 400, 300);
    let id = backend.create_label(parent, "Hello", 10, 10, 200, 20);
    assert_ne!(id, 0);
}

#[test]
fn create_label_sets_text() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 400, 300);
    let id = backend.create_label(parent, "Hello World", 10, 10, 200, 20);
    assert_eq!(backend.get_widget_text(id), "Hello World");
}

#[test]
fn create_checkbox_sets_text() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 400, 300);
    let id = backend.create_checkbox(parent, "Enable feature", 10, 10, 150, 25);
    assert_ne!(id, 0);
    assert_eq!(backend.get_widget_text(id), "Enable feature");
}

#[test]
fn create_radio_button_sets_text() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 400, 300);
    let id = backend.create_radio_button(parent, "Option A", 10, 10, 150, 25);
    assert_ne!(id, 0);
    assert_eq!(backend.get_widget_text(id), "Option A");
}

#[test]
fn widget_ids_are_incremental() {
    let backend = CustomPaintControlBackend::new();
    let id1 = backend.create_window("A", 0, 0, 100, 100);
    let id2 = backend.create_window("B", 0, 0, 100, 100);
    let id3 = backend.create_button(id1, "C", 0, 0, 50, 20);
    assert!(id1 < id2, "first alloc id ({}) must be < second ({})", id1, id2);
    assert!(id2 < id3, "second alloc id ({}) must be < third ({})", id2, id3);
}

#[test]
fn create_multiple_widgets_independent_state() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 500, 400);
    let btn1 = backend.create_button(parent, "Btn1", 0, 0, 50, 20);
    let btn2 = backend.create_button(parent, "Btn2", 60, 0, 50, 20);
    assert_eq!(backend.get_widget_text(btn1), "Btn1");
    assert_eq!(backend.get_widget_text(btn2), "Btn2");
    backend.set_widget_text(btn1, "Updated");
    assert_eq!(backend.get_widget_text(btn1), "Updated");
    assert_eq!(backend.get_widget_text(btn2), "Btn2");
}

#[test]
fn set_and_get_widget_text() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 400, 300);
    let id = backend.create_button(parent, "Original", 0, 0, 100, 30);
    assert_eq!(backend.get_widget_text(id), "Original");
    backend.set_widget_text(id, "Modified");
    assert_eq!(backend.get_widget_text(id), "Modified");
}

#[test]
fn set_and_get_widget_enabled() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 400, 300);
    let id = backend.create_button(parent, "Test", 0, 0, 100, 30);
    assert!(backend.is_widget_enabled(id));
    backend.set_widget_enabled(id, false);
    assert!(!backend.is_widget_enabled(id));
    backend.set_widget_enabled(id, true);
    assert!(backend.is_widget_enabled(id));
}

#[test]
fn set_and_get_widget_visible() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 400, 300);
    let id = backend.create_button(parent, "Test", 0, 0, 100, 30);
    assert!(backend.is_widget_visible(id));
    backend.set_widget_visible(id, false);
    assert!(!backend.is_widget_visible(id));
    backend.set_widget_visible(id, true);
    assert!(backend.is_widget_visible(id));
}

#[test]
fn show_and_hide_widget() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 400, 300);
    let id = backend.create_button(parent, "Test", 0, 0, 100, 30);
    backend.hide_widget(id);
    assert!(!backend.is_widget_visible(id));
    backend.show_widget(id);
    assert!(backend.is_widget_visible(id));
}

#[test]
fn set_and_get_widget_ime_enabled() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 400, 300);
    let id = backend.create_button(parent, "Test", 0, 0, 100, 30);
    assert!(!backend.is_widget_ime_enabled(id));
    assert!(backend.set_widget_ime_enabled(id, true));
    assert!(backend.is_widget_ime_enabled(id));
}

#[test]
fn set_and_get_widget_accessibility_name() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 400, 300);
    let id = backend.create_button(parent, "Test", 0, 0, 100, 30);
    let default_name = backend.get_widget_accessibility_name(id);
    assert_eq!(default_name, "Test");
    assert!(backend.set_widget_accessibility_name(id, "Custom Label"));
    assert_eq!(backend.get_widget_accessibility_name(id), "Custom Label");
}

/// A mounted check box reports its three-state through the backend, and an unknown id does not.
///
/// # Why this is the end-to-end half of the `A11yState` bridge
///
/// `A11yState::from_widget` is unit-tested against live controls, but a derivation nobody can fetch
/// is still unreachable — the same "declared and not delivered" shape the three-state fix was about.
/// Going through the backend is what proves the mounted-control lookup, the property contract and the
/// a11y fields are actually joined up.
#[test]
fn a_mounted_check_box_reports_its_checked_state_through_the_backend() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 400, 300);
    let id = backend.create_checkbox(parent, "Agree", 0, 0, 120, 24);

    let off = backend.widget_a11y_state(id).expect("a mounted control has an a11y state");
    assert_eq!(off.checked, Some(false), "a check box must report off, not silence");
    assert!(!off.mixed);

    // The control is live, so a write through the property channel changes what a11y reports.
    crate::widget::capability::write_widget_property_by_id(
        id,
        "checked",
        crate::widget::capability::CapabilityValue::Bool(true),
    )
    .expect("a check box accepts `checked`");
    let on = backend.widget_a11y_state(id).expect("still mounted");
    assert_eq!(on.checked, Some(true), "a toggled control must report its new state");

    // A button is not checkable, so it must stay silent rather than claim `Some(false)`.
    let button = backend.create_button(parent, "OK", 0, 0, 80, 30);
    let button_state = backend.widget_a11y_state(button).expect("mounted");
    assert_eq!(button_state.checked, None, "a push button has no checked state");

    // And an id addressing nothing is `None`, not an all-defaults node.
    assert!(backend.widget_a11y_state(0xDEAD_BEEF).is_none());
}

#[test]
fn create_slider_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 400, 300);
    let id = backend.create_slider(parent, 10, 10, 200, 30);
    assert_ne!(id, 0);
}

#[test]
fn create_progress_bar_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 400, 300);
    let id = backend.create_progress_bar(parent, 10, 10, 300, 20);
    assert_ne!(id, 0);
}

#[test]
fn create_line_edit_sets_text() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 400, 300);
    let id = backend.create_line_edit(parent, "default text", 10, 10, 200, 25);
    assert_ne!(id, 0);
    assert_eq!(backend.get_widget_text(id), "default text");
}

#[test]
fn create_combo_box_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 400, 300);
    let id = backend.create_combo_box(parent, 10, 10, 150, 25);
    assert_ne!(id, 0);
}

#[test]
fn create_list_box_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 400, 300);
    let id = backend.create_list_box(parent, 10, 10, 150, 100);
    assert_ne!(id, 0);
}

#[test]
fn create_panel_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 400, 300);
    let id = backend.create_panel(parent, 10, 10, 380, 280);
    assert_ne!(id, 0);
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_menu_bar_and_menu() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let menu_bar = backend.create_menu_bar(parent, 0, 0, 800, 30);
    assert_ne!(menu_bar, 0);
    let menu = backend.create_menu(parent, "File", 0, 0, 50, 30);
    assert_ne!(menu, 0);
    let item = backend.menu_add_item(menu, "Open", Some("Ctrl+O"));
    assert_ne!(item, 0);
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_tool_bar_and_status_bar() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let tool_bar = backend.create_tool_bar(parent, 0, 0, 800, 40);
    assert_ne!(tool_bar, 0);
    let status_bar = backend.create_status_bar(parent, "Ready", 0, 560, 800, 40);
    assert_ne!(status_bar, 0);
    assert_eq!(backend.get_widget_text(status_bar), "Ready");
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_dialog_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_dialog(parent, "Settings", 100, 100, 400, 300);
    assert_ne!(id, 0);
    assert_eq!(backend.get_widget_text(id), "Settings");
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_message_box_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_message_box(parent, "Info", "Hello!", 200, 200, 300, 150);
    assert_ne!(id, 0);
    assert_eq!(backend.get_widget_text(id), "Hello!");
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_file_dialog_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_file_dialog(parent, "Open File", 100, 100, 500, 400);
    assert_ne!(id, 0);
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_color_dialog_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_color_dialog(parent, "Pick Color", 100, 100, 400, 300);
    assert_ne!(id, 0);
}

#[test]
fn attach_menu_bar_to_window_returns_true() {
    let backend = CustomPaintControlBackend::new();
    let window = backend.create_window("Win", 0, 0, 800, 600);
    let menu_bar = backend.create_menu_bar(window, 0, 0, 800, 30);
    let result = backend.attach_menu_bar_to_window(window, menu_bar);
    assert!(result);
}

#[test]
fn poll_and_inject_menu_trigger() {
    let backend = CustomPaintControlBackend::new();
    assert!(backend.poll_menu_triggered().is_none());
    let result = backend.inject_menu_trigger(42);
    assert!(result);
    let triggered = backend.poll_menu_triggered();
    assert_eq!(triggered, Some(42));
    assert!(backend.poll_menu_triggered().is_none());
}

#[test]
fn poll_and_inject_widget_trigger_event() {
    let backend = CustomPaintControlBackend::new();
    assert!(backend.poll_widget_trigger_event().is_none());
    assert!(backend.poll_widget_triggered().is_none());
    let injected = backend.inject_widget_trigger_event(99, WidgetTriggerKind::Clicked);
    assert!(injected);
    let event = backend.poll_widget_trigger_event();
    assert!(event.is_some());
    let event = event.unwrap();
    assert_eq!(event.widget_id, 99);
    let triggered = backend.poll_widget_triggered();
    assert!(triggered.is_none());
}

#[cfg(not(alloc_frugal))]
#[test]
fn destroying_a_widget_discards_only_its_pending_triggers() {
    let backend = CustomPaintControlBackend::new();
    let first = backend.create_window("first", 0, 0, 100, 100);
    let second = backend.create_window("second", 0, 0, 100, 100);
    assert_ne!(first, 0);
    assert_ne!(second, 0);
    assert!(backend.inject_widget_trigger_event(first, WidgetTriggerKind::Clicked));
    assert!(backend.inject_widget_trigger_event(second, WidgetTriggerKind::ValueChanged));
    assert!(backend.queue_resize_trigger(first, 120, 110));
    assert!(backend.destroy_widget(first));
    assert_eq!(
        backend.poll_widget_trigger_event(),
        Some(WidgetTriggerEvent { widget_id: second, kind: WidgetTriggerKind::ValueChanged })
    );
    assert_eq!(backend.poll_widget_triggered(), None);
    assert!(!backend.queue_resize_trigger(first, 140, 130));
    assert!(backend.destroy_widget(second));
}

#[cfg(full_widgets)]
#[test]
fn destroying_a_menu_discards_its_entries_and_pending_triggers() {
    let backend = CustomPaintControlBackend::new();
    let window = backend.create_window("window", 0, 0, 100, 100);
    let menu = backend.create_menu(window, "File", 0, 0, 50, 30);
    let item = backend.menu_add_item(menu, "Open", Some("Ctrl+O"));
    let other_menu = backend.create_menu(window, "Edit", 0, 0, 50, 30);
    let other_item = backend.menu_add_item(other_menu, "Copy", Some("Ctrl+C"));
    assert_ne!(item, 0);
    assert_ne!(other_item, 0);
    assert!(backend.inject_menu_trigger(item));
    assert!(backend.inject_menu_trigger(other_item));
    assert!(backend.inject_menu_trigger(item));
    assert!(backend.destroy_widget(menu));
    assert_eq!(backend.poll_menu_triggered(), Some(other_item));
    assert_eq!(backend.poll_menu_triggered(), None);
    backend.note_menu_selection(menu, 0);
    assert_eq!(backend.poll_menu_triggered(), None);
    assert_eq!(backend.menu_item_shortcut(item), None);
    assert_eq!(backend.menu_item_shortcut(other_item).as_deref(), Some("Ctrl+C"));
    assert!(backend.destroy_widget(other_menu));
    assert!(backend.destroy_widget(window));
}

#[cfg(full_widgets)]
#[test]
fn custom_queued_triggers_wake_the_host() {
    let backend = CustomPaintControlBackend::new();
    let window = backend.create_window("window", 0, 0, 100, 100);
    let menu = backend.create_menu(window, "File", 0, 0, 50, 30);
    let item = backend.menu_add_item(menu, "Open", None);
    assert_ne!(item, 0);
    let mut missing = Vec::new();

    let before = crate::platform::frame_wait::generation();
    assert!(backend.inject_widget_trigger_event(window, WidgetTriggerKind::Clicked));
    if crate::platform::frame_wait::generation() == before {
        missing.push("widget injection");
    }
    let before = crate::platform::frame_wait::generation();
    assert!(backend.inject_menu_trigger(item));
    if crate::platform::frame_wait::generation() == before {
        missing.push("menu injection");
    }
    let before = crate::platform::frame_wait::generation();
    backend.note_menu_selection(menu, 0);
    if crate::platform::frame_wait::generation() == before {
        missing.push("menu selection");
    }
    let before = crate::platform::frame_wait::generation();
    assert!(backend.queue_resize_trigger(window, 120, 110));
    if crate::platform::frame_wait::generation() == before {
        missing.push("resize");
    }
    assert!(backend.queue_resize_trigger(window, 140, 130));
    assert_eq!(backend.window_client_size(window), Some((140, 130)));
    assert_eq!(backend.poll_widget_triggered(), Some(window));
    assert_eq!(
        backend.poll_widget_trigger_event(),
        Some(WidgetTriggerEvent { widget_id: window, kind: WidgetTriggerKind::Resized })
    );
    assert_eq!(backend.poll_widget_triggered(), None);
    assert_eq!(backend.poll_menu_triggered(), Some(item));
    assert_eq!(backend.poll_menu_triggered(), Some(item));
    assert_eq!(backend.poll_menu_triggered(), None);
    assert!(backend.destroy_widget(menu));
    assert!(backend.destroy_widget(window));
    assert!(missing.is_empty(), "queued triggers did not wake the host: {missing:?}");
}

#[cfg(full_widgets)]
#[test]
fn menu_activation_reaches_the_backend_that_created_the_item() {
    let first = CustomPaintControlBackend::new();
    let second = CustomPaintControlBackend::new();
    let window = first.create_window("window", 0, 0, 100, 100);
    let first_menu = first.create_menu(window, "File", 0, 0, 50, 30);
    let second_menu = second.create_menu(window, "Edit", 0, 0, 50, 30);
    let open = first.menu_add_item(first_menu, "&Open", None);
    let quit = first.menu_add_item(first_menu, "&Quit", None);
    let copy = second.menu_add_item(second_menu, "&Copy", None);
    assert_ne!(open, 0);
    assert_ne!(quit, 0);
    assert_ne!(copy, 0);

    for (menu_id, mnemonic) in [(first_menu, 'q'), (second_menu, 'c'), (first_menu, 'o')] {
        assert_eq!(
            crate::widget::runtime::with_widget_mut(menu_id, |widget| {
                (widget as &mut dyn std::any::Any)
                    .downcast_mut::<crate::widget::menu_toolbar::menu::Menu>()
                    .map(|menu| menu.activate_mnemonic(mnemonic))
            }),
            Some(Some(true))
        );
    }

    assert_eq!(first.poll_menu_triggered(), Some(quit));
    assert_eq!(first.poll_menu_triggered(), Some(open));
    assert_eq!(first.poll_menu_triggered(), None);
    assert_eq!(second.poll_menu_triggered(), Some(copy));
    assert_eq!(second.poll_menu_triggered(), None);
    assert!(first.destroy_widget(first_menu));
    assert!(second.destroy_widget(second_menu));
    assert!(first.destroy_widget(window));
}

#[cfg(full_widgets)]
#[test]
fn menu_signal_does_not_keep_its_backend_alive() {
    let owner = CustomPaintControlBackend::new();
    let window = owner.create_window("window", 0, 0, 100, 100);
    let backend = CustomPaintControlBackend::new();
    let menu = backend.create_menu(window, "File", 0, 0, 50, 30);
    assert_ne!(backend.menu_add_item(menu, "&Open", None), 0);
    let state = crate::compat::Arc::downgrade(&backend.state);
    drop(backend);
    assert!(state.upgrade().is_none());
    assert_eq!(
        crate::widget::runtime::with_widget_mut(menu, |widget| {
            (widget as &mut dyn std::any::Any)
                .downcast_mut::<crate::widget::menu_toolbar::menu::Menu>()
                .map(|menu| menu.activate_mnemonic('o'))
        }),
        Some(Some(true))
    );
    assert!(owner.destroy_widget(menu));
    assert!(owner.destroy_widget(window));
}

#[cfg(all(
    target_os = "macos",
    full_widgets,
    not(embedded_surface),
    not(feature = "harmony"),
    any(feature = "macos", feature = "cocoa-legacy")
))]
#[test]
fn host_resize_routes_to_its_owning_backend_across_threads() {
    let backend = CustomPaintControlBackend::new();
    let window = backend.create_window("window", 0, 0, 100, 100);
    let host = crate::widget::runtime::host_window_for(window).expect("host window");
    let platform = crate::platform::get_platform();
    assert!(std::thread::spawn(move || platform.queue_resize_trigger(host, 120, 110))
        .join()
        .expect("resize worker"));
    assert_eq!(
        backend.poll_widget_trigger_event(),
        Some(WidgetTriggerEvent { widget_id: window, kind: WidgetTriggerKind::Resized })
    );
    assert_eq!(backend.window_client_size(window), Some((120, 110)));
    assert_eq!(platform.poll_widget_triggered(), None);
    assert!(backend.destroy_widget(window));
    assert!(!platform.queue_resize_trigger(host, 140, 130));
}

#[cfg(all(
    target_os = "macos",
    full_widgets,
    not(embedded_surface),
    not(feature = "harmony"),
    any(feature = "macos", feature = "cocoa-legacy")
))]
#[test]
fn host_resize_route_follows_reassociation_and_unregister() {
    let backend = CustomPaintControlBackend::new();
    let window = backend.create_window("window", 0, 0, 100, 100);
    let old_host = crate::widget::runtime::host_window_for(window).expect("original host");
    let platform = crate::platform::get_platform();
    let new_host = platform.create_window("new host", 0, 0, 100, 100);
    assert_ne!(new_host, 0);
    assert!(crate::widget::runtime::set_host_window(window, new_host));
    assert!(std::thread::spawn(move || platform.queue_resize_trigger(new_host, 120, 110))
        .join()
        .expect("resize worker"));
    assert_eq!(backend.window_client_size(window), Some((120, 110)));
    assert!(crate::widget::runtime::unregister(window));
    assert_eq!(backend.poll_widget_trigger_event(), None);
    assert_eq!(backend.window_client_size(window), None);
    assert!(platform.queue_resize_trigger(new_host, 140, 130));
    assert_eq!(backend.poll_widget_triggered(), None);
    assert_eq!(platform.poll_widget_triggered(), Some(new_host));
    assert!(platform.destroy_widget(new_host));
    assert!(platform.destroy_widget(old_host));
}

#[cfg(all(
    target_os = "macos",
    full_widgets,
    not(embedded_surface),
    not(feature = "harmony"),
    any(feature = "macos", feature = "cocoa-legacy")
))]
#[test]
fn host_resize_route_is_cleared_on_owner_thread_exit() {
    let (backend, host) = std::thread::spawn(|| {
        let backend = CustomPaintControlBackend::new();
        let window = backend.create_window("window", 0, 0, 100, 100);
        let host = crate::widget::runtime::host_window_for(window).expect("host window");
        assert!(crate::platform::get_platform().queue_resize_trigger(host, 120, 110));
        (backend, host)
    })
    .join()
    .expect("window owner");
    assert_eq!(backend.poll_widget_triggered(), None);
    assert_eq!(super::custom_paint::queue_host_resize(host, 140, 130), None);
    assert!(crate::platform::get_platform().destroy_widget(host));
}

#[cfg(all(
    target_os = "macos",
    full_widgets,
    not(embedded_surface),
    not(feature = "harmony"),
    any(feature = "macos", feature = "cocoa-legacy")
))]
#[test]
fn dropping_backend_removes_its_host_resize_routes() {
    let (window, host) = {
        let backend = CustomPaintControlBackend::new();
        let window = backend.create_window("window", 0, 0, 100, 100);
        let host = crate::widget::runtime::host_window_for(window).expect("host window");
        assert!(crate::platform::get_platform().queue_resize_trigger(host, 120, 110));
        (window, host)
    };
    assert_eq!(
        super::custom_paint::queue_host_resize(host, 140, 130),
        None,
        "dropping the backend must unregister host routing"
    );
    assert!(crate::platform::get_platform().destroy_widget(host));
    assert!(crate::widget::runtime::unregister(window));
}

#[cfg(all(
    target_os = "macos",
    full_widgets,
    not(embedded_surface),
    not(feature = "harmony"),
    any(feature = "macos", feature = "cocoa-legacy")
))]
#[test]
fn host_resize_racing_destroy_leaves_no_pending_event() {
    let backend = CustomPaintControlBackend::new();
    let window = backend.create_window("window", 0, 0, 100, 100);
    let host = crate::widget::runtime::host_window_for(window).expect("host window");
    let platform = crate::platform::get_platform();
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let worker_barrier = barrier.clone();
    let worker = std::thread::spawn(move || {
        worker_barrier.wait();
        for _ in 0..200 {
            platform.queue_resize_trigger(host, 120, 110);
        }
    });
    barrier.wait();
    assert!(backend.destroy_widget(window));
    worker.join().expect("resize worker");
    assert_eq!(backend.poll_widget_triggered(), None);
    assert_eq!(platform.poll_widget_triggered(), None);
    assert!(!platform.queue_resize_trigger(host, 120, 110));
}

#[test]
fn set_widget_geometry_updates_properties() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_button(parent, "Btn", 10, 20, 100, 30);
    backend.set_widget_geometry(id, 50, 60, 200, 40);
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_canvas_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_canvas(parent, 0, 0, 400, 300);
    assert_ne!(id, 0);
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_table_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_table(parent, 0, 0, 400, 300);
    assert_ne!(id, 0);
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_grid_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_grid(parent, 0, 0, 400, 300);
    assert_ne!(id, 0);
}

#[test]
fn create_toggle_button_sets_text() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_toggle_button(parent, "Toggle", 0, 0, 100, 30);
    assert_ne!(id, 0);
    assert_eq!(backend.get_widget_text(id), "Toggle");
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_check_list_box_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_check_list_box(parent, 0, 0, 200, 150);
    assert_ne!(id, 0);
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_double_spin_box_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_double_spin_box(parent, 0, 0, 100, 25);
    assert_ne!(id, 0);
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_wizard_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_wizard(parent, "Setup Wizard", 100, 100, 500, 400);
    assert_ne!(id, 0);
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_date_picker_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_date_picker(parent, 0, 0, 200, 30);
    assert_ne!(id, 0);
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_time_picker_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_time_picker(parent, 0, 0, 200, 30);
    assert_ne!(id, 0);
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_date_time_picker_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_date_time_picker(parent, 0, 0, 200, 30);
    assert_ne!(id, 0);
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_directory_dialog_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_directory_dialog(parent, "Open Folder", 100, 100, 500, 400);
    assert_ne!(id, 0);
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_data_view_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_data_view(parent, 0, 0, 400, 300);
    assert_ne!(id, 0);
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_property_grid_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_property_grid(parent, 0, 0, 300, 400);
    assert_ne!(id, 0);
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_toolbox_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_toolbox(parent, 0, 0, 200, 400);
    assert_ne!(id, 0);
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_collapsible_pane_sets_text() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_collapsible_pane(parent, "Details", 0, 0, 300, 200);
    assert_ne!(id, 0);
    assert_eq!(backend.get_widget_text(id), "Details");
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_dock_widget_sets_text() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_dock_widget(parent, "Dock Panel", 0, 0, 200, 400);
    assert_ne!(id, 0);
    assert_eq!(backend.get_widget_text(id), "Dock Panel");
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_web_view_reports_the_unregistered_name() {
    // The web control moved to `rust-widgets-suites` (webview group), which contributes its capabilities through
    // `install(&mut WidgetFactory)`. A host that has not installed that crate has no
    // `web_engine_view` name, and `create_web_view` mounts **by name**, so the honest answer is the
    // ABI's "unknown name" value `0` — not a silently different control reached through
    // `WidgetKind::WebEngineView`, which `MediaPlayer` also carries.
    //
    // The positive side (a registered name mounts) is covered by every other
    // `create_*_allocates_valid_id` case in this file; pinning the negative here is what makes the
    // dependency on the webview crate visible instead of a test that only passes when the whole
    // tree is linked together.
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    assert_eq!(backend.create_web_view(parent, 0, 0, 800, 600), 0);
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_activity_indicator_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_activity_indicator(parent, 0, 0, 40, 40);
    assert_ne!(id, 0);
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_calendar_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_calendar(parent, 0, 0, 300, 250);
    assert_ne!(id, 0);
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_column_view_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_column_view(parent, 0, 0, 300, 400);
    assert_ne!(id, 0);
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_undo_view_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_undo_view(parent, 0, 0, 200, 300);
    assert_ne!(id, 0);
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_command_link_sets_text() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_command_link(parent, "Open Folder", 0, 0, 300, 40);
    assert_ne!(id, 0);
    assert_eq!(backend.get_widget_text(id), "Open Folder");
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_lcd_number_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_lcd_number(parent, 0, 0, 100, 40);
    assert_ne!(id, 0);
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_font_combo_box_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_font_combo_box(parent, 0, 0, 200, 25);
    assert_ne!(id, 0);
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_action_sets_text() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_action(parent, "Save", 0, 0, 50, 25);
    assert_ne!(id, 0);
    assert_eq!(backend.get_widget_text(id), "Save");
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_tool_button_sets_text() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_tool_button(parent, "Save", 0, 0, 40, 40);
    assert_ne!(id, 0);
    assert_eq!(backend.get_widget_text(id), "Save");
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_tool_box_allocates_valid_id() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_tool_box(parent, 0, 0, 200, 400);
    assert_ne!(id, 0);
}

#[cfg(not(alloc_frugal))]
#[test]
fn create_context_menu_sets_text() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_context_menu(parent, "Edit", 0, 0, 100, 200);
    assert_ne!(id, 0);
    assert_eq!(backend.get_widget_text(id), "Edit");
}

#[test]
fn send_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<CustomPaintControlBackend>();
}

#[cfg(not(alloc_frugal))]
#[test]
fn modern_widgets_allocate_valid_ids() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);

    let ids = [
        backend.create_arc(parent, 0, 0, 100, 100),
        backend.create_switch(parent, 0, 0, 60, 30),
        backend.create_spinner(parent, 0, 0, 40, 40),
        backend.create_chip(parent, 0, 0, 80, 30),
        backend.create_avatar(parent, 0, 0, 40, 40),
        backend.create_rating(parent, 0, 0, 100, 24),
        backend.create_tooltip(parent, 0, 0, 120, 40),
        backend.create_search_box(parent, 0, 0, 160, 28),
        backend.create_divider(parent, 0, 0, 200, 2),
        backend.create_icon(parent, 0, 0, 24, 24),
        backend.create_qr_code(parent, 0, 0, 120, 120),
        backend.create_freeform_shape(parent, 0, 0, 120, 80),
        backend.create_tab_bar(parent, 0, 0, 180, 32),
        backend.create_pie_menu(parent, 0, 0, 120, 120),
        backend.create_ribbon_bar(parent, 0, 0, 240, 64),
    ];
    for id in ids {
        assert_ne!(id, 0, "modern widget create methods must allocate non-zero IDs");
    }
    // Allocations must be distinct (each method allocates its own id).
    let unique: std::collections::HashSet<u64> = ids.iter().copied().collect();
    assert_eq!(unique.len(), ids.len(), "modern widget IDs must be unique");

    // The generator-derived alias must also allocate a real widget.
    let alias = backend.create_qrcode(parent, 0, 0, 120, 120);
    assert_ne!(alias, 0);
}

#[cfg(not(alloc_frugal))]
#[test]
fn modern_widgets_store_correct_widget_kind() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);

    let arc = backend.create_arc(parent, 0, 0, 100, 100);
    let switch = backend.create_switch(parent, 0, 0, 60, 30);
    let chip = backend.create_chip(parent, 0, 0, 80, 30);
    let qr_code = backend.create_qr_code(parent, 0, 0, 120, 120);
    let freeform_shape = backend.create_freeform_shape(parent, 0, 0, 120, 80);
    let tab_bar = backend.create_tab_bar(parent, 0, 0, 180, 32);
    let pie_menu = backend.create_pie_menu(parent, 0, 0, 120, 120);
    let ribbon_bar = backend.create_ribbon_bar(parent, 0, 0, 240, 64);

    // Read the mounted widget's kind through the registry, which is where the
    // control actually lives now (the backend keeps no per-widget kind map).
    let stored_kind =
        |id: crate::core::ObjectId| crate::widget::runtime::with_widget(id, |widget| widget.kind());

    assert_eq!(stored_kind(arc), Some(WidgetKind::Arc));
    assert_eq!(stored_kind(switch), Some(WidgetKind::Switch));
    assert_eq!(stored_kind(chip), Some(WidgetKind::Chip));
    assert_eq!(stored_kind(qr_code), Some(WidgetKind::QRCode));
    assert_eq!(stored_kind(freeform_shape), Some(WidgetKind::FreeformShape));
    assert_eq!(stored_kind(tab_bar), Some(WidgetKind::TabBar));
    assert_eq!(stored_kind(pie_menu), Some(WidgetKind::PieMenu));
    assert_eq!(stored_kind(ribbon_bar), Some(WidgetKind::RibbonBar));
}

#[cfg(not(alloc_frugal))]
#[test]
fn modern_widgets_register_standard_state() {
    let backend = CustomPaintControlBackend::new();
    let parent = backend.create_window("Parent", 0, 0, 800, 600);
    let id = backend.create_arc(parent, 0, 0, 100, 100);

    assert!(backend.is_widget_enabled(id));
    assert!(backend.is_widget_visible(id));
    assert!(!backend.is_widget_ime_enabled(id));
    assert_eq!(backend.get_widget_accessibility_name(id), "Arc");
    // Geometry lives on the widget now, so read it from the control itself rather
    // than from a backend-side copy that could disagree with it.
    let geometry = crate::widget::runtime::geometry_of(id).expect("mounted widget");
    assert_eq!((geometry.x, geometry.y, geometry.width, geometry.height), (0, 0, 100, 100));
}
