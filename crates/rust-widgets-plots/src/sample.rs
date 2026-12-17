// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Sample-data fills for the migrated chart controls (BLUE33 M1-04).
//!
//! This module is the chart portion of the parent crate's `widget::sample_fill`
//! table, moved with the controls it fills. The plots capability factory
//! verification path (`tests/capability_factory_test.rs`) calls [`apply`] right
//! after construction and before the first draw, so a control whose state is the
//! feature shows that feature instead of an empty frame.
//!
//! # Sample-data conventions (W11-07)
//!
//! Sample state is split by crate ownership, and both halves are verification-only:
//!
//! * The parent crate's `src/widget/capability/constructors.rs` may seed a
//!   minimal, representative default where the constructor is the only place the
//!   control's data shape is known (`create_step_strip`, `create_chip`). Its
//!   `src/widget/sample_fill.rs` table fills the remaining controls whose
//!   constructors return an honest empty state.
//! * This module is the plots-package half of the same table. Plots factory
//!   constructors may supply a representative default series, and [`apply`]
//!   supplies the richer sample state the capability factory test counts.
//!
//! The production construction path never consults either table: a host asking the
//! factory for a control gets the constructor's state, not a verification fill.

use rust_widgets::core::{Color, Point, Rect};
use rust_widgets::widget::capability::coercion::widget_as_mut;
use rust_widgets::widget::Widget;

use crate::base::Interval;
#[cfg(feature = "polar")]
use crate::base::PolarPoint;
use crate::companions::{AxisEdge, AxisPicker};
use crate::engine::chart_surface::chart_reference_line::{ChartReferenceLine, ReferenceLineSpec};
use crate::engine::chart_surface::{ChartCrosshair, ChartWidget};
#[cfg(feature = "figure")]
use crate::engine::charts::{
    BarChart as EngineBarChart, LineChart as EngineLineChart, ScatterChart as EngineScatterChart,
};
use crate::engine::legend::{LegendEntry as EngineLegendEntry, LegendModel, PlotLegendItem};
use crate::engine::mapper::PointMapper;
#[cfg(feature = "figure")]
use crate::engine::types::{Chart, ChartSeries, DataPoint as ChartPoint};
use crate::engine::PlotAxis;
use crate::items::mini_chart::DataPoint;
use crate::items::{CurveItem, LineChart, MiniChart};
#[cfg(feature = "meter")]
use crate::meter::{
    CompassRose, Counter, DialNeedle, Knob, RangeGauge, RotaryWheel, ScaleSlider, Thermometer,
};
use crate::meter::{Dial, Gauge};
use crate::polar::{PieChart, PieSlice};
#[cfg(feature = "polar")]
use crate::polar::{PolarBar, PolarBarItem, PolarChart, PolarCurve, PolarGrid};

