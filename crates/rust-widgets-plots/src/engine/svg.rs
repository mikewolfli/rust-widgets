// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! SVG chart context and in-memory chart context implementations.

use crate::engine::types::*;
use rust_widgets::core::{Color, Point, Rect};
use std::fs;

#[derive(Default)]
/// In-memory chart draw-command collector used by tests/demos.
pub struct MemoryChartContext {
    /// Recorded draw commands for tests/demos.
    pub commands: Vec<String>,
}
/// SVG chart context that emits real vector drawing output.
pub struct SvgChartContext {
    width: u32,
    height: u32,
    elements: Vec<String>,
}
impl SvgChartContext {
    /// Create SVG context with explicit viewport size.
    pub fn new(width: u32, height: u32) -> Self {
        Self { width: width.max(1), height: height.max(1), elements: Vec::new() }
    }
    /// Return SVG XML text.
    pub fn to_svg_string(&self) -> String {
        let mut svg = String::new();
        svg.push_str(&format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"0 0 {} {}\">\n",
            self.width, self.height, self.width, self.height
        ));
        for element in &self.elements {
            svg.push_str(element);
            svg.push('\n');
        }
        svg.push_str("</svg>\n");
        svg
    }
    /// Save SVG XML text to a file path.
    pub fn save(&self, path: &str) -> Result<(), std::io::Error> {
        fs::write(path, self.to_svg_string())
    }
}
impl ChartContext for SvgChartContext {
    fn draw_line(&mut self, from: Point, to: Point, width: f32, color: Color) {
        self.elements.push(format!(
            "<line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"{}\" stroke-opacity=\"{:.3}\" stroke-width=\"{:.2}\" />",
            from.x,
            from.y,
            to.x,
            to.y,
            svg_color_hex(color),
            svg_alpha(color),
            width.max(0.1)
        ));
    }
    fn draw_rect(&mut self, rect: Rect, color: Color) {
        self.elements.push(format!(
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\" fill-opacity=\"{:.3}\" stroke=\"none\" />",
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            svg_color_hex(color),
            svg_alpha(color)
        ));
    }
    fn draw_text(&mut self, text: &str, pos: Point, font_size: f32, color: Color) {
        // `ChartContext::draw_text` positions the glyph box's top-left edge. SVG `<text>`
        // places its origin on the baseline, so convert through the same 0.8 em ascent the
        // advance model uses; without this every label sat one em too high (titles were
        // clipped by the top edge of the document).
        let font_size = font_size.max(1.0);
        let baseline = pos.y as f32 + font_size * 0.8;
        self.elements.push(format!(
            "<text x=\"{:.2}\" y=\"{:.2}\" fill=\"{}\" fill-opacity=\"{:.3}\" font-size=\"{:.2}\" font-family=\"serif\">{}</text>",
            pos.x,
            baseline,
            svg_color_hex(color),
            svg_alpha(color),
            font_size,
            svg_escape_text(text)
        ));
    }

    fn draw_text_bold(&mut self, text: &str, pos: Point, font_size: f32, color: Color) {
        let font_size = font_size.max(1.0);
        let baseline = pos.y as f32 + font_size * 0.8;
        self.elements.push(format!(
            "<text x=\"{:.2}\" y=\"{:.2}\" fill=\"{}\" fill-opacity=\"{:.3}\" font-size=\"{:.2}\" font-family=\"serif\" font-weight=\"700\">{}</text>",
            pos.x,
            baseline,
            svg_color_hex(color),
            svg_alpha(color),
            font_size,
            svg_escape_text(text)
        ));
    }

    fn draw_text_rotated(
        &mut self,
        text: &str,
        pos: Point,
        angle_degrees: f32,
        font_size: f32,
        color: Color,
    ) {
        let font_size = font_size.max(1.0);
        let baseline = pos.y as f32 + font_size * 0.8;
        self.elements.push(format!(
            "<text x=\"{:.2}\" y=\"{:.2}\" fill=\"{}\" fill-opacity=\"{:.3}\" font-size=\"{:.2}\" font-family=\"serif\" transform=\"rotate({:.2} {:.2} {:.2})\">{}</text>",
            pos.x,
            baseline,
            svg_color_hex(color),
            svg_alpha(color),
            font_size,
            angle_degrees,
            pos.x,
            baseline,
            svg_escape_text(text)
        ));
    }

