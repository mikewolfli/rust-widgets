// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Chart-series data binding (RW-68).
//!
//! # Why the chart family needed a shared snapshot
//!
//! The chart setters take owned `Vec`s (`LineChart::set_data`, `BarChart::set_series`), so a
//! host that keeps its model in a `Binding` had no way to push a change: the model and the
//! control each held a different value, and only a full re-mount re-synchronised them. This
//! module provides the smallest shared shape — a [`ChartSeries`] snapshot with a monotonic
//! [`ChartSeries::revision`] — and the `bind_chart_series` bridge that writes it into the
//! control's own setter.
//!
//! # Scope
//!
//! The bridge is model → control, one way. A chart gesture (legend toggle, zoom) mutates the
//! control but not the model; mirroring those back would require the chart to publish its
//! series on every mutation and is intentionally not claimed here.
//!
//! # Layer distinction (principle #49)
//!
//! This module's [`ChartSeries`] is the **binding-layer snapshot**: a plain point/label payload a
//! host stores in a `Binding` and pushes into a mounted control through [`write_chart_series`].
//! It is deliberately not [`crate::engine::types::ChartSeries`], the **engine-layer series
//! model** (named, coloured, visibility-flagged `DataPoint`s) consumed by the chart renderers.
//! One is the model → control transport shape; the other is renderer state. Keeping them separate
//! lets binding work without requiring a renderer's `DataPoint`/`Color` fields, and neither is a
//! second spelling of the other.

use core::sync::atomic::{AtomicU64, Ordering};

use crate::items::bar_chart::{BarChart, BarSeries};
use crate::items::heatmap::HeatmapCell;
use crate::items::line_chart::LineChart;
use crate::items::Heatmap;
use crate::polar::{PieChart, PieSlice, RadarChart};
use rust_widgets::compat::{format, lock, Arc, Mutex, String, Vec};
use rust_widgets::core::{Color, ObjectId};
use rust_widgets::data_binding::Binding;
use rust_widgets::signal::GenericSignal;

/// One chart snapshot: ordered `(x, y)` points plus optional category labels.
///
/// A line chart reads [`Self::points`] directly. A bar chart reads the `y` components as its
/// values, and uses [`Self::labels`] when the lengths agree; otherwise it derives the labels
/// from the `x` components, which is the same rule the chart's own property carrier uses. A pie
/// chart turns each point into a slice with its resolved label; a radar chart uses the resolved
/// labels as axes and the `y` values as one series; a heatmap renders one row over the resolved
/// labels. Every mapping follows the same label rule, so a snapshot means the same categories in
/// every chart family.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChartSeries {
    /// The ordered samples.
    pub points: Vec<(f64, f64)>,
    /// Category labels, parallel to `points` for a bar chart. Empty means "derive from x".
    pub labels: Vec<String>,
    /// Monotonic revision, bumped by [`Self::set_points`] and [`Self::set`].
    revision: u64,
}

impl ChartSeries {
    /// Creates an empty snapshot.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a snapshot from points, with labels derived from the `x` components.
    pub fn from_points(points: Vec<(f64, f64)>) -> Self {
        Self { points, labels: Vec::new(), revision: 0 }
    }

    /// Creates a snapshot from per-category values (`x` is the index).
    pub fn from_values(values: &[f64]) -> Self {
        Self {
            points: values
                .iter()
                .enumerate()
                .map(|(index, value)| (index as f64, *value))
                .collect(),
            labels: Vec::new(),
            revision: 0,
        }
    }

    /// Creates a bar-chart snapshot from values and their category labels.
    pub fn from_labeled_values(values: &[f64], labels: Vec<String>) -> Self {
        let mut snapshot = Self::from_values(values);
        snapshot.labels = labels;
        snapshot
    }

    /// The samples.
    pub fn points(&self) -> &[(f64, f64)] {
        &self.points
    }

