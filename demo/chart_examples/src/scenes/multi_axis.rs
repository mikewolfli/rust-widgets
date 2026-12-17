// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Multi-axis example: curves and bars drawn inside a shared canvas surrounded by parasite axes.
//!
//! The [`ParasitePlot`] control owns the axis gutters; the demo-local [`MultiAxisPlot`] widget
//! composes it with the `Plot2D` model so items paint into the shared canvas while every axis
//! stays a real parasite axis that can be dragged.

use rust_widgets::core::{Rect, Size};
use rust_widgets::event::{Event, EventHandler};
use rust_widgets::render::RenderContext;
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};
use rust_widgets_plots::base::{Interval, SetSample};
use rust_widgets_plots::engine::adapter::ChartContextAdapter;
use rust_widgets_plots::engine::plot2d::{Plot2D as Plot2DModel, PlotAxis};
use rust_widgets_plots::engine::PlotLayoutConfig;
use rust_widgets_plots::figure::{ParasiteEdge, ParasitePlot};
use rust_widgets_plots::items::{CurveItem, MultiBarItem};

use super::common::{CHART_BLUE, CHART_ORANGE, CHART_PURPLE};

/// A composed multi-axis plot: `Plot2D` items inside a `ParasitePlot` canvas.
pub struct MultiAxisPlot {
    base: BaseWidget,
    parasite: ParasitePlot,
    plot: Plot2DModel,
}

fn build_plot() -> Plot2DModel {
    let mut plot = Plot2DModel::new();
    *plot.layout_config_mut() =
        PlotLayoutConfig::new().without_title().without_legend().without_axes();
    plot.set_show_title(false);
    plot.set_show_axes(false);
    plot.set_legend_visible(false);
    plot.set_title("");
    plot.set_x_axis(PlotAxis::new("X Axis", Interval::new(0.0, 10.0)).with_tick_count(5));
    plot.set_y_axis(PlotAxis::new("Y Axis", Interval::new(-1.5, 1.5)).with_tick_count(4));
    plot.set_grid_enabled(true);

    let mut bars = MultiBarItem::new("");
    bars.set_samples(
        (0..10)
            .map(|index| {
                let x = index as f64 + 0.5;
                let value = 0.35 + 0.85 * (0.6 * x + 0.4).sin().abs();
                SetSample::new(x, vec![value])
            })
            .collect(),
    );
    bars.set_group_width(0.82);
    bars.set_series_color(0, CHART_ORANGE.with_alpha(170));
    bars.set_baseline(0.0);
    plot.add_item(Box::new(bars));

    let signal: Vec<(f64, f64)> = (0..=200)
        .map(|index| {
            let x = index as f64 * 10.0 / 200.0;
            (x, 1.35 * (x * 0.62 + 0.1).sin())
        })
        .collect();
    let mut curve = CurveItem::new("", signal).with_color(CHART_BLUE);
    curve.set_line_width(2.0);
    plot.add_item(Box::new(curve));

    let fast: Vec<(f64, f64)> = (0..=400)
        .map(|index| {
            let x = index as f64 * 10.0 / 400.0;
            (x, 1.35 * (x * 3.6).sin())
        })
        .collect();
    let mut fast_curve = CurveItem::new("", fast).with_color(CHART_PURPLE);
    fast_curve.set_line_width(1.4);
    plot.add_item(Box::new(fast_curve));
    plot
}

/// Scene builder for the composed multi-axis plot.
pub fn build_multi_axis(rect: Rect) -> Box<dyn Widget> {
    Box::new(MultiAxisPlot::new(rect))
}

impl MultiAxisPlot {
    /// Creates the composed plot at `geometry`.
    pub fn new(geometry: Rect) -> Self {
        let mut parasite = ParasitePlot::new(geometry);
        parasite.model_mut().set_gutter_width(54);
        parasite.attach_axis_with_range(ParasiteEdge::Left, "Y1 Axis Left", -1.5, 1.5);
        parasite.attach_axis_with_range(ParasiteEdge::Left, "Y2 Axis Left", 0.0, 1000.0);
        parasite.attach_axis_with_range(ParasiteEdge::Left, "Y3 Axis Left", -50.0, 50.0);
        parasite.attach_axis_with_range(ParasiteEdge::Right, "Y1 Axis Right", 0.0, 100.0);
        parasite.attach_axis_with_range(ParasiteEdge::Right, "Y2 Right Axis", 0.0, 1000.0);
        parasite.attach_axis_with_range(ParasiteEdge::Right, "Y3 Right Axis", -100.0, 100.0);
        parasite.attach_axis_with_range(ParasiteEdge::Top, "X1 Axis Top", 0.0, 1000.0);
        parasite.attach_axis_with_range(ParasiteEdge::Top, "X2 Top Axis", 0.0, 1000.0);
        parasite.attach_axis_with_range(ParasiteEdge::Bottom, "X1 Axis Bottom", 0.0, 10.0);
        parasite.attach_axis_with_range(ParasiteEdge::Bottom, "X2 Bottom Axis", 0.0, 20.0);
        Self {
            base: BaseWidget::new(WidgetKind::Panel, geometry, "MultiAxisPlot"),
            parasite,
            plot: build_plot(),
        }
    }

    /// Number of attached parasite axes.
    pub fn axis_count(&self) -> usize {
        self.parasite.model().axis_count()
    }

    /// Number of items drawn inside the shared canvas.
    pub fn item_count(&self) -> usize {
        self.plot.item_count()
    }
}

impl Widget for MultiAxisPlot {
    fn base(&self) -> &BaseWidget {
        &self.base
    }

    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn size_hint(&self) -> Size {
        Size::new(720, 420)
    }

    fn accessible_name(&self) -> String {
        "Multi Axes Plot".to_string()
    }

    rust_widgets::impl_draw_bridge!();
}

impl EventHandler for MultiAxisPlot {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        let rect = self.base.geometry();
        if self.parasite.geometry() != rect {
            self.parasite.set_geometry(rect);
        }
        self.parasite.handle_event(event);
    }
}

impl Draw for MultiAxisPlot {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.base.geometry();
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        if self.parasite.geometry() != rect {
            self.parasite.set_geometry(rect);
        }
        self.parasite.model_mut().set_host_rect(rect);
        let canvas = self.parasite.model().canvas_rect();
        {
            let mut adapter = ChartContextAdapter::new(context);
            self.plot.draw(&mut adapter, canvas);
        }
        self.parasite.draw(context);
    }
}
