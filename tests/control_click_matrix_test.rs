// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! B32-S5-02: a click reaches fifty representative controls through the full runtime chain.
//!
//! # What this extends
//!
//! `tests/control_click_reaches_widget_test.rs` proves the chain for one button: a press at a
//! control's centre is delivered, a press on empty space is not, and the callback runs. This file
//! runs the same injection shape — `dispatch_pointer_event` press → move → release — over fifty
//! controls, at least three from every widget family, and asserts a *family-independent* predicate
//! so the matrix cannot pass by only checking the controls that happened to be easy:
//!
//! * the press is **delivered** (`dispatch_pointer_event` answers `true`), and
//! * the control **reacted**: either its base reported `Pressed` during the press, or a published
//!   `clicked` signal fired on the release.
//!
//! A control that is painted but receives nothing fails the first half; a control that receives the
//! event and ignores it fails the second. Both are the classes this item exists to catch.
//!
//! # Why the reaction is one predicate rather than per-control assertions
//!
//! The controls in the table differ in what a "click" means (a button fires, a slider moves, a
//! label only hovers). Asserting one *named* effect per control would encode fifty private
//! behaviours in a test and turn a real regression into a table edit. The shared predicate is the
//! strongest claim that is true of all of them; the per-control effects are pinned by each
//! control's own unit tests.
//!
//! `#![cfg(full_widgets)]`: the forty full-only kinds in the table do not exist in a stripped
//! profile, and the window/mounting API the chain needs is compiled out there.

#![cfg(full_widgets)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use rust_widgets::core::{Point, Rect};
use rust_widgets::event::Event;
use rust_widgets::style::WidgetState;
use rust_widgets::widget::capability::WidgetFactory;
use rust_widgets::widget::runtime::{
    dispatch_pointer_event, register, unregister, with_widget, with_widget_mut,
};
use rust_widgets::widget::GroupBox;

/// One representative control per family, at least three per family.
///
/// The names are capability-registry names (the same spelling a document uses). The families are
/// the source modules the control list in `tools/check_control_has_tests.py` walks; the comment
/// groups below keep that attribution visible.
const MATRIX: &[(&str, &str)] = &[
    // base_widgets
    ("button", "button"),
    ("check_box", "check_box"),
    ("radio_button", "radio_button"),
    ("label", "label"),
    ("toggle_button", "toggle_button"),
    ("switch", "switch"),
    // input_widgets
    ("line_edit", "line_edit"),
    ("spin_box", "spin_box"),
    ("combo_box", "combo_box"),
    ("slider", "slider"),
    ("text_area", "text_area"),
    ("drop_down", "drop_down"),
    ("cascader", "cascader"),
    ("date_edit", "date_edit"),
    ("time_edit", "time_edit"),
    ("font_combo_box", "font_combo_box"),
    // display_widgets
    ("progress_bar", "progress_bar"),
    ("scroll_bar", "scroll_bar"),
    ("icon", "icon"),
    ("divider", "divider"),
    ("spinner", "spinner"),
    ("meter", "meter"),
    // view_widgets
    ("list_view", "list_view"),
    ("tree_view", "tree_view"),
    ("data_grid", "data_grid"),
    ("virtual_list", "virtual_list"),
    ("table", "table"),
    // container_widgets
    ("scroll_area", "scroll_area"),
    ("splitter", "splitter"),
    ("tab_widget", "tab_widget"),
    ("accordion", "accordion"),
    ("group_box", "group_box"),
    ("stacked_widget", "stacked_widget"),
    ("tool_box", "tool_box"),
    ("carousel", "carousel"),
    // nav_widgets
    ("bottom_navigation_bar", "bottom_navigation_bar"),
    ("breadcrumb", "breadcrumb"),
    ("pagination", "pagination"),
    // menu_toolbar
    ("menu_bar", "menu_bar"),
    ("tool_bar", "tool_bar"),
    ("status_bar", "status_bar"),
    ("tool_button", "tool_button"),
    // special_widgets
    ("code_editor", "code_editor"),
    ("markdown_editor", "markdown_editor"),
    ("canvas", "canvas"),
    ("qr_code", "qr_code"),
    ("command_palette", "command_palette"),
    ("notification_center", "notification_center"),
    ("timeline_widget", "timeline_widget"),
    ("segmented_control", "segmented_control"),
    // advanced_widgets
    ("key_sequence_edit", "key_sequence_edit"),
    ("command_link", "command_link"),
];

