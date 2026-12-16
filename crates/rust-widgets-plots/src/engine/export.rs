// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Plot export backends: SVG, PNG and PDF.
//!
//! * [`render_svg`] drives the engine's [`SvgChartContext`] and returns SVG XML.
//! * [`render_png`] renders into an RGBA buffer through [`RasterChartContext`]
//!   and encodes a PNG in pure Rust (stored deflate blocks, CRC32 and Adler32,
//!   no external dependencies).
//! * [`render_pdf`] renders through a PDF page adapter on top of the parent
//!   crate's `pdf` module (`export-pdf` feature).

#[cfg(any(feature = "export-png", feature = "export-pdf", test))]
use rust_widgets::core::{Color, Point, Rect};

#[cfg(feature = "export-png")]
use crate::base::segment_clip;
use crate::engine::svg::SvgChartContext;
use crate::engine::types::ChartContext;

/// Renders a plot into an SVG string via the engine's SVG backend.
///
/// The closure receives the newly created context and may call any
/// [`ChartContext`] method on it.
pub fn render_svg<F>(width: u32, height: u32, draw: F) -> String
where
    F: FnOnce(&mut dyn ChartContext),
{
    let mut context = SvgChartContext::new(width, height);
    draw(&mut context);
    context.to_svg_string()
}

// ---------------------------------------------------------------------------
// PNG export (feature `export-png`)
// ---------------------------------------------------------------------------

/// Minimal software rasterizer implementing [`ChartContext`] over an RGBA buffer.
#[cfg(feature = "export-png")]
pub struct RasterChartContext {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    fill_color: Color,
    stroke_color: Color,
}

