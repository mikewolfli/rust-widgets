// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! S3-03: nested scroll chaining — an inner viewport that moved claims the notch; one at its
//! end must let the ancestor try.
//!
//! # What this pins
//!
//! `dispatch_wheel_event` delivers to the target and then climbs the parent chain until a widget
//! calls `claim_wheel`. The claim is conditional (`claim_wheel_if_moved`), so the two halves have
//! to agree in every scrolling control: a wheel that moved the list must stop there, and a wheel
//! that could not move it must not. The list-shaped controls were the half that forgot to claim,
//! so a `VirtualList` inside a `ScrollArea` scrolled **both** on one notch. These tests exercise
//! the chain through the real runtime dispatch, not the predicate in isolation.

#![cfg(all(
    any(feature = "desktop", feature = "tablet", feature = "mobile"),
    not(any(feature = "mini", feature = "embedded"))
))]

use rust_widgets::core::{Rect, Size};
use rust_widgets::event::Event;
use rust_widgets::widget::container_widgets::scrollarea::ScrollArea;
use rust_widgets::widget::runtime;
use rust_widgets::widget::view_widgets::virtual_list::VirtualList;

fn wheel_down() -> Event {
    Event::wheel(0, -120, 0)
}

fn mount(widget: Box<dyn rust_widgets::widget::Widget>) -> rust_widgets::core::ObjectId {
    runtime::register(widget).expect("the widget mounts")
}

fn link(parent: rust_widgets::core::ObjectId, child: rust_widgets::core::ObjectId) {
    runtime::with_widget_mut(child, |widget| widget.set_parent(Some(parent)))
        .expect("the child is mounted");
    runtime::with_widget_mut(parent, |widget| widget.add_child(child))
        .expect("the parent is mounted");
}

fn scroll_area(height: i32) -> ScrollArea {
    let mut area = ScrollArea::new(Rect::new(0, 0, 200, height as u32));
    area.set_content_size(Size::new(200, height as u32 * 10));
    area
}

fn virtual_list() -> VirtualList {
    let mut list = VirtualList::new(Rect::new(0, 0, 180, 100));
    list.set_rows((0..200).map(|index| format!("row {index}")).collect());
    list
}

fn area_position(id: rust_widgets::core::ObjectId) -> (i32, i32) {
    runtime::with_widget(id, |widget| {
        let any: &dyn core::any::Any = widget;
        any.downcast_ref::<ScrollArea>().expect("a scroll area").scroll_position()
    })
    .expect("mounted")
}

fn list_row(id: rust_widgets::core::ObjectId) -> usize {
    runtime::with_widget(id, |widget| {
        let any: &dyn core::any::Any = widget;
        any.downcast_ref::<VirtualList>().expect("a virtual list").scroll_row()
    })
    .expect("mounted")
}

#[test]
fn the_innermost_viewport_that_moves_claims_the_notch() {
    let outer = mount(Box::new(scroll_area(200)));
    let inner = mount(Box::new(virtual_list()));
    link(outer, inner);

    assert!(runtime::dispatch_wheel_event(inner, &wheel_down()));
    assert!(list_row(inner) > 0, "the list scrolled");
    assert_eq!(area_position(outer), (0, 0), "the ancestor must not also scroll");

    runtime::unregister(inner);
    runtime::unregister(outer);
}

#[test]
fn a_list_at_its_end_lets_the_ancestor_scroll() {
    let outer = mount(Box::new(scroll_area(200)));
    let inner = mount(Box::new(virtual_list()));
    link(outer, inner);

    runtime::with_widget_mut(inner, |widget| {
        let any: &mut dyn core::any::Any = widget;
        any.downcast_mut::<VirtualList>().expect("a virtual list").set_scroll_row(usize::MAX);
    })
    .expect("mounted");
    let at_end = list_row(inner);

    assert!(runtime::dispatch_wheel_event(inner, &wheel_down()));
    assert_eq!(list_row(inner), at_end, "the list has nowhere left to go");
    assert_ne!(area_position(outer), (0, 0), "the ancestor receives the chained notch");

    runtime::unregister(inner);
    runtime::unregister(outer);
}

#[test]
fn the_chain_walks_past_several_clamped_ancestors() {
    let grandparent = mount(Box::new(scroll_area(200)));
    let parent = mount(Box::new(scroll_area(150)));
    let child = mount(Box::new(scroll_area(100)));
    link(grandparent, parent);
    link(parent, child);

    // The two inner viewports are already at their end, so only the grandparent can move.
    for id in [parent, child] {
        runtime::with_widget_mut(id, |widget| {
            let any: &mut dyn core::any::Any = widget;
            any.downcast_mut::<ScrollArea>()
                .expect("a scroll area")
                .set_scroll_position(0, i32::MAX);
        })
        .expect("mounted");
    }

    assert!(runtime::dispatch_wheel_event(child, &wheel_down()));
    assert_ne!(area_position(grandparent), (0, 0), "the first ancestor with room scrolls");

    runtime::unregister(child);
    runtime::unregister(parent);
    runtime::unregister(grandparent);
}
