// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! B32-S3-07: menu + toolbar + shortcut linkage through one command registry.
//!
//! # The activation channel is signals, not a poll queue
//!
//! The plan's acceptance line describes a "poll queue" between a menu activation and the
//! callback. In this library there is no queue and nothing polls: a host (menu row, toolbar
//! item, menu-bar entry, shortcut) *reports* the command id on its own signal, the host
//! application forwards that id to [`ActionManager::trigger_action`], and the registry publishes
//! the outcome on [`ActionManager::action_triggered`] / [`ActionManager::action_toggled`]
//! synchronously. These tests pin that chain end to end — the one hop the application owns is
//! made explicit instead of being hidden behind an invented queue:
//!
//! ```text
//! menu row / toolbar item / entry / chord
//!        │  host signal: the id that was chosen
//!        ▼
//! ActionManager::trigger_action(id)   ← the application's one routing hop
//!        │
//!        ▼
//! ActionManager::action_triggered + action_toggled → the application's callback
//! ```
//!
//! `#![cfg(full_widgets)]` because `Menu`, `MenuBar`, `ToolBar` and `Button::bind_action` do not
//! exist in a stripped profile.

#![cfg(full_widgets)]

use rust_widgets::action::{ActionManager, ActionRouter};
use rust_widgets::app::{App, WidgetHandle};
use rust_widgets::core::{Point, Rect};
use rust_widgets::event::{Event, EventHandler};
use rust_widgets::shortcut::{Key, Modifiers, Shortcut, ShortcutManager};
use rust_widgets::widget::{Button, Menu, MenuBar, ToolBar, Widget};
use std::sync::{Arc, Mutex};

fn rect() -> Rect {
    Rect::new(0, 0, 320, 24)
}

/// Collects every id the registry published on `action_triggered`.
fn watch_triggers(manager: &ActionManager) -> Arc<Mutex<Vec<String>>> {
    let fired = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&fired);
    manager.action_triggered.connect(move |id| sink.lock().unwrap().push((*id).clone()));
    fired
}

/// Collects every `(id, checked)` pair the registry published on `action_toggled`.
fn watch_toggles(manager: &ActionManager) -> Arc<Mutex<Vec<(String, bool)>>> {
    let toggled = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&toggled);
    manager.action_toggled.connect_ref(move |value| sink.lock().unwrap().push(value.clone()));
    toggled
}

#[test]
fn a_menu_row_reports_its_command_and_the_registry_runs_it() {
    let mut manager = ActionManager::new();
    assert!(manager.register_action("pin", "Pin"));
    manager.action_mut("pin").expect("pin").set_checkable(true);
    let fired = watch_triggers(&manager);
    let toggled = watch_toggles(&manager);

    let mut menu = Menu::new("View", rect());
    assert!(menu.add_action_from_manager(&mut manager, "pin").is_some());

    // The row's own signal is the routing key; the host forwards it. Recording it separately is
    // what proves the id really crossed the widget boundary instead of the test calling the
    // registry on its own initiative.
    let chosen = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = Arc::clone(&chosen);
    menu.action_triggered.connect(move |id| sink.lock().unwrap().push((*id).clone()));

    menu.open_at(Point::new(0, 0), Rect::new(0, 0, 400, 400));
    menu.handle_event(&Event::KeyPress { key: 13, modifiers: 0 });
    assert_eq!(
        *chosen.lock().unwrap(),
        vec![String::from("pin")],
        "the row reports its command id"
    );

    for id in chosen.lock().unwrap().iter() {
        assert!(manager.trigger_action(id), "the reported id must resolve in the registry");
    }
    assert_eq!(*fired.lock().unwrap(), vec![String::from("pin")]);
    assert_eq!(*toggled.lock().unwrap(), vec![(String::from("pin"), true)]);

    // The row also subscribed to the command's live state, so applying the registry state shows
    // the toggle the activation caused rather than a second, row-local guess.
    menu.refresh_action_states(&manager);
    assert!(menu.items()[0].is_checked(), "the registry is the one authority for the new state");
    let live = menu.live_action_state("pin").expect("the row subscribed to its command");
    assert!(live.checkable && live.checked);
}

