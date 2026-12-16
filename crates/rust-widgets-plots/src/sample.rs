// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Sample-data fills for the migrated chart controls (BLUE33 M1-04).
//!
//! This module is the chart portion of the parent crate's `widget::sample_fill`
//! table, moved with the controls it fills. Verification paths (snapshot export,
//! census) call [`apply`] right after construction and before the first draw, so
//! a control whose state is the feature shows that feature instead of an empty
//! frame. The factory construction path stays honest and never injects data.

use rust_widgets::core::{Color, Point, Rect};
use rust_widgets::widget::capability::coercion::widget_as_mut;
use rust_widgets::widget::Widget;

use crate::companions::{AxisEdge, AxisPicker};
use crate::engine::chart_surface::chart_reference_line::{ChartReferenceLine, ReferenceLineSpec};
use crate::engine::chart_surface::ChartCrosshair;
use crate::items::mini_chart::DataPoint;
use crate::items::{LineChart, MiniChart};
use crate::meter::{Dial, Gauge};
use crate::polar::{PieChart, PieSlice};

/// Applies the chart sample state for `name` to `widget`.
///
/// Returns `true` when a sample was applied, `false` when the name has no arm or
/// the widget is not the expected concrete type. The boolean is the honest
/// answer the verification paths count rather than assume.
pub fn apply(name: &str, widget: &mut dyn Widget) -> bool {
    match name {
        "dial" => match widget_as_mut::<Dial>(widget) {
            Some(dial) => {
                dial.set_notches_visible(true);
                // 10 px is roughly one notch per 10 degrees on a 60 px dial.
                dial.set_notch_target(10.0);
                dial.set_value(65);
                true
            }
            None => false,
        },
        "chart_reference_line" => match widget_as_mut::<ChartReferenceLine>(widget) {
            Some(line) => {
                let mut chart = LineChart::new(Rect::new(0, 0, 200, 120));
                chart.set_data(vec![(0.0, 10.0), (1.0, 40.0), (2.0, 25.0), (3.0, 60.0)]);
                line.add_line(ReferenceLineSpec::new(30.0).with_label("Target"));
                line.attach_line_chart(&chart);
                true
            }
            None => false,
        },
        "chart_crosshair" => match widget_as_mut::<ChartCrosshair>(widget) {
            Some(crosshair) => {
                crosshair.set_position(Some(Point::new(120, 60)));
                true
            }
            None => false,
        },
        "axis_picker" => match widget_as_mut::<AxisPicker>(widget) {
            Some(picker) => {
                picker.set_series(vec![
                    "Revenue".to_string(),
                    "Cost".to_string(),
                    "Margin".to_string(),
                ]);
                picker.set_edge_label(AxisEdge::Left, "Value");
                picker.set_edge_label(AxisEdge::Bottom, "Time");
                true
            }
            None => false,
        },
        "gauge" => match widget_as_mut::<Gauge>(widget) {
            Some(gauge) => {
                let _ = gauge.set_maximum(100.0);
                gauge.set_value(65.0);
                gauge.set_unit_label("deg".to_string());
                true
            }
            None => false,
        },
        "mini_chart" => match widget_as_mut::<MiniChart>(widget) {
            Some(chart) => {
                chart.set_data(vec![
                    DataPoint::new("Mon", 12),
                    DataPoint::new("Tue", 48),
                    DataPoint::new("Wed", 31),
                    DataPoint::new("Thu", 7),
                    DataPoint::new("Fri", 25),
                ]);
                true
            }
            None => false,
        },
        "pie_chart" => match widget_as_mut::<PieChart>(widget) {
            Some(chart) => {
                chart.set_slices(vec![
                    PieSlice::new("Alpha", 40.0, Color::rgb(33, 150, 243)),
                    PieSlice::new("Beta", 30.0, Color::rgb(255, 152, 0)),
                    PieSlice::new("Gamma", 20.0, Color::rgb(76, 175, 80)),
                    PieSlice::new("Delta", 10.0, Color::rgb(244, 67, 54)),
                ]);
                true
            }
            None => false,
        },
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_arms_fill_each_migrated_control() {
        let rect = Rect::new(0, 0, 200, 120);
        let mut dial = Dial::new(rect);
        assert!(apply("dial", &mut dial));
        let mut gauge = Gauge::new(rect);
        assert!(apply("gauge", &mut gauge));
        let mut pie = PieChart::new(rect);
        assert!(apply("pie_chart", &mut pie));
        let mut mini = MiniChart::new(rect);
        assert!(apply("mini_chart", &mut mini));
        let mut picker = AxisPicker::new(rect);
        assert!(apply("axis_picker", &mut picker));
        let mut crosshair = ChartCrosshair::new(rect);
        assert!(apply("chart_crosshair", &mut crosshair));
        let mut line = ChartReferenceLine::new(rect);
        assert!(apply("chart_reference_line", &mut line));
        assert!(!apply("not_a_chart_control", &mut dial));
    }
}
