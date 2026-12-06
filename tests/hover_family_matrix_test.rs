// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! B32-S7-07: every drawing family answers the pointer on screen.
//!
//! # What this pins
//!
//! `tests/state_visual_probe.rs` proves that a *sample* of controls repaint on hover. That sample
//! is chosen by defect history, not by family, so a family whose every control stopped painting
//! hover could still pass as long as none of its members happened to be in the sample. This file
//! closes that hole: at least one control from each of the ten drawing families must render two
//! different SVG frames — resting and hovered — through the same chain a host uses.
//!
//! The mechanism is the one `state_visual_probe.rs` established: build the control with
//! [`WidgetFactory::new_with_defaults`], fill it with the crate's sample data, deliver the hover
//! events, and render the drawable to SVG twice. The assertion is deliberately just "the frames
//! differ": controls differ in *how* they answer the pointer (a blended fill, a wash, a ring, a
//! highlighted row or mark), and pinning one named effect per control would encode private
//! behaviour in this test.
//!
//! # Why the hovered render sends two events
//!
//! `state_visual_probe.rs` sends only `MouseEnter`, which is enough for controls that light the
//! whole rectangle. The view, chart and menu families instead highlight the *item* under the
//! pointer — a row, a bar, a menu entry — and derive that from `MouseMove`, so `MouseEnter` alone
//! leaves their frames identical. A real pointer does both (it enters and then moves), so the
//! hovered render delivers both at the same deterministic point. That is the whole gesture the
//! controls are written against; the assertion is not relaxed, only the input made complete.
//!
//! Run with:
//!   cargo test --features desktop --test hover_family_matrix_test

#![cfg(all(full_widgets, feature = "desktop"))]

use rust_widgets::core::{Color, Point, Rect};
use rust_widgets::event::Event;
use rust_widgets::widget::draw_bridge::draw_of;
use rust_widgets::widget::svg::render_widget_to_svg_on;
use rust_widgets::widget::WidgetFactory;

/// The ten drawing families, in the same spelling `tests/control_click_matrix_test.rs` uses.
const FAMILIES: &[&str] = &[
    "base_widgets",
    "input_widgets",
    "display_widgets",
    "view_widgets",
    "container_widgets",
    "nav_widgets",
    "menu_toolbar",
    "chart_widgets",
    "special_widgets",
    "advanced_widgets",
];

/// One control per family that genuinely paints hover feedback, at its probe geometry.
///
/// Each row was measured, not guessed: a candidate belongs here only if its resting and hovered
/// SVG strings differ. Rejected candidates are recorded in the module's review report rather than
/// in this table, because a "supposed to hover" row would turn a real regression into a table edit.
const MATRIX: &[(&str, &str, u32, u32)] = &[
    // Blended fill on the whole control.
    ("base_widgets", "button", 200, 40),
    // Input fields answer the pointer through the shared hover wash.
    ("input_widgets", "line_edit", 200, 36),
    // Display controls that own a fill (tag, avatar, color_well) tint it; tag is the cheapest.
    ("display_widgets", "tag", 120, 32),
    // A view highlights the row under the pointer, which the pointer move supplies.
    ("view_widgets", "list_view", 240, 160),
    // Container chrome uses the shared hover wash over its frame.
    ("container_widgets", "accordion", 240, 160),
    // Navigation entries light individually; breadcrumb is the compact representative.
    ("nav_widgets", "breadcrumb", 240, 36),
    // A toolbar button, not the bar: `menu_bar`/`tool_bar` themselves have no hover wash.
    ("menu_toolbar", "tool_button", 100, 36),
    // A chart marks the hovered point; sparkline has the smallest deterministic fixture.
    ("chart_widgets", "sparkline", 240, 60),
    // Overlay-like controls answer through the shared hover wash.
    ("special_widgets", "command_palette", 320, 200),
    // The chord recorder paints no state of its own, so the shared layers carry hover.
    ("advanced_widgets", "key_sequence_edit", 200, 30),
];

/// Render one control, optionally hovered at the centre of its rectangle.
fn render(name: &str, geometry: Rect, hovered: bool) -> Option<String> {
    let factory = WidgetFactory::new_with_defaults();
    let mut widget = factory.create(name, geometry, "x")?;
    rust_widgets::widget::sample_fill::apply(name, widget.as_mut());
    if hovered {
        let pos = Point::new(
            geometry.x + geometry.width as i32 / 2,
            geometry.y + geometry.height as i32 / 2,
        );
        widget.handle_event(&Event::MouseEnter { pos });
        widget.handle_event(&Event::MouseMove { pos });
    }
    let drawable = draw_of(widget.as_mut()).expect("draw bridge");
    Some(render_widget_to_svg_on(drawable, geometry, Color::BLACK))
}

#[test]
fn every_family_answers_the_pointer() {
    let mut failures: Vec<String> = Vec::new();
    let mut checked = 0usize;

    for (family, name, w, h) in MATRIX {
        let geometry = Rect::new(0, 0, *w, *h);
        let Some(rest) = render(name, geometry, false) else {
            failures.push(format!("{family}/{name}: the factory has no constructor"));
            continue;
        };
        let Some(hovered) = render(name, geometry, true) else {
            failures.push(format!("{family}/{name}: the factory has no constructor"));
            continue;
        };
        if !rest.contains("fill=") {
            failures.push(format!("{family}/{name}: painted nothing at all"));
        } else if rest == hovered {
            failures.push(format!(
                "{family}/{name}: paints an identical picture when hovered: the state is tracked \
                 but invisible on screen. Its draw must call `paint_hover_wash` or blend its own \
                 fill toward the contrast colour."
            ));
        }
        checked += 1;
    }

    for family in FAMILIES {
        if !MATRIX.iter().any(|row| row.0 == *family) {
            failures.push(format!("{family}: no control in the matrix"));
        }
    }

    assert!(
        checked >= FAMILIES.len(),
        "only {checked} controls were exercised, so the matrix does not span the ten families"
    );
    assert!(failures.is_empty(), "{} check(s) failed:\n{}", failures.len(), failures.join("\n"));
}