/// Applies the chart sample state for `name` to `widget`.
///
/// Returns `true` when a sample was applied, `false` when the name has no arm or
/// the widget is not the expected concrete type. The boolean is the honest
/// answer the verification paths count rather than assume.
pub fn apply(name: &str, widget: &mut dyn Widget) -> bool {
    if let Some(applied) = crate::capability::apply_part_sample(name, widget) {
        return applied;
    }
    match name {
        "dial" => match widget_as_mut::<Dial>(widget) {
            Some(dial) => {
                dial.set_notches_visible(true);
                // 10 px is roughly one notch per 10 degrees on a 60 px dial.
                dial.set_notch_target(10.0);
                // A non-default origin and 240-degree arc exercise the scale geometry.
                dial.set_origin(150.0);
                dial.set_scale_arc(150.0, 390.0);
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
        "chart" => match widget_as_mut::<ChartWidget>(widget) {
            Some(chart) => {
                use rust_widgets::widget::companions::{
                    Legend as CompanionLegend, LegendEntry as CoreLegendEntry,
                };
                chart.set_labels(vec!["A".into(), "B".into(), "C".into(), "D".into()]);
                chart.set_chart_type(crate::engine::chart_surface::ChartType::Bar);
                chart.set_series(vec![vec![4.0, 7.0, 5.0, 8.0], vec![2.0, 4.0, 6.0, 3.0]]);
                chart.set_series_names(vec!["Revenue".into(), "Cost".into()]);
                chart.set_show_legend(true);
                let rect = chart.base().geometry();
                let mut legend = CompanionLegend::new(Rect::new(
                    rect.x.max(0),
                    rect.y.max(0),
                    rect.width.min(90),
                    rect.height.min(48),
                ));
                legend.set_entries(vec![
                    CoreLegendEntry::new("Revenue", Color::rgb(70, 130, 180)),
                    CoreLegendEntry::new("Cost", Color::rgb(255, 127, 14)),
                ]);
                chart.set_legend(Some(legend));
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
        #[cfg(feature = "meter")]
        "range_gauge" => match widget_as_mut::<RangeGauge>(widget) {
            Some(gauge) => {
                let _ = gauge.set_range(30.0, 80.0);
                let _ = gauge.set_target(Some(85.0));
                gauge.set_value(64.0);
                gauge.set_label("CPU load".to_string());
                gauge.set_unit("%".to_string());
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
        "plot2d" => match widget_as_mut::<crate::engine::Plot2D>(widget) {
            Some(plot) => {
                plot.set_title("Sample");
                plot.set_x_axis(PlotAxis::new("X", Interval::new(0.0, 6.0)).with_tick_count(4));
                plot.set_y_axis(PlotAxis::new("Y", Interval::new(0.0, 10.0)).with_tick_count(5));
                let model = plot.model_mut();
                model.set_grid_enabled(true);
                model.add_item(Box::new(
                    CurveItem::new(
                        "Signal",
                        vec![
                            (0.0, 1.0),
                            (1.0, 4.5),
                            (2.0, 2.5),
                            (3.0, 7.0),
                            (4.0, 5.5),
                            (5.0, 8.5),
                        ],
                    )
                    .with_color(Color::rgb(31, 119, 180))
                    .with_show_symbols(true),
                ));
                model.add_item(Box::new(
                    CurveItem::new(
                        "Baseline",
                        vec![
                            (0.0, 2.5),
                            (1.0, 3.0),
                            (2.0, 4.0),
                            (3.0, 3.5),
                            (4.0, 5.0),
                            (5.0, 4.5),
                        ],
                    )
                    .with_color(Color::rgb(255, 127, 14)),
                ));
                let rect = plot.base().geometry();
                let layout = plot.model().layout_in(rect);
                let canvas = layout.canvas;
                if let Some((px, py)) = PointMapper::new(
                    canvas,
                    plot.model().x_axis().range,
                    plot.model().y_axis().range,
                )
                .map(3.0, 7.0)
                {
                    let anchor = Point::new(px.round() as i32, py.round() as i32);
                    let mut crosshair = ChartCrosshair::new(canvas);
                    crosshair.show_at_data(anchor, (3.0, 7.0));
                    plot.attach_crosshair(crosshair);
                    let mut tooltip = rust_widgets::widget::companions::ChartTooltip::new(rect);
                    tooltip.show_lines(
                        anchor,
                        &[rust_widgets::widget::companions::TooltipLine::new(
                            "Signal  3.00 : 7.00",
                        )],
                    );
                    plot.attach_tooltip(tooltip);
                }
                let mut legend_model = LegendModel::new();
                legend_model.set_entries(&[
                    EngineLegendEntry::new("Signal", Color::rgb(31, 119, 180)),
                    EngineLegendEntry::new("Baseline", Color::rgb(255, 127, 14)),
                ]);
                let mut legend = PlotLegendItem::new(legend_model);
                legend.set_interactive(true);
                plot.attach_legend(legend);
                true
            }
            None => false,
        },
        #[cfg(feature = "polar")]
        "polar_chart" => match widget_as_mut::<PolarChart>(widget) {
            Some(chart) => {
                chart.set_title("Sample");
                let model = chart.model_mut();
                model.set_radial_scale(Interval::new(0.0, 10.0));
                model.add_item(Box::new(PolarGrid::new().with_ticks(4, 8)));
                let mut bars = PolarBarItem::new("bars");
                bars.set_bars(vec![
                    PolarBar::new(0.0, 5.0, 0.45),
                    PolarBar::new(1.05, 7.0, 0.45),
                    PolarBar::new(2.1, 4.0, 0.45),
                    PolarBar::new(core::f64::consts::PI, 8.0, 0.45),
                    PolarBar::new(4.2, 6.0, 0.45),
                    PolarBar::new(5.24, 3.0, 0.45),
                ]);
                model.add_item(Box::new(bars));
                model.add_item(Box::new(PolarCurve::new(
                    "curve",
                    vec![
                        PolarPoint::new(6.0, 0.0),
                        PolarPoint::new(8.0, 1.2),
                        PolarPoint::new(5.0, 2.4),
                        PolarPoint::new(9.0, 3.6),
                        PolarPoint::new(4.0, 4.8),
                    ],
                )));
                true
            }
            None => false,
        },
        #[cfg(feature = "figure")]
        "plot_figure" => match widget_as_mut::<crate::figure::PlotFigure>(widget) {
            Some(figure) => {
                figure.set_title("Sample");
                let mut line = EngineLineChart::new();
                line.set_title("Line".to_string());
                line.set_grid_enabled(true);
                line.add_series(ChartSeries {
                    name: "signal".to_string(),
                    data: vec![
                        ChartPoint { x: 0.0, y: 1.0, label: None },
                        ChartPoint { x: 1.0, y: 3.0, label: None },
                        ChartPoint { x: 2.0, y: 2.0, label: None },
                        ChartPoint { x: 3.0, y: 5.0, label: None },
                        ChartPoint { x: 4.0, y: 4.0, label: None },
                    ],
                    color: Color::rgb(31, 119, 180),
                    visible: true,
                });
                let _ = figure.model_mut().add_chart(Box::new(line));
                let mut bars = EngineBarChart::new();
                bars.set_title("Bars".to_string());
                bars.set_grid_enabled(true);
                bars.add_series(ChartSeries {
                    name: "bars".to_string(),
                    data: vec![
                        ChartPoint { x: 0.0, y: 3.0, label: None },
                        ChartPoint { x: 1.0, y: 6.0, label: None },
                        ChartPoint { x: 2.0, y: 4.0, label: None },
                        ChartPoint { x: 3.0, y: 7.0, label: None },
                    ],
                    color: Color::rgb(150, 60, 190),
                    visible: true,
                });
                let _ = figure.model_mut().add_chart(Box::new(bars));
                let mut scatter = EngineScatterChart::new();
                scatter.set_title("Scatter".to_string());
                scatter.set_grid_enabled(true);
                scatter.add_series(ChartSeries {
                    name: "cloud".to_string(),
                    data: vec![
                        ChartPoint { x: 0.0, y: 2.0, label: None },
                        ChartPoint { x: 1.0, y: 3.5, label: None },
                        ChartPoint { x: 2.0, y: 1.5, label: None },
                        ChartPoint { x: 3.0, y: 4.0, label: None },
                    ],
                    color: Color::rgb(214, 39, 40),
                    visible: true,
                });
                let _ = figure.model_mut().add_chart(Box::new(scatter));
                true
            }
            None => false,
        },
        #[cfg(feature = "figure")]
        "parasite_plot" => match widget_as_mut::<crate::figure::ParasitePlot>(widget) {
            Some(plot) => {
                use crate::figure::ParasiteEdge;
                plot.set_title("Sample");
                plot.attach_axis_with_range(ParasiteEdge::Left, "Temperature", 0.0, 100.0);
                plot.attach_axis_with_range(ParasiteEdge::Right, "Pressure", 0.0, 50.0);
                plot.attach_axis(ParasiteEdge::Bottom, "Time");
                true
            }
            None => false,
        },
        #[cfg(feature = "spatial3d")]
        "chart3d" => match widget_as_mut::<crate::spatial3d::Chart3D>(widget) {
            Some(chart) => {
                use crate::spatial3d::Function3D;
                let Ok(function) =
                    Function3D::new(Interval::new(-1.0, 1.0), Interval::new(-1.0, 1.0), 6, 6)
                else {
                    return false;
                };
                let Ok(surface) = function.sample(|x, y| (x * x + y * y).sin() * 2.0) else {
                    return false;
                };
                let Ok(mesh) = surface.to_mesh() else { return false };
                chart.model_mut().add_mesh("surface", mesh);
                true
            }
            None => false,
        },
        #[cfg(feature = "meter")]
        "compass_rose" => match widget_as_mut::<CompassRose>(widget) {
            Some(compass) => {
                compass.set_heading(35.0);
                true
            }
            None => false,
        },
        #[cfg(feature = "meter")]
        "dial_needle" => match widget_as_mut::<DialNeedle>(widget) {
            Some(needle) => {
                needle.set_fraction(0.65);
                true
            }
            None => false,
        },
        #[cfg(feature = "meter")]
        "scale_slider" => match widget_as_mut::<ScaleSlider>(widget) {
            Some(slider) => {
                slider.set_range(0.0, 100.0);
                slider.set_groove(true);
                slider.set_value(62.0);
                true
            }
            None => false,
        },
        #[cfg(feature = "meter")]
        "rotary_wheel" => match widget_as_mut::<RotaryWheel>(widget) {
            Some(wheel) => {
                wheel.set_range(0.0, 100.0);
                wheel.set_total_angle(std::f64::consts::PI * 1.25);
                wheel.set_mass(0.4);
                wheel.set_value(70.0);
                true
            }
            None => false,
        },
        #[cfg(feature = "meter")]
        "knob" => match widget_as_mut::<Knob>(widget) {
            Some(knob) => {
                knob.set_range(0.0, 100.0);
                knob.set_total_angle(std::f64::consts::PI * 1.25);
                knob.set_marker_style(crate::meter::KnobMarkerStyle::Triangle);
                knob.set_value(55.0);
                true
            }
            None => false,
        },
        #[cfg(feature = "meter")]
        "counter" => match widget_as_mut::<Counter>(widget) {
            Some(counter) => {
                counter.set_range(0, 100);
                counter.set_button_steps(1, 5);
                counter.set_value(42);
                counter.set_label("Count");
                true
            }
            None => false,
        },
        #[cfg(feature = "meter")]
        "thermometer" => match widget_as_mut::<Thermometer>(widget) {
            Some(thermometer) => {
                thermometer.set_range(-20.0, 50.0);
                thermometer.set_warning_level(20.0);
                thermometer.set_pipe_width(12);
                thermometer.set_border_width(2);
                thermometer.set_alarm_color(Some(Color::WARNING));
                thermometer.set_value(23.0);
                thermometer.set_unit("°C");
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
        #[cfg(feature = "meter")]
        {
            let mut range = RangeGauge::new(rect);
            assert!(apply("range_gauge", &mut range));
            assert_eq!(range.value(), 64.0);
            assert_eq!(range.range(), Some((30.0, 80.0)));
            assert_eq!(range.target(), Some(85.0));
        }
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
