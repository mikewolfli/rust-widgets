// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Colour maps, scientific presets and series colour cycling.

use rust_widgets::core::Color;

/// Maps a normalised value in `0.0..=1.0` to a colour.
pub trait ColorMap {
    /// The colour at `value`; values outside `0..=1` are clamped.
    fn color(&self, value: f64) -> Color;
}

/// A linear interpolation between RGBA stops.
#[derive(Debug, Clone, PartialEq)]
pub struct LinearColorMap {
    stops: Vec<(f64, [u8; 4])>,
}

impl LinearColorMap {
    /// Builds a map from `(position, [r, g, b, a])` stops. Stops are sorted by position;
    /// an empty stop list produces transparent black.
    pub fn new(mut stops: Vec<(f64, [u8; 4])>) -> Self {
        stops.retain(|(pos, _)| pos.is_finite());
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        Self { stops }
    }

    /// Builds a two-stop map from two colours.
    pub fn two_color(start: Color, end: Color) -> Self {
        Self::new(vec![(0.0, rgba(start)), (1.0, rgba(end))])
    }

    /// The configured stops.
    pub fn stops(&self) -> &[(f64, [u8; 4])] {
        &self.stops
    }

    /// Start colour (position 0), or black with full alpha when no stops exist.
    pub fn start_color(&self) -> Color {
        self.color(0.0)
    }

    /// End colour (position 1).
    pub fn end_color(&self) -> Color {
        self.color(1.0)
    }
}

impl ColorMap for LinearColorMap {
    fn color(&self, value: f64) -> Color {
        if self.stops.is_empty() {
            return Color::rgba(0, 0, 0, 0);
        }
        if !value.is_finite() {
            return Color::rgba(0, 0, 0, 0);
        }
        let value = value.clamp(0.0, 1.0);
        if value <= self.stops[0].0 {
            return from_rgba(self.stops[0].1);
        }
        let last = self.stops[self.stops.len() - 1];
        if value >= last.0 {
            return from_rgba(last.1);
        }
        for pair in self.stops.windows(2) {
            let (p0, c0) = pair[0];
            let (p1, c1) = pair[1];
            if value >= p0 && value <= p1 {
                let span = p1 - p0;
                let t = if span > 0.0 { (value - p0) / span } else { 0.0 };
                return Color::rgba(
                    lerp_u8(c0[0], c1[0], t),
                    lerp_u8(c0[1], c1[1], t),
                    lerp_u8(c0[2], c1[2], t),
                    lerp_u8(c0[3], c1[3], t),
                );
            }
        }
        from_rgba(last.1)
    }
}

/// Hue-saturation-value colour map. Hue spans `0..1` over the value range; saturation and
/// value are configurable.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HsvColorMap {
    /// Saturation in `0..=1`.
    pub saturation: f64,
    /// Brightness in `0..=1`.
    pub value: f64,
    /// Whether hue runs in reverse.
    pub reversed: bool,
}

impl HsvColorMap {
    /// Default rainbow HSV map.
    pub fn new() -> Self {
        Self { saturation: 1.0, value: 1.0, reversed: false }
    }

    /// Sets the saturation.
    pub fn with_saturation(mut self, saturation: f64) -> Self {
        self.saturation = saturation.clamp(0.0, 1.0);
        self
    }

    /// Sets the brightness.
    pub fn with_value(mut self, value: f64) -> Self {
        self.value = value.clamp(0.0, 1.0);
        self
    }

    /// Reverses the hue direction.
    pub fn reversed(mut self, reversed: bool) -> Self {
        self.reversed = reversed;
        self
    }
}

impl Default for HsvColorMap {
    fn default() -> Self {
        Self::new()
    }
}

impl ColorMap for HsvColorMap {
    fn color(&self, value: f64) -> Color {
        if !value.is_finite() {
            return Color::rgba(0, 0, 0, 0);
        }
        let mut hue = value.clamp(0.0, 1.0);
        if self.reversed {
            hue = 1.0 - hue;
        }
        let (r, g, b) = hsv_to_rgb(hue * 360.0, self.saturation, self.value);
        Color::rgba(r, g, b, 255)
    }
}

