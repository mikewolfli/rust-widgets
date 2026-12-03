// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! S3-01: Tab / Shift+Tab across a real window tree, and the `is_focusable` rule.
//!
//! # What this pins
//!
//! `tests/widget_keyboard_focus_test.rs` asserts the *flag* each control reports for
//! `is_focusable`; it never simulates the traversal. The window-level walk is the part a user
//! feels, and it has three separable rules:
//!
//! 1. Tab walks the window's focus order and wraps at the end; Shift+Tab reverses.
//! 2. A disabled control stays registered (so the user can Tab past it) but is skipped.
//! 3. `FocusPolicy::ClickFocus` is a click route, not a Tab stop; `Finder::find_next` applies it.
//! 4. Every constructible control either is in the tab order or is not — never both, and never
//!    "focusable but silently skipped" without an explicit policy that says so.

#![cfg(all(
    any(feature = "desktop", feature = "tablet", feature = "mobile"),
    not(any(feature = "mini", feature = "embedded"))
))]

use rust_widgets::app::{App, WidgetHandle};
use rust_widgets::core::Rect;
use rust_widgets::event::{FocusPolicy, FocusReason};
use rust_widgets::widget::capability::WidgetFactory;
use rust_widgets::widget::{runtime, window};

fn tab_order_window() -> (
    App,
    rust_widgets::app::WindowHandle,
    rust_widgets::app::ButtonHandle,
    rust_widgets::app::LineEditHandle,
    rust_widgets::app::ButtonHandle,
) {
    let app = App::new();
    let win = app.new_window("focus-traversal", 0, 0, 400, 300);
    let first = win.new_button("A", 10, 10, 80, 24);
    let middle = win.new_line_edit("", 10, 40, 120, 24);
    let last = win.new_button("B", 10, 70, 80, 24);
    assert_ne!(first.raw_id(), 0);
    assert_ne!(middle.raw_id(), 0);
    assert_ne!(last.raw_id(), 0);
    (app, win, first, middle, last)
}

#[test]
fn tab_walks_the_window_order_forward_and_backward() {
    let (_app, _win, first, middle, last) = tab_order_window();

    assert!(runtime::focus_widget(first.raw_id()));
    assert_eq!(window::focus_next_in_window(true), Some(middle.raw_id()));
    assert_eq!(window::focus_next_in_window(true), Some(last.raw_id()));
    assert_eq!(
        window::focus_next_in_window(true),
        Some(first.raw_id()),
        "Tab wraps from the last control to the first"
    );
    assert_eq!(
        window::focus_next_in_window(false),
        Some(last.raw_id()),
        "Shift+Tab reverses the same order"
    );
    assert_eq!(window::focus_next_in_window(false), Some(middle.raw_id()));
}

#[test]
fn a_disabled_control_stays_registered_but_is_skipped() {
    let (_app, _win, first, middle, last) = tab_order_window();
    runtime::with_widget_mut(middle.raw_id(), |widget| widget.set_enabled(false))
        .expect("the line edit is mounted");
    assert!(
        runtime::with_focus_manager(|focus| focus.is_registered(&middle.raw_id())).unwrap_or(false),
        "a disabled control keeps its place in the tab order"
    );

    assert!(runtime::focus_widget(first.raw_id()));
    assert_eq!(
        window::focus_next_in_window(true),
        Some(last.raw_id()),
        "the disabled control is skipped, not removed from the order"
    );
}

#[test]
fn a_click_only_policy_is_not_a_tab_stop() {
    let (_app, _win, first, middle, last) = tab_order_window();
    runtime::with_focus_manager(|focus| {
        focus.set_focus_policy(middle.raw_id(), FocusPolicy::ClickFocus);
    })
    .expect("a focus manager exists");

    assert!(runtime::focus_widget(first.raw_id()));
    assert_eq!(
        window::focus_next_in_window(true),
        Some(last.raw_id()),
        "ClickFocus is skipped by Tab"
    );

    // The same control is still a valid pointer destination.
    assert!(runtime::focus_widget(first.raw_id()));
    let by_click =
        runtime::with_focus_manager(|focus| focus.focus_next_for(true, FocusReason::Pointer))
            .flatten();
    assert_eq!(by_click, Some(middle.raw_id()), "the click route still reaches it");
}

/// S3-01 matrix: for every constructible control, `is_focusable` and registration agree, and a
/// registered control is a Tab stop unless a policy says otherwise.
///
/// The two facts (`Widget::is_focusable`, `FocusPolicy`) are stored separately. This walks the
/// factory rather than a hand-written list, so a control added later is covered. A control that
/// answers `true` is registered and accepts Tab; one that answers `false` is not registered.
/// Production code sets no explicit policy, so the matrix also proves there is no unexplained
/// "focusable but not a Tab stop" cell today.
#[test]
fn the_focusability_matrix_has_no_unexplained_cells() {
    let factory = WidgetFactory::new_with_defaults();
    let names = factory.constructible_names();
    assert!(!names.is_empty(), "the factory must publish its constructible names");

    let mut focusable = 0usize;
    let mut non_focusable = 0usize;
    let mut checked = 0usize;
    for name in names {
        let Some(widget) = factory.create(name.as_str(), Rect::new(0, 0, 64, 32), "") else {
            continue;
        };
        let declared = widget.is_focusable();
        let id = match runtime::register(widget) {
            Some(id) => id,
            None => continue,
        };
        checked += 1;
        let registered =
            runtime::with_focus_manager(|focus| focus.is_registered(&id)).unwrap_or(false);
        let policy =
            runtime::with_focus_manager(|focus| focus.focus_policy(id)).unwrap_or_default();
        if declared {
            focusable += 1;
            assert!(registered, "{name}: is_focusable true but not registered");
            assert!(policy.accepts_tab(), "{name}: a focusable control must accept Tab");
        } else {
            non_focusable += 1;
            assert!(!registered, "{name}: is_focusable false but registered in the tab order");
        }
        runtime::unregister(id);
    }

    assert!(checked > 100, "the matrix must cover the control set, checked {checked}");
    println!(
        "focusability matrix: {checked} controls checked, {focusable} focusable, \
         {non_focusable} not focusable"
    );
    // The line above is deliberately not an assertion about the split: a control may change
    // sides when its keyboard arm is added, and the invariants are the assertions above.
    assert_eq!(checked, focusable + non_focusable);
}

/// A focused control is scoped to its own top-level window.
#[test]
fn tab_does_not_cross_into_another_window() {
    let app = App::new();
    let first_window = app.new_window("first", 0, 0, 300, 200);
    let second_window = app.new_window("second", 320, 0, 300, 200);
    let first = first_window.new_button("A", 10, 10, 80, 24);
    let other = second_window.new_button("B", 10, 10, 80, 24);

    assert!(runtime::focus_widget(first.raw_id()));
    // The only other focusable control in the thread is in another window; Tab must stop.
    assert_eq!(
        window::focus_next_in_window(true),
        Some(first.raw_id()),
        "a one-control window wraps to itself instead of entering the other window"
    );
    assert_ne!(other.raw_id(), first.raw_id());
}
