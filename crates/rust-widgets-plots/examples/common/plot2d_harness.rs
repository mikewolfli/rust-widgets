//! Shared Plot2D companion wiring for the 2D plot demos.
//!
//! Attaches the container-level companion family used by `Plot2D`, wires every public signal to
//! an event log sink, and drives a scripted sequence of pointer, wheel and companion events so
//! the exported SVG and event panel show live interaction rather than a static picture.

use std::sync::Arc;

use rust_widgets::core::{Color, Point, Rect};
use rust_widgets::event::{Event, EventHandler};
use rust_widgets::widget::companions::{ChartDataTable, ChartTooltip, ZoomStrip};
use rust_widgets_plots::companions::{AxisEdge, AxisPicker};
use rust_widgets_plots::engine::chart_surface::ChartCrosshair;
use rust_widgets_plots::engine::legend::{LegendModel, PlotLegendItem};
use rust_widgets_plots::engine::mapper::PointMapper;
use rust_widgets_plots::engine::Plot2D;
#[cfg(feature = "interact")]
use rust_widgets_plots::interact::{PickerShape, PlotInteractions, PlotPicker, ZoomStackTool};
#[cfg(feature = "interact")]
use rust_widgets_plots::items::DragPointAnnotation;

use super::event_log::{event_sink, record_event, snapshot, EventSink};

fn connect_plot_signals(plot: &mut Plot2D, events: &EventSink) {
    let sink = Arc::clone(events);
    plot.view_changed.connect(move |bounds| {
        let (x0, x1, y0, y1) = *bounds;
        record_event(&sink, format!("view_changed: x=[{x0:.2}, {x1:.2}] y=[{y0:.2}, {y1:.2}]"));
    });
    let sink = Arc::clone(events);
    plot.item_hovered.connect(move |index| {
        record_event(&sink, format!("item_hovered: {}", *index));
    });
    let sink = Arc::clone(events);
    plot.item_clicked.connect(move |index| {
        record_event(&sink, format!("item_clicked: {}", *index));
    });
}

fn connect_table(table: &mut ChartDataTable, events: &EventSink) {
    let sink = Arc::clone(events);
    table.series_toggled.connect(move |index| {
        record_event(&sink, format!("data_table.series_toggled: {}", *index));
    });
}

fn connect_strip(strip: &mut ZoomStrip, events: &EventSink) {
    let sink = Arc::clone(events);
    strip.zoom_requested.connect(move |level| {
        record_event(&sink, format!("zoom_strip.zoom_requested: {level:.2}"));
    });
    let sink = Arc::clone(events);
    strip.fit_requested.connect(move |_mode| {
        record_event(&sink, "zoom_strip.fit_requested".to_string());
    });
}

fn connect_picker(picker: &mut AxisPicker, events: &EventSink) {
    let sink = Arc::clone(events);
    picker.axis_assigned.connect(move |value| {
        let (series, edge) = *value;
        record_event(&sink, format!("axis_picker.axis_assigned: {series} -> {}", edge.as_str()));
    });
}

fn connect_legend(legend: &mut PlotLegendItem, events: &EventSink) {
    let sink = Arc::clone(events);
    legend.entry_toggled.connect(move |index| {
        record_event(&sink, format!("legend.entry_toggled: {}", *index));
    });
}

fn connect_crosshair(crosshair: &mut ChartCrosshair, events: &EventSink) {
    let sink = Arc::clone(events);
    crosshair.position_changed.connect(move |point| {
        record_event(&sink, format!("crosshair.position_changed: {},{}", point.x, point.y));
    });
    let sink = Arc::clone(events);
    crosshair.crosshair_moved.connect(move |value| {
        let detail = match *value {
            Some((x, y)) => format!("{x:.2},{y:.2}"),
            None => "hidden".to_string(),
        };
        record_event(&sink, format!("crosshair.crosshair_moved: {detail}"));
    });
}

fn connect_tooltip(tooltip: &mut ChartTooltip, events: &EventSink) {
    let sink = Arc::clone(events);
    tooltip.shown.connect(move || {
        record_event(&sink, "tooltip.shown".to_string());
    });
    let sink = Arc::clone(events);
    tooltip.hidden.connect(move || {
        record_event(&sink, "tooltip.hidden".to_string());
    });
}