/// A colour map interpolating independently in RGB channels from start to end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RgbColorMap {
    /// Start colour.
    pub start: Color,
    /// End colour.
    pub end: Color,
}

impl RgbColorMap {
    /// Creates an RGB map.
    pub fn new(start: Color, end: Color) -> Self {
        Self { start, end }
    }
}

impl ColorMap for RgbColorMap {
    fn color(&self, value: f64) -> Color {
        if !value.is_finite() {
            return Color::rgba(0, 0, 0, 0);
        }
        let t = value.clamp(0.0, 1.0);
        let a = rgba(self.start);
        let b = rgba(self.end);
        Color::rgba(
            lerp_u8(a[0], b[0], t),
            lerp_u8(a[1], b[1], t),
            lerp_u8(a[2], b[2], t),
            lerp_u8(a[3], b[3], t),
        )
    }
}

/// Scientific colour-map presets (22).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorMapPreset {
    /// Perceptually uniform viridis.
    Viridis,
    /// Plasma.
    Plasma,
    /// Inferno.
    Inferno,
    /// Magma.
    Magma,
    /// Cividis.
    Cividis,
    /// Turbo.
    Turbo,
    /// Jet.
    Jet,
    /// Rainbow.
    Rainbow,
    /// Cool to warm diverging.
    CoolWarm,
    /// RdBu diverging.
    RdBu,
    /// BrBG diverging.
    BrBG,
    /// PiYG diverging.
    PiYG,
    /// Spectral.
    Spectral,
    /// Grayscale.
    Grayscale,
    /// Blues.
    Blues,
    /// Greens.
    Greens,
    /// Reds.
    Reds,
    /// Hot.
    Hot,
    /// Cool.
    Cool,
    /// Bone.
    Bone,
    /// Copper.
    Copper,
    /// Terrain.
    Terrain,
}

impl ColorMapPreset {
    /// All 22 presets in declaration order.
    pub const ALL: [ColorMapPreset; 22] = [
        Self::Viridis,
        Self::Plasma,
        Self::Inferno,
        Self::Magma,
        Self::Cividis,
        Self::Turbo,
        Self::Jet,
        Self::Rainbow,
        Self::CoolWarm,
        Self::RdBu,
        Self::BrBG,
        Self::PiYG,
        Self::Spectral,
        Self::Grayscale,
        Self::Blues,
        Self::Greens,
        Self::Reds,
        Self::Hot,
        Self::Cool,
        Self::Bone,
        Self::Copper,
        Self::Terrain,
    ];

