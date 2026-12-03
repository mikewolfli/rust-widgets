// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Offscreen RGBA snapshots at an arbitrary density (`widget::snapshot`, EX4-05).
//!
//! Before this file the primitive existed and had no caller outside its own module: the only
//! pixel evidence in the tree came from the rendering census. These tests are the first
//! production-shaped use, and they pin the three facts a gold-image layer relies on:
//!
//! 1. the buffer is the logical size times the requested scale;
//! 2. the control's ink really grows with the scale (it is not a small picture on a big canvas);
//! 3. an invalid scale falls back to 1x, and the control's geometry is restored afterwards.
//!
//! # The font precondition (B32-F-22), and why this layer commits no images
//!
//! A build with a vector face shapes text with rustybuzz; a build without one draws the 8×8
//! 1-bit fallback. Those are two renderers, so a raster committed from one is wrong for the
//! other — the same reason `tests/snapshot_tests.rs` gates its byte baselines on
//! `feature = "fonts-vector-latin"`. S4-05's adjudication is therefore: **this file asserts
//! invariants, not bytes**. Dimensions, ink presence and the ink/scales relationship hold under
//! either measurement path; a committed golden would not, and pinning one here would put a
//! profile- and face-dependent file in the tree for no information the SVG baseline does not
//! already carry. A golden that is ever required must be generated under the pinned face and
//! gated on that same feature, exactly as the SVG baselines are.

// The control types and the paint bridge exist only once the full widget layer is built.
#![cfg(full_widgets)]

use rust_widgets::core::{Color, Rect};
use rust_widgets::widget::base_widgets::Button;
use rust_widgets::widget::display_widgets::divider::Divider;
use rust_widgets::widget::snapshot::render_snapshot_at_scale;
use rust_widgets::widget::Widget;

fn opaque_pixels(buffer: &[u8]) -> usize {
    buffer.as_chunks::<4>().0.iter().filter(|pixel| pixel[3] == 255).count()
}

fn transparent_pixels(buffer: &[u8]) -> usize {
    buffer.as_chunks::<4>().0.iter().filter(|pixel| pixel[3] == 0).count()
}

/// Pixels the control painted at all, whatever their opacity.
///
/// The opaque count is the strict form used where a control paints a solid surface. A chart paints
/// semi-transparent fills by design, so "did it paint" for the ring sweep is alpha > 0.
fn painted_pixels(buffer: &[u8]) -> usize {
    buffer.as_chunks::<4>().0.iter().filter(|pixel| pixel[3] > 0).count()
}

#[test]
fn the_buffer_dimensions_follow_the_requested_scale() {
    let geometry = Rect::new(0, 0, 120, 32);
    let mut button = Button::new("OK".to_string(), geometry);

    let one = render_snapshot_at_scale(&mut button, geometry, 1.0);
    assert_eq!(one.len(), 120 * 32 * 4);

    let two = render_snapshot_at_scale(&mut button, geometry, 2.0);
    assert_eq!(two.len(), 240 * 64 * 4, "2x is four times the pixels, not a padded 1x picture");

    // The ink scales with the surface rather than staying one-pixel-sized.
    let one_ink = opaque_pixels(&one);
    let two_ink = opaque_pixels(&two);
    assert!(one_ink > 0, "the button paints something");
    assert!(two_ink > one_ink, "2x must paint more ink than 1x ({two_ink} vs {one_ink})");
}

#[test]
fn a_control_that_paints_no_backdrop_keeps_its_transparency() {
    let geometry = Rect::new(0, 0, 80, 8);
    let mut divider = Divider::new(geometry);

    let buffer = render_snapshot_at_scale(&mut divider, geometry, 1.0);
    assert_eq!(buffer.len(), 80 * 8 * 4);
    assert!(
        transparent_pixels(&buffer) > 0,
        "a divider leaves its non-line rows transparent instead of inventing a backdrop"
    );
    assert!(opaque_pixels(&buffer) > 0, "the divider line itself is opaque");
}

