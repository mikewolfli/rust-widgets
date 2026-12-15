// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! 3D themes, preset colour tables and the bridge to the base colour maps.

use crate::base::{ColorMap, ColorMapPreset, HsvColorMap, LinearColorMap, RgbColorMap};
use rust_widgets::core::Color;

/// A colour source that maps a normalised value in `0.0..=1.0` to a colour.
///
/// This is the 3D family's colour vocabulary; [`ColorMap3DAdapter`] bridges the
/// existing [`crate::base::ColorMap`] implementations into it (and implements
/// the base trait in the other direction).
pub trait Color3D {
    /// The colour at `value`; implementations clamp or reject out-of-range
    /// values according to their underlying policy.
    fn color_at(&self, value: f64) -> Color;
}

impl Color3D for ColorMapPreset {
    fn color_at(&self, value: f64) -> Color {
        ColorMap::color(self, value)
    }
}

impl Color3D for LinearColorMap {
    fn color_at(&self, value: f64) -> Color {
        ColorMap::color(self, value)
    }
}

impl Color3D for RgbColorMap {
    fn color_at(&self, value: f64) -> Color {
        ColorMap::color(self, value)
    }
}

impl Color3D for HsvColorMap {
    fn color_at(&self, value: f64) -> Color {
        ColorMap::color(self, value)
    }
}

/// Adapter exposing any concrete base colour map through [`Color3D`].
///
/// The enum is intentionally closed over the concrete base maps: it keeps the
/// adapter `Debug + Clone + PartialEq` and avoids a heap allocation per surface
/// without losing access to the 22 scientific presets.
#[derive(Debug, Clone, PartialEq)]
pub enum ColorMap3DAdapter {
    /// One of the 22 scientific presets from [`crate::base::ColorMapPreset`].
    Preset(ColorMapPreset),
    /// A stop-based linear colour map.
    Linear(LinearColorMap),
    /// A two-colour RGB interpolation map.
    Rgb(RgbColorMap),
    /// A hue-saturation-value map.
    Hsv(HsvColorMap),
}

impl Default for ColorMap3DAdapter {
    fn default() -> Self {
        Self::Preset(ColorMapPreset::Viridis)
    }
}

impl ColorMap3DAdapter {
    /// Wraps a scientific colour-map preset.
    pub fn preset(preset: ColorMapPreset) -> Self {
        Self::Preset(preset)
    }

    /// Wraps a linear stop-based map.
    pub fn linear(map: LinearColorMap) -> Self {
        Self::Linear(map)
    }

    /// Wraps an RGB interpolation map.
    pub fn rgb(start: Color, end: Color) -> Self {
        Self::Rgb(RgbColorMap::new(start, end))
    }

    /// Wraps an HSV map.
    pub fn hsv(saturation: f64, value: f64, reversed: bool) -> Self {
        Self::Hsv(
            HsvColorMap::new().with_saturation(saturation).with_value(value).reversed(reversed),
        )
    }

    /// Samples the bridged map at `value`.
    ///
    /// The unqualified inherent method makes the base-trait delegation explicit
    /// and avoids any ambiguity with [`crate::base::ColorMap::color`].
    pub fn sample(&self, value: f64) -> Color {
        match self {
            Self::Preset(preset) => ColorMap::color(preset, value),
            Self::Linear(map) => ColorMap::color(map, value),
            Self::Rgb(map) => ColorMap::color(map, value),
            Self::Hsv(map) => ColorMap::color(map, value),
        }
    }

    /// Maps a data value into the colour range of `interval` and samples it.
    ///
    /// Non-finite values answer transparent black rather than a fabricated
    /// colour; a zero-width interval samples the midpoint.
    pub fn sample_in(&self, value: f64, interval: crate::base::Interval) -> Color {
        if !value.is_finite() || !interval.is_valid() {
            return Color::rgba(0, 0, 0, 0);
        }
        let span = interval.width();
        let t = if span > 0.0 { (value - interval.min) / span } else { 0.5 };
        self.sample(t)
    }

