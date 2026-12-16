// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Preset constructors for the common 2D item configurations.

use rust_widgets::core::Color;

use crate::base::{Interval, WeedingFitter};
use crate::engine::item::PlotItem;

use super::*;

/// Quick-construction presets for common 2D plot items.
///
/// Every preset returns a boxed [`PlotItem`] ready to be added to a
/// [`crate::engine::plot2d::Plot2D`].
pub struct ItemPresetFactory;

impl ItemPresetFactory {
    /// Default series colour matching the curve/bar defaults.
    pub const DEFAULT_COLOR: Color = Color::rgb(31, 119, 180);

    /// A straight polyline curve.
    pub fn line(
        title: impl Into<String>,
        points: Vec<(f64, f64)>,
        color: Color,
    ) -> Box<dyn PlotItem> {
        Box::new(CurveItem::new(title, points).with_style(CurveStyle::Lines).with_color(color))
    }

    /// A smoothed curve using the tolerance-driven smoothing fitter.
    pub fn smooth_line(
        title: impl Into<String>,
        points: Vec<(f64, f64)>,
        color: Color,
        tolerance: f64,
    ) -> Box<dyn PlotItem> {
        Box::new(
            CurveItem::new(title, points)
                .with_style(CurveStyle::Lines)
                .with_color(color)
                .with_smoothing(tolerance),
        )
    }

    /// A weeded curve that drops points within `tolerance` of the polyline.
    pub fn weeded_line(
        title: impl Into<String>,
        points: Vec<(f64, f64)>,
        color: Color,
        tolerance: f64,
    ) -> Box<dyn PlotItem> {
        Box::new(
            CurveItem::new(title, points)
                .with_style(CurveStyle::Lines)
                .with_color(color)
                .with_fitter(Box::new(WeedingFitter::new(tolerance))),
        )
    }

    /// A scatter plot drawn with circular markers.
    pub fn scatter(
        title: impl Into<String>,
        points: Vec<(f64, f64)>,
        color: Color,
    ) -> Box<dyn PlotItem> {
        Box::new(
            CurveItem::new(title, points)
                .with_style(CurveStyle::Symbols)
                .with_color(color)
                .with_symbol(MarkerSymbol::Circle)
                .with_symbol_size(5.0),
        )
    }

    /// A stepped polyline curve.
    pub fn stepped(
        title: impl Into<String>,
        points: Vec<(f64, f64)>,
        color: Color,
    ) -> Box<dyn PlotItem> {
        Box::new(CurveItem::new(title, points).with_style(CurveStyle::Steps).with_color(color))
    }

    /// A single-series bar chart.
    pub fn bars(
        title: impl Into<String>,
        points: Vec<(f64, f64)>,
        color: Color,
    ) -> Box<dyn PlotItem> {
        let title = title.into();
        Box::new(
            BarsItem::new(title.clone())
                .with_series(BarSeries::new(title, points).with_color(color)),
        )
    }

    /// A histogram binned from raw values.
    pub fn histogram(
        title: impl Into<String>,
        values: &[f64],
        bins: usize,
        color: Color,
    ) -> Box<dyn PlotItem> {
        Box::new(HistogramItem::from_values(title, values, bins).with_color(color))
    }

    /// A vertical highlight band over an x interval.
    pub fn vertical_zone(
        title: impl Into<String>,
        x_interval: Interval,
        color: Color,
    ) -> Box<dyn PlotItem> {
        Box::new(ZoneItem::vertical(title, x_interval).with_color(color))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::plot2d::Plot2D;

    #[test]
    fn every_preset_builds_an_item_and_renders_in_plot2d() {
        let points: Vec<(f64, f64)> =
            (0..20).map(|index| (index as f64 * 0.5, (index as f64 * 0.4).sin())).collect();
        let presets: Vec<(&str, Box<dyn PlotItem>)> = vec![
            (
                "line",
                ItemPresetFactory::line("line", points.clone(), ItemPresetFactory::DEFAULT_COLOR),
            ),
            (
                "smooth",
                ItemPresetFactory::smooth_line(
                    "smooth",
                    points.clone(),
                    ItemPresetFactory::DEFAULT_COLOR,
                    0.05,
                ),
            ),
            (
                "weeded",
                ItemPresetFactory::weeded_line(
                    "weeded",
                    points.clone(),
                    ItemPresetFactory::DEFAULT_COLOR,
                    0.05,
                ),
            ),
            (
                "scatter",
                ItemPresetFactory::scatter(
                    "scatter",
                    points.clone(),
                    ItemPresetFactory::DEFAULT_COLOR,
                ),
            ),
            (
                "stepped",
                ItemPresetFactory::stepped(
                    "stepped",
                    points.clone(),
                    ItemPresetFactory::DEFAULT_COLOR,
                ),
            ),
            (
                "bars",
                ItemPresetFactory::bars(
                    "bars",
                    vec![(0.0, 1.0), (1.0, 2.0), (2.0, 3.0)],
                    ItemPresetFactory::DEFAULT_COLOR,
                ),
            ),
            (
                "histogram",
                ItemPresetFactory::histogram(
                    "histogram",
                    &[1.0, 2.0, 2.5, 3.0, 4.0],
                    3,
                    ItemPresetFactory::DEFAULT_COLOR,
                ),
            ),
            (
                "zone",
                ItemPresetFactory::vertical_zone(
                    "zone",
                    Interval::new(0.5, 1.5),
                    Color::rgba(255, 196, 0, 64),
                ),
            ),
        ];

        let mut plot = Plot2D::new().with_title("Presets");
        for (name, item) in presets {
            assert_eq!(item.title(), name);
            assert!(plot.add_item(item) < 9);
        }
        assert_eq!(plot.item_count(), 8);
        let svg = plot.to_svg(480, 300);
        assert!(svg.starts_with("<svg"));
        assert!(svg.contains("<path"));
        assert!(svg.contains("Presets"));
        for title in ["line", "smooth", "scatter", "bars", "zone"] {
            assert!(svg.contains(title), "legend should include {title}: {svg}");
        }
    }

    #[test]
    fn presets_handle_degenerate_points_without_panicking() {
        let empty = ItemPresetFactory::line("empty", Vec::new(), Color::BLACK);
        assert_eq!(empty.title(), "empty");
        let single = ItemPresetFactory::scatter("single", vec![(1.0, 1.0)], Color::RED);
        let mut plot = Plot2D::new();
        plot.add_item(empty);
        plot.add_item(single);
        assert!(!plot.to_svg(200, 150).is_empty());
        let out = ItemPresetFactory::bars("out", vec![(1.0e9, 1.0e9)], Color::BLACK);
        assert_eq!(out.title(), "out");
    }
}
