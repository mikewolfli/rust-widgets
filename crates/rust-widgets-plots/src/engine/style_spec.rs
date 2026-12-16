// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Short style-format string parsing (colour, line style, marker, size).

use core::fmt;
use rust_widgets::core::Color;

use crate::items::symbols::MarkerSymbol;
use crate::items::CurveItem;

/// Line style parsed from a style string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineStyle {
    /// Solid line (`-`).
    Solid,
    /// Dashed line (`--`).
    Dashed,
    /// Dotted line (`:`).
    Dotted,
    /// Dash-dot line (`-.`).
    DashDot,
}

/// Parsed style specification.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StyleSpec {
    /// Stroke/marker colour.
    pub color: Option<Color>,
    /// Line style.
    pub line_style: Option<LineStyle>,
    /// Marker symbol.
    pub marker: Option<MarkerSymbol>,
    /// Marker size in pixels.
    pub size: Option<f32>,
}

/// Why a style string was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StyleSpecError {
    /// The input contained no style tokens.
    Empty,
    /// A token was not a recognised colour, line style, marker or size.
    UnknownToken(String),
    /// A colour token had an invalid value.
    InvalidColor(String),
    /// A marker token had no known symbol.
    InvalidMarker(String),
    /// A size token was not a positive finite number within range.
    InvalidSize(String),
}

impl fmt::Display for StyleSpecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "style string is empty"),
            Self::UnknownToken(token) => write!(f, "unknown style token `{token}`"),
            Self::InvalidColor(value) => write!(f, "invalid colour `{value}`"),
            Self::InvalidMarker(value) => write!(f, "invalid marker `{value}`"),
            Self::InvalidSize(value) => write!(f, "invalid size `{value}`"),
        }
    }
}

impl core::error::Error for StyleSpecError {}

impl StyleSpec {
    /// Parses a whitespace/comma separated style string.
    ///
    /// Accepted tokens: `#RRGGBB`, named colours (`black`, `white`, `red`,
    /// `green`, `blue`, `orange`, `purple`, `gray`, `cyan`, `magenta`,
    /// `yellow`), line styles (`-`, `--`, `:`, `-.`), markers (`o`, `s`, `d`,
    /// `^`, `v`, `+`, `x`, `*`) and sizes (`size=6`).
    pub fn parse(input: &str) -> Result<Self, StyleSpecError> {
        let mut spec = Self::default();
        let mut tokens = 0usize;
        for raw in input.split(|ch: char| ch.is_whitespace() || ch == ',') {
            let token = raw.trim();
            if token.is_empty() {
                continue;
            }
            tokens += 1;
            if let Some(value) = token.strip_prefix("size=") {
                let size = value
                    .parse::<f32>()
                    .map_err(|_| StyleSpecError::InvalidSize(value.to_string()))?;
                if !size.is_finite() || size <= 0.0 || size > 1000.0 {
                    return Err(StyleSpecError::InvalidSize(value.to_string()));
                }
                spec.size = Some(size);
                continue;
            }
            match token {
                "-" => {
                    spec.line_style = Some(LineStyle::Solid);
                    continue;
                }
                "--" => {
                    spec.line_style = Some(LineStyle::Dashed);
                    continue;
                }
                ":" => {
                    spec.line_style = Some(LineStyle::Dotted);
                    continue;
                }
                "-." => {
                    spec.line_style = Some(LineStyle::DashDot);
                    continue;
                }
                _ => {}
            }
            if let Some(color) = parse_color(token)? {
                spec.color = Some(color);
                continue;
            }
            if let Some(marker) = parse_marker(token) {
                spec.marker = Some(marker);
                continue;
            }
            return Err(StyleSpecError::UnknownToken(token.to_string()));
        }
        if tokens == 0 {
            return Err(StyleSpecError::Empty);
        }
        Ok(spec)
    }

    /// Applies the parsed colour, marker and size to a curve item.
    ///
    /// The line style is retained in the spec; curve items currently render a
    /// solid stroke, so only the supported properties are written.
    pub fn apply_to_curve(&self, item: &mut CurveItem) {
        if let Some(color) = self.color {
            item.set_color(color);
        }
        if let Some(marker) = self.marker {
            item.set_symbol(marker);
        }
        if let Some(size) = self.size {
            item.set_symbol_size(size);
        }
    }
}

