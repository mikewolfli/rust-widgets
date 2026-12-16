// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! SVG document display item.
//!
//! A limited SVG subset emitted by [`crate::engine::svg::SvgChartContext`] is
//! parsed into a [`PaintRecord`] (`line`, `rect`, `circle`, `polygon`, `path`,
//! `ellipse` and `text` with `#RRGGBB` colours and opacity attributes) and then
//! replayed through the common record path. Empty or malformed documents return an
//! error instead of panicking or drawing a blank image.

use rust_widgets::core::{Color, Rect};

use crate::engine::item::PlotItem;
use crate::engine::mapper::PointMapper;
use crate::engine::paint_record::{PaintCommand, PaintRecord};
use crate::engine::types::ChartContext;

use super::paint_record::PaintRecordItem;

/// Why an SVG document could not be turned into a [`PaintRecord`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SvgImageError {
    /// The document was empty or contained no drawable elements.
    Empty,
    /// The document was structurally malformed.
    Malformed(String),
    /// An element outside the supported subset was encountered.
    UnsupportedElement(String),
}

impl core::fmt::Display for SvgImageError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Empty => write!(f, "SVG document contains no drawable elements"),
            Self::Malformed(reason) => write!(f, "malformed SVG document: {reason}"),
            Self::UnsupportedElement(name) => {
                write!(f, "unsupported SVG element <{name}>")
            }
        }
    }
}

impl std::error::Error for SvgImageError {}

