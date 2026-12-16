// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Integration probe for the container-level interaction wiring (W9-07 / W9-24).

#![cfg(all(feature = "charts", feature = "interact", device_profile))]

use rust_widgets::core::{Point, Rect};
use rust_widgets::event::{Event, EventHandler};
use rust_widgets_plots::base::Interval;
use rust_widgets_plots::engine::plot2d::PlotAxis;
use rust_widgets_plots::engine::plot2d_widget::Plot2D;
use rust_widgets_plots::interact::PlotInteractions;
use rust_widgets_plots::items::CurveItem;

#[test]
fn plot2d_widget_zoom_and_pan_change_the_axis_ranges() {
    let mut widget = Plot2D::new(Rect::new(0, 0, 240, 160));
    widget.set_x_axis(PlotAxis::new("x", Interval::new(0.0, 10.0)));
    widget.set_y_axis(PlotAxis::new("y", Interval::new(0.0, 10.0)));
    widget.model_mut().add_item(Box::new(CurveItem::new("signal", vec![(0.0, 0.0), (10.0, 5.0)])));
    widget.attach_interactions(PlotInteractions::new());

    let before = widget.view_bounds();
    widget.handle_event(&Event::Wheel { delta: Point::new(0, 1), modifiers: 0 });
    let after_zoom = widget.view_bounds();
    assert!(after_zoom.1 - after_zoom.0 < before.1 - before.0, "wheel zooms in");

    widget.handle_event(&Event::MousePress { pos: Point::new(120, 80), button: 1, modifiers: 0 });
    widget.handle_event(&Event::MouseMove { pos: Point::new(150, 80) });
    let after_pan = widget.view_bounds();
    assert_ne!(after_pan, after_zoom, "dragging pans the range");
    widget.handle_event(&Event::MouseRelease { pos: Point::new(150, 80), button: 1, modifiers: 0 });

    widget.handle_event(&Event::MouseDoubleClick {
        pos: Point::new(120, 80),
        button: 1,
        modifiers: 0,
    });
    assert_eq!(widget.view_bounds(), (0.0, 10.0, 0.0, 10.0));
}
