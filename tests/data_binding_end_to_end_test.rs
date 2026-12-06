// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! S3-06: a binding value reaches a live control through the declarative view, and a control
//! edit reaches the model, with the property's `user_input` marker telling the two apart.
//!
//! # The two halves, and why they were separate
//!
//! * model → control: `ViewEngine` diffs a declarative `Node` tree, `apply` writes the changed
//!   property through the control's contract. `ReactiveHost` is the cross-thread queue in front
//!   of that engine.
//! * control → model: `bind_widget_property_two_way` subscribes the control's value trigger and
//!   pulls the property back into the `Binding`.
//!
//! Each half had unit tests; nothing drove both against a real control in one test. That is what
//! this file adds. `PropertySchema::user_input` is the marker a host uses to tell "a person typed
//! this" from "the document declared it", so the editable property is asserted to carry it and a
//! display-only property is asserted not to.

#![cfg(all(full_widgets, declarative_view))]

use rust_widgets::core::{ObjectId, Rect};
use rust_widgets::data_binding::{bind_widget_property_two_way, Binding};
use rust_widgets::view::{Node, ReactiveHost, View};
use rust_widgets::widget::capability::{CapabilityValue, WidgetFactory};
use rust_widgets::widget::runtime;

fn capability_text(value: &str) -> CapabilityValue {
    CapabilityValue::String(String::from(value))
}

fn widget_text(id: ObjectId) -> CapabilityValue {
    runtime::with_widget(id, |widget| rust_widgets::widget::widget_property_get(widget, "text"))
        .expect("the widget is mounted")
        .expect("the control publishes `text`")
}

/// A view whose label text is the binding's current value.
struct BoundLabel {
    text: Binding<String>,
}

impl View for BoundLabel {
    fn build(&self) -> Node {
        Node::new("label").key("value").prop("text", capability_text(&self.text.get()))
    }
}

fn creator() -> impl Fn(&Node) -> Option<ObjectId> {
    let factory = WidgetFactory::new_with_defaults();
    move |node: &Node| {
        let widget = factory.create(&node.widget, Rect::new(0, 0, 80, 24), node.key_str()?)?;
        runtime::register(widget)
    }
}

#[test]
fn a_binding_set_reaches_the_live_control_through_diff_and_apply() {
    let text = Binding::new(String::from("alpha"));
    let mut host = ReactiveHost::new(BoundLabel { text: text.clone() }, Box::new(creator()));
    host.mount();
    let id = host.engine().id_at(&[]).expect("the label is the root");
    assert_eq!(widget_text(id), capability_text("alpha"));

    host.subscribe(&text);

    text.set(String::from("beta"));
    assert_eq!(host.pump(), 1, "one set queues one rebuild");
    assert_eq!(
        widget_text(id),
        capability_text("beta"),
        "the binding value reached the mounted label through the diff/apply path"
    );

    // The same pump with nothing queued is a no-op.
    assert_eq!(host.pump(), 0);
    runtime::unregister(id);
}

#[test]
fn a_control_edit_reaches_the_model_and_the_property_carries_the_user_input_marker() {
    let factory = WidgetFactory::new_with_defaults();
    let editable = factory
        .capability("line_edit")
        .expect("line_edit is registered")
        .properties
        .iter()
        .find(|schema| schema.name == "text")
        .expect("line_edit publishes text");
    assert!(editable.user_input, "a typed field must mark its text as user input");

    let display_only = factory
        .capability("button")
        .expect("button is registered")
        .properties
        .iter()
        .find(|schema| schema.name == "text")
        .expect("button publishes text");
    assert!(!display_only.user_input, "a label/button text is a declaration, not a person typing");

    let edit = rust_widgets::widget::input_widgets::text_entry::lineedit::LineEdit::new(Rect::new(
        0, 0, 160, 24,
    ));
    let id = runtime::register(Box::new(edit)).expect("the line edit mounts");
    let handle = rust_widgets::app::LineEditHandle::from_raw(id);
    let model = Binding::new(capability_text("model"));

    bind_widget_property_two_way(&model, "text", &handle, id, "text");

    // model → control: the initial push already happened when the binding attached.
    assert_eq!(widget_text(id), capability_text("model"));

    // control → model: write the property as the control's own edit would, then deliver the
    // value trigger that edit emits. The pull reads the live property, so the model follows.
    let _ = runtime::with_widget_mut(id, |widget| {
        rust_widgets::widget::widget_property_set(widget, "text", capability_text("typed"))
    });
    rust_widgets::app::dispatch_trigger(
        id,
        rust_widgets::platform::WidgetTriggerKind::ValueChanged,
    );
    assert_eq!(
        model.get(),
        capability_text("typed"),
        "the control edit is written back into the model"
    );

    rust_widgets::app::remove_callbacks(id);
    runtime::unregister(id);
}