/// Attaches the Plot2D companion family to `plot`, drives scripted events, and returns the log.
pub fn attach_and_drive(plot: &mut Plot2D, rect: Rect) -> Vec<String> {
    let events = event_sink();
    connect_plot_signals(plot, &events);

    let mut table =
        ChartDataTable::new(Rect::new(rect.x, rect.y + rect.height as i32 + 16, rect.width, 140));
    connect_table(&mut table, &events);
    plot.attach_data_table(&mut table);

    let mut strip = ZoomStrip::new(Rect::new(
        rect.x,
        rect.y + rect.height as i32 + 164,
        rect.width.min(260),
        28,
    ));
    connect_strip(&mut strip, &events);
    plot.attach_zoom_strip(&mut strip);

    let mut picker = AxisPicker::new(Rect::new(rect.x + rect.width as i32 + 16, rect.y, 220, 100));
    connect_picker(&mut picker, &events);
    plot.attach_axis_picker(&mut picker);

    let mut legend = PlotLegendItem::new(LegendModel::new());
    legend.set_interactive(true);
    legend.set_draggable(true);
    connect_legend(&mut legend, &events);
    plot.attach_legend(legend);

    let mut crosshair = ChartCrosshair::new(rect);
    connect_crosshair(&mut crosshair, &events);
    plot.attach_crosshair(crosshair);

    let mut tooltip = ChartTooltip::new(rect);
    connect_tooltip(&mut tooltip, &events);
    plot.attach_tooltip(tooltip);

    #[cfg(feature = "interact")]
    {
        let annotation = DragPointAnnotation::new(1.5, 60.0)
            .with_label("pin")
            .with_color(Color::rgb(214, 39, 40));
        let sink = Arc::clone(&events);
        annotation.position_changed.connect(move |position| {
            record_event(
                &sink,
                format!("annotation.position_changed: {:.2},{:.2}", position.0, position.1),
            );
        });
        plot.attach_interactions(
            PlotInteractions::new()
                .with_picker(PlotPicker::new(rect).with_shape(PickerShape::Cross))
                .with_zoom_stack(ZoomStackTool::new().with_max_depth(4))
                .with_drag_point_annotation(annotation),
        );
        record_event(
            &events,
            "interactions attached (picker=Cross, zoom_stack=4, drag_annotation=point)".to_string(),
        );
    }

    let layout = plot.model().layout_in(rect);
    let canvas = layout.canvas;
    let hover = Point::new(canvas.x + canvas.width as i32 / 2, canvas.y + canvas.height as i32 / 2);
    plot.handle_event(&Event::MouseMove { pos: hover });
    plot.handle_event(&Event::MousePress { pos: hover, button: 1, modifiers: 0 });
    plot.handle_event(&Event::MouseRelease { pos: hover, button: 1, modifiers: 0 });

    let mapper = PointMapper::new(canvas, plot.model().x_axis().range, plot.model().y_axis().range);
    if let Some((px, py)) = mapper.map(1.5, 60.0) {
        let start = Point::new(px.round() as i32, py.round() as i32);
        let moved = Point::new(start.x + 24, start.y - 12);
        plot.handle_event(&Event::MousePress { pos: start, button: 1, modifiers: 0 });
        plot.handle_event(&Event::MouseMove { pos: moved });
        plot.handle_event(&Event::MouseRelease { pos: moved, button: 1, modifiers: 0 });
    }

    let _ = table.toggle_series(0);
    plot.poll_data_table();

    let _ = picker.assign(0, AxisEdge::Right);
    plot.poll_axis_picker();

    strip.set_zoom(2.0);
    let _ = plot.poll_zoom_strip();

    if let Some(item) = plot.legend_item_mut() {
        let _ = item.toggle_entry(0);
    }
    let _ = plot.model_mut().sync_from_legend_item();

    plot.handle_event(&Event::Wheel { delta: Point::new(0, 1), modifiers: 0 });
    // A right press rolls the zoom stack back one step, logging the resulting view change.
    plot.handle_event(&Event::MousePress { pos: hover, button: 3, modifiers: 0 });

    snapshot(&events)
}