#[test]
fn a_toolbar_item_reports_its_command_and_the_registry_runs_it() {
    let mut manager = ActionManager::new();
    assert!(manager.register_action("bold", "Bold"));
    manager.action_mut("bold").expect("bold").set_checkable(true);
    let fired = watch_triggers(&manager);

    let mut toolbar = ToolBar::new(rect());
    assert_eq!(toolbar.add_action_from_manager(&mut manager, "bold"), Some(0));

    let chosen = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = Arc::clone(&chosen);
    toolbar.action_triggered.connect(move |id| sink.lock().unwrap().push((*id).clone()));

    let band = toolbar.item_rect(0).expect("the item owns a box");
    toolbar.handle_event(&Event::mouse_press(band.x + 2, band.y + 2, 1));
    assert_eq!(
        *chosen.lock().unwrap(),
        vec![String::from("bold")],
        "pressing the item reports exactly one activation"
    );

    for id in chosen.lock().unwrap().iter() {
        assert!(manager.trigger_action(id));
    }
    assert_eq!(*fired.lock().unwrap(), vec![String::from("bold")]);
    assert_eq!(
        manager.action("bold").map(|action| action.is_checked()),
        Some(true),
        "the registry, not the button, owns the toggled state"
    );
    toolbar.refresh_action_states(&manager);
    assert!(toolbar.items()[0].is_checked());
}

#[test]
fn a_menu_bar_entry_reports_its_command_and_the_registry_runs_it() {
    let mut manager = ActionManager::new();
    assert!(manager.register_action("save", "Save"));
    let fired = watch_triggers(&manager);

    let mut bar = MenuBar::new(rect());
    let index = bar.add_menu("File");
    assert!(bar.set_entry_action_id(index, Some(String::from("save"))));
    assert_eq!(bar.entry_action_id(index), Some("save"));

    let reported = Arc::new(Mutex::new(Vec::<(String, Rect)>::new()));
    let sink = Arc::clone(&reported);
    bar.entry_action_triggered.connect_ref(move |value| sink.lock().unwrap().push(value.clone()));

    let entry = bar.entry_rect(index).expect("the entry owns a box");
    bar.handle_event(&Event::mouse_press(entry.x + 2, entry.y + 2, 1));
    let reported = reported.lock().unwrap().clone();
    assert_eq!(reported.len(), 1, "one click reports one entry activation");
    assert_eq!(reported[0].0, "save");
    assert_eq!(reported[0].1, entry, "the report carries the box the user clicked");

    for (id, _) in &reported {
        assert!(manager.trigger_action(id));
    }
    assert_eq!(*fired.lock().unwrap(), vec![String::from("save")]);
}

#[test]
fn a_shortcut_and_the_direct_call_publish_one_event_per_activation() {
    let mut shortcuts = ShortcutManager::new();
    let mut manager = ActionManager::new();
    let fired = watch_triggers(&manager);

    {
        let mut router = ActionRouter::new(&mut shortcuts, &mut manager);
        assert!(router.connect("save", Shortcut::primary(Key::S), "Save"));
    }

    // The keyboard path is the router's; it triggers the command itself rather than handing the
    // id back for the caller to run (otherwise a host could accept the chord and forget it).
    {
        let mut router = ActionRouter::new(&mut shortcuts, &mut manager);
        assert_eq!(router.dispatch_key(Key::S, Modifiers::PRIMARY), Some(String::from("save")));
    }
    assert_eq!(
        *fired.lock().unwrap(),
        vec![String::from("save")],
        "one chord press is one publication, not a queue drain"
    );

    // The programmatic path lands on the same channel.
    assert!(manager.trigger_shortcut("Ctrl+S"));
    assert_eq!(*fired.lock().unwrap(), vec![String::from("save"), String::from("save")]);
}

#[test]
fn the_menu_handle_reports_a_chosen_row_to_its_callback() {
    // The `App`/`WindowHandle` layer is the surface an application actually programs against, so
    // the same chain has to work through a mounted menu, not only a bare widget.
    let mut app = App::new();
    app.init();
    let win = app.new_window("actions", 0, 0, 800, 600);
    let bar = win.new_menu_bar(0, 0, 0, 0);
    let file = win.new_menu(&bar, "File", 0, 0, 0, 0);
    win.new_menu_item(&file, "Pin", None);
    assert!(file.set_item_action_id(0, Some(String::from("pin"))));

    let mut manager = ActionManager::new();
    assert!(manager.register_action("pin", "Pin"));
    let fired = watch_triggers(&manager);

    let chosen = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = Arc::clone(&chosen);
    file.on_item_action_triggered(move |id| sink.lock().unwrap().push(id));

    assert!(file.open_at(0, 0, Rect::new(0, 0, 800, 600)));
    rust_widgets::widget::runtime::with_widget_mut(file.raw_id(), |widget| {
        widget.handle_event(&Event::KeyPress { key: 13, modifiers: 0 });
    })
    .expect("the menu is mounted");

    assert_eq!(
        *chosen.lock().unwrap(),
        vec![String::from("pin")],
        "the handle callback hears the id"
    );
    for id in chosen.lock().unwrap().iter() {
        assert!(manager.trigger_action(id));
    }
    assert_eq!(*fired.lock().unwrap(), vec![String::from("pin")]);
}

