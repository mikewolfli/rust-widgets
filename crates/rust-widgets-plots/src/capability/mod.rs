// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Capability surface for the plotting suite.
//!
//! Migrated chart capabilities are defined beside the new meter and container
//! capabilities, with all schemas split by family in the `*_schemas` submodules.

mod chart_schemas;
mod container_schemas;
mod meter_schemas;
mod part_controls;

use rust_widgets::core::{Color, Rect};
use rust_widgets::widget::capability::coercion::widget_as_mut;
use rust_widgets::widget::capability::types::{
    CapabilityValue, EventSchema, PropertySchema, RegistrationError, WidgetCapability, WidgetCtor,
};
use rust_widgets::widget::capability::WidgetFactory;
use rust_widgets::widget::{Widget, WidgetKind};

use crate::companions::AxisPicker;
use crate::engine::chart_surface::{
    chart_reference_line::ChartReferenceLine, ChartCrosshair, ChartWidget,
};
use crate::items::{BarChart, BarEntry, Heatmap, HeatmapCell, LineChart, MiniChart, Sparkline};
#[cfg(feature = "meter")]
use crate::meter::{CompassRose, DialNeedle, RangeGauge};
use crate::meter::{Dial, Gauge};
use crate::polar::{PieChart, PieSlice, RadarChart};
use part_controls::PlotLegendControl;
#[cfg(feature = "figure")]
use part_controls::{ScaleDisplayControl, ScaleWidgetControl};

use chart_schemas::*;
use container_schemas::*;
use meter_schemas::*;

/// Fills the composition-part controls that have no public concrete type with
/// representative verification state. Returns `None` for any other control.
pub(crate) fn apply_part_sample(name: &str, widget: &mut dyn Widget) -> Option<bool> {
    match name {
        "plot_legend" => Some(match widget_as_mut::<part_controls::PlotLegendControl>(widget) {
            Some(control) => {
                control.fill_sample();
                true
            }
            None => false,
        }),
        #[cfg(feature = "figure")]
        "scale_widget" => Some(match widget_as_mut::<part_controls::ScaleWidgetControl>(widget) {
            Some(control) => {
                control.fill_sample();
                true
            }
            None => false,
        }),
        #[cfg(feature = "figure")]
        "scale_display" => {
            Some(match widget_as_mut::<part_controls::ScaleDisplayControl>(widget) {
                Some(control) => {
                    control.fill_sample();
                    true
                }
                None => false,
            })
        }
        _ => None,
    }
}

/// A control registered in the plots extension table.
#[derive(Clone, Copy)]
struct PlotRow {
    capability: fn() -> WidgetCapability,
    ctor: WidgetCtor,
}

fn line_chart_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::LineChart,
        canonical_name: "line_chart",
        aliases: &["line_graph"],
        properties: LINE_CHART_PROPERTIES,
        events: EV_LINE_CHART,
        commands: &[
            "set_data",
            "set_stroke_width",
            "set_title",
            "set_x_axis_label",
            "set_y_axis_label",
            "set_show_grid",
            "set_show_labels",
            "set_show_legend",
            "set_show_tooltip",
            "set_zoom_enabled",
            "set_fill_area",
            "set_line_color",
            "set_fill_color",
        ],
    }
}

fn bar_chart_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::BarChart,
        canonical_name: "bar_chart",
        aliases: &["bar_graph"],
        properties: BAR_CHART_PROPERTIES,
        events: EV_BAR_CHART,
        commands: &[
            "set_data",
            "set_bar_spacing",
            "set_title",
            "set_x_axis_label",
            "set_y_axis_label",
            "set_show_grid",
            "set_show_values",
            "set_show_legend",
            "set_show_tooltip",
            "set_zoom_enabled",
            "set_bar_color",
        ],
    }
}

fn pie_chart_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::PieChart,
        canonical_name: "pie_chart",
        aliases: &["pie_graph"],
        properties: PIE_CHART_PROPERTIES,
        events: EV_PIE_CHART,
        commands: &["set_donut"],
    }
}

fn sparkline_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::Sparkline,
        canonical_name: "sparkline",
        aliases: &["sparkline_chart"],
        properties: SPARKLINE_PROPERTIES,
        events: EV_SPARKLINE,
        commands: &[
            "set_stroke_width",
            "set_capacity",
            "set_fill",
            "set_show_end_value",
            "set_show_last_marker",
            "set_show_points",
        ],
    }
}

fn radar_chart_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::RadarChart,
        canonical_name: "radar_chart",
        aliases: &["radar", "spider_chart"],
        properties: RADAR_CHART_PROPERTIES,
        events: EV_RADAR_CHART,
        commands: &["set_show_axis_labels", "set_show_grid", "set_show_legend"],
    }
}

fn heatmap_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::Heatmap,
        canonical_name: "heatmap",
        aliases: &["heatmap_chart"],
        properties: HEATMAP_PROPERTIES,
        events: EV_HEATMAP,
        commands: &[
            "clear",
            "set_scale_maximum",
            "set_scale_minimum",
            "set_show_labels",
            "set_viewport_columns",
            "set_viewport_rows",
            "set_show_legend",
            "collapse",
            "set_selected_path",
            "set_filterable",
            "set_placeholder",
            "set_separator",
            "set_max_visible",
            "set_multi_select",
        ],
    }
}

fn mini_chart_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::MiniChart,
        canonical_name: "mini_chart",
        aliases: &["mini_chart_widget"],
        properties: MINI_CHART_PROPERTIES,
        events: EV_MINI_CHART,
        commands: &["set_chart_type", "set_data", "set_hover_enabled"],
    }
}

