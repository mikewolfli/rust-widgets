// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Integration probe for container-level companion attachments (W9-09 / W9-24).

#![cfg(all(feature = "charts", device_profile))]

use rust_widgets::core::Rect;
use rust_widgets::widget::companions::{ChartDataTable, ChartTooltip, ZoomStrip};
use rust_widgets_plots::base::Interval;
use rust_widgets_plots::companions::AxisPicker;
use rust_widgets_plots::engine::chart_surface::ChartCrosshair;
use rust_widgets_plots::engine::legend::LegendModel;
use rust_widgets_plots::engine::legend::PlotLegendItem;
use rust_widgets_plots::engine::plot2d::PlotAxis;
use rust_widgets_plots::engine::plot2d_widget::Plot2D;
use rust_widgets_plots::items::CurveItem;

#[test]
fn plot2d_container_attaches_the_companion_set() {
    let mut widget = Plot2D::new(Rect::new(0, 0, 320, 200));
    widget.set_x_axis(PlotAxis::new("x", Interval::new(0.0, 10.0)));
    widget.set_y_axis(PlotAxis::new("y", Interval::new(0.0, 10.0)));
    widget.model_mut().add_item(Box::new(CurveItem::new("signal", vec![(0.0, 0.0), (10.0, 5.0)])));

    let mut table = ChartDataTable::new(Rect::new(0, 0, 240, 140));
    widget.attach_data_table(&mut table);
    assert!(widget.is_data_table_attached());
    assert_eq!(table.series_count(), 1);

    let mut strip = ZoomStrip::new(Rect::new(0, 0, 240, 28));
    widget.attach_zoom_strip(&mut strip);
    assert!(widget.is_zoom_strip_attached());
    strip.zoom_requested.emit(2.0);
    assert!(widget.poll_zoom_strip());
    assert!((widget.model().x_axis().range.width() - 5.0).abs() < 1e-9);

    let mut picker = AxisPicker::new(Rect::new(0, 0, 200, 80));
    widget.attach_axis_picker(&mut picker);
    assert!(widget.is_axis_picker_attached());
    assert_eq!(picker.series_names(), ["signal"]);

    let mut legend = PlotLegendItem::new(LegendModel::new());
    legend.set_interactive(true);
    legend.set_draggable(true);
    widget.attach_legend(legend);
    assert!(widget.is_legend_attached());

    widget.attach_crosshair(ChartCrosshair::new(Rect::new(0, 0, 320, 200)));
    assert!(widget.is_crosshair_attached());
    widget.attach_tooltip(ChartTooltip::new(Rect::new(0, 0, 320, 200)));
    assert!(widget.is_tooltip_attached());

    widget.detach_data_table();
    widget.detach_zoom_strip();
    widget.detach_axis_picker();
    widget.detach_legend();
    widget.detach_crosshair();
    widget.detach_tooltip();
    assert!(!widget.is_data_table_attached());
    assert!(!widget.is_zoom_strip_attached());
    assert!(!widget.is_axis_picker_attached());
    assert!(!widget.is_legend_attached());
    assert!(!widget.is_crosshair_attached());
    assert!(!widget.is_tooltip_attached());
}