/// Parses a supported SVG document subset into a [`PaintRecord`].
pub fn parse_svg_document(svg: &str) -> Result<PaintRecord, SvgImageError> {
    let mut rest = svg.trim_start();
    if rest.is_empty() {
        return Err(SvgImageError::Empty);
    }
    let mut commands = Vec::new();
    let mut saw_root = false;
    while let Some(start) = rest.find('<') {
        rest = &rest[start..];
        if rest.starts_with("<!--") {
            let end = rest
                .find("-->")
                .ok_or_else(|| SvgImageError::Malformed("unterminated comment".to_string()))?;
            rest = &rest[end + 3..];
            continue;
        }
        let end = rest
            .find('>')
            .ok_or_else(|| SvgImageError::Malformed("unterminated tag".to_string()))?;
        let inner = rest[1..end].trim().to_string();
        rest = &rest[end + 1..];
        if inner.is_empty() || inner.starts_with('/') {
            continue;
        }
        let (name, attributes_text) = split_tag(&inner)?;
        let attributes_text = attributes_text.trim();
        let attributes_text = attributes_text.strip_suffix('/').unwrap_or(attributes_text).trim();
        if name == "svg" {
            saw_root = true;
            continue;
        }
        if !saw_root {
            return Err(SvgImageError::Malformed("element outside <svg> root".to_string()));
        }
        let attributes = parse_attributes(attributes_text)?;
        match name.as_str() {
            "line" => {
                let x1 = number(&attributes, "x1")?;
                let y1 = number(&attributes, "y1")?;
                let x2 = number(&attributes, "x2")?;
                let y2 = number(&attributes, "y2")?;
                let width = optional_number(&attributes, "stroke-width")?.unwrap_or(1.0);
                let color = color(&attributes, "stroke", "stroke-opacity")?;
                commands.push(PaintCommand::Line {
                    from: (x1, y1),
                    to: (x2, y2),
                    width: width.max(0.1),
                    color,
                });
            }
            "rect" => {
                let x = number(&attributes, "x")?;
                let y = number(&attributes, "y")?;
                let width = number(&attributes, "width")?;
                let height = number(&attributes, "height")?;
                let color = color(&attributes, "fill", "fill-opacity")?;
                commands.push(PaintCommand::Rect {
                    rect: Rect::new(
                        x.round() as i32,
                        y.round() as i32,
                        width.max(0.0).round() as u32,
                        height.max(0.0).round() as u32,
                    ),
                    color,
                });
            }
            "circle" => {
                let cx = number(&attributes, "cx")?;
                let cy = number(&attributes, "cy")?;
                let radius = number(&attributes, "r")?;
                let color = color(&attributes, "fill", "fill-opacity")?;
                commands.push(PaintCommand::Circle {
                    center: (cx, cy),
                    radius: radius.max(0.0),
                    color,
                });
            }
            "ellipse" => {
                let cx = number(&attributes, "cx")?;
                let cy = number(&attributes, "cy")?;
                let rx = number(&attributes, "rx")?;
                let ry = number(&attributes, "ry")?;
                let color = color(&attributes, "fill", "fill-opacity")?;
                let steps = 24usize;
                let points: Vec<(f32, f32)> = (0..steps)
                    .map(|step| {
                        let angle = core::f64::consts::TAU * step as f64 / steps as f64;
                        (
                            (cx as f64 + rx as f64 * angle.cos()) as f32,
                            (cy as f64 + ry as f64 * angle.sin()) as f32,
                        )
                    })
                    .collect();
                commands.push(PaintCommand::Polygon { points, color });
            }
            "polygon" => {
                let raw = attribute(&attributes, "points").ok_or_else(|| {
                    SvgImageError::Malformed("polygon missing points".to_string())
                })?;
                let points = parse_points(raw)?;
                let color = color(&attributes, "fill", "fill-opacity")?;
                commands.push(PaintCommand::Polygon { points, color });
            }
            "path" => {
                let data = attribute(&attributes, "d")
                    .ok_or_else(|| SvgImageError::Malformed("path missing d".to_string()))?;
                let width = optional_number(&attributes, "stroke-width")?.unwrap_or(1.0);
                let color = color(&attributes, "stroke", "stroke-opacity")?;
                let points = parse_path(data)?;
                for pair in points.windows(2) {
                    commands.push(PaintCommand::Line {
                        from: pair[0],
                        to: pair[1],
                        width: width.max(0.1),
                        color,
                    });
                }
            }
            "text" => {
                let x = number(&attributes, "x")?;
                let y = number(&attributes, "y")?;
                let font_size = number(&attributes, "font-size")?;
                let color = color(&attributes, "fill", "fill-opacity")?;
                let closing = rest.find("</text>").ok_or_else(|| {
                    SvgImageError::Malformed("unterminated <text> element".to_string())
                })?;
                let raw_text = &rest[..closing];
                rest = &rest[closing + "</text>".len()..];
                let text = unescape_text(raw_text);
                if !text.is_empty() {
                    commands.push(PaintCommand::Text {
                        text,
                        pos: (x, y - font_size * 0.8),
                        font_size,
                        color,
                    });
                }
            }
            other => return Err(SvgImageError::UnsupportedElement(other.to_string())),
        }
    }
    if !saw_root {
        return Err(SvgImageError::Malformed("missing <svg> root element".to_string()));
    }
    if commands.is_empty() {
        return Err(SvgImageError::Empty);
    }
    let record = PaintRecord::from_commands(commands);
    if record.is_empty() {
        return Err(SvgImageError::Empty);
    }
    Ok(record)
}

/// A plot item displaying an SVG document through the [`PaintRecord`] replay path.
pub struct SvgImageItem {
    item: PaintRecordItem,
}

impl SvgImageItem {
    /// Parses `svg` and builds an item displaying the result.
    pub fn from_svg(title: impl Into<String>, svg: &str) -> Result<Self, SvgImageError> {
        let record = parse_svg_document(svg)?;
        Ok(Self { item: PaintRecordItem::new(title, record) })
    }

    /// Builder helper setting the data-space anchor rectangle.
    pub fn with_anchor_rect(mut self, anchor_rect: (f64, f64, f64, f64)) -> Self {
        self.item.set_anchor_rect(Some(anchor_rect));
        self
    }

    /// Builder helper enabling or disabling aspect-ratio preservation.
    pub fn with_preserve_aspect(mut self, preserve: bool) -> Self {
        self.item.set_preserve_aspect(preserve);
        self
    }