fn chart_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::Chart,
        canonical_name: "chart",
        aliases: &["chart_widget", "chart_surface"],
        properties: CHART_PROPERTIES,
        events: EV_CHART,
        commands: &[
            "set_chart_type",
            "set_data",
            "set_labels",
            "set_series_names",
            "set_show_legend",
            "set_show_tooltip",
            "reset_zoom",
        ],
    }
}

fn chart_crosshair_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::ChartTooltip,
        canonical_name: "chart_crosshair",
        aliases: &["crosshair"],
        properties: CHART_CROSSHAIR_PROPERTIES,
        events: EV_CHART_CROSSHAIR,
        commands: &["set_follow_pointer"],
    }
}

fn chart_reference_line_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::LineChart,
        canonical_name: "chart_reference_line",
        aliases: &[],
        properties: CHART_REFERENCE_LINE_PROPERTIES,
        events: EV_CHART_REFERENCE_LINE,
        commands: &["set_label_visible"],
    }
}

fn axis_picker_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::Panel,
        canonical_name: "axis_picker",
        aliases: &[],
        properties: AXIS_PICKER_PROPERTIES,
        events: EV_AXIS_PICKER,
        commands: &["set_series_names", "set_assignments", "set_edges"],
    }
}

#[cfg(feature = "meter")]
fn range_gauge_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::Gauge,
        canonical_name: "range_gauge",
        aliases: &["range_gauge_widget"],
        properties: RANGE_GAUGE_PROPERTIES,
        events: EV_RANGE_GAUGE,
        commands: &[],
    }
}

#[cfg(feature = "meter")]
fn compass_rose_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::Compass,
        canonical_name: "compass_rose",
        aliases: &["compass"],
        properties: COMPASS_ROSE_PROPERTIES,
        events: EV_COMPASS_ROSE,
        commands: &["set_heading", "set_rose_style"],
    }
}

#[cfg(feature = "meter")]
fn dial_needle_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::Dial,
        canonical_name: "dial_needle",
        aliases: &["needle"],
        properties: DIAL_NEEDLE_PROPERTIES,
        events: EV_DIAL_NEEDLE,
        commands: &["set_fraction", "set_needle_style"],
    }
}

fn plot_legend_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::Legend,
        canonical_name: "plot_legend",
        aliases: &["plot_legend_item"],
        properties: PLOT_LEGEND_PROPERTIES,
        events: EV_PLOT_LEGEND,
        commands: &["set_interactive", "set_draggable"],
    }
}

#[cfg(feature = "figure")]
fn scale_widget_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::Panel,
        canonical_name: "scale_widget",
        aliases: &["plot_scale_widget"],
        properties: SCALE_WIDGET_PROPERTIES,
        events: EV_SCALE_WIDGET,
        commands: &["set_title", "set_side"],
    }
}

#[cfg(feature = "figure")]
fn scale_display_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::Panel,
        canonical_name: "scale_display",
        aliases: &["plot_scale_display"],
        properties: SCALE_DISPLAY_PROPERTIES,
        events: EV_SCALE_DISPLAY,
        commands: &[],
    }
}

fn gauge_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::Gauge,
        canonical_name: "gauge",
        aliases: &["dial_gauge"],
        properties: GAUGE_PROPERTIES,
        events: EV_GAUGE,
        commands: &[
            "set_end_angle",
            "set_maximum",
            "set_minimum",
            "set_needle_style",
            "set_start_angle",
            "set_thickness",
            "set_tick_count",
            "set_unit",
            "set_unit_label",
            "set_label",
            "set_value",
        ],
    }
}

fn dial_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::Dial,
        canonical_name: "dial",
        aliases: &["dial_widget"],
        properties: DIAL_PROPERTIES,
        events: EV_DIAL,
        commands: &[
            "set_value",
            "set_wrapping",
            "set_maximum",
            "set_minimum",
            "set_notch_target",
            "set_notches_visible",
            "set_page_step",
            "set_single_step",
            "set_origin",
            "set_scale_start",
            "set_scale_end",
        ],
    }
}

#[cfg(feature = "meter")]
fn scale_slider_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::ScaleSlider,
        canonical_name: "scale_slider",
        aliases: &["scale_slider_widget"],
        properties: SCALE_SLIDER_PROPERTIES,
        events: EV_SCALE_SLIDER,
        commands: &["set_value", "set_range", "set_step", "set_inverted", "set_groove"],
    }
}

#[cfg(feature = "meter")]
fn rotary_wheel_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::RotaryWheel,
        canonical_name: "rotary_wheel",
        aliases: &["rotary_wheel_widget"],
        properties: ROTARY_WHEEL_PROPERTIES,
        events: EV_ROTARY_WHEEL,
        commands: &[
            "set_value",
            "set_range",
            "set_step",
            "set_wrapping",
            "set_total_angle",
            "set_mass",
        ],
    }
}

#[cfg(feature = "meter")]
fn knob_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::Knob,
        canonical_name: "knob",
        aliases: &["plot_knob"],
        properties: KNOB_PROPERTIES,
        events: EV_KNOB,
        commands: &[
            "set_value",
            "set_range",
            "set_step",
            "set_ticks_visible",
            "set_total_angle",
            "set_marker_style",
        ],
    }
}

#[cfg(feature = "meter")]
fn counter_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::Counter,
        canonical_name: "counter",
        aliases: &["plot_counter"],
        properties: COUNTER_PROPERTIES,
        events: EV_COUNTER,
        commands: &[
            "set_value",
            "set_range",
            "set_step",
            "set_decrement_step",
            "set_increment_step",
        ],
    }
}

#[cfg(feature = "meter")]
fn thermometer_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::Thermometer,
        canonical_name: "thermometer",
        aliases: &["temperature_gauge"],
        properties: THERMOMETER_PROPERTIES,
        events: EV_THERMOMETER,
        commands: &[
            "set_value",
            "set_range",
            "set_warning_level",
            "set_unit",
            "set_pipe_width",
            "set_border_width",
            "set_alarm_color",
        ],
    }
}