    fn text_line(&self, band: Rect, font_size: f32) -> Rect {
        // This context has no renderer to measure with, so the line box is the
        // font's own 1.2 em advance — consistent with the 0.8 em ascent `draw_text`
        // uses for the baseline conversion. The band's own top edge is deliberately
        // not used: it would be the halved-height origin this method exists to replace.
        let font_size = font_size.max(1.0);
        let height = (font_size * 1.2).ceil().max(1.0) as u32;
        let offset = ((band.height.saturating_sub(height)) / 2) as i32;
        Rect { x: band.x, y: band.y + offset, width: band.width, height }
    }
    fn draw_circle(&mut self, center: Point, radius: f32, color: Color) {
        self.elements.push(format!(
            "<circle cx=\"{}\" cy=\"{}\" r=\"{:.2}\" fill=\"{}\" fill-opacity=\"{:.3}\" stroke=\"none\" />",
            center.x,
            center.y,
            radius.max(0.1),
            svg_color_hex(color),
            svg_alpha(color)
        ));
    }
    fn draw_polygon(&mut self, points: &[Point], color: Color) {
        if points.is_empty() {
            return;
        }
        let pts: String =
            points.iter().map(|p| format!("{:.2},{:.2}", p.x, p.y)).collect::<Vec<_>>().join(" ");
        self.elements.push(format!(
            "<polygon points=\"{}\" fill=\"{}\" fill-opacity=\"{:.3}\" stroke=\"none\" />",
            pts,
            svg_color_hex(color),
            svg_alpha(color)
        ));
    }
    fn fill_triangle(&mut self, a: Point, b: Point, c: Point, color: Color) {
        self.elements.push(format!(
            "<polygon points=\"{:.2},{:.2} {:.2},{:.2} {:.2},{:.2}\" fill=\"{}\" fill-opacity=\"{:.3}\" stroke=\"none\" />",
            a.x,
            a.y,
            b.x,
            b.y,
            c.x,
            c.y,
            svg_color_hex(color),
            svg_alpha(color)
        ));
    }
    fn draw_path_segment(&mut self, start: Point, end: Point, width: f32, color: Color) {
        self.elements.push(format!(
            "<line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"{}\" stroke-opacity=\"{:.3}\" stroke-width=\"{:.2}\" />",
            start.x, start.y, end.x, end.y,
            svg_color_hex(color),
            svg_alpha(color),
            width.max(0.1)
        ));
    }
    fn draw_arc(
        &mut self,
        center: Point,
        radius: f32,
        start_angle: f64,
        end_angle: f64,
        color: Color,
    ) {
        // The trait's angles are radians (`-1.57..0.0` is a quarter arc), and the arc is a
        // stroked polyline exactly as the on-screen adapter paints it. The old form called
        // `to_radians` on an already-radian angle and emitted a filled fan, so a quarter arc
        // exported as a ~1.5 degree wedge that vanished next to the widget's rendering.
        let cx = center.x as f64;
        let cy = center.y as f64;
        let r = radius as f64;
        let sweep = end_angle - start_angle;
        let steps = ((sweep.abs() * r / 2.0).ceil() as i64).clamp(2, 180);
        let mut points = Vec::with_capacity(steps as usize + 1);
        for step in 0..=steps {
            let angle = start_angle + sweep * (step as f64 / steps as f64);
            points.push(Point::from_f64(cx + angle.cos() * r, cy + angle.sin() * r));
        }
        self.draw_path(&points, 1.0, color);
    }
    fn draw_path(&mut self, points: &[Point], width: f32, color: Color) {
        if points.len() < 2 {
            return;
        }
        let mut d = String::new();
        if let Some(first) = points.first() {
            d.push_str(&format!("M {:.2} {:.2}", first.x as f64, first.y as f64));
        }
        for p in &points[1..] {
            d.push_str(&format!(" L {:.2} {:.2}", p.x as f64, p.y as f64));
        }
        self.elements.push(format!(
            "<path d=\"{}\" fill=\"none\" stroke=\"{}\" stroke-opacity=\"{:.3}\" stroke-width=\"{:.2}\" />",
            d,
            svg_color_hex(color),
            svg_alpha(color),
            width.max(0.1)
        ));
    }
    fn draw_ellipse(&mut self, center: Point, radius_x: f32, radius_y: f32, color: Color) {
        self.elements.push(format!(
            "<ellipse cx=\"{}\" cy=\"{}\" rx=\"{:.2}\" ry=\"{:.2}\" fill=\"{}\" fill-opacity=\"{:.3}\" stroke=\"none\" />",
            center.x,
            center.y,
            radius_x.max(0.1),
            radius_y.max(0.1),
            svg_color_hex(color),
            svg_alpha(color)
        ));
    }
    fn set_fill_color(&mut self, _color: Color) {
        // SVG context bakes color into each element, so this is a no-op.
        // Kept for API compatibility with stateful backends.
    }
    fn set_stroke_color(&mut self, _color: Color) {
        // SVG context bakes color into each element, so this is a no-op.
        // Kept for API compatibility with stateful backends.
    }
}
/// Render chart into SVG content and write to file.
///
/// This is the engine layer's production entry point: the headless structs in
/// [`rust_widgets::widget::charts`] own no widget and no rectangle, so a chart can be
/// exported without a window, a `RenderContext` or an event loop.
///
/// # Example
///
/// ```
/// use rust_widgets::core::{Color, Rect};
/// use rust_widgets_plots::engine::charts::BarChart;
/// use rust_widgets_plots::engine::svg::render_chart_to_svg_file;
/// use rust_widgets_plots::engine::types::{Chart, ChartSeries, DataPoint};
///
/// let mut chart = BarChart::new();
/// chart.add_series(ChartSeries {
///     name: "Sales".to_string(),
///     data: vec![
///         DataPoint { x: 0.0, y: 3.0, label: None },
///         DataPoint { x: 1.0, y: 5.0, label: None },
///     ],
///     color: Color::rgb(30, 120, 220),
///     visible: true,
/// });
///
/// let path = std::env::temp_dir().join(format!(
///     "rust_widgets_chart_export_doctest_{}.svg",
///     std::process::id()
/// ));
/// let path = path.to_string_lossy().into_owned();
/// render_chart_to_svg_file(&chart, Rect::new(0, 0, 200, 120), &path).unwrap();
///
/// let svg = std::fs::read_to_string(&path).unwrap();
/// assert!(svg.starts_with("<svg"), "{svg}");
/// std::fs::remove_file(&path).ok();
/// ```
pub fn render_chart_to_svg_file(
    chart: &dyn Chart,
    rect: Rect,
    path: &str,
) -> Result<(), std::io::Error> {
    let width = (rect.x.max(0) as u32).saturating_add(rect.width);
    let height = (rect.y.max(0) as u32).saturating_add(rect.height);
    let mut context = SvgChartContext::new(width.max(1), height.max(1));
    chart.draw(rect, &mut context);
    context.save(path)
}
impl ChartContext for MemoryChartContext {
    fn draw_line(&mut self, from: Point, to: Point, width: f32, _color: Color) {
        self.commands.push(format!("line:{},{}->{},{}:{width}", from.x, from.y, to.x, to.y));
    }
    fn draw_rect(&mut self, rect: Rect, _color: Color) {
        self.commands.push(format!("rect:{},{},{},{}", rect.x, rect.y, rect.width, rect.height));
    }
    fn draw_text(&mut self, text: &str, pos: Point, font_size: f32, _color: Color) {
        self.commands.push(format!("text:{text}@{},{}:{font_size}", pos.x, pos.y));
    }
    fn text_line(&self, band: Rect, font_size: f32) -> Rect {
        // Mirrors [`SvgChartContext::text_line`]: the font's own 1.2 em line box,
        // which is the height this in-memory context can know.
        let font_size = font_size.max(1.0);
        let height = (font_size * 1.2).ceil().max(1.0) as u32;
        let offset = ((band.height.saturating_sub(height)) / 2) as i32;
        Rect { x: band.x, y: band.y + offset, width: band.width, height }
    }
    fn draw_circle(&mut self, center: Point, radius: f32, _color: Color) {
        self.commands.push(format!("circle:{},{}:{radius}", center.x, center.y));
    }
    fn draw_polygon(&mut self, points: &[Point], _color: Color) {
        let pts: String =
            points.iter().map(|p| format!("{},{}", p.x, p.y)).collect::<Vec<_>>().join(" ");
        self.commands.push(format!("polygon:[{pts}]"));
    }
    fn fill_triangle(&mut self, a: Point, b: Point, c: Point, _color: Color) {
        self.commands.push(format!("triangle:{},{},{},{},{},{}", a.x, a.y, b.x, b.y, c.x, c.y));
    }
    fn draw_path_segment(&mut self, start: Point, end: Point, width: f32, _color: Color) {
        self.commands
            .push(format!("path_segment:{},{}->{},{}:{width}", start.x, start.y, end.x, end.y));
    }
    fn draw_arc(
        &mut self,
        center: Point,
        radius: f32,
        start_angle: f64,
        end_angle: f64,
        _color: Color,
    ) {
        self.commands.push(format!(
            "arc:{},{}:{}:{}rad->{}rad",
            center.x, center.y, radius, start_angle, end_angle
        ));
    }
    fn draw_path(&mut self, points: &[Point], width: f32, _color: Color) {
        let pts: String =
            points.iter().map(|p| format!("{},{}", p.x, p.y)).collect::<Vec<_>>().join(" ");
        self.commands.push(format!("path:[{pts}]:{width}"));
    }
    fn draw_ellipse(&mut self, center: Point, radius_x: f32, radius_y: f32, _color: Color) {
        self.commands.push(format!("ellipse:{},{}:{}x{}", center.x, center.y, radius_x, radius_y));
    }
    fn set_fill_color(&mut self, color: Color) {
        self.commands.push(format!("set_fill_color:{}", svg_color_hex(color)));
    }
    fn set_stroke_color(&mut self, color: Color) {
        self.commands.push(format!("set_stroke_color:{}", svg_color_hex(color)));
    }
}
fn svg_color_hex(color: Color) -> String {
    format!("#{:02X}{:02X}{:02X}", color.r, color.g, color.b)
}
fn svg_alpha(color: Color) -> f32 {
    color.a as f32 / 255.0
}
fn svg_escape_text(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `draw_arc` takes radians and strokes the arc, matching the on-screen adapter.
    ///
    /// # The defect this pins
    ///
    /// The SVG backend called `to_radians` on an already-radian angle and emitted a filled fan:
    /// `draw_arc(c, r, -1.57, 0.0, color)` exported a ~1.5 degree wedge while the widget painted
    /// a quarter circle.
    #[test]
    fn fill_triangle_emits_a_single_filled_polygon() {
        let mut context = SvgChartContext::new(80, 80);
        context.fill_triangle(
            Point::new(10, 10),
            Point::new(70, 10),
            Point::new(40, 60),
            Color::rgb(10, 20, 30),
        );
        let svg = context.to_svg_string();
        assert!(svg.contains("<polygon points=\"10,10 70,10 40,60\""), "{svg}");
        assert!(!svg.contains("<path"), "a filled triangle is one polygon, not a stroke: {svg}");
    }

    #[test]
    fn draw_arc_uses_radians_and_strokes_the_arc() {
        let mut context = SvgChartContext::new(120, 120);
        context.draw_arc(Point::new(60, 60), 40.0, -std::f64::consts::FRAC_PI_2, 0.0, Color::BLACK);
        let svg = context.to_svg_string();
        assert!(svg.contains("<path"), "the arc is stroked: {svg}");
        assert!(!svg.contains("<polygon"), "a partial arc is not a filled wedge: {svg}");
        assert!(svg.contains("M 60.00 20.00"), "-pi/2 starts at 12 o'clock: {svg}");
        assert!(svg.contains("100.00 60.00"), "0 rad ends at 3 o'clock: {svg}");
    }
}