    /// The parsed record.
    pub fn record(&self) -> &PaintRecord {
        self.item.record()
    }

    /// The data-space anchor rectangle, if configured.
    pub fn anchor_rect(&self) -> Option<(f64, f64, f64, f64)> {
        self.item.anchor_rect()
    }

    /// Sets or clears the data-space anchor rectangle.
    pub fn set_anchor_rect(&mut self, anchor_rect: Option<(f64, f64, f64, f64)>) {
        self.item.set_anchor_rect(anchor_rect);
    }

    /// Whether the document keeps its aspect ratio inside the target rectangle.
    pub fn preserve_aspect(&self) -> bool {
        self.item.preserve_aspect()
    }

    /// Enables or disables aspect-ratio preservation.
    pub fn set_preserve_aspect(&mut self, preserve: bool) {
        self.item.set_preserve_aspect(preserve);
    }
}

impl PlotItem for SvgImageItem {
    fn title(&self) -> &str {
        self.item.title()
    }

    fn is_visible(&self) -> bool {
        self.item.is_visible()
    }

    fn set_visible(&mut self, visible: bool) {
        self.item.set_visible(visible);
    }

    fn bounding_rect(&self) -> Option<(f64, f64, f64, f64)> {
        self.item.bounding_rect()
    }

    fn legend_label(&self) -> Option<&str> {
        self.item.legend_label()
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        self.item.draw(mapper, ctx);
    }

    fn dirty_notify(&self) -> bool {
        self.item.dirty_notify()
    }
}

fn split_tag(inner: &str) -> Result<(String, &str), SvgImageError> {
    let trimmed = inner.trim();
    let split = trimmed.find(|ch: char| ch.is_whitespace() || ch == '/').unwrap_or(trimmed.len());
    let name = &trimmed[..split];
    if name.is_empty() {
        return Err(SvgImageError::Malformed("empty tag name".to_string()));
    }
    Ok((name.to_ascii_lowercase(), &trimmed[split..]))
}

fn parse_attributes(text: &str) -> Result<Vec<(String, String)>, SvgImageError> {
    let mut attributes = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        while index < chars.len() && chars[index].is_whitespace() {
            index += 1;
        }
        if index >= chars.len() {
            break;
        }
        let name_start = index;
        while index < chars.len() && chars[index] != '=' && !chars[index].is_whitespace() {
            index += 1;
        }
        let name: String = chars[name_start..index].iter().collect();
        while index < chars.len() && chars[index].is_whitespace() {
            index += 1;
        }
        if index >= chars.len() || chars[index] != '=' {
            return Err(SvgImageError::Malformed(format!("attribute '{name}' is missing '='")));
        }
        index += 1;
        while index < chars.len() && chars[index].is_whitespace() {
            index += 1;
        }
        if index >= chars.len() || (chars[index] != '"' && chars[index] != '\'') {
            return Err(SvgImageError::Malformed(format!(
                "attribute '{name}' value is not quoted"
            )));
        }
        let quote = chars[index];
        index += 1;
        let value_start = index;
        while index < chars.len() && chars[index] != quote {
            index += 1;
        }
        if index >= chars.len() {
            return Err(SvgImageError::Malformed(format!(
                "attribute '{name}' quote is unterminated"
            )));
        }
        let value: String = chars[value_start..index].iter().collect();
        index += 1;
        attributes.push((name.to_ascii_lowercase(), value));
    }
    Ok(attributes)
}

fn attribute<'a>(attributes: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attributes.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
}

fn parse_number(value: &str) -> Result<f32, SvgImageError> {
    value
        .trim()
        .parse::<f64>()
        .map(|number| number as f32)
        .map_err(|_| SvgImageError::Malformed(format!("invalid number '{value}'")))
}

fn number(attributes: &[(String, String)], name: &str) -> Result<f32, SvgImageError> {
    let raw = attribute(attributes, name)
        .ok_or_else(|| SvgImageError::Malformed(format!("missing attribute '{name}'")))?;
    parse_number(raw)
}