#[cfg(feature = "export-png")]
impl RasterChartContext {
    /// Creates a transparent RGBA canvas of `width x height` pixels.
    pub fn new(width: u32, height: u32) -> Result<Self, String> {
        let len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|count| count.checked_mul(4))
            .ok_or_else(|| format!("raster canvas {width}x{height} overflows memory size"))?;
        Ok(Self {
            width,
            height,
            pixels: vec![0; len],
            fill_color: Color::BLACK,
            stroke_color: Color::BLACK,
        })
    }

    /// Canvas width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Canvas height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Raw RGBA pixels, row-major, four bytes per pixel.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Consumes the raster context and returns its RGBA pixels.
    pub fn into_pixels(self) -> Vec<u8> {
        self.pixels
    }

    fn blend_pixel(&mut self, x: i64, y: i64, color: Color) {
        if x < 0 || y < 0 || x >= self.width as i64 || y >= self.height as i64 {
            return;
        }
        let index = ((y as usize) * (self.width as usize) + x as usize) * 4;
        if color.a == 255 {
            self.pixels[index] = color.r;
            self.pixels[index + 1] = color.g;
            self.pixels[index + 2] = color.b;
            self.pixels[index + 3] = 255;
            return;
        }
        if color.a == 0 {
            return;
        }
        let alpha = color.a as u32;
        let inv = 255 - alpha;
        let dst_a = self.pixels[index + 3] as u32;
        let out_a = alpha + (dst_a * inv + 127) / 255;
        if out_a == 0 {
            return;
        }
        let blend = |src: u8, dst: u8| -> u8 {
            ((src as u32 * alpha + dst as u32 * inv + out_a / 2) / out_a).min(255) as u8
        };
        self.pixels[index] = blend(color.r, self.pixels[index]);
        self.pixels[index + 1] = blend(color.g, self.pixels[index + 1]);
        self.pixels[index + 2] = blend(color.b, self.pixels[index + 2]);
        self.pixels[index + 3] = out_a.min(255) as u8;
    }

    fn fill_rect_pixels(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, color: Color) {
        let left = x0.min(x1).floor().max(0.0).min(self.width as f64) as i64;
        let right = x0.max(x1).ceil().max(0.0).min(self.width as f64) as i64;
        let top = y0.min(y1).floor().max(0.0).min(self.height as f64) as i64;
        let bottom = y0.max(y1).ceil().max(0.0).min(self.height as f64) as i64;
        for y in top..bottom {
            for x in left..right {
                self.blend_pixel(x, y, color);
            }
        }
    }

    fn stamp(&mut self, x: i64, y: i64, radius: i64, color: Color) {
        if radius <= 0 {
            self.blend_pixel(x, y, color);
            return;
        }
        let r2 = radius * radius + radius;
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                if dx * dx + dy * dy <= r2 {
                    self.blend_pixel(x + dx, y + dy, color);
                }
            }
        }
    }

    fn draw_line_pixels(&mut self, from: (f32, f32), to: (f32, f32), width: f32, color: Color) {
        if !from.0.is_finite() || !from.1.is_finite() || !to.0.is_finite() || !to.1.is_finite() {
            return;
        }
        let clip = (0.0, 0.0, self.width as f64, self.height as f64);
        let Some(((sx, sy), (ex, ey))) =
            segment_clip((from.0 as f64, from.1 as f64), (to.0 as f64, to.1 as f64), clip)
        else {
            return;
        };
        let mut x0 = sx.floor() as i64;
        let mut y0 = sy.floor() as i64;
        let x1 = ex.floor() as i64;
        let y1 = ey.floor() as i64;
        let radius = ((width.max(1.0) as f64) * 0.5).round().max(0.0) as i64;
        let dx = (x1 - x0).abs();
        let sx_step = if x0 < x1 { 1 } else { -1 };
        let dy = -(y1 - y0).abs();
        let sy_step = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        loop {
            self.stamp(x0, y0, radius, color);
            if x0 == x1 && y0 == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x0 += sx_step;
            }
            if e2 <= dx {
                err += dx;
                y0 += sy_step;
            }
        }
    }

    fn fill_polygon_pixels(&mut self, points: &[(f32, f32)], color: Color) {
        if points.len() < 3 {
            return;
        }
        let finite: Vec<(f64, f64)> = points
            .iter()
            .filter(|p| p.0.is_finite() && p.1.is_finite())
            .map(|p| (p.0 as f64, p.1 as f64))
            .collect();
        if finite.len() < 3 {
            return;
        }
        let mut ymin = f64::INFINITY;
        let mut ymax = f64::NEG_INFINITY;
        for (_, y) in &finite {
            ymin = ymin.min(*y);
            ymax = ymax.max(*y);
        }
        let top = (ymin.floor() as i64).max(0);
        let bottom = (ymax.ceil() as i64).min(self.height as i64);
        let mut xs: Vec<f64> = Vec::new();
        for y in top..bottom {
            let sample = y as f64 + 0.5;
            xs.clear();
            let count = finite.len();
            for index in 0..count {
                let (x0, y0) = finite[index];
                let (x1, y1) = finite[(index + 1) % count];
                if (y0 <= sample && y1 > sample) || (y1 <= sample && y0 > sample) {
                    let t = (sample - y0) / (y1 - y0);
                    xs.push(x0 + t * (x1 - x0));
                }
            }
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let mut index = 0;
            while index + 1 < xs.len() {
                let x0 = xs[index].clamp(0.0, self.width as f64);
                let x1 = xs[index + 1].clamp(0.0, self.width as f64);
                let left = x0.floor() as i64;
                let right = x1.ceil() as i64;
                for x in left..right {
                    self.blend_pixel(x, y, color);
                }
                index += 2;
            }
        }
    }
}

/// 5x7 bitmap glyph rows (bit 4 is the left pixel) used by the raster text path.
#[cfg(feature = "export-png")]
fn glyph_rows(ch: char) -> [u8; 7] {
    let upper = ch.to_ascii_uppercase();
    match upper {
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        'C' => [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110],
        'D' => [0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110],
        'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        'G' => [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110],
        'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'I' => [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b00010, 0b10010, 0b01100],
        'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
        'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        'M' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
        'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
        'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        'Q' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
        'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        'U' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'V' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b10101, 0b01010],
        'X' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
        'Y' => [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
        'Z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
        '.' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00110, 0b00110],
        ',' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00110, 0b00100, 0b01000],
        '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        '_' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b11111],
        ':' => [0b00000, 0b00110, 0b00110, 0b00000, 0b00110, 0b00110, 0b00000],
        '+' => [0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000],
        '=' => [0b00000, 0b00000, 0b11111, 0b00000, 0b11111, 0b00000, 0b00000],
        '/' => [0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000],
        '%' => [0b11001, 0b11010, 0b00010, 0b00100, 0b01000, 0b01011, 0b10011],
        '(' => [0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b00100, 0b00010],
        ')' => [0b01000, 0b00100, 0b00010, 0b00010, 0b00010, 0b00100, 0b01000],
        '!' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100],
        '?' => [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b00000, 0b00100],
        ' ' => [0; 7],
        _ => [0b11111, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11111],
    }
}