    /// The `y` components, in order.
    pub fn values(&self) -> Vec<f64> {
        self.points.iter().map(|(_, y)| *y).collect()
    }

    /// The revision, bumped by every write through this type.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Replaces the samples and bumps the revision.
    pub fn set_points(&mut self, points: Vec<(f64, f64)>) {
        self.points = points;
        self.revision = self.revision.wrapping_add(1);
    }

    /// Replaces the whole snapshot and bumps the revision.
    pub fn set(&mut self, points: Vec<(f64, f64)>, labels: Vec<String>) {
        self.points = points;
        self.labels = labels;
        self.revision = self.revision.wrapping_add(1);
    }

    /// The labels a bar chart should use: the explicit ones when they line up, otherwise the `x`
    /// components spelled out.
    pub fn resolved_labels(&self) -> Vec<String> {
        if self.labels.len() == self.points.len() {
            return self.labels.clone();
        }
        self.points.iter().map(|(x, _)| format!("{}", x)).collect()
    }
}

fn slice_color(index: usize) -> Color {
    const PALETTE: [(u8, u8, u8); 6] = [
        (33, 150, 243),
        (255, 152, 0),
        (76, 175, 80),
        (244, 67, 54),
        (156, 39, 176),
        (0, 188, 212),
    ];
    let (r, g, b) = PALETTE[index % PALETTE.len()];
    Color::rgb(r, g, b)
}

/// A control that accepts a binding-layer [`ChartSeries`] snapshot (model → control).
///
/// This is the unmounted counterpart to [`write_chart_series`]: a control can own a bridge
/// without being registered in the runtime widget registry.
pub trait ChartSeriesSink {
    /// Applies `series` to the control, reporting whether the control changed.
    fn apply_chart_series(&mut self, series: &ChartSeries) -> bool;
}

/// Writes a snapshot into a control implementing [`ChartSeriesSink`].
pub fn write_chart_series_to<S: ChartSeriesSink + ?Sized>(
    sink: &mut S,
    series: &ChartSeries,
) -> bool {
    sink.apply_chart_series(series)
}

/// A poll-based model → control subscription for a [`Binding<ChartSeries>`].
///
/// A binding listener cannot borrow the control, so it publishes the newest snapshot into a
/// shared slot and asks the control to repaint; the control drains the slot from its own
/// drain path. This is the same queue shape used by the attached data table and zoom strip
/// companions.
pub struct ChartSeriesBinding {
    binding: Binding<ChartSeries>,
    key: String,
    pending: Arc<Mutex<Option<ChartSeries>>>,
}

impl ChartSeriesBinding {
    /// Subscribes to `binding` under a unique key derived from `prefix`, emitting `redraw`
    /// whenever the model changes.
    pub fn attach(binding: &Binding<ChartSeries>, prefix: &str, redraw: GenericSignal) -> Self {
        static NEXT_KEY: AtomicU64 = AtomicU64::new(0);
        let key = format!("{prefix}-{}", NEXT_KEY.fetch_add(1, Ordering::Relaxed));
        Self::attach_with_key(binding, &key, redraw)
    }

    /// Subscribes to `binding` under an explicit `key`, emitting `redraw` on each change.
    pub fn attach_with_key(
        binding: &Binding<ChartSeries>,
        key: &str,
        redraw: GenericSignal,
    ) -> Self {
        let pending = Arc::new(Mutex::new(None));
        let sink = Arc::clone(&pending);
        binding.observe(key, move |series| {
            *lock(&sink) = Some(series.clone());
            redraw.emit();
        });
        Self { binding: binding.clone(), key: key.to_string(), pending }
    }

    /// Takes the newest model value queued since the last poll.
    pub fn take_pending(&self) -> Option<ChartSeries> {
        lock(&self.pending).take()
    }

    /// Whether a model change is waiting to be polled.
    pub fn has_pending(&self) -> bool {
        lock(&self.pending).is_some()
    }
}

