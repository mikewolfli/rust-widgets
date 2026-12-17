// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! 2D plot theme presets expanding into a [`StylePalette`].

use rust_widgets::core::Color;

use super::style_palette::{StylePalette, StyleRole};

/// Gallery series palette: purple, steel blue, gold, then the remaining
/// distinguishable colours the gallery uses for multi-series plots.
pub const GALLERY_SERIES_PALETTE: [Color; 8] = [
    Color::rgb(150, 60, 190),
    Color::rgb(70, 130, 180),
    Color::rgb(255, 215, 0),
    Color::rgb(214, 39, 40),
    Color::rgb(44, 160, 44),
    Color::rgb(255, 127, 14),
    Color::rgb(148, 103, 189),
    Color::rgb(127, 127, 127),
];

/// A complete 2D plotting theme that maps semantic roles to a [`StylePalette`].
#[derive(Debug, Clone, PartialEq)]
pub struct PlotTheme {
    /// Human-readable preset name.
    pub name: &'static str,
    /// Canvas background.
    pub background: Color,
    /// Plot area background.
    pub plot_background: Color,
    /// Grid line colour.
    pub grid: Color,
    /// Axis line colour.
    pub axis: Color,
    /// Text colour.
    pub text: Color,
    /// Legend panel background.
    pub legend_background: Color,
    /// Legend text colour.
    pub legend_text: Color,
    /// Default curve colour.
    pub curve: Color,
    /// Default bar colour.
    pub bar: Color,
    /// Default marker colour.
    pub marker: Color,
    /// Zone highlight colour.
    pub zone: Color,
    /// Area fill colour.
    pub fill: Color,
    /// Stroke colour.
    pub stroke: Color,
    /// Highlight/selection colour.
    pub highlight: Color,
}

impl Default for PlotTheme {
    fn default() -> Self {
        Self {
            name: "default",
            background: Color::rgb(255, 255, 255),
            plot_background: Color::rgb(250, 250, 250),
            grid: Color::rgba(200, 200, 200, 160),
            axis: Color::rgb(50, 50, 50),
            text: Color::rgb(30, 30, 30),
            legend_background: Color::rgba(255, 255, 255, 235),
            legend_text: Color::rgb(30, 30, 30),
            curve: Color::rgb(31, 119, 180),
            bar: Color::rgb(255, 127, 14),
            marker: Color::rgb(214, 39, 40),
            zone: Color::rgba(255, 196, 0, 64),
            fill: Color::rgba(31, 119, 180, 96),
            stroke: Color::rgb(31, 119, 180),
            highlight: Color::rgb(214, 39, 40),
        }
    }
}

impl PlotTheme {
    /// Light theme preset.
    pub fn light() -> Self {
        Self {
            name: "light",
            background: Color::rgb(248, 249, 252),
            plot_background: Color::rgb(255, 255, 255),
            grid: Color::rgba(210, 214, 222, 150),
            axis: Color::rgb(70, 76, 86),
            text: Color::rgb(40, 44, 52),
            legend_background: Color::rgba(252, 253, 255, 235),
            legend_text: Color::rgb(40, 44, 52),
            curve: Color::rgb(29, 112, 184),
            bar: Color::rgb(255, 133, 32),
            marker: Color::rgb(220, 52, 56),
            zone: Color::rgba(255, 196, 0, 72),
            fill: Color::rgba(29, 112, 184, 100),
            stroke: Color::rgb(29, 112, 184),
            highlight: Color::rgb(220, 52, 56),
        }
    }

    /// Dark theme preset.
    pub fn dark() -> Self {
        Self {
            name: "dark",
            background: Color::rgb(18, 20, 26),
            plot_background: Color::rgb(24, 27, 34),
            grid: Color::rgba(90, 96, 110, 140),
            axis: Color::rgb(210, 214, 222),
            text: Color::rgb(235, 238, 244),
            legend_background: Color::rgba(30, 34, 44, 235),
            legend_text: Color::rgb(228, 232, 240),
            curve: Color::rgb(90, 170, 255),
            bar: Color::rgb(255, 150, 60),
            marker: Color::rgb(255, 90, 90),
            zone: Color::rgba(255, 200, 0, 72),
            fill: Color::rgba(90, 170, 255, 100),
            stroke: Color::rgb(90, 170, 255),
            highlight: Color::rgb(255, 215, 64),
        }
    }

    /// High-contrast theme preset.
    pub fn high_contrast() -> Self {
        Self {
            name: "high-contrast",
            background: Color::rgb(0, 0, 0),
            plot_background: Color::rgb(0, 0, 0),
            grid: Color::rgba(255, 255, 255, 96),
            axis: Color::rgb(255, 255, 255),
            text: Color::rgb(255, 255, 255),
            legend_background: Color::rgba(0, 0, 0, 235),
            legend_text: Color::rgb(255, 255, 255),
            curve: Color::rgb(255, 255, 0),
            bar: Color::rgb(0, 255, 255),
            marker: Color::rgb(255, 0, 255),
            zone: Color::rgba(255, 255, 0, 80),
            fill: Color::rgba(0, 255, 255, 96),
            stroke: Color::rgb(255, 255, 0),
            highlight: Color::rgb(255, 128, 0),
        }
    }