fn plot2d_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::Plot2D,
        canonical_name: "plot2d",
        aliases: &["plot_2d"],
        properties: PLOT2D_PROPERTIES,
        events: EV_PLOT2D,
        commands: &[
            "set_title",
            "set_grid_enabled",
            "set_show_axes",
            "set_legend_visible",
            "set_x_label",
            "set_y_label",
            "set_x_min",
            "set_x_max",
            "set_y_min",
            "set_y_max",
            "set_x_tick_count",
            "set_y_tick_count",
            "set_x_axis_kind",
            "set_y_axis_kind",
            "zoom_in",
            "zoom_out",
            "pan_left",
            "pan_right",
            "pan_up",
            "pan_down",
            "reset_view",
        ],
    }
}

#[cfg(feature = "polar")]
fn polar_chart_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::PolarChart,
        canonical_name: "polar_chart",
        aliases: &["polar_chart_widget"],
        properties: POLAR_CHART_PROPERTIES,
        events: EV_POLAR_CHART,
        commands: &[
            "set_title",
            "set_radial_min",
            "set_radial_max",
            "set_angular_min",
            "set_angular_max",
            "set_radial_ticks",
            "set_angular_ticks",
            "set_margin",
        ],
    }
}

#[cfg(feature = "figure")]
fn plot_figure_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::PlotFigure,
        canonical_name: "plot_figure",
        aliases: &["figure"],
        properties: PLOT_FIGURE_PROPERTIES,
        events: EV_PLOT_FIGURE,
        commands: &["set_title", "set_row_ratios", "set_column_ratios", "align_axes"],
    }
}

#[cfg(feature = "figure")]
fn parasite_plot_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::ParasitePlot,
        canonical_name: "parasite_plot",
        aliases: &["parasite"],
        properties: PARASITE_PLOT_PROPERTIES,
        events: EV_PARASITE_PLOT,
        commands: &["set_title", "clear_axes"],
    }
}

#[cfg(feature = "spatial3d")]
fn chart3d_capability() -> WidgetCapability {
    WidgetCapability {
        kind: WidgetKind::Chart3D,
        canonical_name: "chart3d",
        aliases: &["chart_3d"],
        properties: CHART3D_PROPERTIES,
        events: EV_CHART3D,
        commands: &[
            "set_title",
            "set_toolbar_visible",
            "clear_camera_controller",
            "reset_camera",
            "zoom_in",
            "zoom_out",
            "rotate_left",
            "rotate_right",
            "rotate_up",
            "rotate_down",
            "pan_left",
            "pan_right",
            "pan_up",
            "pan_down",
        ],
    }
}

fn create_line_chart(geometry: Rect, _text: &str) -> Box<dyn Widget> {
    let mut chart = LineChart::new(geometry);
    chart.set_data(vec![(0.0, 0.0), (1.0, 1.0), (2.0, 0.5), (3.0, 1.5)]);
    Box::new(chart)
}

fn create_bar_chart(geometry: Rect, _text: &str) -> Box<dyn Widget> {
    let mut chart = BarChart::new(geometry);
    chart.set_bars(vec![
        BarEntry::new("A", 3.0),
        BarEntry::new("B", 5.0),
        BarEntry::new("C", 2.0),
        BarEntry::new("D", 4.0),
    ]);
    Box::new(chart)
}

fn create_pie_chart(geometry: Rect, _text: &str) -> Box<dyn Widget> {
    let mut chart = PieChart::new(geometry);
    chart.set_slices(vec![
        PieSlice::new("A", 30.0, Color::rgb(66, 133, 244)),
        PieSlice::new("B", 50.0, Color::rgb(219, 68, 55)),
        PieSlice::new("C", 20.0, Color::rgb(244, 180, 0)),
    ]);
    Box::new(chart)
}

fn create_sparkline(geometry: Rect, _text: &str) -> Box<dyn Widget> {
    let mut sparkline = Sparkline::new(geometry);
    sparkline.set_data(vec![3.0, 1.0, 4.0, 1.0, 5.0, 9.0, 2.0, 6.0]);
    Box::new(sparkline)
}

fn create_radar_chart(geometry: Rect, _text: &str) -> Box<dyn Widget> {
    let mut chart = RadarChart::new(geometry);
    let _ =
        chart.set_axes(vec!["A".to_string(), "B".to_string(), "C".to_string(), "D".to_string()]);
    chart.set_series(vec![vec![3.0, 4.0, 2.0, 5.0]]);
    Box::new(chart)
}

fn create_heatmap(geometry: Rect, _text: &str) -> Box<dyn Widget> {
    let mut heatmap = Heatmap::new(geometry);
    let rows = vec!["R1".to_string(), "R2".to_string(), "R3".to_string()];
    let columns = vec!["C1".to_string(), "C2".to_string(), "C3".to_string(), "C4".to_string()];
    let values = vec![
        vec![
            HeatmapCell::new(1.0),
            HeatmapCell::new(3.0),
            HeatmapCell::new(6.0),
            HeatmapCell::new(9.0),
        ],
        vec![
            HeatmapCell::new(4.0),
            HeatmapCell::new(7.0),
            HeatmapCell::new(2.0),
            HeatmapCell::new(5.0),
        ],
        vec![
            HeatmapCell::new(8.0),
            HeatmapCell::new(2.0),
            HeatmapCell::new(5.0),
            HeatmapCell::new(3.0),
        ],
    ];
    heatmap.set_data(rows, columns, values);
    Box::new(heatmap)
}

fn create_mini_chart(geometry: Rect, _text: &str) -> Box<dyn Widget> {
    Box::new(MiniChart::new(geometry))
}

