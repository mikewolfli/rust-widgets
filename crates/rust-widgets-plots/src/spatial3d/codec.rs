// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Binary serialization for 3D value types and themes with magic/version checks.

use core::fmt;

use rust_widgets::core::Color;

use super::geom::Vec3;
use super::theme::{ColorMap3DAdapter, Theme3D};
use crate::base::{ColorMapPreset, HsvColorMap, LinearColorMap};

/// Magic prefix of every encoded payload (`RW3D`).
pub const DATA3D_MAGIC: [u8; 4] = *b"RW3D";
/// Current binary format version.
pub const DATA3D_VERSION: u16 = 1;

const TAG_VEC3: u8 = 1;
const TAG_COLOR: u8 = 2;
const TAG_THEME: u8 = 3;
const MAP_PRESET: u8 = 0;
const MAP_LINEAR: u8 = 1;
const MAP_RGB: u8 = 2;
const MAP_HSV: u8 = 3;

/// Why a 3D payload could not be encoded or decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Data3DCodecError {
    /// The leading magic bytes did not match [`DATA3D_MAGIC`].
    InvalidMagic,
    /// The format version is not supported.
    UnsupportedVersion(u16),
    /// The payload ended before all expected bytes were read.
    Truncated,
    /// Bytes remained after decoding the payload.
    TrailingBytes,
    /// An enum discriminant was not recognised.
    InvalidDiscriminant {
        /// What the discriminant described.
        field: &'static str,
        /// The offending value.
        value: u8,
    },
    /// The payload type tag did not match the requested decode function.
    WrongType {
        /// Expected type tag.
        expected: u8,
        /// Actual type tag.
        found: u8,
    },
    /// Theme names map to `&'static str`; unknown names cannot be represented.
    UnknownThemeName(String),
}

impl fmt::Display for Data3DCodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidMagic => write!(f, "invalid 3D payload magic"),
            Self::UnsupportedVersion(version) => {
                write!(f, "unsupported 3D payload version {version}")
            }
            Self::Truncated => write!(f, "3D payload ended unexpectedly"),
            Self::TrailingBytes => write!(f, "3D payload has trailing bytes"),
            Self::InvalidDiscriminant { field, value } => {
                write!(f, "invalid discriminant {value} for {field}")
            }
            Self::WrongType { expected, found } => {
                write!(f, "expected payload type {expected}, found {found}")
            }
            Self::UnknownThemeName(name) => write!(f, "unknown theme name `{name}`"),
        }
    }
}

impl core::error::Error for Data3DCodecError {}

fn push_f32(out: &mut Vec<u8>, value: f32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_f64(out: &mut Vec<u8>, value: f64) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_color(out: &mut Vec<u8>, color: Color) {
    out.extend_from_slice(&[color.r, color.g, color.b, color.a]);
}

fn push_vec3(out: &mut Vec<u8>, value: Vec3) {
    push_f32(out, value.x);
    push_f32(out, value.y);
    push_f32(out, value.z);
}

fn header(tag: u8) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&DATA3D_MAGIC);
    out.extend_from_slice(&DATA3D_VERSION.to_le_bytes());
    out.push(tag);
    out
}

