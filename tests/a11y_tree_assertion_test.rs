// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! B32-S7-09: the a11y tree reports a live control's role, name and checkable state.
//!
//! # Why this is a runtime assertion, not a source scan
//!
//! The F-03/F-04 fixes changed what `accessible_name` falls back to and which state spellings
//! `accessible_description` recognises. A source-level gate can see the code changed; only a live
//! control proves the derivation produces the role/label/`checked` a screen reader receives.
//! `A11yState::from_widget` is the one producer of that state, so the journey mounts real controls,
//! builds the tree from them, and queries it the way an assistive technology would.
//!
//! # Why a button and a check box
//!
//! A button has **no** checked state, so `checked == None` pins the "do not invent a value" rule
//! (a push button must not announce as unchecked). A check box publishes `checked`, which pins the
//! contract-to-a11y bridge in the other direction.
//!
//! `#![cfg(full_widgets)]`: the a11y provider and the runtime mount API exist only on an unstripped
//! device profile.

#![cfg(full_widgets)]

mod uat_headless;

use rust_widgets::core::Rect;
use rust_widgets::platform::accessibility::{A11yNode, A11yRole, A11yState, A11yTree};
use rust_widgets::widget::runtime::with_widget;
use rust_widgets::widget::{Button, CheckBox};

use uat_headless::HeadlessScene;

#[test]
fn the_a11y_tree_reports_each_controls_role_and_checkable_state() {
    let mut scene = HeadlessScene::open("a11y UAT", 320, 200);
    let button = scene.mount(Button::new("Save".to_string(), Rect::new(16, 48, 120, 32)));
    let check = scene.mount(CheckBox::new(Rect::new(16, 96, 200, 24)));

    let mut tree = A11yTree::new();
    for id in [button, check] {
        let state = with_widget(id, A11yState::from_widget).expect("the control is mounted");
        tree.register_node(A11yNode::new(id, state));
    }

    let button_node = tree.get(button).expect("the button is in the tree");
    assert_eq!(button_node.state.role, A11yRole::Button, "a button is announced as a button");
    assert_eq!(button_node.state.label, "Save", "the button's text is its accessible name");
    assert_eq!(
        button_node.state.checked, None,
        "a push button has no checked state; `Some(false)` would announce it as unchecked"
    );
    assert!(button_node.state.enabled, "a mounted button is enabled");

    let check_node = tree.get(check).expect("the check box is in the tree");
    assert_eq!(check_node.state.role, A11yRole::CheckBox);
    assert_eq!(
        check_node.state.checked,
        Some(false),
        "an unchecked box reports `Some(false)`, which is different from a role with no state"
    );

    assert_eq!(tree.find_by_role(A11yRole::Button).len(), 1, "roles are queryable");
    assert_eq!(tree.find_by_role(A11yRole::CheckBox).len(), 1);

    scene.close();
}