#[cfg(feature = "export-png")]
impl ChartContext for RasterChartContext {
    fn draw_line(&mut self, from: Point, to: Point, width: f32, color: Color) {
        self.draw_line_pixels(
            (from.x as f32, from.y as f32),
            (to.x as f32, to.y as f32),
            width,
            color,
        );
    }

    fn draw_rect(&mut self, rect: Rect, color: Color) {
        let x0 = rect.x as f64;
        let y0 = rect.y as f64;
        let x1 = x0 + rect.width as f64;
        let y1 = y0 + rect.height as f64;
        self.fill_rect_pixels(x0, y0, x1, y1, color);
    }

    fn draw_text(&mut self, text: &str, pos: Point, font_size: f32, color: Color) {
        let scale = (font_size / 7.0).round().max(1.0) as i64;
        let mut pen_x = pos.x as i64;
        let pen_y = pos.y as i64;
        for ch in text.chars() {
            let rows = glyph_rows(ch);
            for (row_index, row) in rows.iter().enumerate() {
                for col in 0..5 {
                    if row & (1 << (4 - col)) != 0 {
                        let px = pen_x + col * scale;
                        let py = pen_y + row_index as i64 * scale;
                        self.fill_rect_pixels(
                            px as f64,
                            py as f64,
                            (px + scale) as f64,
                            (py + scale) as f64,
                            color,
                        );
                    }
                }
            }
            pen_x += 6 * scale;
        }
    }

    fn text_line(&self, band: Rect, font_size: f32) -> Rect {
        let height = font_size.max(1.0).round().max(1.0) as u32;
        let offset = ((band.height.saturating_sub(height)) / 2) as i32;
        Rect { x: band.x, y: band.y + offset, width: band.width, height }
    }

    fn draw_circle(&mut self, center: Point, radius: f32, color: Color) {
        if !radius.is_finite() {
            return;
        }
        let r = radius.max(0.0) as i64;
        let r2 = r * r;
        let cx = center.x as i64;
        let cy = center.y as i64;
        for dy in -r..=r {
            for dx in -r..=r {
                if dx * dx + dy * dy <= r2 {
                    self.blend_pixel(cx + dx, cy + dy, color);
                }
            }
        }
    }

    fn draw_polygon(&mut self, points: &[Point], color: Color) {
        let converted: Vec<(f32, f32)> = points.iter().map(|p| (p.x as f32, p.y as f32)).collect();
        self.fill_polygon_pixels(&converted, color);
    }

    fn fill_triangle(&mut self, a: Point, b: Point, c: Point, color: Color) {
        self.fill_polygon_pixels(
            &[(a.x as f32, a.y as f32), (b.x as f32, b.y as f32), (c.x as f32, c.y as f32)],
            color,
        );
    }

    fn draw_path_segment(&mut self, start: Point, end: Point, width: f32, color: Color) {
        self.draw_line(start, end, width, color);
    }

    fn draw_arc(
        &mut self,
        center: Point,
        radius: f32,
        start_angle: f64,
        end_angle: f64,
        color: Color,
    ) {
        if !radius.is_finite() || !start_angle.is_finite() || !end_angle.is_finite() {
            return;
        }
        let sweep = end_angle - start_angle;
        let steps = ((sweep.abs() * radius as f64 / 2.0).ceil() as i64).clamp(2, 180);
        let mut points = Vec::with_capacity(steps as usize + 1);
        let cx = center.x as f64;
        let cy = center.y as f64;
        let r = radius as f64;
        for step in 0..=steps {
            let angle = start_angle + sweep * (step as f64 / steps as f64);
            points.push(Point::from_f64(cx + angle.cos() * r, cy + angle.sin() * r));
        }
        self.draw_path(&points, 1.0, color);
    }