    /// Stop table for this preset: `(position, [r, g, b, a])`.
    pub fn stops(self) -> &'static [(f64, [u8; 4])] {
        const T: [u8; 4] = [0, 0, 0, 0];
        let _ = T;
        match self {
            Self::Viridis => {
                &[(0.0, [68, 1, 84, 255]), (0.5, [33, 145, 140, 255]), (1.0, [253, 231, 37, 255])]
            }
            Self::Plasma => {
                &[(0.0, [13, 8, 135, 255]), (0.5, [204, 71, 120, 255]), (1.0, [240, 249, 33, 255])]
            }
            Self::Inferno => {
                &[(0.0, [0, 0, 4, 255]), (0.5, [187, 55, 84, 255]), (1.0, [252, 255, 164, 255])]
            }
            Self::Magma => {
                &[(0.0, [0, 0, 4, 255]), (0.5, [183, 55, 121, 255]), (1.0, [252, 253, 191, 255])]
            }
            Self::Cividis => {
                &[(0.0, [0, 32, 76, 255]), (0.5, [124, 133, 112, 255]), (1.0, [255, 234, 70, 255])]
            }
            Self::Turbo => {
                &[(0.0, [48, 18, 59, 255]), (0.5, [164, 252, 60, 255]), (1.0, [122, 4, 3, 255])]
            }
            Self::Jet => {
                &[(0.0, [0, 0, 143, 255]), (0.5, [0, 255, 0, 255]), (1.0, [128, 0, 0, 255])]
            }
            Self::Rainbow => {
                &[(0.0, [128, 0, 255, 255]), (0.5, [0, 255, 0, 255]), (1.0, [255, 0, 0, 255])]
            }
            Self::CoolWarm => {
                &[(0.0, [59, 76, 192, 255]), (0.5, [221, 221, 221, 255]), (1.0, [180, 4, 38, 255])]
            }
            Self::RdBu => {
                &[(0.0, [5, 48, 97, 255]), (0.5, [247, 247, 247, 255]), (1.0, [103, 0, 31, 255])]
            }
            Self::BrBG => {
                &[(0.0, [0, 60, 48, 255]), (0.5, [245, 245, 245, 255]), (1.0, [84, 48, 5, 255])]
            }
            Self::PiYG => {
                &[(0.0, [142, 1, 82, 255]), (0.5, [247, 247, 247, 255]), (1.0, [39, 100, 25, 255])]
            }
            Self::Spectral => {
                &[(0.0, [158, 1, 66, 255]), (0.5, [255, 255, 191, 255]), (1.0, [94, 79, 162, 255])]
            }
            Self::Grayscale => {
                &[(0.0, [0, 0, 0, 255]), (0.5, [128, 128, 128, 255]), (1.0, [255, 255, 255, 255])]
            }
            Self::Blues => &[
                (0.0, [247, 251, 255, 255]),
                (0.5, [107, 174, 214, 255]),
                (1.0, [8, 48, 107, 255]),
            ],
            Self::Greens => {
                &[(0.0, [247, 252, 245, 255]), (0.5, [116, 196, 118, 255]), (1.0, [0, 68, 27, 255])]
            }
            Self::Reds => {
                &[(0.0, [255, 245, 240, 255]), (0.5, [251, 106, 74, 255]), (1.0, [103, 0, 13, 255])]
            }
            Self::Hot => {
                &[(0.0, [0, 0, 0, 255]), (0.5, [255, 0, 0, 255]), (1.0, [255, 255, 255, 255])]
            }
            Self::Cool => {
                &[(0.0, [0, 255, 255, 255]), (0.5, [128, 128, 255, 255]), (1.0, [255, 0, 255, 255])]
            }
            Self::Bone => {
                &[(0.0, [0, 0, 0, 255]), (0.5, [140, 140, 138, 255]), (1.0, [255, 255, 255, 255])]
            }
            Self::Copper => {
                &[(0.0, [0, 0, 0, 255]), (0.5, [180, 112, 63, 255]), (1.0, [255, 199, 154, 255])]
            }
            Self::Terrain => {
                &[(0.0, [51, 51, 153, 255]), (0.5, [0, 153, 102, 255]), (1.0, [204, 153, 102, 255])]
            }
        }
    }

    /// Builds a linear colour map from this preset.
    pub fn linear(self) -> LinearColorMap {
        LinearColorMap::new(self.stops().to_vec())
    }

    /// The start colour of this preset.
    pub fn start_color(self) -> Color {
        from_rgba(self.stops()[0].1)
    }

    /// The end colour of this preset.
    pub fn end_color(self) -> Color {
        let stops = self.stops();
        from_rgba(stops[stops.len() - 1].1)
    }

    /// The colour at the midpoint of this preset.
    pub fn mid_color(self) -> Color {
        self.linear().color(0.5)
    }
}

impl ColorMap for ColorMapPreset {
    fn color(&self, value: f64) -> Color {
        self.linear().color(value)
    }
}

/// Cycles through a palette of series colours.
#[derive(Debug, Clone, PartialEq)]
pub struct ColorCycle {
    palette: Vec<Color>,
    index: usize,
}