fn create_chart(geometry: Rect, _text: &str) -> Box<dyn Widget> {
    let mut chart = ChartWidget::new(geometry);
    chart.set_labels(vec!["A".to_string(), "B".to_string(), "C".to_string(), "D".to_string()]);
    chart.set_series(vec![vec![1.0, 3.0, 2.0, 4.0]]);
    Box::new(chart)
}

fn create_chart_crosshair(geometry: Rect, _text: &str) -> Box<dyn Widget> {
    Box::new(ChartCrosshair::new(geometry))
}

fn create_chart_reference_line(geometry: Rect, _text: &str) -> Box<dyn Widget> {
    Box::new(ChartReferenceLine::new(geometry))
}

fn create_axis_picker(geometry: Rect, _text: &str) -> Box<dyn Widget> {
    Box::new(AxisPicker::new(geometry))
}

fn create_gauge(geometry: Rect, _text: &str) -> Box<dyn Widget> {
    Box::new(Gauge::new(geometry))
}

fn create_dial(geometry: Rect, _text: &str) -> Box<dyn Widget> {
    Box::new(Dial::new(geometry))
}

#[cfg(feature = "meter")]
fn create_range_gauge(geometry: Rect, _text: &str) -> Box<dyn Widget> {
    Box::new(RangeGauge::new(geometry))
}

#[cfg(feature = "meter")]
fn create_compass_rose(geometry: Rect, _text: &str) -> Box<dyn Widget> {
    Box::new(CompassRose::new(geometry))
}

#[cfg(feature = "meter")]
fn create_dial_needle(geometry: Rect, _text: &str) -> Box<dyn Widget> {
    Box::new(DialNeedle::new(geometry))
}

fn create_plot_legend(geometry: Rect, _text: &str) -> Box<dyn Widget> {
    Box::new(PlotLegendControl::new(geometry))
}

#[cfg(feature = "figure")]
fn create_scale_widget(geometry: Rect, _text: &str) -> Box<dyn Widget> {
    Box::new(ScaleWidgetControl::new(geometry))
}

#[cfg(feature = "figure")]
fn create_scale_display(geometry: Rect, _text: &str) -> Box<dyn Widget> {
    Box::new(ScaleDisplayControl::new(geometry))
}

#[cfg(feature = "meter")]
fn create_scale_slider(geometry: Rect, _text: &str) -> Box<dyn Widget> {
    Box::new(crate::meter::ScaleSlider::new(geometry))
}

#[cfg(feature = "meter")]
fn create_rotary_wheel(geometry: Rect, _text: &str) -> Box<dyn Widget> {
    Box::new(crate::meter::RotaryWheel::new(geometry))
}

#[cfg(feature = "meter")]
fn create_knob(geometry: Rect, _text: &str) -> Box<dyn Widget> {
    Box::new(crate::meter::Knob::new(geometry))
}

#[cfg(feature = "meter")]
fn create_counter(geometry: Rect, _text: &str) -> Box<dyn Widget> {
    Box::new(crate::meter::Counter::new(geometry))
}

#[cfg(feature = "meter")]
fn create_thermometer(geometry: Rect, _text: &str) -> Box<dyn Widget> {
    Box::new(crate::meter::Thermometer::new(geometry))
}

fn create_plot2d(geometry: Rect, text: &str) -> Box<dyn Widget> {
    let mut widget = crate::engine::Plot2D::new(geometry);
    if !text.is_empty() {
        widget.set_title(text);
    }
    Box::new(widget)
}

#[cfg(feature = "polar")]
fn create_polar_chart(geometry: Rect, text: &str) -> Box<dyn Widget> {
    let mut widget = crate::polar::PolarChart::new(geometry);
    if !text.is_empty() {
        widget.set_title(text);
    }
    Box::new(widget)
}

#[cfg(feature = "figure")]
fn create_plot_figure(geometry: Rect, text: &str) -> Box<dyn Widget> {
    let mut widget = crate::figure::PlotFigure::new(geometry);
    if !text.is_empty() {
        widget.set_title(text);
    }
    Box::new(widget)
}

#[cfg(feature = "figure")]
fn create_parasite_plot(geometry: Rect, _text: &str) -> Box<dyn Widget> {
    Box::new(crate::figure::ParasitePlot::new(geometry))
}

#[cfg(feature = "spatial3d")]
fn create_chart3d(geometry: Rect, _text: &str) -> Box<dyn Widget> {
    Box::new(crate::spatial3d::Chart3D::new(geometry))
}

fn generic_property_default(
    properties: Option<&[PropertySchema]>,
    property: &str,
) -> Option<CapabilityValue> {
    let schema = properties?.iter().find(|schema| schema.name == property)?;
    Some(match schema.value_kind {
        rust_widgets::widget::capability::PropertyValueKind::Bool => CapabilityValue::Bool(false),
        rust_widgets::widget::capability::PropertyValueKind::Int => CapabilityValue::Int(0),
        rust_widgets::widget::capability::PropertyValueKind::UInt => CapabilityValue::UInt(0),
        rust_widgets::widget::capability::PropertyValueKind::Float
        | rust_widgets::widget::capability::PropertyValueKind::Number => {
            CapabilityValue::Float(0.0)
        }
        rust_widgets::widget::capability::PropertyValueKind::String => {
            CapabilityValue::String(String::new())
        }
        rust_widgets::widget::capability::PropertyValueKind::Enum => CapabilityValue::String(
            schema.accepted_tokens.first().copied().unwrap_or("").to_string(),
        ),
        rust_widgets::widget::capability::PropertyValueKind::Color => {
            CapabilityValue::Color(Color::rgb(0, 0, 0))
        }
        rust_widgets::widget::capability::PropertyValueKind::Rect => {
            CapabilityValue::Rect(Rect::new(0, 0, 0, 0))
        }
        rust_widgets::widget::capability::PropertyValueKind::IconSpec => return None,
        rust_widgets::widget::capability::PropertyValueKind::Records => {
            let record_schema = schema.record_schema?;
            CapabilityValue::Records(rust_widgets::widget::capability::RecordList::new(
                record_schema,
            ))
        }
        rust_widgets::widget::capability::PropertyValueKind::StringList
        | rust_widgets::widget::capability::PropertyValueKind::NumberList
        | rust_widgets::widget::capability::PropertyValueKind::ColorList => {
            CapabilityValue::Tuple(Vec::new())
        }
    })
}