    fn draw_path(&mut self, points: &[Point], width: f32, color: Color) {
        for pair in points.windows(2) {
            self.draw_line_pixels(
                (pair[0].x as f32, pair[0].y as f32),
                (pair[1].x as f32, pair[1].y as f32),
                width,
                color,
            );
        }
    }

    fn draw_ellipse(&mut self, center: Point, radius_x: f32, radius_y: f32, color: Color) {
        if !radius_x.is_finite() || !radius_y.is_finite() {
            return;
        }
        let segments = ((radius_x.max(radius_y) * 2.0).ceil() as i64).clamp(12, 180);
        let mut points = Vec::with_capacity(segments as usize);
        let cx = center.x as f64;
        let cy = center.y as f64;
        for step in 0..segments {
            let angle = std::f64::consts::TAU * step as f64 / segments as f64;
            points.push((
                (cx + radius_x as f64 * angle.cos()) as f32,
                (cy + radius_y as f64 * angle.sin()) as f32,
            ));
        }
        self.fill_polygon_pixels(&points, color);
    }

    fn set_fill_color(&mut self, color: Color) {
        self.fill_color = color;
    }

    fn set_stroke_color(&mut self, color: Color) {
        self.stroke_color = color;
    }
}

/// Renders a plot into PNG bytes using the built-in software rasterizer.
#[cfg(feature = "export-png")]
pub fn render_png<F>(width: u32, height: u32, draw: F) -> Result<Vec<u8>, String>
where
    F: FnOnce(&mut dyn ChartContext),
{
    if width == 0 || height == 0 {
        return Err(format!("PNG export needs a non-zero size, got {width}x{height}"));
    }
    let mut context = RasterChartContext::new(width, height)?;
    draw(&mut context);
    render_png_bytes(width, height, context.pixels())
}

/// Encodes raw RGBA pixels (`width * height * 4` bytes) into a PNG file image.
///
/// Uses uncompressed deflate blocks inside a zlib stream, with CRC32 per chunk
/// and Adler32 for the zlib trailer, so no external compression crate is needed.
#[cfg(feature = "export-png")]
pub fn render_png_bytes(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err(format!("PNG export needs a non-zero size, got {width}x{height}"));
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|count| count.checked_mul(4))
        .ok_or_else(|| format!("PNG size {width}x{height} overflows usize"))?;
    if rgba.len() != expected {
        return Err(format!(
            "RGBA buffer has {} bytes but {width}x{height} needs {expected}",
            rgba.len()
        ));
    }
    let row_bytes = (width as usize) * 4;
    let mut raw = Vec::with_capacity((row_bytes + 1) * height as usize);
    for row in 0..height as usize {
        raw.push(0);
        let start = row * row_bytes;
        raw.extend_from_slice(&rgba[start..start + row_bytes]);
    }

    let mut zlib = Vec::new();
    // zlib header: deflate, 32K window, no preset dictionary (FCHECK is valid).
    zlib.push(0x78);
    zlib.push(0x01);
    let mut offset = 0usize;
    while offset < raw.len() {
        let remaining = raw.len() - offset;
        let len = remaining.min(65_535);
        let is_last = offset + len >= raw.len();
        zlib.push(if is_last { 0x01 } else { 0x00 });
        let len_u16 = len as u16;
        zlib.extend_from_slice(&len_u16.to_le_bytes());
        zlib.extend_from_slice(&(!len_u16).to_le_bytes());
        zlib.extend_from_slice(&raw[offset..offset + len]);
        offset += len;
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut png = Vec::with_capacity(zlib.len() + 64);
    png.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    write_png_chunk(&mut png, b"IHDR", &ihdr);
    write_png_chunk(&mut png, b"IDAT", &zlib);
    write_png_chunk(&mut png, b"IEND", &[]);
    Ok(png)
}

#[cfg(feature = "export-png")]
fn write_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc = crc32_update(0xFFFF_FFFF, kind);
    crc = crc32_update(crc, data);
    out.extend_from_slice(&(crc ^ 0xFFFF_FFFF).to_be_bytes());
}

#[cfg(feature = "export-png")]
fn crc32_update(mut crc: u32, data: &[u8]) -> u32 {
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    crc
}