fn parse_color(token: &str) -> Result<Option<Color>, StyleSpecError> {
    if let Some(hex) = token.strip_prefix('#') {
        if hex.len() != 6 {
            return Err(StyleSpecError::InvalidColor(token.to_string()));
        }
        let r = u8::from_str_radix(&hex[0..2], 16)
            .map_err(|_| StyleSpecError::InvalidColor(token.to_string()))?;
        let g = u8::from_str_radix(&hex[2..4], 16)
            .map_err(|_| StyleSpecError::InvalidColor(token.to_string()))?;
        let b = u8::from_str_radix(&hex[4..6], 16)
            .map_err(|_| StyleSpecError::InvalidColor(token.to_string()))?;
        return Ok(Some(Color::rgb(r, g, b)));
    }
    let named = match token.to_ascii_lowercase().as_str() {
        "black" => Some(Color::rgb(0, 0, 0)),
        "white" => Some(Color::rgb(255, 255, 255)),
        "red" => Some(Color::rgb(255, 0, 0)),
        "green" => Some(Color::rgb(0, 128, 0)),
        "blue" => Some(Color::rgb(0, 0, 255)),
        "orange" => Some(Color::rgb(255, 165, 0)),
        "purple" => Some(Color::rgb(128, 0, 128)),
        "gray" | "grey" => Some(Color::rgb(128, 128, 128)),
        "cyan" => Some(Color::rgb(0, 255, 255)),
        "magenta" => Some(Color::rgb(255, 0, 255)),
        "yellow" => Some(Color::rgb(255, 255, 0)),
        _ => None,
    };
    Ok(named)
}

fn parse_marker(token: &str) -> Option<MarkerSymbol> {
    match token.to_ascii_lowercase().as_str() {
        "o" | "circle" => Some(MarkerSymbol::Circle),
        "s" | "square" => Some(MarkerSymbol::Square),
        "d" | "diamond" => Some(MarkerSymbol::Diamond),
        "^" | "triangle" => Some(MarkerSymbol::Triangle),
        "v" | "triangleinverted" => Some(MarkerSymbol::TriangleInverted),
        "+" | "plus" => Some(MarkerSymbol::Plus),
        "x" | "cross" => Some(MarkerSymbol::Cross),
        "*" | "star" => Some(MarkerSymbol::Star),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legal_style_strings_parse_each_property() {
        let spec = StyleSpec::parse("#112233").expect("hex colour");
        assert_eq!(spec.color, Some(Color::rgb(0x11, 0x22, 0x33)));
        assert_eq!(StyleSpec::parse("red").expect("named").color, Some(Color::rgb(255, 0, 0)));
        assert_eq!(StyleSpec::parse("blue").expect("named").color, Some(Color::rgb(0, 0, 255)));
        assert_eq!(StyleSpec::parse("-").expect("solid").line_style, Some(LineStyle::Solid));
        assert_eq!(StyleSpec::parse("--").expect("dashed").line_style, Some(LineStyle::Dashed));
        assert_eq!(StyleSpec::parse(":").expect("dotted").line_style, Some(LineStyle::Dotted));
        assert_eq!(StyleSpec::parse("-.").expect("dashdot").line_style, Some(LineStyle::DashDot));
        assert_eq!(StyleSpec::parse("o").expect("circle").marker, Some(MarkerSymbol::Circle));
        assert_eq!(StyleSpec::parse("x").expect("cross").marker, Some(MarkerSymbol::Cross));
        assert_eq!(StyleSpec::parse("*").expect("star").marker, Some(MarkerSymbol::Star));
        assert_eq!(StyleSpec::parse("size=6.5").expect("size").size, Some(6.5));

        let combined = StyleSpec::parse("#ff0000 -- o size=4, green").expect("combined");
        assert_eq!(combined.color, Some(Color::rgb(0, 128, 0)));
        assert_eq!(combined.line_style, Some(LineStyle::Dashed));
        assert_eq!(combined.marker, Some(MarkerSymbol::Circle));
        assert_eq!(combined.size, Some(4.0));
    }

    #[test]
    fn invalid_empty_and_out_of_range_fragments_error_honestly() {
        assert_eq!(StyleSpec::parse(""), Err(StyleSpecError::Empty));
        assert_eq!(StyleSpec::parse("   ,  "), Err(StyleSpecError::Empty));
        assert_eq!(
            StyleSpec::parse("bogus"),
            Err(StyleSpecError::UnknownToken("bogus".to_string()))
        );
        assert_eq!(StyleSpec::parse("#12"), Err(StyleSpecError::InvalidColor("#12".to_string())));
        assert_eq!(
            StyleSpec::parse("#zzzzzz"),
            Err(StyleSpecError::InvalidColor("#zzzzzz".to_string()))
        );
        assert_eq!(
            StyleSpec::parse("size=abc"),
            Err(StyleSpecError::InvalidSize("abc".to_string()))
        );
        assert_eq!(StyleSpec::parse("size=0"), Err(StyleSpecError::InvalidSize("0".to_string())));
        assert_eq!(StyleSpec::parse("size=-3"), Err(StyleSpecError::InvalidSize("-3".to_string())));
        assert_eq!(
            StyleSpec::parse("size=5000"),
            Err(StyleSpecError::InvalidSize("5000".to_string()))
        );
    }

    #[test]
    fn apply_to_curve_writes_supported_fields() {
        let spec = StyleSpec::parse("#010203 * size=7").expect("valid");
        let mut curve = CurveItem::new("c", vec![(0.0, 0.0), (1.0, 1.0)]);
        spec.apply_to_curve(&mut curve);
        assert_eq!(curve.color(), Color::rgb(1, 2, 3));
        assert_eq!(curve.symbol(), MarkerSymbol::Star);
        assert_eq!(curve.style(), crate::items::CurveStyle::Lines);
    }
}