fn is_pressed(id: rust_widgets::core::ObjectId) -> bool {
    with_widget(id, |widget| matches!(widget.widget_state(), WidgetState::Pressed)).unwrap_or(false)
}

#[test]
fn a_click_reaches_fifty_representative_controls() {
    rust_widgets::init();
    let factory = WidgetFactory::new_with_defaults();

    // One wide/tall root so every control gets a non-overlapping cell: an overlap would make the
    // hit test's answer ambiguous and the matrix would pass on a neighbour's reaction.
    let columns = 5u32;
    let cell = (180u32, 100u32);
    let rows = (MATRIX.len() as u32).div_ceil(columns);
    let root = register(Box::new(GroupBox::new(Rect::new(0, 0, cell.0 * columns, cell.1 * rows))))
        .expect("a test thread has a widget registry");

    let mut failures: Vec<String> = Vec::new();
    let mut checked = 0usize;
    for (index, (family, name)) in MATRIX.iter().enumerate() {
        if *name == "code_editor" && !cfg!(feature = "code-editor") {
            assert!(
                factory.capability(name).is_none(),
                "`code_editor` is gated out of this build but still registered"
            );
            continue;
        }
        if *name == "markdown_editor" && !cfg!(feature = "markdown-editor") {
            assert!(
                factory.capability(name).is_none(),
                "`markdown_editor` is gated out of this build but still registered"
            );
            continue;
        }
        let x = (index as u32 % columns) * cell.0;
        let y = (index as u32 / columns) * cell.1;
        let rect = Rect::new(x as i32, y as i32, cell.0 - 8, cell.1 - 8);
        let Some(mut widget) = factory.create(name, rect, "probe") else {
            failures.push(format!("{family}/{name}: the factory has no constructor"));
            continue;
        };
        widget.set_geometry(rect);
        let id = register(widget).expect("a test thread has a widget registry");
        with_widget_mut(root, |parent| parent.add_child(id));

        // A published `clicked`, when the control has one, is the second half of the predicate.
        let clicks = Arc::new(AtomicUsize::new(0));
        let sink = Arc::clone(&clicks);
        let subscribed = with_widget(id, |widget| {
            widget.event_signal_dyn("clicked").map(|signal| {
                signal.subscribe(Box::new(move |_payload| {
                    sink.fetch_add(1, Ordering::SeqCst);
                }))
            })
        })
        .flatten();

        let centre = Point::new(rect.x + rect.width as i32 / 2, rect.y + rect.height as i32 / 2);
        let inside = Point::new(centre.x + 4, centre.y);
        let delivered = dispatch_pointer_event(
            root,
            &Event::MousePress { pos: centre, button: 1, modifiers: 0 },
            centre,
        );
        if !delivered {
            failures.push(format!("{family}/{name}: the press was not delivered"));
            unregister(id);
            continue;
        }
        let reacted_to_press = is_pressed(id);
        dispatch_pointer_event(root, &Event::MouseMove { pos: inside }, inside);
        dispatch_pointer_event(
            root,
            &Event::MouseRelease { pos: inside, button: 1, modifiers: 0 },
            inside,
        );
        let clicked = clicks.load(Ordering::SeqCst) > 0;
        if !(reacted_to_press || clicked) {
            failures.push(format!(
                "{family}/{name}: the press was delivered but the control neither pressed nor \
                 fired a click"
            ));
        }

        if let Some(handle) = subscribed {
            with_widget(id, |widget| {
                if let Some(signal) = widget.event_signal_dyn("clicked") {
                    signal.disconnect(handle);
                }
            });
        }
        checked += 1;
        unregister(id);
    }
    unregister(root);

    assert!(
        checked >= 46,
        "only {checked} controls were exercised, so the matrix lost its representative coverage"
    );
    assert!(failures.is_empty(), "{} control(s) failed:\n{}", failures.len(), failures.join("\n"));
}