    /// Whether this adapter wraps one of the scientific presets.
    pub fn preset_value(&self) -> Option<ColorMapPreset> {
        match self {
            Self::Preset(preset) => Some(*preset),
            _ => None,
        }
    }
}

impl From<ColorMapPreset> for ColorMap3DAdapter {
    fn from(preset: ColorMapPreset) -> Self {
        Self::Preset(preset)
    }
}

impl From<LinearColorMap> for ColorMap3DAdapter {
    fn from(map: LinearColorMap) -> Self {
        Self::Linear(map)
    }
}

impl Color3D for ColorMap3DAdapter {
    fn color_at(&self, value: f64) -> Color {
        self.sample(value)
    }
}

impl ColorMap for ColorMap3DAdapter {
    fn color(&self, value: f64) -> Color {
        self.sample(value)
    }
}

/// Visual configuration for a 3D chart.
#[derive(Debug, Clone, PartialEq)]
pub struct Theme3D {
    /// Human-readable preset name.
    pub name: &'static str,
    /// Clear colour behind the scene.
    pub background: Color,
    /// Default surface colour used when no colour map is applied.
    pub surface: Color,
    /// Colour map used for height/value colouring.
    pub color_map: ColorMap3DAdapter,
    /// Axis line and tick colour.
    pub axis: Color,
    /// Grid line colour.
    pub grid: Color,
    /// Label and title colour.
    pub text: Color,
    /// Legend panel background.
    pub legend_background: Color,
    /// Legend entry text colour.
    pub legend_text: Color,
    /// Default line-plot colour.
    pub line: Color,
    /// Default bar colour.
    pub bar: Color,
    /// Selection/highlight colour.
    pub highlight: Color,
    /// Ambient light coefficient.
    pub ambient_light: f32,
    /// Diffuse light coefficient.
    pub diffuse_light: f32,
    /// Specular light coefficient.
    pub specular_light: f32,
    /// Direction toward the light in model space (normalised when used).
    pub light_direction: [f32; 3],
    /// Default label font size in logical pixels.
    pub font_size: f32,
    /// Default line width in logical pixels.
    pub line_width: f32,
}

impl Default for Theme3D {
    fn default() -> Self {
        Self {
            name: "default",
            background: Color::rgb(24, 26, 32),
            surface: Color::rgb(180, 190, 200),
            color_map: ColorMap3DAdapter::preset(ColorMapPreset::Viridis),
            axis: Color::rgb(230, 232, 236),
            grid: Color::rgb(90, 96, 108),
            text: Color::rgb(240, 242, 246),
            legend_background: Color::rgb(36, 40, 48),
            legend_text: Color::rgb(232, 236, 242),
            line: Color::rgb(250, 250, 250),
            bar: Color::rgb(200, 205, 210),
            highlight: Color::rgb(255, 255, 255),
            ambient_light: 0.20,
            diffuse_light: 0.70,
            specular_light: 0.10,
            light_direction: [0.3, 0.5, 0.8],
            font_size: 12.0,
            line_width: 1.0,
        }
    }
}

impl Theme3D {
    /// Bright theme for light backgrounds.
    pub fn light() -> Self {
        Self {
            name: "light",
            background: Color::rgb(250, 250, 252),
            surface: Color::rgb(70, 130, 180),
            color_map: ColorMap3DAdapter::preset(ColorMapPreset::Plasma),
            axis: Color::rgb(30, 34, 40),
            grid: Color::rgb(200, 205, 212),
            text: Color::rgb(20, 22, 26),
            legend_background: Color::rgb(255, 255, 255),
            legend_text: Color::rgb(18, 20, 24),
            line: Color::rgb(190, 55, 45),
            bar: Color::rgb(60, 120, 185),
            highlight: Color::rgb(245, 150, 20),
            ambient_light: 0.35,
            diffuse_light: 0.65,
            specular_light: 0.15,
            light_direction: [0.4, 0.6, 0.7],
            font_size: 13.0,
            line_width: 1.25,
        }
    }

