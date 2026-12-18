// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Headless touch input demo: drive a control through the touch event path.
//!
//! Run with: `cargo run --example touch_input --features touch`
//!
//! The example builds a `ListBox`, delivers a `TouchBegin` contact to a row and
//! prints the selected row and a rendered SVG length. It needs no window, so it
//! exercises touch handling in CI on hosts without a display server.

#[cfg(all(full_widgets, feature = "touch"))]
fn main() {
    use rust_widgets::core::{Point, Rect};
    use rust_widgets::event::{Event, EventHandler};
    use rust_widgets::widget::input_widgets::listbox::ListBox;

    let mut list = ListBox::new(Rect::new(0, 0, 200, 120));
    list.set_item_height(24.0);
    list.add_item("Alpha".to_string());
    list.add_item("Beta".to_string());
    list.add_item("Gamma".to_string());

    // Row 1 occupies y 25..49 with the 1 px content inset and the 24 px row height.
    list.handle_event(&Event::TouchBegin { pos: Point::new(20, 30), touch_id: 1 });
    let selected = list.selected_indices().to_vec();
    let svg = rust_widgets::widget::svg::render_to_svg(&mut list);
    println!("touch_input: selected={selected:?} svg_bytes={}", svg.len());
    assert_eq!(selected, vec![1], "the touch contact selected the second row");
}

#[cfg(not(all(full_widgets, feature = "touch")))]
fn main() {
    println!("touch_input: touch/full_widgets feature is disabled in this profile");
}
