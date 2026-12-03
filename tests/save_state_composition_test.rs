// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! B32-S3-11: `save_state` composition — host renames and two instances under one key.
//!
//! # The adjudication this pins
//!
//! The plan recorded the duplicate-key rule as an open question and asked for the evidence from
//! `collect_save_state` first. The code already answered it, in one direction only: the collector
//! keeps the **first** widget that declares a key and logs a warning for the rest, and the
//! restorer consumes a key at the first widget that accepts it. The two halves walk the tree in
//! the same order, so a duplicated key round-trips to the same instance. That is why the
//! framework keeps first-wins rather than the plan's tentative "last write wins": a last-wins
//! collector would hand the later instance's bytes to the earlier one on restore, which is worse
//! than dropping them. The warning is a log line, not a debug assertion, because two live
//! instances can be a legitimate state while a host replaces a dialog — a panic would turn a
//! recoverable misconfiguration into a crash. `duplicate_save_state_keys` makes the conflict
//! answerable as a value before anything is written.
//!
//! A **rename** is the host's decision, so it is expressed by the host's own key resolver plus a
//! key rewrite on the persisted entries; nothing in the framework guesses which old name a new
//! one replaces.

#![cfg(all(
    any(feature = "desktop", feature = "tablet", feature = "mobile"),
    not(any(feature = "mini", feature = "embedded"))
))]

use rust_widgets::core::{ObjectId, Rect};
use rust_widgets::widget::runtime::{register, unregister, with_widget_mut};
use rust_widgets::widget::{
    collect_save_state, duplicate_save_state_keys, restore_save_state, GroupBox, Splitter,
};

fn splitter_with_two_panes() -> ObjectId {
    let id = register(Box::new(Splitter::new(Rect::new(0, 0, 200, 200))))
        .expect("a test thread has a widget registry");
    with_widget_mut(id, |widget| {
        let splitter = (widget as &mut dyn std::any::Any)
            .downcast_mut::<Splitter>()
            .expect("a splitter was registered");
        splitter.add_pane(0, 1);
        splitter.add_pane(0, 1);
    });
    id
}

fn ratios(id: ObjectId) -> Vec<f32> {
    rust_widgets::widget::runtime::read_widget(id, |widget| {
        (widget as &dyn std::any::Any)
            .downcast_ref::<Splitter>()
            .expect("a splitter was registered")
            .ratios()
            .to_vec()
    })
    .expect("the widget is mounted")
}

fn set_ratios(id: ObjectId, left: f32, right: f32) {
    with_widget_mut(id, |widget| {
        let splitter = (widget as &mut dyn std::any::Any)
            .downcast_mut::<Splitter>()
            .expect("a splitter was registered");
        assert!(splitter.set_ratios(&[left, right]));
    });
}

#[test]
fn a_duplicated_key_round_trips_to_the_first_declaring_instance() {
    let root = register(Box::new(GroupBox::new(Rect::new(0, 0, 400, 300)))).expect("registry");
    let first = splitter_with_two_panes();
    let second = splitter_with_two_panes();
    with_widget_mut(root, |parent| {
        parent.add_child(first);
        parent.add_child(second);
    });
    let key_of =
        |id: ObjectId| (id == first || id == second).then(|| String::from("workspace.split"));

    // Both instances set the layout up differently, so the restored value identifies its owner.
    set_ratios(first, 0.25, 0.75);
    set_ratios(second, 0.6, 0.4);

    // The conflict is answerable before anything is persisted (F-10's missing API).
    assert_eq!(duplicate_save_state_keys(root, key_of), vec![String::from("workspace.split")]);

    let states = collect_save_state(root, key_of);
    assert_eq!(states.len(), 1, "one entry per key, not a second copy for the second instance");

    // Move both away, then restore: the entry belongs to the instance the collector kept.
    set_ratios(first, 0.9, 0.1);
    set_ratios(second, 0.1, 0.9);
    let applied = restore_save_state(root, &states, key_of);
    assert_eq!(applied, 1, "the key is consumed once");
    assert_eq!(ratios(first), vec![0.25, 0.75], "the first instance gets the saved layout");
    assert_eq!(ratios(second), vec![0.1, 0.9], "the second instance keeps what it had");

    unregister(second);
    unregister(first);
    unregister(root);
}

#[test]
fn a_renamed_component_migrates_when_the_host_rekeys_its_entries() {
    let root = register(Box::new(GroupBox::new(Rect::new(0, 0, 400, 300)))).expect("registry");
    let pane = splitter_with_two_panes();
    with_widget_mut(root, |parent| parent.add_child(pane));
    set_ratios(pane, 0.4, 0.6);

    let states =
        collect_save_state(root, |id| (id == pane).then(|| String::from("workspace.old_name")));
    assert_eq!(states[0].key, "workspace.old_name");

    // The host renames the component. Nothing is applied until it also moves the saved entry:
    // the framework keys strictly on the resolver's answer, so a stale name simply misses.
    let renamed = |id: ObjectId| (id == pane).then(|| String::from("workspace.new_name"));
    set_ratios(pane, 0.8, 0.2);
    assert_eq!(
        restore_save_state(root, &states, renamed),
        0,
        "state saved under the old name is not guessed onto the new one"
    );
    assert_eq!(ratios(pane), vec![0.8, 0.2], "a miss leaves the control untouched");

    // The migration itself: rewrite the key on the persisted entries.
    let mut migrated = states.clone();
    migrated[0].key = String::from("workspace.new_name");
    assert_eq!(restore_save_state(root, &migrated, renamed), 1);
    assert_eq!(ratios(pane), vec![0.4, 0.6], "the old snapshot follows the new name");

    unregister(pane);
    unregister(root);
}