macro_rules! define_defaults {
    ($fn_name:ident, $canonical:literal) => {
        fn $fn_name(property: &str) -> Option<CapabilityValue> {
            default_property_value($canonical, property)
                .or_else(|| generic_property_default(property_schemas($canonical), property))
        }
    };
}

define_defaults!(line_chart_defaults, "line_chart");
define_defaults!(bar_chart_defaults, "bar_chart");
define_defaults!(pie_chart_defaults, "pie_chart");
define_defaults!(sparkline_defaults, "sparkline");
define_defaults!(radar_chart_defaults, "radar_chart");
define_defaults!(heatmap_defaults, "heatmap");
define_defaults!(mini_chart_defaults, "mini_chart");
define_defaults!(chart_defaults, "chart");
define_defaults!(chart_crosshair_defaults, "chart_crosshair");
define_defaults!(chart_reference_line_defaults, "chart_reference_line");
define_defaults!(axis_picker_defaults, "axis_picker");
define_defaults!(gauge_defaults, "gauge");
define_defaults!(dial_defaults, "dial");
#[cfg(feature = "meter")]
define_defaults!(range_gauge_defaults, "range_gauge");
#[cfg(feature = "meter")]
define_defaults!(compass_rose_defaults, "compass_rose");
#[cfg(feature = "meter")]
define_defaults!(dial_needle_defaults, "dial_needle");
define_defaults!(plot_legend_defaults, "plot_legend");
#[cfg(feature = "figure")]
define_defaults!(scale_widget_defaults, "scale_widget");
#[cfg(feature = "figure")]
define_defaults!(scale_display_defaults, "scale_display");
define_defaults!(plot2d_defaults, "plot2d");
#[cfg(feature = "meter")]
define_defaults!(scale_slider_defaults, "scale_slider");
#[cfg(feature = "meter")]
define_defaults!(rotary_wheel_defaults, "rotary_wheel");
#[cfg(feature = "meter")]
define_defaults!(knob_defaults, "knob");
#[cfg(feature = "meter")]
define_defaults!(counter_defaults, "counter");
#[cfg(feature = "meter")]
define_defaults!(thermometer_defaults, "thermometer");
#[cfg(feature = "polar")]
define_defaults!(polar_chart_defaults, "polar_chart");
#[cfg(feature = "figure")]
define_defaults!(plot_figure_defaults, "plot_figure");
#[cfg(feature = "figure")]
define_defaults!(parasite_plot_defaults, "parasite_plot");
#[cfg(feature = "spatial3d")]
define_defaults!(chart3d_defaults, "chart3d");

fn defaults_for(canonical_name: &str) -> Option<fn(&str) -> Option<CapabilityValue>> {
    match canonical_name {
        "line_chart" => Some(line_chart_defaults),
        "bar_chart" => Some(bar_chart_defaults),
        "pie_chart" => Some(pie_chart_defaults),
        "sparkline" => Some(sparkline_defaults),
        "radar_chart" => Some(radar_chart_defaults),
        "heatmap" => Some(heatmap_defaults),
        "mini_chart" => Some(mini_chart_defaults),
        "chart" => Some(chart_defaults),
        "chart_crosshair" => Some(chart_crosshair_defaults),
        "chart_reference_line" => Some(chart_reference_line_defaults),
        "axis_picker" => Some(axis_picker_defaults),
        "gauge" => Some(gauge_defaults),
        "dial" => Some(dial_defaults),
        "plot2d" => Some(plot2d_defaults),
        "plot_legend" => Some(plot_legend_defaults),
        #[cfg(feature = "meter")]
        "range_gauge" => Some(range_gauge_defaults),
        #[cfg(feature = "meter")]
        "compass_rose" => Some(compass_rose_defaults),
        #[cfg(feature = "meter")]
        "dial_needle" => Some(dial_needle_defaults),
        #[cfg(feature = "figure")]
        "scale_widget" => Some(scale_widget_defaults),
        #[cfg(feature = "figure")]
        "scale_display" => Some(scale_display_defaults),
        #[cfg(feature = "meter")]
        "scale_slider" => Some(scale_slider_defaults),
        #[cfg(feature = "meter")]
        "rotary_wheel" => Some(rotary_wheel_defaults),
        #[cfg(feature = "meter")]
        "knob" => Some(knob_defaults),
        #[cfg(feature = "meter")]
        "counter" => Some(counter_defaults),
        #[cfg(feature = "meter")]
        "thermometer" => Some(thermometer_defaults),
        #[cfg(feature = "polar")]
        "polar_chart" => Some(polar_chart_defaults),
        #[cfg(feature = "figure")]
        "plot_figure" => Some(plot_figure_defaults),
        #[cfg(feature = "figure")]
        "parasite_plot" => Some(parasite_plot_defaults),
        #[cfg(feature = "spatial3d")]
        "chart3d" => Some(chart3d_defaults),
        _ => None,
    }
}

