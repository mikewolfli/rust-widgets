// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! B32-S7-04: a user-acceptance journey over a real chart control.
//!
//! The story is one analyst session with a category chart:
//!
//! 1. **zoom** — a wheel notch narrows the category window;
//! 2. **crosshair** — hovering a category shows the crosshair at the data point;
//! 3. **reference line** — a threshold overlay is added and paints over the plot;
//! 4. **legend toggle** — clicking a legend row hides the series it names;
//! 5. **animation progress 0 / 1** — the bar-growth reveal can be scrubbed to either end of
//!    its range and both frames are reproducible.
//!
//! # Which control, and why `BarChart`
//!
//! `BarChart` is the one chart control that publishes *all* of the journey's state through
//! public setters: `set_zoom_enabled` / `view_window`, `set_crosshair`, `attach_bar_chart` on
//! the `ChartReferenceLine` companion, an attached checkable `Legend`, and
//! `set_bar_growth_progress`. `LineChart` has the first two and the reference-line attach, but
//! no public growth-progress setter; `PieChart` has the growth setter but no cartesian zoom,
//! crosshair or reference line. The control is given 360×240 because a tiny `BarChart`
//! (the 96×32 probes used elsewhere) has no plot area to paint into.
//!
//! # Honest boundary recorded by this journey
//!
//! `ChartReferenceLine` is a *sibling overlay*, not a child of the chart, and it paints using
//! the plot rectangle [`ChartReferenceLine::attach_bar_chart`] copies — not its own geometry.
//! The harness can lend the mounted `&BarChart` to that attach call, but a full-plot sibling
//! would then win the hit test for the later legend click. The overlay is therefore mounted
//! with a 1×1 hit rectangle at the window origin; `draw` still uses the attached plot area, so
//! the threshold line covers the plot, while pointer routing stays on the chart. This is the
//! companion's documented `plot_area`-first paint rule, not a fabricated behaviour.

#![cfg(all(device_profile, feature = "charts"))]

mod uat_headless;

use std::sync::atomic::Ordering;

use rust_widgets::core::{ObjectId, Point, Rect};
use rust_widgets::event::Event;
use rust_widgets::platform::with_platform;
use rust_widgets::test::SnapshotComparison;
use rust_widgets::widget::capability::coercion::{widget_as, widget_as_mut};
use rust_widgets::widget::capability::{read_widget_property_by_id, CapabilityValue};
use rust_widgets::widget::runtime::{
    dispatch_event, dispatch_wheel_event, with_widget, with_widget_mut,
};
use rust_widgets::widget::Legend;
use rust_widgets_plots::engine::chart_surface::{
    ChartCrosshair, ChartReferenceLine, ReferenceLineSpec,
};
use rust_widgets_plots::items::bar_chart::BarSeries;
use rust_widgets_plots::items::BarChart;

use uat_headless::HeadlessScene;

/// Index of the series the legend click hides (the second one).
const TOGGLED_SERIES: usize = 1;

fn view_window(chart: ObjectId) -> Option<(f64, f64)> {
    with_widget(chart, |widget| {
        widget_as::<BarChart>(widget).expect("the mounted id is a BarChart").view_window()
    })
    .flatten()
}

fn is_series_visible(chart: ObjectId, index: usize) -> bool {
    with_widget(chart, |widget| {
        widget_as::<BarChart>(widget)
            .expect("the mounted id is a BarChart")
            .is_series_visible(index)
    })
    .expect("the chart stays mounted")
}

fn growth_progress(chart: ObjectId) -> f32 {
    with_widget(chart, |widget| {
        widget_as::<BarChart>(widget).expect("the mounted id is a BarChart").growth_progress()
    })
    .expect("the chart stays mounted")
}

fn crosshair_position(chart: ObjectId) -> Option<Point> {
    with_widget(chart, |widget| {
        widget_as::<BarChart>(widget)
            .expect("the mounted id is a BarChart")
            .crosshair()
            .expect("the journey attached a crosshair")
            .position()
    })
    .flatten()
}