impl Drop for ChartSeriesBinding {
    fn drop(&mut self) {
        self.binding.unsubscribe(&self.key);
    }
}

/// Writes one snapshot into a chart control.
///
/// Supports the line and bar controls directly, and maps the same snapshot onto pie, radar and
/// heatmap controls. Returns `false` when the mounted control is none of those, or when a radar
/// control receives fewer than three points (a radar needs three axes, so a two-point snapshot
/// has no honest polygon and the control is left untouched).
pub fn write_chart_series(widget_id: ObjectId, series: &ChartSeries) -> bool {
    rust_widgets::widget::runtime::with_widget_mut(widget_id, |widget| {
        let any = widget as &mut dyn core::any::Any;
        if let Some(line) = any.downcast_mut::<LineChart>() {
            line.set_data(series.points.clone());
            true
        } else if let Some(bar) = any.downcast_mut::<BarChart>() {
            bar.set_series(vec![BarSeries::new("", series.values())], series.resolved_labels());
            true
        } else if let Some(pie) = any.downcast_mut::<PieChart>() {
            let labels = series.resolved_labels();
            let slices = labels
                .into_iter()
                .zip(series.values())
                .enumerate()
                .map(|(index, (label, value))| PieSlice::new(label, value, slice_color(index)))
                .collect();
            pie.set_slices(slices);
            true
        } else if let Some(radar) = any.downcast_mut::<RadarChart>() {
            let axes = series.resolved_labels();
            if axes.len() < 3 {
                false
            } else {
                radar.set_axes(axes);
                radar.set_series(vec![series.values()]);
                true
            }
        } else if let Some(heatmap) = any.downcast_mut::<Heatmap>() {
            if series.points.is_empty() {
                heatmap.set_data(Vec::new(), Vec::new(), Vec::new());
            } else {
                let columns = series.resolved_labels();
                let row = series.values().into_iter().map(HeatmapCell::new).collect();
                heatmap.set_data(vec!["Series".to_string()], columns, vec![row]);
            }
            true
        } else {
            false
        }
    })
    .unwrap_or(false)
}