struct Cursor<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8], expected_tag: u8) -> Result<Self, Data3DCodecError> {
        if bytes.len() < 4 || bytes[0..4] != DATA3D_MAGIC {
            return Err(Data3DCodecError::InvalidMagic);
        }
        if bytes.len() < 7 {
            return Err(Data3DCodecError::Truncated);
        }
        let version = u16::from_le_bytes([bytes[4], bytes[5]]);
        if version != DATA3D_VERSION {
            return Err(Data3DCodecError::UnsupportedVersion(version));
        }
        let tag = bytes[6];
        if tag != expected_tag {
            return Err(Data3DCodecError::WrongType { expected: expected_tag, found: tag });
        }
        Ok(Self { bytes, offset: 7 })
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8], Data3DCodecError> {
        if self.offset + count > self.bytes.len() {
            return Err(Data3DCodecError::Truncated);
        }
        let slice = &self.bytes[self.offset..self.offset + count];
        self.offset += count;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, Data3DCodecError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, Data3DCodecError> {
        let bytes = self.take(2)?;
        Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn u32(&mut self) -> Result<u32, Data3DCodecError> {
        let bytes = self.take(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn f32(&mut self) -> Result<f32, Data3DCodecError> {
        let bytes = self.take(4)?;
        Ok(f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn f64(&mut self) -> Result<f64, Data3DCodecError> {
        let bytes = self.take(8)?;
        let mut array = [0u8; 8];
        array.copy_from_slice(bytes);
        Ok(f64::from_le_bytes(array))
    }

    fn color(&mut self) -> Result<Color, Data3DCodecError> {
        let bytes = self.take(4)?;
        Ok(Color::rgba(bytes[0], bytes[1], bytes[2], bytes[3]))
    }

    fn vec3(&mut self) -> Result<Vec3, Data3DCodecError> {
        Ok(Vec3::new(self.f32()?, self.f32()?, self.f32()?))
    }

    fn finish(self) -> Result<(), Data3DCodecError> {
        if self.offset == self.bytes.len() {
            Ok(())
        } else {
            Err(Data3DCodecError::TrailingBytes)
        }
    }
}

/// Binary codec for 3D value types (`Vec3`, `Color`) and [`Theme3D`].
pub struct Data3DCodec;

impl Data3DCodec {
    /// Encodes a `Vec3`.
    pub fn encode_vec3(value: Vec3) -> Vec<u8> {
        let mut out = header(TAG_VEC3);
        push_vec3(&mut out, value);
        out
    }

    /// Decodes a `Vec3`.
    pub fn decode_vec3(bytes: &[u8]) -> Result<Vec3, Data3DCodecError> {
        let mut cursor = Cursor::new(bytes, TAG_VEC3)?;
        let value = cursor.vec3()?;
        cursor.finish()?;
        Ok(value)
    }

    /// Encodes a colour.
    pub fn encode_color(color: Color) -> Vec<u8> {
        let mut out = header(TAG_COLOR);
        push_color(&mut out, color);
        out
    }

    /// Decodes a colour.
    pub fn decode_color(bytes: &[u8]) -> Result<Color, Data3DCodecError> {
        let mut cursor = Cursor::new(bytes, TAG_COLOR)?;
        let value = cursor.color()?;
        cursor.finish()?;
        Ok(value)
    }

    /// Encodes a 3D theme and its colour map.
    ///
    /// The theme name must be one of the known preset names (`default`,
    /// `light`, `dark`, `scientific`, `high-contrast`); other names cannot be
    /// reconstructed as `&'static str` and are rejected with
    /// [`Data3DCodecError::UnknownThemeName`].
    pub fn encode_theme(theme: &Theme3D) -> Result<Vec<u8>, Data3DCodecError> {
        if theme_name_code(theme.name).is_none() {
            return Err(Data3DCodecError::UnknownThemeName(theme.name.to_string()));
        }
        let mut out = header(TAG_THEME);
        let name_bytes = theme.name.as_bytes();
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(name_bytes);
        push_color(&mut out, theme.background);
        push_color(&mut out, theme.surface);
        encode_color_map(&mut out, &theme.color_map);
        push_color(&mut out, theme.axis);
        push_color(&mut out, theme.grid);
        push_color(&mut out, theme.text);
        push_color(&mut out, theme.legend_background);
        push_color(&mut out, theme.legend_text);
        push_color(&mut out, theme.line);
        push_color(&mut out, theme.bar);
        push_color(&mut out, theme.highlight);
        push_f32(&mut out, theme.ambient_light);
        push_f32(&mut out, theme.diffuse_light);
        push_f32(&mut out, theme.specular_light);
        for component in theme.light_direction {
            push_f32(&mut out, component);
        }
        push_f32(&mut out, theme.font_size);
        push_f32(&mut out, theme.line_width);
        Ok(out)
    }

    /// Decodes a theme encoded by [`Self::encode_theme`].
    pub fn decode_theme(bytes: &[u8]) -> Result<Theme3D, Data3DCodecError> {
        let mut cursor = Cursor::new(bytes, TAG_THEME)?;
        let name_len = cursor.u16()? as usize;
        let name_bytes = cursor.take(name_len)?;
        let name_text = core::str::from_utf8(name_bytes).map_err(|_| {
            Data3DCodecError::UnknownThemeName(String::from_utf8_lossy(name_bytes).into_owned())
        })?;
        let name = theme_name_from_text(name_text)?;
        let background = cursor.color()?;
        let surface = cursor.color()?;
        let color_map = decode_color_map(&mut cursor)?;
        let axis = cursor.color()?;
        let grid = cursor.color()?;
        let text = cursor.color()?;
        let legend_background = cursor.color()?;
        let legend_text = cursor.color()?;
        let line = cursor.color()?;
        let bar = cursor.color()?;
        let highlight = cursor.color()?;
        let ambient_light = cursor.f32()?;
        let diffuse_light = cursor.f32()?;
        let specular_light = cursor.f32()?;
        let light_direction = [cursor.f32()?, cursor.f32()?, cursor.f32()?];
        let font_size = cursor.f32()?;
        let line_width = cursor.f32()?;
        cursor.finish()?;
        Ok(Theme3D {
            name,
            background,
            surface,
            color_map,
            axis,
            grid,
            text,
            legend_background,
            legend_text,
            line,
            bar,
            highlight,
            ambient_light,
            diffuse_light,
            specular_light,
            light_direction,
            font_size,
            line_width,
        })
    }
}

fn theme_name_code(name: &str) -> Option<&'static str> {
    match name {
        "default" => Some("default"),
        "light" => Some("light"),
        "dark" => Some("dark"),
        "scientific" => Some("scientific"),
        "high-contrast" => Some("high-contrast"),
        _ => None,
    }
}

fn theme_name_from_text(text: &str) -> Result<&'static str, Data3DCodecError> {
    theme_name_code(text).ok_or_else(|| Data3DCodecError::UnknownThemeName(text.to_string()))
}

fn preset_index(preset: ColorMapPreset) -> Option<u8> {
    ColorMapPreset::ALL.iter().position(|candidate| *candidate == preset).map(|index| index as u8)
}

fn encode_color_map(out: &mut Vec<u8>, map: &ColorMap3DAdapter) {
    match map {
        ColorMap3DAdapter::Preset(preset) => {
            out.push(MAP_PRESET);
            out.push(preset_index(*preset).unwrap_or(0));
        }
        ColorMap3DAdapter::Linear(linear) => {
            out.push(MAP_LINEAR);
            let stops = linear.stops();
            out.extend_from_slice(&(stops.len() as u32).to_le_bytes());
            for (position, rgba) in stops {
                push_f64(out, *position);
                out.extend_from_slice(rgba);
            }
        }
        ColorMap3DAdapter::Rgb(rgb) => {
            out.push(MAP_RGB);
            push_color(out, rgb.start);
            push_color(out, rgb.end);
        }
        ColorMap3DAdapter::Hsv(hsv) => {
            out.push(MAP_HSV);
            push_f64(out, hsv.saturation);
            push_f64(out, hsv.value);
            out.push(u8::from(hsv.reversed));
        }
    }
}

fn decode_color_map(cursor: &mut Cursor<'_>) -> Result<ColorMap3DAdapter, Data3DCodecError> {
    let tag = cursor.u8()?;
    match tag {
        MAP_PRESET => {
            let index = cursor.u8()?;
            let preset = ColorMapPreset::ALL.get(index as usize).copied().ok_or(
                Data3DCodecError::InvalidDiscriminant { field: "color map preset", value: index },
            )?;
            Ok(ColorMap3DAdapter::Preset(preset))
        }
        MAP_LINEAR => {
            let count = cursor.u32()? as usize;
            if count > 4096 {
                return Err(Data3DCodecError::Truncated);
            }
            let mut stops = Vec::with_capacity(count);
            for _ in 0..count {
                let position = cursor.f64()?;
                let rgba = cursor.take(4)?;
                stops.push((position, [rgba[0], rgba[1], rgba[2], rgba[3]]));
            }
            Ok(ColorMap3DAdapter::Linear(LinearColorMap::new(stops)))
        }
        MAP_RGB => {
            let start = cursor.color()?;
            let end = cursor.color()?;
            Ok(ColorMap3DAdapter::rgb(start, end))
        }
        MAP_HSV => {
            let saturation = cursor.f64()?;
            let value = cursor.f64()?;
            let reversed = match cursor.u8()? {
                0 => false,
                1 => true,
                other => {
                    return Err(Data3DCodecError::InvalidDiscriminant {
                        field: "hsv reversed",
                        value: other,
                    })
                }
            };
            Ok(ColorMap3DAdapter::Hsv(
                HsvColorMap::new().with_saturation(saturation).with_value(value).reversed(reversed),
            ))
        }
        other => Err(Data3DCodecError::InvalidDiscriminant { field: "color map", value: other }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vec3_and_color_round_trip_with_validation() {
        let vector = Vec3::new(1.5, -2.25, 3.75);
        let encoded = Data3DCodec::encode_vec3(vector);
        assert_eq!(&encoded[0..4], b"RW3D");
        assert_eq!(Data3DCodec::decode_vec3(&encoded), Ok(vector));

        let color = Color::rgba(1, 2, 3, 4);
        let encoded = Data3DCodec::encode_color(color);
        assert_eq!(Data3DCodec::decode_color(&encoded), Ok(color));

        let mut bad_magic = Data3DCodec::encode_vec3(vector);
        bad_magic[0] = b'X';
        assert_eq!(Data3DCodec::decode_vec3(&bad_magic), Err(Data3DCodecError::InvalidMagic));

        let mut bad_version = Data3DCodec::encode_vec3(vector);
        bad_version[4] = 99;
        assert_eq!(
            Data3DCodec::decode_vec3(&bad_version),
            Err(Data3DCodecError::UnsupportedVersion(99))
        );
        let truncated = Data3DCodec::encode_vec3(vector);
        assert_eq!(
            Data3DCodec::decode_vec3(&truncated[..truncated.len() - 1]),
            Err(Data3DCodecError::Truncated)
        );
        let mut trailing = Data3DCodec::encode_vec3(vector);
        trailing.push(0);
        assert_eq!(Data3DCodec::decode_vec3(&trailing), Err(Data3DCodecError::TrailingBytes));
        let color_bytes = Data3DCodec::encode_color(color);
        assert_eq!(
            Data3DCodec::decode_vec3(&color_bytes),
            Err(Data3DCodecError::WrongType { expected: TAG_VEC3, found: TAG_COLOR })
        );
        assert!(Data3DCodec::decode_vec3(&[]).is_err());
    }

    #[test]
    fn every_preset_theme_round_trips() {
        let themes = [
            Theme3D::default(),
            Theme3D::light(),
            Theme3D::dark(),
            Theme3D::scientific(),
            Theme3D::high_contrast(),
        ];
        for theme in themes {
            let encoded = Data3DCodec::encode_theme(&theme).expect("encodable");
            let decoded = Data3DCodec::decode_theme(&encoded).expect("decodable");
            assert_eq!(decoded, theme);
        }
    }

    #[test]
    fn all_colour_map_variants_round_trip() {
        let base = Theme3D::dark();
        let variants = [
            ColorMap3DAdapter::preset(ColorMapPreset::Plasma),
            ColorMap3DAdapter::linear(LinearColorMap::new(vec![
                (0.0, [0, 0, 0, 255]),
                (1.0, [255, 255, 255, 255]),
            ])),
            ColorMap3DAdapter::rgb(Color::RED, Color::BLUE),
            ColorMap3DAdapter::hsv(0.8, 0.7, true),
        ];
        for adapter in variants {
            let mut theme = base.clone();
            theme.color_map = adapter;
            let encoded = Data3DCodec::encode_theme(&theme).expect("encodable");
            assert_eq!(Data3DCodec::decode_theme(&encoded), Ok(theme));
        }
    }

    #[test]
    fn unknown_theme_name_and_corrupt_map_tags_fail_honestly() {
        let theme = Theme3D { name: "custom-name", ..Default::default() };
        assert_eq!(
            Data3DCodec::encode_theme(&theme),
            Err(Data3DCodecError::UnknownThemeName("custom-name".to_string()))
        );

        let encoded = Data3DCodec::encode_theme(&Theme3D::default()).expect("encodable");
        // Corrupt the colour-map tag: name length (2) + name bytes (7) + background/surface (8).
        let map_offset = 7 + 2 + "default".len() + 8;
        let mut corrupt = encoded.clone();
        corrupt[map_offset] = 99;
        assert_eq!(
            Data3DCodec::decode_theme(&corrupt),
            Err(Data3DCodecError::InvalidDiscriminant { field: "color map", value: 99 })
        );
        let mut corrupt_preset = encoded.clone();
        corrupt_preset[map_offset + 1] = 250;
        assert!(matches!(
            Data3DCodec::decode_theme(&corrupt_preset),
            Err(Data3DCodecError::InvalidDiscriminant { field: "color map preset", .. })
        ));
        assert!(Data3DCodec::decode_theme(&encoded[..10]).is_err());
    }
}