    /// Dark theme for dark backgrounds.
    pub fn dark() -> Self {
        Self {
            name: "dark",
            background: Color::rgb(16, 18, 24),
            surface: Color::rgb(80, 155, 215),
            color_map: ColorMap3DAdapter::preset(ColorMapPreset::Inferno),
            axis: Color::rgb(215, 220, 230),
            grid: Color::rgb(70, 76, 90),
            text: Color::rgb(235, 238, 242),
            legend_background: Color::rgb(26, 30, 40),
            legend_text: Color::rgb(225, 230, 240),
            line: Color::rgb(250, 110, 85),
            bar: Color::rgb(90, 165, 225),
            highlight: Color::rgb(255, 195, 50),
            ambient_light: 0.25,
            diffuse_light: 0.75,
            specular_light: 0.20,
            light_direction: [0.5, 0.7, 0.6],
            font_size: 14.0,
            line_width: 1.5,
        }
    }

    /// Publication-oriented theme with a white background and Cividis colouring.
    pub fn scientific() -> Self {
        Self {
            name: "scientific",
            background: Color::rgb(255, 255, 255),
            surface: Color::rgb(40, 90, 160),
            color_map: ColorMap3DAdapter::preset(ColorMapPreset::Cividis),
            axis: Color::rgb(40, 40, 40),
            grid: Color::rgb(180, 180, 180),
            text: Color::rgb(30, 30, 30),
            legend_background: Color::rgb(245, 245, 245),
            legend_text: Color::rgb(25, 25, 25),
            line: Color::rgb(0, 100, 180),
            bar: Color::rgb(0, 140, 120),
            highlight: Color::rgb(220, 60, 80),
            ambient_light: 0.40,
            diffuse_light: 0.55,
            specular_light: 0.05,
            light_direction: [0.2, 0.4, 0.9],
            font_size: 11.0,
            line_width: 0.75,
        }
    }

    /// High-contrast theme with saturated primaries and a pure black background.
    pub fn high_contrast() -> Self {
        Self {
            name: "high-contrast",
            background: Color::rgb(0, 0, 0),
            surface: Color::rgb(255, 230, 0),
            color_map: ColorMap3DAdapter::preset(ColorMapPreset::Jet),
            axis: Color::rgb(255, 255, 255),
            grid: Color::rgb(210, 200, 0),
            text: Color::rgb(255, 255, 255),
            legend_background: Color::rgb(0, 0, 0),
            legend_text: Color::rgb(255, 230, 0),
            line: Color::rgb(255, 0, 255),
            bar: Color::rgb(0, 255, 255),
            highlight: Color::rgb(255, 80, 0),
            ambient_light: 0.50,
            diffuse_light: 0.90,
            specular_light: 0.30,
            light_direction: [0.7, 0.3, 0.4],
            font_size: 16.0,
            line_width: 2.5,
        }
    }

    /// All named presets in a stable order.
    pub fn presets() -> [Self; 4] {
        [Self::light(), Self::dark(), Self::scientific(), Self::high_contrast()]
    }
}