fn optional_number(
    attributes: &[(String, String)],
    name: &str,
) -> Result<Option<f32>, SvgImageError> {
    attribute(attributes, name).map(parse_number).transpose()
}

fn color(
    attributes: &[(String, String)],
    color_key: &str,
    opacity_key: &str,
) -> Result<Color, SvgImageError> {
    let raw = attribute(attributes, color_key)
        .ok_or_else(|| SvgImageError::Malformed(format!("missing attribute '{color_key}'")))?;
    let hex = raw.strip_prefix('#').ok_or_else(|| {
        SvgImageError::Malformed(format!("unsupported colour '{raw}', expected #RRGGBB"))
    })?;
    if hex.len() != 6 {
        return Err(SvgImageError::Malformed(format!("invalid colour '{raw}'")));
    }
    let r = u8::from_str_radix(&hex[0..2], 16)
        .map_err(|_| SvgImageError::Malformed(format!("invalid colour '{raw}'")))?;
    let g = u8::from_str_radix(&hex[2..4], 16)
        .map_err(|_| SvgImageError::Malformed(format!("invalid colour '{raw}'")))?;
    let b = u8::from_str_radix(&hex[4..6], 16)
        .map_err(|_| SvgImageError::Malformed(format!("invalid colour '{raw}'")))?;
    let opacity = match attribute(attributes, opacity_key) {
        Some(value) => parse_number(value)?.clamp(0.0, 1.0),
        None => 1.0,
    };
    Ok(Color::rgba(r, g, b, (opacity * 255.0).round() as u8))
}

fn parse_points(raw: &str) -> Result<Vec<(f32, f32)>, SvgImageError> {
    let mut points = Vec::new();
    for token in raw.split_whitespace() {
        let mut pair = token.split(',');
        let x = pair
            .next()
            .ok_or_else(|| SvgImageError::Malformed("polygon point missing x".to_string()))?;
        let y = pair
            .next()
            .ok_or_else(|| SvgImageError::Malformed("polygon point missing y".to_string()))?;
        if pair.next().is_some() {
            return Err(SvgImageError::Malformed(format!("invalid point '{token}'")));
        }
        points.push((parse_number(x)?, parse_number(y)?));
    }
    if points.len() < 3 {
        return Err(SvgImageError::Malformed("polygon needs at least three points".to_string()));
    }
    Ok(points)
}

fn parse_path(data: &str) -> Result<Vec<(f32, f32)>, SvgImageError> {
    let tokens: Vec<&str> = data.split_whitespace().collect();
    let mut points = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        match tokens[index] {
            "M" | "L" => {
                if index + 2 >= tokens.len() {
                    return Err(SvgImageError::Malformed("incomplete path coordinate".to_string()));
                }
                let x = parse_number(tokens[index + 1])?;
                let y = parse_number(tokens[index + 2])?;
                points.push((x, y));
                index += 3;
            }
            other => {
                return Err(SvgImageError::Malformed(format!(
                    "unsupported path command '{other}'"
                )));
            }
        }
    }
    Ok(points)
}