impl ColorCycle {
    /// Creates a cycle with the default palette (10 colours).
    pub fn new() -> Self {
        Self {
            palette: vec![
                Color::rgb(31, 119, 180),
                Color::rgb(255, 127, 14),
                Color::rgb(44, 160, 44),
                Color::rgb(214, 39, 40),
                Color::rgb(148, 103, 189),
                Color::rgb(140, 86, 75),
                Color::rgb(227, 119, 194),
                Color::rgb(127, 127, 127),
                Color::rgb(188, 189, 34),
                Color::rgb(23, 190, 207),
            ],
            index: 0,
        }
    }

    /// Creates a cycle from an explicit palette. An empty palette yields black.
    pub fn with_palette(palette: Vec<Color>) -> Self {
        Self { palette, index: 0 }
    }

    /// The next colour in the cycle.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Color {
        if self.palette.is_empty() {
            return Color::rgb(0, 0, 0);
        }
        let color = self.palette[self.index % self.palette.len()];
        self.index = (self.index + 1) % self.palette.len();
        color
    }

    /// The current index.
    pub fn index(&self) -> usize {
        self.index
    }

    /// Resets the index to the start of the palette.
    pub fn reset(&mut self) {
        self.index = 0;
    }

    /// The configured palette.
    pub fn palette(&self) -> &[Color] {
        &self.palette
    }
}

impl Default for ColorCycle {
    fn default() -> Self {
        Self::new()
    }
}

fn rgba(color: Color) -> [u8; 4] {
    [color.r, color.g, color.b, color.a]
}

fn from_rgba(c: [u8; 4]) -> Color {
    Color::rgba(c[0], c[1], c[2], c[3])
}

fn lerp_u8(a: u8, b: u8, t: f64) -> u8 {
    (a as f64 + (b as f64 - a as f64) * t).round().clamp(0.0, 255.0) as u8
}

fn hsv_to_rgb(hue_deg: f64, saturation: f64, value: f64) -> (u8, u8, u8) {
    let c = value * saturation;
    let h = (hue_deg % 360.0) / 60.0;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h.floor() as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = value - c;
    (
        ((r + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_endpoints_and_midpoint() {
        for preset in ColorMapPreset::ALL {
            let stops = preset.stops();
            assert!(stops.len() >= 3, "{preset:?} needs at least three stops");
            assert_eq!(preset.color(0.0), preset.start_color());
            assert_eq!(preset.color(1.0), preset.end_color());
            let mid = preset.mid_color();
            assert!(mid.a > 0, "{preset:?} midpoint must be visible");
            assert_eq!(preset.color(-1.0), preset.start_color());
            assert_eq!(preset.color(2.0), preset.end_color());
        }
        assert_eq!(ColorMapPreset::ALL.len(), 22);
    }

    #[test]
    fn linear_map_interpolates_midpoint() {
        let map = LinearColorMap::new(vec![(0.0, [0, 0, 0, 255]), (1.0, [200, 100, 50, 255])]);
        let mid = map.color(0.5);
        assert_eq!((mid.r, mid.g, mid.b, mid.a), (100, 50, 25, 255));
        assert_eq!(map.color(f64::NAN), Color::rgba(0, 0, 0, 0));
        let empty = LinearColorMap::new(vec![]);
        assert_eq!(empty.color(0.5), Color::rgba(0, 0, 0, 0));
    }

    #[test]
    fn hsv_and_rgb_and_cycle() {
        let hsv = HsvColorMap::new();
        let red = hsv.color(0.0);
        assert_eq!((red.r, red.g, red.b), (255, 0, 0));
        let rgb = RgbColorMap::new(Color::rgb(0, 0, 0), Color::rgb(255, 255, 255));
        assert_eq!(rgb.color(0.5).r, 128);
        let mut cycle = ColorCycle::new();
        let first = cycle.next();
        assert_eq!(cycle.next(), ColorCycle::new().palette()[1]);
        assert_ne!(first, cycle.palette()[1]);
        cycle.reset();
        assert_eq!(cycle.index(), 0);
    }
}