/// Installs every enabled plot capability and constructor into `factory`.
pub fn install(factory: &mut WidgetFactory) -> Result<(), RegistrationError> {
    // Feature-gated rows below extend this list; a build with none of those features leaves
    // it unmodified.
    #[allow(unused_mut)]
    let mut rows = vec![
        PlotRow { capability: line_chart_capability, ctor: create_line_chart },
        PlotRow { capability: bar_chart_capability, ctor: create_bar_chart },
        PlotRow { capability: pie_chart_capability, ctor: create_pie_chart },
        PlotRow { capability: sparkline_capability, ctor: create_sparkline },
        PlotRow { capability: radar_chart_capability, ctor: create_radar_chart },
        PlotRow { capability: heatmap_capability, ctor: create_heatmap },
        PlotRow { capability: mini_chart_capability, ctor: create_mini_chart },
        PlotRow { capability: chart_capability, ctor: create_chart },
        PlotRow { capability: chart_crosshair_capability, ctor: create_chart_crosshair },
        PlotRow { capability: chart_reference_line_capability, ctor: create_chart_reference_line },
        PlotRow { capability: axis_picker_capability, ctor: create_axis_picker },
        PlotRow { capability: gauge_capability, ctor: create_gauge },
        PlotRow { capability: dial_capability, ctor: create_dial },
        PlotRow { capability: plot_legend_capability, ctor: create_plot_legend },
        PlotRow { capability: plot2d_capability, ctor: create_plot2d },
    ];
    #[cfg(feature = "meter")]
    rows.extend([
        PlotRow { capability: range_gauge_capability, ctor: create_range_gauge },
        PlotRow { capability: compass_rose_capability, ctor: create_compass_rose },
        PlotRow { capability: dial_needle_capability, ctor: create_dial_needle },
        PlotRow { capability: scale_slider_capability, ctor: create_scale_slider },
        PlotRow { capability: rotary_wheel_capability, ctor: create_rotary_wheel },
        PlotRow { capability: knob_capability, ctor: create_knob },
        PlotRow { capability: counter_capability, ctor: create_counter },
        PlotRow { capability: thermometer_capability, ctor: create_thermometer },
    ]);
    #[cfg(feature = "polar")]
    rows.push(PlotRow { capability: polar_chart_capability, ctor: create_polar_chart });
    #[cfg(feature = "figure")]
    rows.extend([
        PlotRow { capability: plot_figure_capability, ctor: create_plot_figure },
        PlotRow { capability: parasite_plot_capability, ctor: create_parasite_plot },
        PlotRow { capability: scale_widget_capability, ctor: create_scale_widget },
        PlotRow { capability: scale_display_capability, ctor: create_scale_display },
    ]);
    #[cfg(feature = "spatial3d")]
    rows.push(PlotRow { capability: chart3d_capability, ctor: create_chart3d });
    for row in rows {
        let capability = (row.capability)();
        let name = capability.canonical_name;
        factory.try_register(capability, row.ctor)?;
        if let Some(defaults) = defaults_for(name) {
            factory.register_property_defaults(name, defaults);
        }
    }
    Ok(())
}

