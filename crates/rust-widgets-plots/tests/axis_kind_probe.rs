// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Probe for `AxisKind::Log` and `AxisKind::Date` on the public scale-draw contract (W9-11).
//!
//! `engine/scale_draw.rs` is owned by the engine surface; this integration test exercises the
//! public `AxisScaleDraw` / `AxisKind` / `Interval` / `DateAxis` exports so the log and date
//! behaviours are locked without touching that file.

#![cfg(feature = "charts")]

use rust_widgets_plots::base::{format_date_tick, DateAxis, Interval};
use rust_widgets_plots::engine::{AxisKind, AxisScaleDraw};

#[test]
fn linear_is_the_default_even_spacing_and_decimal_labels() {
    let draw = AxisScaleDraw::new();
    assert_eq!(draw.axis_kind(), AxisKind::Linear);
    assert_eq!(draw.tick_count(), 5);
    let ticks = draw.tick_values(Interval::new(0.0, 10.0));
    assert_eq!(ticks, vec![0.0, 2.0, 4.0, 6.0, 8.0, 10.0]);
    assert_eq!(draw.format_label(2.5), "2.5");
    let evenly = AxisScaleDraw::new().with_tick_count(4);
    let ticks = evenly.tick_values(Interval::new(0.0, 1.0));
    assert_eq!(ticks, vec![0.0, 0.25, 0.5, 0.75, 1.0]);
    for pair in ticks.windows(2) {
        assert!((pair[1] - pair[0] - 0.25).abs() < 1e-12);
    }
}

#[test]
fn log_spacing_is_geometric_and_stays_strictly_positive() {
    let draw = AxisScaleDraw::new().with_axis_kind(AxisKind::Log).with_tick_count(3);
    assert_eq!(draw.axis_kind(), AxisKind::Log);
    let ticks = draw.tick_values(Interval::new(1.0, 1000.0));
    assert_eq!(ticks.len(), 4);
    assert!((ticks[0] - 1.0).abs() < 1e-9);
    assert!((ticks[1] - 10.0).abs() < 1e-9);
    assert!((ticks[2] - 100.0).abs() < 1e-9);
    assert!((ticks[3] - 1000.0).abs() < 1e-9);
    assert!(ticks.iter().all(|tick| *tick > 0.0));
    for pair in ticks.windows(2) {
        let ratio = pair[1] / pair[0];
        assert!((ratio - 10.0).abs() < 1e-9, "log ticks have a constant ratio");
    }

    // A log axis has no honest value at or below zero, so it declines rather than fabricating one.
    assert!(draw.tick_values(Interval::new(0.0, 10.0)).is_empty());
    assert!(draw.tick_values(Interval::new(-5.0, 10.0)).is_empty());
    // A degenerate interval is the one-point case, independent of the axis kind.
    assert_eq!(draw.tick_values(Interval::new(5.0, 5.0)), vec![5.0]);
    assert!(draw.tick_values(Interval::new(f64::NAN, 10.0)).is_empty());
}

#[test]
fn date_ticks_are_calendar_aligned_and_labels_differ_from_linear() {
    let draw = AxisScaleDraw::new().with_axis_kind(AxisKind::Date).with_tick_count(4);
    assert_eq!(draw.axis_kind(), AxisKind::Date);
    let interval = Interval::new(0.0, 4.0 * 86_400.0);
    let ticks = draw.tick_values(interval);
    assert_eq!(ticks, DateAxis::new().divide(&interval, 4));
    assert!(ticks.windows(2).all(|pair| pair[1] > pair[0]));
    assert!(ticks.iter().all(|tick| tick.is_finite()));
    assert_eq!(draw.format_label(0.0), format_date_tick(0.0));
    let labels = draw.tick_labels(interval);
    assert_eq!(labels.len(), ticks.len());
    let linear = AxisScaleDraw::new().with_tick_count(4);
    assert_ne!(linear.format_label(86_400.0), draw.format_label(86_400.0));
    assert_eq!(draw.format_label(86_400.0), "1970-01-02");
    assert_eq!(draw.format_label(0.0), "1970");
    // A year-long interval produces year-boundary labels.
    let year = AxisScaleDraw::new().with_axis_kind(AxisKind::Date).with_tick_count(3);
    let ticks = year.tick_values(Interval::new(0.0, 3.0 * 365.25 * 86_400.0));
    assert!(ticks.windows(2).all(|pair| pair[1] > pair[0]));
    assert!(year
        .tick_labels(Interval::new(0.0, 3.0 * 365.25 * 86_400.0))
        .iter()
        .all(|(_, label)| label.starts_with("197")));
}