#[test]
fn a_relabelled_command_reaches_every_host_on_the_next_refresh() {
    let mut manager = ActionManager::new();
    assert!(manager.register_action("copy", "Copy"));

    let mut menu = Menu::new("Edit", rect());
    assert!(menu.add_action_from_manager(&mut manager, "copy").is_some());
    let mut toolbar = ToolBar::new(rect());
    assert!(toolbar.add_action_from_manager(&mut manager, "copy").is_some());
    let mut bar = MenuBar::new(rect());
    assert!(bar.add_action_from_manager(&mut manager, "copy").is_some());
    let mut button = Button::new(String::from("placeholder"), rect());
    assert!(button.bind_action(&mut manager, "copy"));

    // The label is the one command field with no change signal: it is a public field on the
    // registry row. A refresh therefore has to read the registry, not the subscription-time
    // snapshot in the live cell, or every host keeps presenting the old label forever.
    manager.action_mut("copy").expect("copy").text = String::from("Copied");
    menu.refresh_action_states(&manager);
    toolbar.refresh_action_states(&manager);
    bar.refresh_action_states(&manager);
    assert!(button.refresh_action_state(&manager));

    assert_eq!(menu.items()[0].text(), "Copied");
    assert_eq!(toolbar.items()[0].text(), "Copied");
    assert_eq!(bar.actions()[0].text(), "Copied");
    assert_eq!(button.text(), "Copied");

    // The same refresh must not lose the flag state the live cell carries.
    assert!(manager.action_mut("copy").expect("copy").is_enabled());
}

#[test]
fn the_live_cell_reports_a_visibility_transition() {
    let mut manager = ActionManager::new();
    assert!(manager.register_action("copy", "Copy"));
    let cell = manager.watch_action("copy").expect("a registered command has a live cell");
    assert!(cell.lock().unwrap().visible);

    assert!(manager.set_action_visible_in_scope("", "copy", false));
    assert!(
        !cell.lock().unwrap().visible,
        "the cell promises live state, so it must observe the action's own visible_changed signal"
    );
}

#[test]
fn a_disabled_command_is_disabled_in_every_host_and_runs_from_no_path() {
    let mut manager = ActionManager::new();
    assert!(manager.register_action("copy", "Copy"));
    let fired = watch_triggers(&manager);

    let mut menu = Menu::new("Edit", rect());
    assert!(menu.add_action_from_manager(&mut manager, "copy").is_some());
    let mut toolbar = ToolBar::new(rect());
    assert!(toolbar.add_action_from_manager(&mut manager, "copy").is_some());
    let mut bar = MenuBar::new(rect());
    let entry = bar.add_menu("Edit");
    assert!(bar.set_entry_action_id(entry, Some(String::from("copy"))));
    assert!(bar.add_action_from_manager(&mut manager, "copy").is_some());
    let mut button = Button::new(String::from("placeholder"), rect());
    assert!(button.bind_action(&mut manager, "copy"));

    assert!(manager.set_action_enabled("copy", false));
    menu.refresh_action_states(&manager);
    toolbar.refresh_action_states(&manager);
    bar.refresh_action_states(&manager);
    assert!(button.refresh_action_state(&manager));

    // Every host presents the refusal...
    assert!(!menu.items()[0].is_enabled());
    assert!(!toolbar.items()[0].is_enabled());
    assert!(!bar.actions()[0].cmd().is_enabled());
    assert!(!button.is_enabled());

    // ...and every activation path is refused, not merely painted as refused.
    let menu_chosen = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = Arc::clone(&menu_chosen);
    menu.action_triggered.connect(move |id| sink.lock().unwrap().push((*id).clone()));
    menu.open_at(Point::new(0, 0), Rect::new(0, 0, 400, 400));
    menu.handle_event(&Event::KeyPress { key: 13, modifiers: 0 });
    assert!(menu_chosen.lock().unwrap().is_empty(), "a disabled row is not selectable");

    let toolbar_chosen = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = Arc::clone(&toolbar_chosen);
    toolbar.action_triggered.connect(move |id| sink.lock().unwrap().push((*id).clone()));
    let band = toolbar.item_rect(0).expect("the item owns a box");
    toolbar.handle_event(&Event::mouse_press(band.x + 2, band.y + 2, 1));
    assert!(toolbar_chosen.lock().unwrap().is_empty(), "a disabled item does not fire");

    assert!(!button.trigger_linked_action(&mut manager));
    assert!(!manager.trigger_action("copy"));
    assert!(fired.lock().unwrap().is_empty(), "no path published a disabled command");
}