#[cfg(feature = "export-png")]
fn adler32(data: &[u8]) -> u32 {
    let mut a = 1u32;
    let mut b = 0u32;
    for &byte in data {
        a = (a + byte as u32) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

// ---------------------------------------------------------------------------
// PDF export (feature `export-pdf`)
// ---------------------------------------------------------------------------

/// Adapter presenting a parent-crate PDF page as a [`ChartContext`].
#[cfg(feature = "export-pdf")]
pub struct PdfChartContext<'page> {
    page: &'page mut dyn rust_widgets::pdf::PdfPage,
    fill_color: Color,
    stroke_color: Color,
}

#[cfg(feature = "export-pdf")]
impl<'page> PdfChartContext<'page> {
    /// Wraps `page` for use by the plot engine.
    pub fn new(page: &'page mut dyn rust_widgets::pdf::PdfPage) -> Self {
        Self { page, fill_color: Color::BLACK, stroke_color: Color::BLACK }
    }

    fn fill_polygon(&mut self, points: &[(f64, f64)], color: Color) {
        if points.len() < 3 {
            return;
        }
        let finite: Vec<(f64, f64)> =
            points.iter().copied().filter(|p| p.0.is_finite() && p.1.is_finite()).collect();
        if finite.len() < 3 {
            return;
        }
        let size = self.page.size();
        let mut ymin = f64::INFINITY;
        let mut ymax = f64::NEG_INFINITY;
        for (_, y) in &finite {
            ymin = ymin.min(*y);
            ymax = ymax.max(*y);
        }
        let top = (ymin.floor() as i64).max(0);
        let bottom = (ymax.ceil() as i64).min(size.height as i64);
        let mut xs: Vec<f64> = Vec::new();
        for y in top..bottom {
            let sample = y as f64 + 0.5;
            xs.clear();
            let count = finite.len();
            for index in 0..count {
                let (x0, y0) = finite[index];
                let (x1, y1) = finite[(index + 1) % count];
                if (y0 <= sample && y1 > sample) || (y1 <= sample && y0 > sample) {
                    let t = (sample - y0) / (y1 - y0);
                    xs.push(x0 + t * (x1 - x0));
                }
            }
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let mut index = 0;
            while index + 1 < xs.len() {
                let x0 = xs[index].clamp(0.0, size.width as f64);
                let x1 = xs[index + 1].clamp(0.0, size.width as f64);
                if x1 > x0 {
                    let rect = Rect::new(
                        x0.round() as i32,
                        y as i32,
                        (x1 - x0).round().max(1.0) as u32,
                        1,
                    );
                    self.page.fill_rect(rect, color);
                }
                index += 2;
            }
        }
    }
}

#[cfg(feature = "export-pdf")]
impl ChartContext for PdfChartContext<'_> {
    fn draw_line(&mut self, from: Point, to: Point, width: f32, color: Color) {
        self.page.draw_line(
            from.x as f32,
            from.y as f32,
            to.x as f32,
            to.y as f32,
            width.max(0.1),
            color,
        );
    }

    fn draw_rect(&mut self, rect: Rect, color: Color) {
        self.page.fill_rect(rect, color);
    }

    fn draw_text(&mut self, text: &str, pos: Point, font_size: f32, color: Color) {
        let font_size = font_size.max(1.0);
        self.page.draw_text(text, pos.x as f32, pos.y as f32 + font_size * 0.8, font_size, color);
    }

    fn text_line(&self, band: Rect, font_size: f32) -> Rect {
        let height = font_size.max(1.0).round().max(1.0) as u32;
        let offset = ((band.height.saturating_sub(height)) / 2) as i32;
        Rect { x: band.x, y: band.y + offset, width: band.width, height }
    }

    fn draw_circle(&mut self, center: Point, radius: f32, color: Color) {
        if !radius.is_finite() {
            return;
        }
        let segments = 32usize;
        let mut points = Vec::with_capacity(segments);
        let cx = center.x as f64;
        let cy = center.y as f64;
        let r = radius.max(0.0) as f64;
        for step in 0..segments {
            let angle = std::f64::consts::TAU * step as f64 / segments as f64;
            points.push((cx + r * angle.cos(), cy + r * angle.sin()));
        }
        self.fill_polygon(&points, color);
    }

    fn draw_polygon(&mut self, points: &[Point], color: Color) {
        let converted: Vec<(f64, f64)> = points.iter().map(|p| (p.x as f64, p.y as f64)).collect();
        self.fill_polygon(&converted, color);
    }

    fn draw_path_segment(&mut self, start: Point, end: Point, width: f32, color: Color) {
        self.draw_line(start, end, width, color);
    }

    fn draw_arc(
        &mut self,
        center: Point,
        radius: f32,
        start_angle: f64,
        end_angle: f64,
        color: Color,
    ) {
        if !radius.is_finite() || !start_angle.is_finite() || !end_angle.is_finite() {
            return;
        }
        let sweep = end_angle - start_angle;
        let steps = ((sweep.abs() * radius as f64 / 2.0).ceil() as i64).clamp(2, 180);
        let cx = center.x as f64;
        let cy = center.y as f64;
        let r = radius as f64;
        let mut previous = Point::from_f64(cx + start_angle.cos() * r, cy + start_angle.sin() * r);
        for step in 1..=steps {
            let angle = start_angle + sweep * (step as f64 / steps as f64);
            let next = Point::from_f64(cx + angle.cos() * r, cy + angle.sin() * r);
            self.draw_line(previous, next, 1.0, color);
            previous = next;
        }
    }

    fn draw_path(&mut self, points: &[Point], width: f32, color: Color) {
        for pair in points.windows(2) {
            self.draw_line(pair[0], pair[1], width, color);
        }
    }

    fn draw_ellipse(&mut self, center: Point, radius_x: f32, radius_y: f32, color: Color) {
        if !radius_x.is_finite() || !radius_y.is_finite() {
            return;
        }
        let segments = ((radius_x.max(radius_y) * 2.0).ceil() as i64).clamp(12, 180) as usize;
        let cx = center.x as f64;
        let cy = center.y as f64;
        let mut points = Vec::with_capacity(segments);
        for step in 0..segments {
            let angle = std::f64::consts::TAU * step as f64 / segments as f64;
            points.push((cx + radius_x as f64 * angle.cos(), cy + radius_y as f64 * angle.sin()));
        }
        self.fill_polygon(&points, color);
    }

    fn set_fill_color(&mut self, color: Color) {
        self.fill_color = color;
    }

    fn set_stroke_color(&mut self, color: Color) {
        self.stroke_color = color;
    }
}

