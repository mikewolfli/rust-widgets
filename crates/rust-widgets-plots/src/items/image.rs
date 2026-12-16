// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Bitmap image item drawn on the CPU path with UV cropping and tint colouring.

use rust_widgets::core::Color;

use crate::engine::item::PlotItem;
use crate::engine::mapper::PointMapper;
use crate::engine::types::ChartContext;

use super::util::{pixel_rect, DirtyFlag};

/// Owned RGBA pixel buffer for [`ImageItem`].
#[derive(Debug, Clone, PartialEq)]
pub struct ImageData {
    width: usize,
    height: usize,
    pixels: Vec<Color>,
}

impl ImageData {
    /// Creates image data; returns `None` for zero dimensions or a wrong pixel count.
    pub fn new(width: usize, height: usize, pixels: Vec<Color>) -> Option<Self> {
        if width == 0 || height == 0 || pixels.len() != width.checked_mul(height)? {
            return None;
        }
        Some(Self { width, height, pixels })
    }

    /// Image width in pixels.
    pub fn width(&self) -> usize {
        self.width
    }

    /// Image height in pixels.
    pub fn height(&self) -> usize {
        self.height
    }

    /// Pixel at `(x, y)`, or `None` when out of bounds.
    pub fn pixel(&self, x: usize, y: usize) -> Option<Color> {
        if x >= self.width || y >= self.height {
            return None;
        }
        self.pixels.get(y * self.width + x).copied()
    }

    /// Raw pixel slice in row-major order.
    pub fn pixels(&self) -> &[Color] {
        &self.pixels
    }
}

/// A bitmap image item mapped into a data-space rectangle with UV cropping.
pub struct ImageItem {
    title: String,
    visible: bool,
    image: Option<ImageData>,
    data_rect: (f64, f64, f64, f64),
    uv: (f64, f64, f64, f64),
    tint: Option<Color>,
    dirty: DirtyFlag,
}

impl ImageItem {
    /// Creates an item displaying `image` over `(0, 0, width, height)` in data space.
    pub fn new(title: impl Into<String>, image: ImageData) -> Self {
        let data_rect = (0.0, 0.0, image.width() as f64, image.height() as f64);
        Self {
            title: title.into(),
            visible: true,
            image: Some(image),
            data_rect,
            uv: (0.0, 0.0, 1.0, 1.0),
            tint: None,
            dirty: DirtyFlag::new(),
        }
    }

    /// Creates an item with no image data.
    pub fn empty(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            visible: true,
            image: None,
            data_rect: (0.0, 0.0, 1.0, 1.0),
            uv: (0.0, 0.0, 1.0, 1.0),
            tint: None,
            dirty: DirtyFlag::new(),
        }
    }

    /// Builder helper setting the data-space rectangle `(x, y, width, height)`.
    pub fn with_data_rect(mut self, x: f64, y: f64, width: f64, height: f64) -> Self {
        self.set_data_rect(x, y, width, height);
        self
    }

    /// Builder helper setting the normalised UV crop `(u0, v0, u1, v1)`.
    pub fn with_uv_rect(mut self, u0: f64, v0: f64, u1: f64, v1: f64) -> Self {
        self.set_uv_rect(u0, v0, u1, v1);
        self
    }

    /// Builder helper setting the multiplicative RGB tint.
    pub fn with_tint(mut self, tint: Option<Color>) -> Self {
        self.set_tint(tint);
        self
    }

    /// The image data, if present.
    pub fn image(&self) -> Option<&ImageData> {
        self.image.as_ref()
    }

    /// Whether image data is present.
    pub fn has_image(&self) -> bool {
        self.image.is_some()
    }

    /// Replaces or clears the image data.
    pub fn set_image(&mut self, image: Option<ImageData>) {
        self.image = image;
        self.dirty.mark();
    }

    /// The data-space target rectangle.
    pub fn data_rect(&self) -> (f64, f64, f64, f64) {
        self.data_rect
    }

    /// Sets the data-space target rectangle. Non-finite or non-positive sizes are ignored.
    pub fn set_data_rect(&mut self, x: f64, y: f64, width: f64, height: f64) {
        if x.is_finite()
            && y.is_finite()
            && width.is_finite()
            && height.is_finite()
            && width > 0.0
            && height > 0.0
        {
            self.data_rect = (x, y, width, height);
            self.dirty.mark();
        }
    }

    /// The normalised UV crop `(u0, v0, u1, v1)`.
    pub fn uv_rect(&self) -> (f64, f64, f64, f64) {
        self.uv
    }

    /// Sets the UV crop, ordered and clamped into `0..=1`.
    pub fn set_uv_rect(&mut self, u0: f64, v0: f64, u1: f64, v1: f64) {
        if !u0.is_finite() || !v0.is_finite() || !u1.is_finite() || !v1.is_finite() {
            return;
        }
        let (u_min, u_max) = if u0 <= u1 { (u0, u1) } else { (u1, u0) };
        let (v_min, v_max) = if v0 <= v1 { (v0, v1) } else { (v1, v0) };
        self.uv = (
            u_min.clamp(0.0, 1.0),
            v_min.clamp(0.0, 1.0),
            u_max.clamp(0.0, 1.0),
            v_max.clamp(0.0, 1.0),
        );
        self.dirty.mark();
    }

    /// The multiplicative RGB tint, if any.
    pub fn tint(&self) -> Option<Color> {
        self.tint
    }

    /// Sets or clears the multiplicative RGB tint.
    pub fn set_tint(&mut self, tint: Option<Color>) {
        self.tint = tint;
        self.dirty.mark();
    }

    fn colorize(&self, pixel: Color) -> Color {
        match self.tint {
            Some(tint) => Color::rgba(
                ((pixel.r as u32 * tint.r as u32 + 127) / 255) as u8,
                ((pixel.g as u32 * tint.g as u32 + 127) / 255) as u8,
                ((pixel.b as u32 * tint.b as u32 + 127) / 255) as u8,
                pixel.a,
            ),
            None => pixel,
        }
    }
}