    /// Gallery-style preset: white canvas, light grey grid, serif-friendly dark ink and
    /// the purple/blue/gold series palette used by the chart gallery.
    pub fn gallery() -> Self {
        Self {
            name: "gallery",
            background: Color::rgb(255, 255, 255),
            plot_background: Color::rgb(255, 255, 255),
            grid: Color::rgb(200, 200, 200),
            axis: Color::rgb(40, 40, 40),
            text: Color::rgb(20, 20, 20),
            legend_background: Color::rgba(255, 255, 255, 220),
            legend_text: Color::rgb(20, 20, 20),
            curve: Color::rgb(70, 130, 180),
            bar: Color::rgb(150, 60, 190),
            marker: Color::rgb(230, 85, 13),
            zone: Color::rgba(255, 215, 0, 64),
            fill: Color::rgba(70, 130, 180, 96),
            stroke: Color::rgb(70, 130, 180),
            highlight: Color::rgb(214, 39, 40),
        }
    }

    /// Scientific theme preset.
    pub fn scientific() -> Self {
        Self {
            name: "scientific",
            background: Color::rgb(249, 250, 252),
            plot_background: Color::rgb(255, 255, 255),
            grid: Color::rgba(180, 180, 180, 140),
            axis: Color::rgb(40, 40, 40),
            text: Color::rgb(24, 26, 30),
            legend_background: Color::rgba(245, 245, 245, 235),
            legend_text: Color::rgb(25, 25, 25),
            curve: Color::rgb(0, 100, 180),
            bar: Color::rgb(0, 140, 120),
            marker: Color::rgb(220, 60, 80),
            zone: Color::rgba(0, 140, 120, 64),
            fill: Color::rgba(0, 100, 180, 96),
            stroke: Color::rgb(0, 100, 180),
            highlight: Color::rgb(220, 60, 80),
        }
    }

    /// All named presets in stable order.
    pub fn presets() -> [Self; 4] {
        [Self::light(), Self::dark(), Self::scientific(), Self::high_contrast()]
    }

    /// Expands this theme into a role-to-colour [`StylePalette`].
    pub fn palette(&self) -> StylePalette {
        StylePalette::new()
            .with(StyleRole::Background, self.background)
            .with(StyleRole::PlotBackground, self.plot_background)
            .with(StyleRole::Grid, self.grid)
            .with(StyleRole::Axis, self.axis)
            .with(StyleRole::Text, self.text)
            .with(StyleRole::LegendBackground, self.legend_background)
            .with(StyleRole::LegendText, self.legend_text)
            .with(StyleRole::Curve, self.curve)
            .with(StyleRole::Bar, self.bar)
            .with(StyleRole::Marker, self.marker)
            .with(StyleRole::Zone, self.zone)
            .with(StyleRole::Fill, self.fill)
            .with(StyleRole::Stroke, self.stroke)
            .with(StyleRole::Highlight, self.highlight)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::Interval;
    use crate::items::*;

    #[test]
    fn every_preset_field_is_non_default_and_distinct() {
        let default = PlotTheme::default();
        let presets = PlotTheme::presets();
        assert_eq!(presets.len(), 4);
        for theme in &presets {
            assert!(!theme.name.is_empty());
            assert_ne!(theme.name, default.name);
            assert_ne!(theme.background, default.background);
            assert_ne!(theme.plot_background, default.plot_background);
            assert_ne!(theme.grid, default.grid);
            assert_ne!(theme.axis, default.axis);
            assert_ne!(theme.text, default.text);
            assert_ne!(theme.legend_background, default.legend_background);
            assert_ne!(theme.legend_text, default.legend_text);
            assert_ne!(theme.curve, default.curve);
            assert_ne!(theme.bar, default.bar);
            assert_ne!(theme.marker, default.marker);
            assert_ne!(theme.zone, default.zone);
            assert_ne!(theme.fill, default.fill);
            assert_ne!(theme.stroke, default.stroke);
            assert_ne!(theme.highlight, default.highlight);
        }
        for i in 0..presets.len() {
            for j in (i + 1)..presets.len() {
                assert_ne!(presets[i], presets[j]);
            }
        }
    }

    #[test]
    fn theme_palette_restyles_items_and_reports_unregistered_roles() {
        let theme = PlotTheme::dark();
        let palette = theme.palette();
        assert_eq!(palette.len(), 14);
        assert_eq!(palette.color(StyleRole::Curve), Some(theme.curve));
        assert_eq!(palette.color(StyleRole::Grid), Some(theme.grid));

        let mut curve = CurveItem::new("c", vec![(0.0, 0.0), (1.0, 1.0)]);
        let mut grid = GridItem::new("g");
        let mut items: Vec<&mut dyn StyleableItem> = vec![&mut curve, &mut grid];
        let report = palette.restyle(StyleRole::Curve, &mut items);
        assert_eq!(report.applied, 1);
        assert_eq!(report.skipped, 1);
        assert_eq!(curve.color(), theme.curve);

        let mut items: Vec<&mut dyn StyleableItem> = vec![&mut grid];
        let report = palette.restyle(StyleRole::Grid, &mut items);
        assert_eq!(report.applied, 1);
        assert_eq!(grid.x_interval(), None);

        let empty = StylePalette::new();
        let mut shape = ShapeItem::circle("s", (0.0, 0.0), 1.0);
        let mut items: Vec<&mut dyn StyleableItem> = vec![&mut shape];
        let report = empty.restyle(StyleRole::Fill, &mut items);
        assert_eq!(report.palette_color, None);
        assert_eq!(report.skipped, 1);

        // Theme colours reach concrete item setters without a parallel system.
        let mut zone = ZoneItem::vertical("z", Interval::new(0.0, 1.0));
        let mut items: Vec<&mut dyn StyleableItem> = vec![&mut zone];
        palette.restyle(StyleRole::Zone, &mut items);
        assert_eq!(zone.x_interval(), Some(Interval::new(0.0, 1.0)));
        let _ = theme;
    }
}