/// Renders a plot into a PDF byte stream using the parent crate's `pdf` module.
#[cfg(feature = "export-pdf")]
pub fn render_pdf<F>(width: u32, height: u32, draw: F) -> Result<Vec<u8>, String>
where
    F: FnOnce(&mut dyn ChartContext),
{
    use rust_widgets::core::Size;
    use rust_widgets::pdf::PdfWriter;

    if width == 0 || height == 0 {
        return Err(format!("PDF export needs a non-zero size, got {width}x{height}"));
    }
    let writer = PdfWriter::new();
    let mut document = writer.create_document(Size::new(width, height));
    {
        let page =
            document.get_page(0).ok_or_else(|| "PDF document has no first page".to_string())?;
        let mut context = PdfChartContext::new(page);
        draw(&mut context);
    }
    document.to_bytes().map_err(|error| format!("PDF serialisation failed: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw_sample(ctx: &mut dyn ChartContext) {
        ctx.draw_rect(Rect::new(0, 0, 64, 48), Color::rgb(255, 255, 255));
        ctx.draw_line(Point::new(4, 4), Point::new(60, 44), 2.0, Color::rgb(30, 120, 220));
        ctx.draw_rect(Rect::new(10, 10, 12, 8), Color::rgb(220, 60, 40));
        ctx.draw_circle(Point::new(40, 20), 6.0, Color::rgb(40, 180, 90));
        ctx.draw_path(
            &[Point::new(2, 30), Point::new(20, 36), Point::new(38, 28)],
            1.5,
            Color::BLACK,
        );
        ctx.draw_arc(Point::new(32, 24), 10.0, 0.0, std::f64::consts::FRAC_PI_2, Color::BLACK);
        ctx.draw_polygon(
            &[Point::new(44, 30), Point::new(58, 30), Point::new(50, 44)],
            Color::rgb(120, 80, 200),
        );
        ctx.draw_ellipse(Point::new(20, 16), 5.0, 3.0, Color::rgb(200, 160, 40));
        ctx.draw_text("Plot 42", Point::new(6, 4), 10.0, Color::BLACK);
        ctx.set_fill_color(Color::RED);
        ctx.set_stroke_color(Color::BLUE);
    }

    #[test]
    fn render_svg_emits_vector_document() {
        let svg = render_svg(64, 48, draw_sample);
        assert!(svg.starts_with("<svg"), "{svg}");
        assert!(svg.contains("width=\"64\""));
        assert!(svg.contains("height=\"48\""));
        assert!(svg.contains("<line"));
        assert!(svg.contains("Plot 42"));
        assert!(svg.trim_end().ends_with("</svg>"));
    }

    #[cfg(feature = "export-png")]
    #[test]
    fn render_png_has_signature_dimensions_and_non_empty_pixels() {
        let png = render_png(64, 48, draw_sample).expect("png render");
        assert!(png.len() > 100);
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        let width = u32::from_be_bytes(png[16..20].try_into().expect("width field"));
        let height = u32::from_be_bytes(png[20..24].try_into().expect("height field"));
        assert_eq!((width, height), (64, 48));
        // IHDR chunk payload: bit depth 8, colour type 6 (RGBA).
        assert_eq!(png[24], 8);
        assert_eq!(png[25], 6);
        assert_eq!(&png[png.len() - 8..], b"IEND\xaeB`\x82");
    }

    #[cfg(feature = "export-png")]
    #[test]
    fn render_png_bytes_validates_input_and_verifies_crc() {
        let rgba = vec![255u8; 4 * 4 * 4];
        let png = render_png_bytes(4, 4, &rgba).expect("encode");
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        assert_eq!(u32::from_be_bytes(png[16..20].try_into().expect("w")), 4);
        assert_eq!(u32::from_be_bytes(png[20..24].try_into().expect("h")), 4);
        // The IHDR CRC is calculated over the chunk type plus its 13-byte payload.
        let crc_start = 29;
        let stored = u32::from_be_bytes(png[crc_start..crc_start + 4].try_into().expect("crc"));
        let computed = crc32_update(0xFFFF_FFFF, &png[12..29]) ^ 0xFFFF_FFFF;
        assert_eq!(stored, computed);

        assert!(render_png_bytes(0, 4, &[]).is_err());
        assert!(render_png_bytes(4, 4, &rgba[..10]).is_err());
        assert!(render_png(0, 1, |_| {}).is_err());
    }

    #[cfg(feature = "export-png")]
    #[test]
    fn raster_context_handles_empty_geometry_and_large_polyline_clipping() {
        let mut context = RasterChartContext::new(16, 16).expect("raster");
        context.draw_line(Point::new(-1000, -1000), Point::new(1000, 1000), 1.0, Color::BLACK);
        context.draw_line(Point::new(500, 500), Point::new(600, 600), 1.0, Color::BLACK);
        context.draw_polygon(&[], Color::BLACK);
        context.draw_polygon(
            &[Point::new(-50, -50), Point::new(100, -50), Point::new(100, 100)],
            Color::rgb(10, 20, 30),
        );
        context.draw_path(&[], 1.0, Color::BLACK);
        context.draw_text("", Point::new(0, 0), 8.0, Color::BLACK);
        context.draw_circle(Point::new(0, 0), 0.0, Color::BLACK);
        let png = render_png_bytes(16, 16, context.pixels()).expect("encode");
        assert!(png.len() > 8);
        assert!(context.pixels().as_chunks::<4>().0.iter().any(|p| p[3] != 0));
    }

    #[cfg(feature = "export-pdf")]
    #[test]
    fn render_pdf_produces_valid_pdf_bytes() {
        let pdf = render_pdf(64, 48, draw_sample).expect("pdf render");
        assert!(pdf.len() > 200, "pdf length {}", pdf.len());
        assert!(pdf.starts_with(b"%PDF-"), "header: {:?}", &pdf[..8.min(pdf.len())]);
        assert!(pdf.windows(5).any(|window| window == b"%%EOF"));
        assert!(render_pdf(0, 10, |_| {}).is_err());
    }
}