fn set_growth_progress(chart: ObjectId, progress: f32) {
    let applied = with_widget_mut(chart, |widget| {
        widget_as_mut::<BarChart>(widget)
            .expect("the mounted id is a BarChart")
            .set_bar_growth_progress(progress);
    });
    assert!(applied.is_some(), "the chart must be mounted");
}

#[test]
fn a_chart_journey_zooms_crosshairs_marks_a_line_toggles_the_legend_and_scrubs_the_reveal() {
    let mut scene = HeadlessScene::open("UAT chart journey", 420, 300);
    let chart_rect = Rect::new(0, 0, 360, 240);

    // Two series over four categories. Multi-series is what gives the legend rows to click.
    let series = vec![
        BarSeries::new("Revenue", vec![20.0, 60.0, 35.0, 80.0]),
        BarSeries::new("Cost", vec![10.0, 25.0, 30.0, 40.0]),
    ];
    let categories: Vec<String> =
        ["Q1", "Q2", "Q3", "Q4"].iter().map(|name| name.to_string()).collect();

    let mut chart = BarChart::new(chart_rect);
    chart.set_series(series, categories);
    chart.set_zoom_enabled(true);
    // The legend is an attached companion: the chart syncs its rows from the series and
    // forwards presses inside this rectangle to it.
    chart.set_legend(Some(Legend::new(Rect::new(260, 10, 90, 90))));

    let chart_id = scene.mount(chart);
    let toggles = scene.count_signal(chart_id, "series_toggled");

    // ── Baseline ────────────────────────────────────────────────────────────────────────────
    let start = scene.snapshot("chart-journey-start");
    scene.assert_repaint_is_stable("chart-journey-start-stable");

    let plot = with_widget(chart_id, |widget| {
        widget_as::<BarChart>(widget).expect("the mounted id is a BarChart").last_plot_area()
    })
    .flatten()
    .expect("the first paint records the plot rectangle");
    assert!(
        plot.width >= 200 && plot.height >= 100,
        "the chart must have a real plot area: {plot:?}"
    );

    // The pointer anchor is inside the plot and clear of the legend column.
    let anchor = Point::new(plot.x + plot.width as i32 / 3, plot.y + plot.height as i32 / 2);

    // ── Step 1: wheel zoom narrows the category window ──────────────────────────────────────
    //
    // The chart anchors a wheel turn on its last pointer position, so a hover move is the
    // documented precondition rather than a scene click (which would also press a bar).
    with_platform(scene.backend, || {
        assert!(
            dispatch_event(chart_id, &Event::MouseMove { pos: anchor }),
            "the hover move must reach the chart"
        );
    });
    let before_zoom = scene.snapshot("chart-journey-before-zoom");
    // Three notches, because the chart paints whole category slots: one 0.8 notch leaves the
    // 0..4 window rounding to the same four slots and would change no pixels.
    with_platform(scene.backend, || {
        for _ in 0..3 {
            let _ = dispatch_wheel_event(chart_id, &Event::wheel(0, -1, 0));
        }
    });
    let zoomed = view_window(chart_id).expect("wheel notches must set a category window");
    assert!(
        zoomed.1 - zoomed.0 < 3.0,
        "zooming in must show fewer than all four categories, got {zoomed:?}"
    );
    scene.assert_changed_since(&before_zoom, "chart-journey-zoomed");

    // ── Step 2: the crosshair follows the hovered category ──────────────────────────────────
    let attached = with_widget_mut(chart_id, |widget| {
        widget_as_mut::<BarChart>(widget)
            .expect("the mounted id is a BarChart")
            .set_crosshair(Some(ChartCrosshair::new(chart_rect)));
    });
    assert!(attached.is_some(), "the chart must be mounted");
    let before_crosshair = scene.snapshot("chart-journey-before-crosshair");
    with_platform(scene.backend, || {
        assert!(
            dispatch_event(chart_id, &Event::MouseMove { pos: anchor }),
            "the hover move must reach the chart"
        );
    });
    let crosshair_at =
        crosshair_position(chart_id).expect("hovering a data point shows the crosshair");
    assert!(
        plot.contains_point(crosshair_at),
        "the crosshair anchor must sit inside the plot, got {crosshair_at:?} in {plot:?}"
    );
    scene.assert_changed_since(&before_crosshair, "chart-journey-crosshair");

    // ── Step 3: a reference line over the real plot ─────────────────────────────────────────
    //
    // Attach to the *mounted* chart (inside `with_widget`) before mounting the overlay, so the
    // copied plot rectangle and ranges are the ones the user is looking at, after the zoom.
    let mut reference_line = ChartReferenceLine::new(Rect::new(0, 0, 1, 1));
    reference_line
        .set_lines(vec![ReferenceLineSpec::new(50.0).with_label("Budget").with_dashed(true)]);
    let before_reference = scene.snapshot("chart-journey-before-reference-line");
    let copied = with_widget(chart_id, |widget| {
        let chart = widget_as::<BarChart>(widget).expect("the mounted id is a BarChart");
        reference_line.attach_bar_chart(chart);
        chart.last_plot_area()
    })
    .flatten();
    assert_eq!(copied, Some(plot), "the overlay must copy the chart's painted plot rectangle");
    let overlay_id = scene.mount(reference_line);
    let line_count = match read_widget_property_by_id(overlay_id, "line_count") {
        Ok(CapabilityValue::UInt(count)) => count,
        other => panic!("the reference overlay must publish `line_count`, got {other:?}"),
    };
    assert_eq!(line_count, 1, "the threshold line is part of the overlay's published state");
    scene.assert_changed_since(&before_reference, "chart-journey-reference-line");

    // ── Step 4: a legend click hides the series it names ────────────────────────────────────
    //
    // The legend is 90x90 with two rows: (90 - 2*4) / 2 = 41 px each, starting 4 px in.
    let legend_row = Point::new(260 + 45, 10 + 4 + 41 + 20);
    assert!(is_series_visible(chart_id, TOGGLED_SERIES), "the series starts visible");
    let before_legend = scene.snapshot("chart-journey-before-legend");
    scene.click(legend_row);
    assert!(!is_series_visible(chart_id, TOGGLED_SERIES), "the legend click must hide the series");
    assert_eq!(
        toggles.load(Ordering::SeqCst),
        1,
        "one legend click must publish exactly one `series_toggled`"
    );
    scene.assert_changed_since(&before_legend, "chart-journey-legend-toggle");

    // ── Step 5: animation progress 0 and 1 are exact, different, and reproducible ───────────
    set_growth_progress(chart_id, 0.0);
    assert_eq!(growth_progress(chart_id), 0.0, "progress 0 is settable through the public API");
    let at_zero = scene.snapshot("chart-journey-progress-0");

    set_growth_progress(chart_id, 1.0);
    assert_eq!(growth_progress(chart_id), 1.0, "progress 1 is settable through the public API");
    let at_one = scene.snapshot("chart-journey-progress-1");
    assert!(
        !at_one.compare(&at_zero, 0.0).is_match(),
        "growth 0 (no bars) and growth 1 (full bars) must paint different frames"
    );

    // Returning to the same progress must reproduce the same frame exactly; that is the
    // reproducibility half of the 0/1 contract.
    set_growth_progress(chart_id, 0.0);
    let at_zero_again = scene.snapshot("chart-journey-progress-0-again");
    assert!(
        matches!(at_zero.compare(&at_zero_again, 0.0), SnapshotComparison::Identical),
        "progress 0 must be reproducible after visiting progress 1"
    );
    scene.assert_repaint_is_stable("chart-journey-progress-0-stable");

    // The non-chart steps are still applied: zoom, crosshair, overlay and legend state are
    // part of the final frame rather than reset by the scrubbing.
    assert!(view_window(chart_id).is_some(), "scrubbing must not reset the zoom");
    assert!(crosshair_position(chart_id).is_some(), "scrubbing must not hide the crosshair");
    assert!(!is_series_visible(chart_id, TOGGLED_SERIES), "scrubbing must not re-show the series");
    assert!(
        !at_zero_again.compare(&start, 0.0).is_match(),
        "the journey as a whole must have changed the picture"
    );

    scene.close();
}