/// Default values for the migrated and new controls, used by manifest export.
pub fn default_property_value(canonical_name: &str, property: &str) -> Option<CapabilityValue> {
    match (canonical_name, property) {
        ("line_chart", "data") | ("bar_chart", "data") | ("sparkline", "data") => {
            Some(CapabilityValue::Tuple(Vec::new()))
        }
        ("chart", "data") | ("chart", "labels") | ("chart", "series_names") => {
            Some(CapabilityValue::Tuple(Vec::new()))
        }
        ("chart", "show_legend") => Some(CapabilityValue::Bool(false)),
        ("chart", "show_tooltip") => Some(CapabilityValue::Bool(false)),
        ("line_chart", "stroke_width") => Some(CapabilityValue::Float(2.0)),
        ("line_chart", "line_color") => Some(CapabilityValue::Color(Color::rgb(31, 119, 180))),
        ("line_chart", "fill_color") => Some(CapabilityValue::Color(Color::rgba(31, 119, 180, 96))),
        ("line_chart", "show_labels") | ("line_chart", "show_legend") => {
            Some(CapabilityValue::Bool(true))
        }
        ("sparkline", "stroke_width") => Some(CapabilityValue::Float(1.5)),
        ("bar_chart", "bar_spacing") => Some(CapabilityValue::Float(0.2)),
        ("bar_chart", "bar_color") => Some(CapabilityValue::Color(Color::rgb(31, 119, 180))),
        ("bar_chart", "show_grid") | ("bar_chart", "show_legend") => {
            Some(CapabilityValue::Bool(true))
        }
        ("bar_chart", "show_values") => Some(CapabilityValue::Bool(false)),
        ("pie_chart", "values") | ("pie_chart", "labels") => {
            Some(CapabilityValue::Tuple(Vec::new()))
        }
        ("pie_chart", "donut") => Some(CapabilityValue::Bool(false)),
        ("heatmap", "values") | ("heatmap", "row_labels") | ("heatmap", "column_labels") => {
            Some(CapabilityValue::Tuple(Vec::new()))
        }
        ("radar_chart", "axes") | ("radar_chart", "series") | ("radar_chart", "series_names") => {
            Some(CapabilityValue::Tuple(Vec::new()))
        }
        ("mini_chart", "data") => {
            Some(CapabilityValue::Records(rust_widgets::widget::capability::RecordList::new(
                &crate::items::mini_chart::MINI_CHART_DATA_SCHEMA,
            )))
        }
        ("mini_chart", "min_value") => Some(CapabilityValue::UInt(0)),
        ("mini_chart", "max_value") => Some(CapabilityValue::UInt(100)),
        ("mini_chart", "chart_type") => Some(CapabilityValue::String("line".to_string())),
        ("gauge", "maximum") => Some(CapabilityValue::Float(100.0)),
        ("gauge", "value") | ("gauge", "minimum") => Some(CapabilityValue::Float(0.0)),
        ("dial", "minimum") => Some(CapabilityValue::Int(0)),
        ("dial", "maximum") => Some(CapabilityValue::Int(99)),
        ("dial", "value") => Some(CapabilityValue::Int(0)),
        ("dial", "origin") | ("dial", "scale_start") => Some(CapabilityValue::Float(135.0)),
        ("dial", "scale_end") => Some(CapabilityValue::Float(405.0)),
        ("scale_slider", "groove") => Some(CapabilityValue::Bool(true)),
        ("rotary_wheel", "total_angle") | ("knob", "total_angle") => {
            Some(CapabilityValue::Float(std::f64::consts::PI * 1.5))
        }
        ("rotary_wheel", "mass") => Some(CapabilityValue::Float(0.0)),
        ("knob", "marker_style") => Some(CapabilityValue::String("tick".to_string())),
        ("counter", "decrement_step") | ("counter", "increment_step") => {
            Some(CapabilityValue::UInt(1))
        }
        ("thermometer", "pipe_width") => Some(CapabilityValue::UInt(0)),
        ("thermometer", "border_width") => Some(CapabilityValue::UInt(1)),
        ("thermometer", "alarm_color") => Some(CapabilityValue::Null),
        ("plot2d", "title") | ("polar_chart", "title") | ("plot_figure", "title") => {
            Some(CapabilityValue::String("Plot".to_string()))
        }
        ("line_chart", "title") | ("bar_chart", "title") => {
            Some(CapabilityValue::String(String::new()))
        }
        ("line_chart", "x_axis_label") | ("line_chart", "y_axis_label") => {
            Some(CapabilityValue::String(String::new()))
        }
        ("bar_chart", "x_axis_label") | ("bar_chart", "y_axis_label") => {
            Some(CapabilityValue::String(String::new()))
        }
        ("plot2d", "x_label") => Some(CapabilityValue::String("x".to_string())),
        ("plot2d", "y_label") => Some(CapabilityValue::String("y".to_string())),
        ("plot2d", "show_axes") | ("plot2d", "legend_visible") => Some(CapabilityValue::Bool(true)),

        ("plot2d", "x_min") => Some(CapabilityValue::Float(0.0)),
        ("plot2d", "y_min") => Some(CapabilityValue::Float(0.0)),
        ("plot2d", "x_max") | ("plot2d", "y_max") => Some(CapabilityValue::Float(1.0)),
        ("plot2d", "x_tick_count") | ("plot2d", "y_tick_count") => Some(CapabilityValue::UInt(5)),
        ("plot2d", "x_axis_kind") | ("plot2d", "y_axis_kind") => {
            Some(CapabilityValue::String("linear".to_string()))
        }
        ("polar_chart", "radial_min") | ("polar_chart", "angular_min") => {
            Some(CapabilityValue::Float(0.0))
        }
        ("polar_chart", "radial_max") => Some(CapabilityValue::Float(1.0)),
        ("polar_chart", "angular_max") => Some(CapabilityValue::Float(std::f64::consts::PI * 2.0)),
        ("polar_chart", "radial_ticks") => Some(CapabilityValue::UInt(4)),
        ("polar_chart", "angular_ticks") => Some(CapabilityValue::UInt(8)),
        ("polar_chart", "margin") => Some(CapabilityValue::Float(12.0)),
        ("plot_figure", "row_ratios") | ("plot_figure", "column_ratios") => {
            Some(CapabilityValue::Tuple(Vec::new()))
        }
        ("parasite_plot", "title") => Some(CapabilityValue::String(String::new())),
        ("chart3d", "title") => Some(CapabilityValue::String(String::new())),
        ("chart3d", "toolbar_visible") => Some(CapabilityValue::Bool(true)),
        ("range_gauge", "maximum") => Some(CapabilityValue::Float(100.0)),
        ("range_gauge", "value") | ("range_gauge", "minimum") => Some(CapabilityValue::Float(0.0)),
        ("compass_rose", "style") => Some(CapabilityValue::String("circle".to_string())),
        ("compass_rose", "rays") => Some(CapabilityValue::UInt(8)),
        ("compass_rose", "size_ratio") => Some(CapabilityValue::Float(0.85)),
        ("compass_rose", "step") => Some(CapabilityValue::Float(5.0)),
        ("compass_rose", "heading") => Some(CapabilityValue::Float(0.0)),
        ("dial_needle", "style") => Some(CapabilityValue::String("simple".to_string())),
        ("dial_needle", "width") => Some(CapabilityValue::UInt(2)),
        ("dial_needle", "hub_radius") => Some(CapabilityValue::UInt(4)),
        ("dial_needle", "length") => Some(CapabilityValue::Float(0.72)),
        ("dial_needle", "step") => Some(CapabilityValue::Float(0.05)),
        ("dial_needle", "fraction") => Some(CapabilityValue::Float(0.0)),
        ("plot_legend", "position") => Some(CapabilityValue::String("top_right".to_string())),
        ("scale_widget", "title") => Some(CapabilityValue::String("Scale".to_string())),
        ("scale_widget", "side") => Some(CapabilityValue::String("left".to_string())),
        ("scale_widget", "minimum") | ("scale_widget", "maximum") => {
            Some(CapabilityValue::Float(0.0))
        }
        ("scale_widget", "tick_count") => Some(CapabilityValue::UInt(5)),
        ("chart3d", "item_count") | ("chart3d", "frame_count") => Some(CapabilityValue::UInt(0)),
        (_, "enabled") => Some(CapabilityValue::Bool(true)),
        (_, "visible") => Some(CapabilityValue::Bool(true)),
        _ => None,
    }
}

/// Names of every capability function exported for schema inspection.
pub fn capability_names() -> Vec<&'static str> {
    vec![
        "line_chart",
        "bar_chart",
        "pie_chart",
        "sparkline",
        "radar_chart",
        "heatmap",
        "mini_chart",
        "chart",
        "chart_crosshair",
        "chart_reference_line",
        "axis_picker",
        "gauge",
        "dial",
        "plot_legend",
        "plot2d",
        #[cfg(feature = "meter")]
        "range_gauge",
        #[cfg(feature = "meter")]
        "compass_rose",
        #[cfg(feature = "meter")]
        "dial_needle",
        #[cfg(feature = "figure")]
        "scale_widget",
        #[cfg(feature = "figure")]
        "scale_display",
    ]
}