impl Color3D for Theme3D {
    fn color_at(&self, value: f64) -> Color {
        self.color_map.color_at(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::ColorMapPreset;

    fn assert_all_fields_differ_from_default(theme: &Theme3D) {
        let default = Theme3D::default();
        assert_ne!(theme.name, default.name);
        assert_ne!(theme.background, default.background);
        assert_ne!(theme.surface, default.surface);
        assert_ne!(theme.color_map, default.color_map);
        assert_ne!(theme.axis, default.axis);
        assert_ne!(theme.grid, default.grid);
        assert_ne!(theme.text, default.text);
        assert_ne!(theme.legend_background, default.legend_background);
        assert_ne!(theme.legend_text, default.legend_text);
        assert_ne!(theme.line, default.line);
        assert_ne!(theme.bar, default.bar);
        assert_ne!(theme.highlight, default.highlight);
        assert_ne!(theme.ambient_light, default.ambient_light);
        assert_ne!(theme.diffuse_light, default.diffuse_light);
        assert_ne!(theme.specular_light, default.specular_light);
        assert_ne!(theme.light_direction, default.light_direction);
        assert_ne!(theme.font_size, default.font_size);
        assert_ne!(theme.line_width, default.line_width);
    }

    #[test]
    fn every_preset_field_is_non_default_and_presets_are_distinguishable() {
        let presets = Theme3D::presets();
        assert_eq!(presets.len(), 4);
        for theme in &presets {
            assert!(!theme.name.is_empty());
            assert_all_fields_differ_from_default(theme);
        }
        for i in 0..presets.len() {
            for j in (i + 1)..presets.len() {
                assert_ne!(presets[i], presets[j], "presets {i} and {j} must differ");
                assert_ne!(presets[i].color_map, presets[j].color_map);
            }
        }
    }

    #[test]
    fn presets_colour_map_endpoints_are_consistent_with_base_presets() {
        for theme in Theme3D::presets() {
            let preset = theme.color_map.preset_value().expect("presets use a base preset");
            assert_eq!(theme.color_map.sample(0.0), preset.start_color());
            assert_eq!(theme.color_map.sample(1.0), preset.end_color());
            assert_eq!(theme.color_at(0.5), preset.mid_color());
        }
    }

    #[test]
    fn color_adapter_bridges_base_color_map_both_ways() {
        let preset = ColorMapPreset::Viridis;
        let adapter = ColorMap3DAdapter::from(preset);
        for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let base = ColorMap::color(&preset, t);
            let via_base_trait = ColorMap::color(&adapter, t);
            let via_color3d = adapter.color_at(t);
            assert_eq!(via_base_trait, base);
            assert_eq!(via_color3d, base);
        }
        assert_eq!(adapter.preset_value(), Some(preset));

        let linear = LinearColorMap::two_color(Color::rgb(10, 20, 30), Color::rgb(200, 210, 220));
        let linear_adapter = ColorMap3DAdapter::linear(linear.clone());
        assert_eq!(linear_adapter.color_at(0.0), Color::rgb(10, 20, 30));
        assert_eq!(linear_adapter.color_at(1.0), Color::rgb(200, 210, 220));

        let rgb = ColorMap3DAdapter::rgb(Color::BLACK, Color::WHITE);
        assert_eq!(rgb.color_at(0.5), Color::rgb(128, 128, 128));

        let hsv = ColorMap3DAdapter::hsv(1.0, 1.0, false);
        assert_eq!(hsv.color_at(0.0), Color::rgba(255, 0, 0, 255));

        assert_eq!(
            ColorMap3DAdapter::default(),
            ColorMap3DAdapter::preset(ColorMapPreset::Viridis)
        );
    }

    #[test]
    fn adapter_sample_in_interval_handles_degenerate_and_non_finite_input() {
        let adapter = ColorMap3DAdapter::preset(ColorMapPreset::Viridis);
        let interval = crate::base::Interval::new(0.0, 10.0);
        assert_eq!(adapter.sample_in(5.0, interval), adapter.sample(0.5));
        assert_eq!(
            adapter.sample_in(5.0, crate::base::Interval::new(2.0, 2.0)),
            adapter.sample(0.5)
        );
        assert_eq!(adapter.sample_in(f64::NAN, interval), Color::rgba(0, 0, 0, 0));
        assert_eq!(adapter.sample_in(1.0, crate::base::Interval::empty()), Color::rgba(0, 0, 0, 0));
    }
}