#[test]
fn an_invalid_scale_falls_back_to_one() {
    let geometry = Rect::new(0, 0, 20, 10);
    let mut button = Button::new("X".to_string(), geometry);

    for bad in [0.0, -2.0, f32::NAN, f32::INFINITY] {
        let buffer = render_snapshot_at_scale(&mut button, geometry, bad);
        assert_eq!(buffer.len(), 20 * 10 * 4, "scale {bad} must fall back to 1x");
    }
}

#[test]
fn a_snapshot_is_a_read_and_restores_the_control_geometry() {
    let geometry = Rect::new(0, 0, 40, 20);
    let probe_geometry = Rect::new(5, 5, 30, 30);
    let mut button = Button::new("X".to_string(), geometry);

    let buffer = render_snapshot_at_scale(&mut button, probe_geometry, 2.0);
    assert_eq!(buffer.len(), 60 * 60 * 4);
    assert_eq!(
        button.geometry(),
        geometry,
        "snapshotting a live control must not change what it paints next frame"
    );
    // A transparent clear colour, never a fabricated background.
    assert_eq!(Color::TRANSPARENT.a, 0);
}

/// The deep-test ring at both densities (S4-05's "first ring + core set").
///
/// Six controls that between them cover text, a toggle, an editable field, a value track, a fill
/// and a chart: one per painting shape the pixel layer exists to watch. For each, at 1x and 2x,
/// the three invariants hold — exact buffer size, some ink, and more ink at the higher density.
/// Byte comparison is deliberately absent: see the file header (F-22).
#[test]
fn the_first_ring_paints_at_one_and_two_times_density() {
    use rust_widgets::widget::base_widgets::toggle_button::ToggleButton;
    use rust_widgets::widget::chart_widgets::bar_chart::{BarChart, BarEntry};
    use rust_widgets::widget::display_widgets::progressbar::ProgressBar;
    use rust_widgets::widget::display_widgets::slider::Slider;
    use rust_widgets::widget::input_widgets::text_entry::lineedit::LineEdit;
    use rust_widgets::widget::Draw;

    /// One control's two densities. Generic rather than a `Box<dyn Widget>`, because
    /// `render_snapshot_at_scale` needs `Draw + Widget` and `dyn Widget` is not `Draw`.
    ///
    /// The geometry is per control: a chart needs room for axes before it can express data, and at
    /// 96x32 it legitimately paints nothing because every bar's plot area collapses. The ring's
    /// other controls are single-row shapes and are checked at the small size.
    fn sweep<W: Draw + Widget>(name: &str, control: &mut W, geometry: Rect) {
        let one = render_snapshot_at_scale(control, geometry, 1.0);
        let two = render_snapshot_at_scale(control, geometry, 2.0);
        assert_eq!(
            one.len(),
            (geometry.width * geometry.height * 4) as usize,
            "{name}: 1x buffer"
        );
        assert_eq!(
            two.len(),
            (geometry.width * 2 * geometry.height * 2 * 4) as usize,
            "{name}: 2x buffer"
        );
        let one_ink = painted_pixels(&one);
        let two_ink = painted_pixels(&two);
        assert!(one_ink > 0, "{name}: the control must paint something at 1x");
        assert!(
            two_ink > one_ink,
            "{name}: the ink must grow with the surface (1x={one_ink}, 2x={two_ink})"
        );
    }

    let row = Rect::new(0, 0, 96, 32);
    sweep("button", &mut Button::new("OK".to_string(), row), row);
    sweep("toggle_button", &mut ToggleButton::new("On".to_string(), row), row);
    sweep("line_edit", &mut LineEdit::new(row), row);
    sweep("slider", &mut Slider::new(row), row);
    sweep("progress_bar", &mut ProgressBar::new(row), row);
    let chart_rect = Rect::new(0, 0, 240, 120);
    let mut chart = BarChart::new(chart_rect);
    chart.add_bar(BarEntry::new("A", 4.0));
    chart.add_bar(BarEntry::new("B", 9.0));
    sweep("bar_chart", &mut chart, chart_rect);
}
