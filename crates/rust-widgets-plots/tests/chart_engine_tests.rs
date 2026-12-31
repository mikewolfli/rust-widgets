// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Chart engine tests.
//!
//! These exercise the **engine layer** in [`super`] (and its SVG snapshots).
//! The control-layer widgets [`super::bar_chart`] etc. share the bare name in
//! [`super`], so the engine's concrete renderers are qualified through
//! [`super::charts`] here.

// The module-level gate, so tooling that scans file text recognises this as a test module.
// The parent declares `mod tests;` under `#[cfg(test)]`, which the compiler sees but a text scan
// of this file does not — and a scan that cannot tell a test module from production code reports
// its `Mutex` as widget state (`tools/check_locking.sh`). Same line as
// `special_widgets/toast/tests.rs`, which records the reasoning in full.

#![cfg(all(device_profile, feature = "charts"))]

use rust_widgets::core::{Color, Rect};
use rust_widgets_plots::engine::charts::{BarChart, LineChart};
use rust_widgets_plots::engine::svg::{MemoryChartContext, SvgChartContext};
use rust_widgets_plots::engine::types::{Axis, AxisEdge, ChartSeries, DataPoint};
use rust_widgets_plots::engine::Chart;
fn stable_hash64(input: &str) -> u64 {
    // FNV-1a 64-bit stable hash for deterministic snapshot checks.
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in input.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}
fn count_numeric_text_labels(commands: &[String]) -> usize {
    commands
        .iter()
        .filter_map(|cmd| cmd.strip_prefix("text:"))
        .filter_map(|payload| payload.split_once('@').map(|(text, _)| text))
        .filter(|text| text.parse::<f64>().is_ok())
        .count()
}
fn sample_series(name: &str, color: Color, points: &[(f64, f64)]) -> ChartSeries {
    ChartSeries {
        name: name.to_string(),
        data: points.iter().map(|(x, y)| DataPoint { x: *x, y: *y, label: None }).collect(),
        color,
        visible: true,
    }
}
#[test]
fn line_chart_draws_axis_labels_and_legend() {
    let mut chart = LineChart::new();
    chart.set_title("Latency".to_string());
    chart.set_x_axis_label("Time".to_string());
    chart.set_y_axis_label("ms".to_string());
    chart.add_series(sample_series(
        "p50",
        Color { r: 0, g: 120, b: 255, a: 255 },
        &[(0.0, 10.0), (1.0, 20.0), (2.0, 16.0)],
    ));
    chart.add_series(sample_series(
        "p95",
        Color { r: 255, g: 128, b: 0, a: 255 },
        &[(0.0, 15.0), (1.0, 30.0), (2.0, 24.0)],
    ));
    let mut context = MemoryChartContext::default();
    chart.draw(Rect { x: 0, y: 0, width: 640, height: 360 }, &mut context);
    assert!(context.commands.iter().any(|cmd| cmd.contains("text:Time@")));
    assert!(context.commands.iter().any(|cmd| cmd.contains("text:ms@")));
    assert!(context.commands.iter().any(|cmd| cmd.contains("text:p50@")));
    assert!(context.commands.iter().any(|cmd| cmd.contains("text:p95@")));
}
#[test]
fn bar_chart_draws_legend_and_axis_ticks() {
    let mut chart = BarChart::new();
    chart.set_title("Throughput".to_string());
    chart.set_x_axis_label("Bucket".to_string());
    chart.set_y_axis_label("req/s".to_string());
    chart.add_series(sample_series(
        "region-a",
        Color { r: 40, g: 180, b: 99, a: 255 },
        &[(0.0, 20.0), (1.0, 40.0), (2.0, 30.0)],
    ));
    let mut context = MemoryChartContext::default();
    chart.draw(Rect { x: 0, y: 0, width: 500, height: 280 }, &mut context);
    assert!(context.commands.iter().any(|cmd| cmd.contains("text:Bucket@")));
    assert!(context.commands.iter().any(|cmd| cmd.contains("text:req/s@")));
    assert!(context.commands.iter().any(|cmd| cmd.contains("text:region-a@")));
    assert!(context.commands.iter().any(|cmd| cmd.starts_with("line:")));
}
#[test]
fn legend_truncates_long_labels() {
    let mut chart = LineChart::new();
    chart.set_title("Legend".to_string());
    chart.add_series(sample_series(
        "this-is-a-very-long-legend-label-that-should-truncate",
        Color { r: 0, g: 100, b: 220, a: 255 },
        &[(0.0, 1.0), (1.0, 2.0)],
    ));
    let mut context = MemoryChartContext::default();
    chart.draw(Rect { x: 0, y: 0, width: 640, height: 220 }, &mut context);
    let truncated_entry = context
        .commands
        .iter()
        .find(|cmd| cmd.starts_with("text:this-is-a-very-") && cmd.contains('\u{2026}'));
    assert!(
        truncated_entry.is_some(),
        "the long legend label must be elided: {:?}",
        context.commands
    );
    assert!(!context
        .commands
        .iter()
        .any(|cmd| cmd.contains("text:this-is-a-very-long-legend-label-that-should-truncate@")));
}
#[test]
fn legend_shows_overflow_summary() {
    let mut chart = LineChart::new();
    chart.set_title("Overflow".to_string());
    for index in 0..10 {
        chart.add_series(sample_series(
            &format!("s{index}"),
            Color { r: 20, g: 120, b: 200, a: 255 },
            &[(0.0, index as f64 + 1.0), (1.0, index as f64 + 2.0)],
        ));
    }
    let mut context = MemoryChartContext::default();
    chart.draw(Rect { x: 0, y: 0, width: 640, height: 110 }, &mut context);
    assert!(context.commands.iter().any(|cmd| cmd.contains("text:+")));
    assert!(context.commands.iter().any(|cmd| cmd.contains("more@")));
}
#[test]
fn line_chart_respects_tick_density_configuration() {
    let mut chart = LineChart::new();
    chart.set_title("Ticks".to_string());
    chart.set_x_tick_count(3);
    chart.set_y_tick_count(4);
    chart.add_series(sample_series(
        "s1",
        Color { r: 0, g: 120, b: 255, a: 255 },
        &[(0.0, 0.0), (1.0, 10.0), (2.0, 20.0)],
    ));
    let mut context = MemoryChartContext::default();
    chart.draw(Rect { x: 0, y: 0, width: 640, height: 320 }, &mut context);
    // x ticks: 4 labels (0..=3), y ticks: 5 labels (0..=4)
    assert_eq!(count_numeric_text_labels(&context.commands), 9);
}
#[test]
fn bar_chart_respects_tick_density_configuration() {
    let mut chart = BarChart::new();
    chart.set_title("Bars".to_string());
    chart.set_x_tick_count(6);
    chart.set_y_tick_count(2);
    chart.add_series(sample_series(
        "s1",
        Color { r: 20, g: 160, b: 100, a: 255 },
        &[(0.0, 5.0), (1.0, 10.0), (2.0, 8.0)],
    ));
    let mut context = MemoryChartContext::default();
    chart.draw(Rect { x: 0, y: 0, width: 520, height: 280 }, &mut context);
    // x ticks: 7 labels (0..=6), y ticks: 3 labels (0..=2)
    assert_eq!(count_numeric_text_labels(&context.commands), 10);
}
#[test]
fn line_chart_gridline_toggle_changes_line_count() {
    let mut chart = LineChart::new();
    chart.set_title("Grid".to_string());
    chart.set_x_tick_count(3);
    chart.set_y_tick_count(3);
    chart.add_series(sample_series(
        "s1",
        Color { r: 0, g: 120, b: 255, a: 255 },
        &[(0.0, 1.0), (1.0, 2.0), (2.0, 3.0)],
    ));
    let mut without_grid = MemoryChartContext::default();
    chart.draw(Rect { x: 0, y: 0, width: 640, height: 320 }, &mut without_grid);
    let without_count = without_grid.commands.iter().filter(|cmd| cmd.starts_with("line:")).count();
    chart.set_grid_enabled(true);
    let mut with_grid = MemoryChartContext::default();
    chart.draw(Rect { x: 0, y: 0, width: 640, height: 320 }, &mut with_grid);
    let with_count = with_grid.commands.iter().filter(|cmd| cmd.starts_with("line:")).count();
    assert!(with_count > without_count);
}
#[test]
fn bar_chart_gridline_toggle_changes_line_count() {
    let mut chart = BarChart::new();
    chart.set_title("GridBar".to_string());
    chart.set_x_tick_count(4);
    chart.set_y_tick_count(2);
    chart.add_series(sample_series(
        "s1",
        Color { r: 20, g: 160, b: 100, a: 255 },
        &[(0.0, 5.0), (1.0, 10.0), (2.0, 8.0)],
    ));
    let mut without_grid = MemoryChartContext::default();
    chart.draw(Rect { x: 0, y: 0, width: 520, height: 280 }, &mut without_grid);
    let without_count = without_grid.commands.iter().filter(|cmd| cmd.starts_with("line:")).count();
    chart.set_grid_enabled(true);
    let mut with_grid = MemoryChartContext::default();
    chart.draw(Rect { x: 0, y: 0, width: 520, height: 280 }, &mut with_grid);
    let with_count = with_grid.commands.iter().filter(|cmd| cmd.starts_with("line:")).count();
    assert!(with_count > without_count);
}
#[test]
fn svg_snapshot_line_chart_stable() {
    // A chart's axis chrome reads the active theme, and the theme registry is process-wide, so a
    // hash-pinned snapshot has to pin the appearance it hashes. Without this the test compared its
    // hash against whichever theme happened to be active while it ran, and it failed
    // intermittently whenever a concurrently-running test had switched to dark — a real
    // "observe another test's state" failure, not a defect in the chart.
    let _guard = rust_widgets::style::theme_test_guard();
    rust_widgets::widget::census::install_preset_appearances();
    rust_widgets::theme::global_theme_manager()
        .set_appearance(rust_widgets::theme::AppearanceMode::Light);
    let mut chart = LineChart::new();
    chart.set_title("SnapshotLine".to_string());
    chart.set_x_axis_label("X".to_string());
    chart.set_y_axis_label("Y".to_string());
    chart.set_grid_enabled(true);
    chart.set_x_tick_count(4);
    chart.set_y_tick_count(3);
    chart.add_series(sample_series(
        "line-a",
        Color { r: 15, g: 120, b: 240, a: 255 },
        &[(0.0, 1.0), (1.0, 4.0), (2.0, 2.0), (3.0, 5.0)],
    ));
    let mut context = SvgChartContext::new(640, 360);
    chart.draw(Rect { x: 0, y: 0, width: 640, height: 360 }, &mut context);
    let svg = context.to_svg_string();
    let got = stable_hash64(&svg);
    // Re-pinned by BLUE23 §93: the engine's cartesian axes, titles and labels used to be struct
    // literals written for a "light" chart (`Color { r: 90, g: 90, b: 90 }` and friends), so this
    // hash was pinned against a picture that ignored the appearance. They now come from
    // `axis_chrome`/`axis_chrome_color`, so the same chart renders differently under light and
    // dark — which is the fix, not a regression. The pin is kept, and re-pinned deliberately:
    // dropping it would remove the only tripwire that notices an unintended chart change.
    // Re-pinned by the 2026-10-23 scan: the rightmost x-axis label is now clamped by its own
    // measured width (`plot_x + plot_w - label_width`), where clamping the *origin* to the plot's
    // right edge let a `1000.0` label paint past the margin and over the legend column. Only that
    // label moved; the rest of the picture is byte-identical.
    // Re-pinned again for the y-label fix: `draw_y_ticks` now right-anchors each value at
    // `plot_x - 4` (using its measured width) instead of starting every label at `plot_x - 44`,
    // so a wide value no longer paints over the plot. Only the y-tick labels moved.
    // Re-pinned by B33-M17-01: `SvgChartContext::draw_text` now converts the glyph-box
    // top-left passed by `ChartContext::draw_text` into the SVG text baseline
    // (`y + 0.8 * font_size`), so every text element moved down by its ascent. The
    // geometry is unchanged; the generated snapshot is the corrected rendering.
    // Re-pinned for the gallery visual alignment: the SVG text face is now `serif` and the axis
    // scale draw paints minor ticks / nice tick values, so the emitted text and tick commands
    // changed while the chart geometry stayed the same.
    let expected = 9755844823855905525u64;
    assert_eq!(got, expected, "line snapshot hash changed: {got}");
}
#[test]
fn svg_snapshot_bar_chart_stable() {
    // Same guard and pin as the line chart's snapshot, for the same reason.
    let _guard = rust_widgets::style::theme_test_guard();
    rust_widgets::widget::census::install_preset_appearances();
    rust_widgets::theme::global_theme_manager()
        .set_appearance(rust_widgets::theme::AppearanceMode::Light);
    let mut chart = BarChart::new();
    chart.set_title("SnapshotBar".to_string());
    chart.set_x_axis_label("Bucket".to_string());
    chart.set_y_axis_label("Value".to_string());
    chart.set_grid_enabled(true);
    chart.set_x_tick_count(5);
    chart.set_y_tick_count(4);
    chart.add_series(sample_series(
        "bar-a",
        Color { r: 20, g: 170, b: 100, a: 255 },
        &[(0.0, 2.0), (1.0, 5.0), (2.0, 3.0)],
    ));
    let mut context = SvgChartContext::new(640, 360);
    chart.draw(Rect { x: 0, y: 0, width: 640, height: 360 }, &mut context);
    let svg = context.to_svg_string();
    let got = stable_hash64(&svg);
    // Re-pinned by BLUE23 §93, for the same reason as the line chart's: the engine's chrome is now
    // theme-derived rather than a light-mode literal. See that pin for the full note.
    // Same re-pin as the line chart's snapshot, for the same clamped rightmost axis label.
    // And the same y-label right-anchor re-pin: only the y-tick labels moved.
    // Re-pinned by B33-M17-01 for the same SVG text baseline conversion as the line chart.
    // Re-pinned for the same gallery visual alignment as the line chart: serif text face plus
    // minor ticks / nice tick values on the scale draw.
    let expected = 8939361875673982396u64;
    assert_eq!(got, expected, "bar snapshot hash changed: {got}");
}

