// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Polar spectrogram item: raster values mapped through a colour map into polar cells.

use rust_widgets::core::{Color, Point};

use crate::base::{ColorMap, ColorMapPreset, Interval, MatrixRaster, PolarPoint, RasterData};
use crate::engine::types::ChartContext;

use super::item::PolarItem;
use super::layout::PolarLayout;

/// Polar spectrogram built from a raster where x is angle and y is radius.
pub struct PolarSpectrogram {
    title: String,
    visible: bool,
    raster: Box<dyn RasterData>,
    color_map: Box<dyn ColorMap>,
    value_range: Interval,
    dirty: bool,
}

impl PolarSpectrogram {
    /// Creates a spectrogram from a matrix raster using the viridis preset.
    pub fn new(title: impl Into<String>, raster: MatrixRaster) -> Self {
        let value_range = value_range_of(&raster);
        Self {
            title: title.into(),
            visible: true,
            raster: Box::new(raster),
            color_map: Box::new(ColorMapPreset::Viridis),
            value_range,
            dirty: true,
        }
    }

    /// Creates a spectrogram from any boxed raster.
    pub fn from_raster(title: impl Into<String>, raster: Box<dyn RasterData>) -> Self {
        let value_range = value_range_of(raster.as_ref());
        Self {
            title: title.into(),
            visible: true,
            raster,
            color_map: Box::new(ColorMapPreset::Viridis),
            value_range,
            dirty: true,
        }
    }

    /// Replaces the colour map.
    pub fn with_color_map(mut self, map: Box<dyn ColorMap>) -> Self {
        self.color_map = map;
        self
    }

    /// Replaces the colour map with a built-in preset.
    pub fn with_color_preset(mut self, preset: ColorMapPreset) -> Self {
        self.color_map = Box::new(preset);
        self
    }

    /// Sets an explicit value range used for colour normalisation.
    pub fn with_value_range(mut self, range: Interval) -> Self {
        self.value_range = range.normalized();
        self
    }

    /// The value range used for colour normalisation.
    pub fn value_range(&self) -> Interval {
        self.value_range
    }

    /// The backing raster.
    pub fn raster(&self) -> &dyn RasterData {
        self.raster.as_ref()
    }

    /// Maps a scalar value through the normalised colour map.
    ///
    /// Non-finite values produce transparent black. Values outside the range clamp to the
    /// end colours.
    pub fn color_for(&self, value: f64) -> Color {
        if !value.is_finite() {
            return Color::rgba(0, 0, 0, 0);
        }
        let fraction = if self.value_range.is_valid() && self.value_range.width() > 0.0 {
            ((value - self.value_range.min) / self.value_range.width()).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.color_map.color(fraction)
    }

    /// The colour of the raster cell at column `x`, row `y`.
    pub fn cell_color(&self, x: usize, y: usize) -> Option<Color> {
        let value = self.raster.value(x, y)?;
        if !value.is_finite() {
            return None;
        }
        Some(self.color_for(value))
    }

    /// The colour sampled at a polar position where x is angle and y is radius.
    pub fn sample_color(&self, point: PolarPoint) -> Option<Color> {
        let value = self.raster.sample(point.angle, point.radius)?;
        if !value.is_finite() {
            return None;
        }
        Some(self.color_for(value))
    }
}

impl PolarItem for PolarSpectrogram {
    fn title(&self) -> &str {
        &self.title
    }

    fn is_visible(&self) -> bool {
        self.visible
    }

    fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    fn draw(&self, layout: &PolarLayout, ctx: &mut dyn ChartContext) {
        let columns = self.raster.width();
        let rows = self.raster.height();
        if columns == 0 || rows == 0 {
            return;
        }
        let angles = self.raster.x_interval();
        let radii = self.raster.y_interval();
        if !angles.is_valid() || angles.width() <= 0.0 || !radii.is_valid() || radii.width() <= 0.0
        {
            return;
        }
        let angle_span = angles.width();
        let radius_span = radii.width();
        for row in 0..rows {
            let r0 = radii.min + radius_span * row as f64 / rows as f64;
            let r1 = radii.min + radius_span * (row + 1) as f64 / rows as f64;
            for column in 0..columns {
                let Some(value) = self.raster.value(column, row) else {
                    continue;
                };
                if !value.is_finite() {
                    continue;
                }
                let color = self.color_for(value);
                if color.a == 0 {
                    continue;
                }
                let a0 = angles.min + angle_span * column as f64 / columns as f64;
                let a1 = angles.min + angle_span * (column + 1) as f64 / columns as f64;
                let corners = [
                    PolarPoint::new(r0, a0),
                    PolarPoint::new(r0, a1),
                    PolarPoint::new(r1, a1),
                    PolarPoint::new(r1, a0),
                ];
                let mut points = Vec::with_capacity(4);
                let mut complete = true;
                for corner in corners {
                    match layout.map_polar(corner) {
                        Some(pixel) => points.push(Point::from_f32(pixel.0, pixel.1)),
                        None => {
                            complete = false;
                            break;
                        }
                    }
                }
                if complete && points.len() >= 3 {
                    ctx.draw_polygon(&points, color);
                }
            }
        }
    }