/// Binds a [`Binding<ChartSeries>`] to a chart control (model → control).
///
/// The initial value is applied immediately, mirroring `bind_widget_property`; every later
/// `Binding::set` applies through the chart's own setter. `key` is the subscription name, so the
/// same binding can drive several charts under distinct keys.
///
/// Returns whether the initial write reached a supported chart (line, bar, pie, radar or heatmap).
/// A `false` means the id is not a supported chart or the snapshot shape cannot represent it (a
/// radar needs at least three points), and no subscription is installed — a silent success would
/// promise updates that can never arrive.
pub fn bind_chart_series(binding: &Binding<ChartSeries>, key: &str, widget_id: ObjectId) -> bool {
    let initial = binding.get();
    if !write_chart_series(widget_id, &initial) {
        return false;
    }
    binding.observe(key, move |series| {
        let _ = write_chart_series(widget_id, series);
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_widgets::core::Rect;
    use rust_widgets::widget::runtime::{register, unregister, with_widget_mut};

    #[test]
    fn chart_series_revision_advances_on_value_changes() {
        let mut series = ChartSeries::from_values(&[1.0, 3.0]);
        assert_eq!(series.revision(), 0);
        series.set_points(vec![(0.0, 2.0), (1.0, 4.0)]);
        assert_eq!(series.revision(), 1);
        series.set(vec![(0.0, 5.0)], vec!["A".to_string()]);
        assert_eq!(series.revision(), 2);
    }

    #[test]
    fn write_chart_series_reaches_a_mounted_line_chart() {
        let id = register(Box::new(LineChart::new(Rect::new(0, 0, 200, 120))))
            .expect("mount line chart");
        let series =
            ChartSeries::from_labeled_values(&[2.0, 4.0], vec!["A".to_string(), "B".to_string()]);
        assert!(write_chart_series(id, &series));
        let points = with_widget_mut(id, |widget| {
            let any = widget as &mut dyn core::any::Any;
            any.downcast_mut::<LineChart>().map(|line| line.data().to_vec())
        })
        .flatten()
        .expect("line chart is mounted");
        assert_eq!(points, vec![(0.0, 2.0), (1.0, 4.0)]);
        assert!(write_chart_series(id, &series));
        assert!(unregister(id));
    }

    #[test]
    fn bind_chart_series_applies_the_initial_and_later_values() {
        let id = register(Box::new(LineChart::new(Rect::new(0, 0, 200, 120))))
            .expect("mount line chart");
        let binding = Binding::new(ChartSeries::from_points(vec![(0.0, 1.0), (1.0, 2.0)]));
        assert!(bind_chart_series(&binding, "line", id));
        binding.set(ChartSeries::from_points(vec![(0.0, 3.0), (1.0, 4.0), (2.0, 5.0)]));
        let points = with_widget_mut(id, |widget| {
            let any = widget as &mut dyn core::any::Any;
            any.downcast_mut::<LineChart>().map(|line| line.data().len())
        })
        .flatten()
        .expect("line chart is mounted");
        assert_eq!(points, 3);
        assert!(unregister(id));
    }

    #[test]
    fn write_chart_series_reaches_pie_radar_and_heatmap_controls() {
        let series = ChartSeries::from_labeled_values(
            &[3.0, 5.0, 2.0],
            vec!["A".to_string(), "B".to_string(), "C".to_string()],
        );

        let pie_id =
            register(Box::new(PieChart::new(Rect::new(0, 0, 160, 120)))).expect("mount pie chart");
        assert!(write_chart_series(pie_id, &series));
        let pie = with_widget_mut(pie_id, |widget| {
            let any = widget as &mut dyn core::any::Any;
            any.downcast_mut::<PieChart>().map(|chart| {
                chart.slices().iter().map(|slice| slice.label.clone()).collect::<Vec<_>>()
            })
        })
        .flatten()
        .expect("pie chart is mounted");
        assert_eq!(pie, vec!["A".to_string(), "B".to_string(), "C".to_string()]);
        assert!(unregister(pie_id));

        let radar_id = register(Box::new(RadarChart::new(Rect::new(0, 0, 160, 120))))
            .expect("mount radar chart");
        assert!(write_chart_series(radar_id, &series));
        let (axes, values) = with_widget_mut(radar_id, |widget| {
            let any = widget as &mut dyn core::any::Any;
            any.downcast_mut::<RadarChart>()
                .map(|chart| (chart.axes().to_vec(), chart.series().to_vec()))
        })
        .flatten()
        .expect("radar chart is mounted");
        assert_eq!(axes, vec!["A".to_string(), "B".to_string(), "C".to_string()]);
        assert_eq!(values, vec![vec![3.0, 5.0, 2.0]]);
        let too_few = ChartSeries::from_values(&[1.0, 2.0]);
        assert!(!write_chart_series(radar_id, &too_few));
        assert!(unregister(radar_id));

        let heatmap_id =
            register(Box::new(Heatmap::new(Rect::new(0, 0, 160, 120)))).expect("mount heatmap");
        assert!(write_chart_series(heatmap_id, &series));
        let (rows, columns, cell) = with_widget_mut(heatmap_id, |widget| {
            let any = widget as &mut dyn core::any::Any;
            any.downcast_mut::<Heatmap>().map(|chart| {
                (
                    chart.row_labels().to_vec(),
                    chart.column_labels().to_vec(),
                    chart.cell(0, 1).and_then(|cell| cell.value),
                )
            })
        })
        .flatten()
        .expect("heatmap is mounted");
        assert_eq!(rows, vec!["Series".to_string()]);
        assert_eq!(columns, vec!["A".to_string(), "B".to_string(), "C".to_string()]);
        assert_eq!(cell, Some(5.0));
        assert!(unregister(heatmap_id));
    }
}