fn unescape_text(raw: &str) -> String {
    raw.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::Interval;
    use crate::engine::svg::{MemoryChartContext, SvgChartContext};
    use rust_widgets::core::Point;

    fn mapper() -> PointMapper {
        PointMapper::new(
            Rect::new(0, 0, 200, 200),
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 10.0),
        )
    }

    fn sample_svg() -> String {
        let mut svg = SvgChartContext::new(200, 200);
        svg.draw_rect(Rect::new(10, 10, 40, 30), Color::rgb(10, 20, 30));
        svg.draw_line(Point::new(0, 0), Point::new(100, 100), 2.0, Color::rgb(200, 100, 50));
        svg.draw_circle(Point::new(80, 60), 12.0, Color::rgb(0, 128, 255));
        svg.draw_polygon(
            &[Point::new(5, 5), Point::new(25, 5), Point::new(15, 25)],
            Color::rgb(50, 200, 50),
        );
        svg.draw_path(&[Point::new(1, 2), Point::new(3, 4), Point::new(5, 6)], 1.5, Color::BLACK);
        svg.draw_text("hi", Point::new(12, 20), 10.0, Color::rgb(90, 90, 90));
        svg.to_svg_string()
    }

    #[test]
    fn parse_and_replay_round_trips_supported_elements() {
        let record = parse_svg_document(&sample_svg()).expect("valid svg");
        assert_eq!(record.len(), 7, "rect + line + circle + polygon + 2 path lines + text");
        let item = SvgImageItem::from_svg("svg", &sample_svg()).expect("item");
        assert_eq!(item.title(), "svg");
        assert_eq!(item.legend_label(), Some("svg"));
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        assert_eq!(ctx.commands.len(), 7);
        assert!(ctx.commands.iter().any(|c| c.starts_with("rect:")), "{:?}", ctx.commands);
        assert!(ctx.commands.iter().any(|c| c.starts_with("circle:")), "{:?}", ctx.commands);
        assert!(ctx.commands.iter().any(|c| c.starts_with("text:hi@")), "{:?}", ctx.commands);
    }

    #[test]
    fn round_trip_preserves_drawn_geometry_coordinates() {
        let mut svg = SvgChartContext::new(100, 100);
        svg.draw_line(Point::new(0, 0), Point::new(100, 100), 1.0, Color::BLACK);
        let record = parse_svg_document(&svg.to_svg_string()).expect("record");
        match &record.commands()[0] {
            PaintCommand::Line { from, to, .. } => {
                assert!((from.0 - 0.0).abs() < 1e-3 && (from.1 - 0.0).abs() < 1e-3);
                assert!((to.0 - 100.0).abs() < 1e-3 && (to.1 - 100.0).abs() < 1e-3);
            }
            other => panic!("expected line, got {other:?}"),
        }
        let item = SvgImageItem::from_svg("roundtrip", &svg.to_svg_string())
            .expect("item")
            .with_anchor_rect((0.0, 0.0, 10.0, 10.0))
            .with_preserve_aspect(true);
        assert!(item.preserve_aspect());
        assert_eq!(item.anchor_rect(), Some((0.0, 0.0, 10.0, 10.0)));
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        assert_eq!(ctx.commands.len(), 1);
    }

    #[test]
    fn empty_and_corrupt_documents_report_errors() {
        assert_eq!(parse_svg_document("   "), Err(SvgImageError::Empty));
        assert_eq!(parse_svg_document("<svg></svg>"), Err(SvgImageError::Empty));
        assert!(matches!(parse_svg_document("<line"), Err(SvgImageError::Malformed(_))));
        assert!(matches!(
            parse_svg_document("<svg><line x1=\"0\" /></svg>"),
            Err(SvgImageError::Malformed(_))
        ));
        assert_eq!(
            parse_svg_document("<svg><g></g></svg>"),
            Err(SvgImageError::UnsupportedElement("g".to_string()))
        );
        assert!(matches!(
            parse_svg_document(
                "<svg><line x1=\"a\" y1=\"0\" x2=\"1\" y2=\"1\" stroke=\"#000000\" /></svg>"
            ),
            Err(SvgImageError::Malformed(_))
        ));
        assert!(SvgImageItem::from_svg("bad", "not svg").is_err());
        assert!(SvgImageItem::from_svg("bad", "").is_err());
    }

    #[test]
    fn visibility_and_state_can_be_updated() {
        let mut item = SvgImageItem::from_svg("svg", &sample_svg()).expect("item");
        assert!(item.dirty_notify());
        item.set_anchor_rect(Some((1.0, 1.0, 4.0, 4.0)));
        item.set_preserve_aspect(true);
        item.set_visible(false);
        assert!(!item.is_visible());
        assert_eq!(item.bounding_rect(), Some((1.0, 1.0, 4.0, 4.0)));
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        assert!(ctx.commands.is_empty());
    }
}