    fn dirty_notify(&self) -> bool {
        self.dirty
    }
}

fn value_range_of(raster: &dyn RasterData) -> Interval {
    let mut range = Interval::empty();
    for row in 0..raster.height() {
        for column in 0..raster.width() {
            if let Some(value) = raster.value(column, row) {
                range.extend_point(value);
            }
        }
    }
    range
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::svg::MemoryChartContext;
    use rust_widgets::core::Rect;

    fn raster() -> MatrixRaster {
        MatrixRaster::new(
            2,
            2,
            vec![0.0, 5.0, 10.0, 15.0],
            Interval::new(-std::f64::consts::PI, std::f64::consts::PI),
            Interval::new(0.0, 1.0),
        )
        .expect("valid raster")
    }

    fn layout() -> PolarLayout {
        PolarLayout::new(
            Rect::new(0, 0, 200, 200),
            0.0,
            Interval::new(0.0, 1.0),
            Interval::new(-std::f64::consts::PI, std::f64::consts::PI),
        )
    }

    #[test]
    fn raster_values_map_to_preset_colors() {
        let spectrogram = PolarSpectrogram::new("spec", raster());
        assert_eq!(spectrogram.value_range(), Interval::new(0.0, 15.0));
        assert_eq!(spectrogram.color_for(0.0), ColorMapPreset::Viridis.start_color());
        assert_eq!(spectrogram.color_for(15.0), ColorMapPreset::Viridis.end_color());
        assert_eq!(spectrogram.color_for(7.5), ColorMapPreset::Viridis.mid_color());
        // Out-of-range values clamp to the end stops.
        assert_eq!(spectrogram.color_for(-100.0), spectrogram.color_for(0.0));
        assert_eq!(spectrogram.color_for(100.0), spectrogram.color_for(15.0));
        // Non-finite values are transparent.
        assert_eq!(spectrogram.color_for(f64::NAN), Color::rgba(0, 0, 0, 0));

        assert_eq!(spectrogram.cell_color(0, 0), Some(spectrogram.color_for(0.0)));
        assert_eq!(spectrogram.cell_color(1, 1), Some(spectrogram.color_for(15.0)));
        assert_eq!(spectrogram.cell_color(2, 0), None);

        let custom = PolarSpectrogram::new("spec", raster())
            .with_color_preset(ColorMapPreset::Grayscale)
            .with_value_range(Interval::new(0.0, 10.0));
        assert_eq!(custom.color_for(0.0), ColorMapPreset::Grayscale.start_color());
        assert_eq!(custom.color_for(10.0), ColorMapPreset::Grayscale.end_color());
        assert_eq!(custom.color_for(5.0), ColorMapPreset::Grayscale.mid_color());
    }

    #[test]
    fn spectrogram_draws_one_polygon_per_cell_and_samples_polar() {
        let spectrogram = PolarSpectrogram::new("spec", raster());
        let mut ctx = MemoryChartContext::default();
        spectrogram.draw(&layout(), &mut ctx);
        assert_eq!(ctx.commands.iter().filter(|c| c.starts_with("polygon:")).count(), 4);

        let sampled = spectrogram.sample_color(PolarPoint::new(0.5, 0.0)).expect("sample");
        assert_eq!(sampled.a, 255);

        // An empty matrix is rejected at construction.
        assert!(MatrixRaster::new(0, 0, vec![], Interval::new(0.0, 1.0), Interval::new(0.0, 1.0))
            .is_none());
    }

    #[test]
    fn nonfinite_cells_are_skipped() {
        let raster = MatrixRaster::new(
            1,
            2,
            vec![f64::NAN, 2.0],
            Interval::new(-std::f64::consts::PI, std::f64::consts::PI),
            Interval::new(0.0, 1.0),
        )
        .expect("raster");
        let spectrogram = PolarSpectrogram::new("nan", raster);
        assert_eq!(spectrogram.value_range(), Interval::new(2.0, 2.0));
        assert_eq!(spectrogram.cell_color(0, 0), None);
        assert!(spectrogram.cell_color(1, 0).is_some());
        let mut ctx = MemoryChartContext::default();
        spectrogram.draw(&layout(), &mut ctx);
        assert_eq!(ctx.commands.iter().filter(|c| c.starts_with("polygon:")).count(), 1);
    }
}