/// A cartesian engine chart accepts a zoom window and an attached secondary axis, and the
/// difference is visible in the emitted commands rather than merely stored.
#[test]
fn a_cartesian_chart_accepts_zoom_scroll_and_an_attached_axis() {
    let mut chart = LineChart::new();
    chart.add_series(sample_series(
        "series",
        Color::PRIMARY,
        &[(0.0, 1.0), (1.0, 3.0), (2.0, 2.0)],
    ));
    let mut plain = MemoryChartContext::default();
    chart.draw(Rect::new(0, 0, 240, 160), &mut plain);

    assert!(chart.zoom_in(Rect::new(0, 0, 1, 2)));
    assert!(!chart.zoom_in(Rect::new(0, 0, 0, 2)), "a zero-width window is refused");
    let mut zoomed = MemoryChartContext::default();
    chart.draw(Rect::new(0, 0, 240, 160), &mut zoomed);
    assert_ne!(plain.commands, zoomed.commands, "the zoom window must reach the plot");

    chart.scroll(0.5, 0.0);
    let mut scrolled = MemoryChartContext::default();
    chart.draw(Rect::new(0, 0, 240, 160), &mut scrolled);
    assert_ne!(zoomed.commands, scrolled.commands, "a pan moves the window");

    chart.zoom_reset();
    chart.attach_axis(Axis::new("secondary").with_range(0.0, 10.0), AxisEdge::Right);
    let mut with_axis = MemoryChartContext::default();
    chart.draw(Rect::new(0, 0, 240, 160), &mut with_axis);
    assert!(
        with_axis.commands.iter().any(|command| command.contains("secondary")),
        "the attached axis caption is drawn: {:?}",
        with_axis.commands
    );
}