/// Property schema accessor used by the schema-export example.
pub fn property_schemas(canonical_name: &str) -> Option<&'static [PropertySchema]> {
    match canonical_name {
        "line_chart" => Some(LINE_CHART_PROPERTIES),
        "bar_chart" => Some(BAR_CHART_PROPERTIES),
        "pie_chart" => Some(PIE_CHART_PROPERTIES),
        "sparkline" => Some(SPARKLINE_PROPERTIES),
        "radar_chart" => Some(RADAR_CHART_PROPERTIES),
        "heatmap" => Some(HEATMAP_PROPERTIES),
        "mini_chart" => Some(MINI_CHART_PROPERTIES),
        "chart" => Some(CHART_PROPERTIES),
        "chart_crosshair" => Some(CHART_CROSSHAIR_PROPERTIES),
        "chart_reference_line" => Some(CHART_REFERENCE_LINE_PROPERTIES),
        "axis_picker" => Some(AXIS_PICKER_PROPERTIES),
        "gauge" => Some(GAUGE_PROPERTIES),
        "dial" => Some(DIAL_PROPERTIES),
        "plot2d" => Some(PLOT2D_PROPERTIES),
        "plot_legend" => Some(PLOT_LEGEND_PROPERTIES),
        #[cfg(feature = "meter")]
        "range_gauge" => Some(RANGE_GAUGE_PROPERTIES),
        #[cfg(feature = "meter")]
        "compass_rose" => Some(COMPASS_ROSE_PROPERTIES),
        #[cfg(feature = "meter")]
        "dial_needle" => Some(DIAL_NEEDLE_PROPERTIES),
        #[cfg(feature = "figure")]
        "scale_widget" => Some(SCALE_WIDGET_PROPERTIES),
        #[cfg(feature = "figure")]
        "scale_display" => Some(SCALE_DISPLAY_PROPERTIES),
        #[cfg(feature = "meter")]
        "scale_slider" => Some(SCALE_SLIDER_PROPERTIES),
        #[cfg(feature = "meter")]
        "rotary_wheel" => Some(ROTARY_WHEEL_PROPERTIES),
        #[cfg(feature = "meter")]
        "knob" => Some(KNOB_PROPERTIES),
        #[cfg(feature = "meter")]
        "counter" => Some(COUNTER_PROPERTIES),
        #[cfg(feature = "meter")]
        "thermometer" => Some(THERMOMETER_PROPERTIES),
        #[cfg(feature = "polar")]
        "polar_chart" => Some(POLAR_CHART_PROPERTIES),
        #[cfg(feature = "figure")]
        "plot_figure" => Some(PLOT_FIGURE_PROPERTIES),
        #[cfg(feature = "figure")]
        "parasite_plot" => Some(PARASITE_PLOT_PROPERTIES),
        #[cfg(feature = "spatial3d")]
        "chart3d" => Some(CHART3D_PROPERTIES),
        _ => None,
    }
}

/// Event schema accessor used by the schema-export example.
pub fn event_schemas(canonical_name: &str) -> Option<&'static [EventSchema]> {
    match canonical_name {
        "line_chart" => Some(EV_LINE_CHART),
        "bar_chart" => Some(EV_BAR_CHART),
        "pie_chart" => Some(EV_PIE_CHART),
        "sparkline" => Some(EV_SPARKLINE),
        "radar_chart" => Some(EV_RADAR_CHART),
        "heatmap" => Some(EV_HEATMAP),
        "mini_chart" => Some(EV_MINI_CHART),
        #[cfg(feature = "polar")]
        "polar_chart" => Some(EV_POLAR_CHART),
        #[cfg(feature = "figure")]
        "plot_figure" => Some(EV_PLOT_FIGURE),
        #[cfg(feature = "figure")]
        "parasite_plot" => Some(EV_PARASITE_PLOT),
        #[cfg(feature = "spatial3d")]
        "chart3d" => Some(EV_CHART3D),
        "plot2d" => Some(EV_PLOT2D),
        "chart" => Some(EV_CHART),
        "chart_crosshair" => Some(EV_CHART_CROSSHAIR),
        "chart_reference_line" => Some(EV_CHART_REFERENCE_LINE),
        "axis_picker" => Some(EV_AXIS_PICKER),
        "gauge" => Some(EV_GAUGE),
        "dial" => Some(EV_DIAL),
        "plot_legend" => Some(EV_PLOT_LEGEND),
        #[cfg(feature = "meter")]
        "range_gauge" => Some(EV_RANGE_GAUGE),
        #[cfg(feature = "meter")]
        "compass_rose" => Some(EV_COMPASS_ROSE),
        #[cfg(feature = "meter")]
        "dial_needle" => Some(EV_DIAL_NEEDLE),
        #[cfg(feature = "figure")]
        "scale_widget" => Some(EV_SCALE_WIDGET),
        #[cfg(feature = "figure")]
        "scale_display" => Some(EV_SCALE_DISPLAY),
        #[cfg(feature = "meter")]
        "scale_slider" => Some(EV_SCALE_SLIDER),
        #[cfg(feature = "meter")]
        "rotary_wheel" => Some(EV_ROTARY_WHEEL),
        #[cfg(feature = "meter")]
        "knob" => Some(EV_KNOB),
        #[cfg(feature = "meter")]
        "counter" => Some(EV_COUNTER),
        #[cfg(feature = "meter")]
        "thermometer" => Some(EV_THERMOMETER),
        _ => None,
    }
}