impl PlotItem for ImageItem {
    fn title(&self) -> &str {
        &self.title
    }

    fn is_visible(&self) -> bool {
        self.visible
    }

    fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        self.dirty.mark();
    }

    fn bounding_rect(&self) -> Option<(f64, f64, f64, f64)> {
        self.image.as_ref()?;
        let (x, y, width, height) = self.data_rect;
        Some((x, y, width, height))
    }

    fn legend_label(&self) -> Option<&str> {
        if self.title.is_empty() {
            None
        } else {
            Some(&self.title)
        }
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible {
            return;
        }
        let Some(image) = &self.image else {
            self.dirty.clear();
            return;
        };
        let (rect_x, rect_y, rect_w, rect_h) = self.data_rect;
        let (u0, v0, u1, v1) = self.uv;
        let rect_valid = rect_w > 0.0 && rect_h > 0.0;
        if !rect_valid || u1 <= u0 || v1 <= v0 {
            self.dirty.clear();
            return;
        }
        let image_w = image.width() as f64;
        let image_h = image.height() as f64;
        let crop_x0 = (u0 * image_w).floor().clamp(0.0, image_w) as usize;
        let crop_x1 = (u1 * image_w).ceil().clamp(0.0, image_w) as usize;
        let crop_y0 = (v0 * image_h).floor().clamp(0.0, image_h) as usize;
        let crop_y1 = (v1 * image_h).ceil().clamp(0.0, image_h) as usize;
        if crop_x0 >= crop_x1 || crop_y0 >= crop_y1 {
            self.dirty.clear();
            return;
        }
        let crop_w = (crop_x1 - crop_x0) as f64;
        let crop_h = (crop_y1 - crop_y0) as f64;
        for sy in crop_y0..crop_y1 {
            let y0 = rect_y + rect_h * (sy - crop_y0) as f64 / crop_h;
            let y1 = rect_y + rect_h * (sy - crop_y0 + 1) as f64 / crop_h;
            for sx in crop_x0..crop_x1 {
                let Some(pixel) = image.pixel(sx, sy) else { continue };
                let x0 = rect_x + rect_w * (sx - crop_x0) as f64 / crop_w;
                let x1 = rect_x + rect_w * (sx - crop_x0 + 1) as f64 / crop_w;
                let Some(first) = mapper.map(x0, y0) else { continue };
                let Some(second) = mapper.map(x1, y1) else { continue };
                if let Some(rect) =
                    pixel_rect(mapper.canvas(), first.0, first.1, second.0, second.1)
                {
                    ctx.draw_rect(rect, self.colorize(pixel));
                }
            }
        }
        self.dirty.clear();
    }

    fn dirty_notify(&self) -> bool {
        self.dirty.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::Interval;
    use crate::engine::svg::{MemoryChartContext, SvgChartContext};
    use rust_widgets::core::Rect;

    fn mapper() -> PointMapper {
        PointMapper::new(
            Rect::new(0, 0, 100, 100),
            Interval::new(0.0, 4.0),
            Interval::new(0.0, 4.0),
        )
    }

    fn sample_image() -> ImageData {
        ImageData::new(
            2,
            2,
            vec![
                Color::rgb(255, 0, 0),
                Color::rgb(0, 255, 0),
                Color::rgb(0, 0, 255),
                Color::rgb(255, 255, 255),
            ],
        )
        .expect("valid image")
    }

    #[test]
    fn pixel_to_geometry_mapping_and_uv_crop() {
        let map = mapper();
        let item = ImageItem::new("image", sample_image());
        let mut ctx = MemoryChartContext::default();
        item.draw(&map, &mut ctx);
        assert_eq!(ctx.commands.len(), 4, "all four pixels draw");

        let cropped = ImageItem::new("crop", sample_image()).with_uv_rect(0.0, 0.0, 0.5, 0.5);
        assert_eq!(cropped.uv_rect(), (0.0, 0.0, 0.5, 0.5));
        let mut ctx = MemoryChartContext::default();
        cropped.draw(&map, &mut ctx);
        assert_eq!(ctx.commands.len(), 1, "UV crop selects a single source pixel");

        let reversed = ImageItem::new("rev", sample_image()).with_uv_rect(1.5, -0.5, 0.5, 2.0);
        assert_eq!(reversed.uv_rect(), (0.5, 0.0, 1.0, 1.0), "uv is ordered and clamped");
        let mut ctx = MemoryChartContext::default();
        reversed.draw(&map, &mut ctx);
        assert_eq!(ctx.commands.len(), 2, "one column, two rows remain after clamping");
    }

    #[test]
    fn tint_colours_pixels_and_snapshot_renders() {
        let item = ImageItem::new("image", sample_image())
            .with_data_rect(0.0, 0.0, 4.0, 4.0)
            .with_tint(Some(Color::rgb(255, 128, 0)));
        let tinted = item.colorize(Color::rgb(200, 200, 100));
        assert_eq!(tinted, Color::rgb(200, 100, 0));

        let mut svg = SvgChartContext::new(100, 100);
        item.draw(&mapper(), &mut svg);
        let output = svg.to_svg_string();
        assert!(output.matches("<rect").count() >= 4);
        assert!(output.contains("<rect"));
        assert_eq!(item.title(), "image");
        assert_eq!(item.legend_label(), Some("image"));
    }

    #[test]
    fn degenerate_empty_and_out_of_range_images_do_not_panic() {
        let map = mapper();
        let mut ctx = MemoryChartContext::default();
        ImageItem::empty("empty").draw(&map, &mut ctx);
        assert!(ctx.commands.is_empty());
        assert!(ImageItem::empty("empty").bounding_rect().is_none());

        let out = ImageItem::new("out", sample_image()).with_data_rect(100.0, 100.0, 4.0, 4.0);
        let mut ctx = MemoryChartContext::default();
        out.draw(&map, &mut ctx);
        assert!(ctx.commands.is_empty(), "off-canvas image draws nothing");

        let single = ImageData::new(1, 1, vec![Color::BLACK]).expect("single");
        let item = ImageItem::new("single", single);
        let mut ctx = MemoryChartContext::default();
        item.draw(&map, &mut ctx);
        assert_eq!(ctx.commands.len(), 1);

        assert!(ImageData::new(0, 1, vec![]).is_none());
        assert!(ImageData::new(2, 2, vec![Color::BLACK]).is_none());
        let mut item = ImageItem::new("guard", sample_image());
        item.set_data_rect(0.0, 0.0, -1.0, 1.0);
        assert_eq!(item.data_rect(), (0.0, 0.0, 2.0, 2.0));
        item.set_uv_rect(f64::NAN, 0.0, 1.0, 1.0);
        assert_eq!(item.uv_rect(), (0.0, 0.0, 1.0, 1.0));
        item.set_image(None);
        assert!(!item.has_image());
    }
}
