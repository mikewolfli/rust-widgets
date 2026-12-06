// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Image format enumeration and pixel-data containers.
//!
//! # Format support matrix (truthful)
//!
//! The [`ImageFormat`] enum is a format identifier list; it does **not** imply
//! that this crate ships a codec for every variant. Actual codec status:
//!
//! - **Decoded**: PNG, JPEG, BMP, QOI, Farbfeld, PNM (P1-P6), GIF, WebP,
//!   TIFF, AVIF, ICO and SVG/SVGZ when the `image` capability is enabled.
//! - GIF and animated WebP are represented by the existing single-frame API,
//!   so decoding returns the first frame and does not preserve animation timing.
//!
//! Decoders never return fabricated placeholder pixels.

use std::time::Duration;

/// Image format identifier.
///
/// See the module docs for which formats are actually decodable/encodable
/// in this crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ImageFormat {
    /// Unknown/unrecognized format.
    #[default]
    Unknown,
    /// Raw RGBA pixel data (8 bits per channel).
    Rgba8,
    /// Raw RGB pixel data (8 bits per channel).
    Rgb8,
    /// Portable Network Graphics.
    Png,
    /// Joint Photographic Experts Group.
    Jpeg,
    /// Bitmap.
    Bmp,
    /// Graphics Interchange Format (static and animated).
    Gif,
    /// WebP (both lossy and lossless).
    WebP,
    /// Tagged Image File Format.
    Tiff,
    /// AV1 Image File Format.
    Avif,
    /// ICO (Windows icon).
    Ico,
    /// Netpbm (PBM/PGM/PPM/PAM).
    Pnm,
    /// Quite OK Image format.
    Qoi,
    /// Farbfeld (lossless image format).
    Farbfeld,
    /// Scalable Vector Graphics.
    Svg,
    /// Compressed SVG (.svgz).
    Svgz,
}

/// Decoded animation frames with per-frame delays.
#[derive(Debug, Clone)]
pub struct DecodedAnimation {
    /// Frames in display order.
    pub frames: Vec<DecodedImage>,
    /// Delay before each corresponding frame is shown.
    pub delays: Vec<Duration>,
    /// Number of repeats; `None` means infinite looping.
    pub loop_count: Option<u32>,
}

impl DecodedAnimation {
    /// Creates an animation after validating its frame metadata lengths.
    pub fn new(
        frames: Vec<DecodedImage>,
        delays: Vec<Duration>,
        loop_count: Option<u32>,
    ) -> Result<Self, String> {
        if frames.len() != delays.len() {
            return Err(format!(
                "animation frame and delay counts differ: {} frames but {} delays; expected exactly one delay per frame",
                frames.len(),
                delays.len()
            ));
        }
        Ok(Self { frames, delays, loop_count })
    }

    /// Returns the number of decoded frames.
    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }
}

impl ImageFormat {
    /// Returns the MIME type string for this format.
    pub fn mime_type(&self) -> &'static str {
        match self {
            ImageFormat::Unknown => "application/octet-stream",
            ImageFormat::Rgba8 => "image/x-rgba",
            ImageFormat::Rgb8 => "image/x-rgb",
            ImageFormat::Png => "image/png",
            ImageFormat::Jpeg => "image/jpeg",
            ImageFormat::Bmp => "image/bmp",
            ImageFormat::Gif => "image/gif",
            ImageFormat::WebP => "image/webp",
            ImageFormat::Tiff => "image/tiff",
            ImageFormat::Avif => "image/avif",
            ImageFormat::Ico => "image/x-icon",
            ImageFormat::Pnm => "image/x-portable-anymap",
            ImageFormat::Qoi => "image/x-qoi",
            ImageFormat::Farbfeld => "image/x-farbfeld",
            ImageFormat::Svg => "image/svg+xml",
            ImageFormat::Svgz => "image/svg+xml-compressed",
        }
    }

    /// Returns the common file extension (without dot) for this format.
    pub fn extension(&self) -> &'static str {
        match self {
            ImageFormat::Unknown => "bin",
            ImageFormat::Rgba8 => "rgba",
            ImageFormat::Rgb8 => "rgb",
            ImageFormat::Png => "png",
            ImageFormat::Jpeg => "jpg",
            ImageFormat::Bmp => "bmp",
            ImageFormat::Gif => "gif",
            ImageFormat::WebP => "webp",
            ImageFormat::Tiff => "tiff",
            ImageFormat::Avif => "avif",
            ImageFormat::Ico => "ico",
            ImageFormat::Pnm => "pnm",
            ImageFormat::Qoi => "qoi",
            ImageFormat::Farbfeld => "ff",
            ImageFormat::Svg => "svg",
            ImageFormat::Svgz => "svgz",
        }
    }

    /// Returns true if this format supports animation (multiple frames).
    pub fn supports_animation(&self) -> bool {
        matches!(self, ImageFormat::Gif | ImageFormat::WebP | ImageFormat::Avif | ImageFormat::Png)
    }

    /// Returns true if this format supports lossy compression.
    pub fn supports_lossy(&self) -> bool {
        matches!(self, ImageFormat::Jpeg | ImageFormat::WebP | ImageFormat::Avif)
    }

    /// Returns true if this format supports transparency/alpha channel.
    pub fn supports_alpha(&self) -> bool {
        !matches!(self, ImageFormat::Jpeg | ImageFormat::Bmp | ImageFormat::Pnm | ImageFormat::Rgb8)
    }

    /// Returns true if this is a vector format (SVG/SVGZ).
    pub fn is_vector(&self) -> bool {
        matches!(self, ImageFormat::Svg | ImageFormat::Svgz)
    }
}

/// Pixel data representation variants.
#[derive(Debug, Clone, PartialEq)]
pub enum ImageData {
    /// 8-bit RGBA pixels (4 bytes per pixel).
    Rgba8(Vec<u8>),
    /// 8-bit RGB pixels (3 bytes per pixel).
    Rgb8(Vec<u8>),
    /// 8-bit grayscale (1 byte per pixel).
    Grayscale8(Vec<u8>),
    /// 16-bit grayscale (2 bytes per pixel, big-endian).
    Grayscale16(Vec<u8>),
    /// 16-bit RGBA pixels (8 bytes per pixel, big-endian per channel).
    Rgba16(Vec<u8>),
    /// 16-bit RGB pixels (6 bytes per pixel, big-endian per channel).
    Rgb16(Vec<u8>),
}

impl ImageData {
    /// Returns the raw pixel bytes.
    pub fn as_bytes(&self) -> &[u8] {
        match self {
            ImageData::Rgba8(d) => d,
            ImageData::Rgb8(d) => d,
            ImageData::Grayscale8(d) => d,
            ImageData::Grayscale16(d) => d,
            ImageData::Rgba16(d) => d,
            ImageData::Rgb16(d) => d,
        }
    }

    /// Consumes self and returns the raw pixel bytes.
    pub fn into_bytes(self) -> Vec<u8> {
        match self {
            ImageData::Rgba8(d) => d,
            ImageData::Rgb8(d) => d,
            ImageData::Grayscale8(d) => d,
            ImageData::Grayscale16(d) => d,
            ImageData::Rgba16(d) => d,
            ImageData::Rgb16(d) => d,
        }
    }

    /// Returns the pixel layout's name, for use in error messages.
    ///
    /// Exists so a caller that rejects a layout can say *which* one it got
    /// (`resize needs RGBA8 data, got Rgb16`) instead of only that the layout was
    /// wrong — the reader cannot fix the call without knowing the actual variant.
    pub fn variant_name(&self) -> &'static str {
        match self {
            ImageData::Rgba8(_) => "Rgba8",
            ImageData::Rgb8(_) => "Rgb8",
            ImageData::Grayscale8(_) => "Grayscale8",
            ImageData::Grayscale16(_) => "Grayscale16",
            ImageData::Rgba16(_) => "Rgba16",
            ImageData::Rgb16(_) => "Rgb16",
        }
    }

    /// Returns the number of bytes per pixel.
    pub fn bytes_per_pixel(&self) -> usize {
        match self {
            ImageData::Rgba8(_) => 4,
            ImageData::Rgb8(_) => 3,
            ImageData::Grayscale8(_) => 1,
            ImageData::Grayscale16(_) => 2,
            ImageData::Rgba16(_) => 8,
            ImageData::Rgb16(_) => 6,
        }
    }

    /// Returns the number of channels.
    pub fn channels(&self) -> usize {
        match self {
            ImageData::Rgba8(_) | ImageData::Rgba16(_) => 4,
            ImageData::Rgb8(_) | ImageData::Rgb16(_) => 3,
            ImageData::Grayscale8(_) | ImageData::Grayscale16(_) => 1,
        }
    }

    /// Converts to RGBA8. An `Rgba8` buffer is returned **cloned** unchanged.
    ///
    /// # Why the `Rgba8` arm is written out rather than `unreachable!()`
    ///
    /// The early `return` above makes the `Rgba8` arm here unreachable *today*, so it used to be
    /// an `unreachable!()`. A panic is the wrong way to express "the code above guarantees this":
    /// the guard is a `matches!` ten lines up, and a later edit that narrows or moves it turns
    /// this arm into a crash in a draw path rather than a wrong-coloured pixel. Writing the
    /// idempotent branch out costs one `clone` that the early return already pays for, and it keeps
    /// the match exhaustive over [`ImageData`] — so adding a variant is still a compile error.
    pub fn to_rgba8(&self, width: u32, height: u32) -> ImageData {
        if matches!(self, ImageData::Rgba8(_)) {
            return self.clone();
        }
        let total = (width as usize).saturating_mul(height as usize);
        match self {
            // `chunks_exact` rather than `chunks`: a trailing partial pixel is a
            // malformed buffer, and the last `chunks` slice would be shorter
            // than the tuple being unpacked, panicking on `chunk[k]`. This
            // matches the convention already used in `wgpu_backend/raster.rs`
            // and `audio/format.rs`.
            ImageData::Rgb8(d) => {
                let mut rgba = Vec::with_capacity(total * 4);
                for chunk in d.as_chunks::<3>().0 {
                    rgba.push(chunk[0]);
                    rgba.push(chunk[1]);
                    rgba.push(chunk[2]);
                    rgba.push(255);
                }
                ImageData::Rgba8(rgba)
            }
            ImageData::Grayscale8(d) => {
                let mut rgba = Vec::with_capacity(total * 4);
                for &g in d {
                    rgba.push(g);
                    rgba.push(g);
                    rgba.push(g);
                    rgba.push(255);
                }
                ImageData::Rgba8(rgba)
            }
            ImageData::Grayscale16(d) => {
                let mut rgba = Vec::with_capacity(total * 4);
                for chunk in d.as_chunks::<2>().0 {
                    let g = (u16::from_be_bytes([chunk[0], chunk[1]]) >> 8) as u8;
                    rgba.push(g);
                    rgba.push(g);
                    rgba.push(g);
                    rgba.push(255);
                }
                ImageData::Rgba8(rgba)
            }
            ImageData::Rgba16(d) => {
                let mut rgba = Vec::with_capacity(total * 4);
                for chunk in d.as_chunks::<8>().0 {
                    rgba.push((u16::from_be_bytes([chunk[0], chunk[1]]) >> 8) as u8);
                    rgba.push((u16::from_be_bytes([chunk[2], chunk[3]]) >> 8) as u8);
                    rgba.push((u16::from_be_bytes([chunk[4], chunk[5]]) >> 8) as u8);
                    rgba.push((u16::from_be_bytes([chunk[6], chunk[7]]) >> 8) as u8);
                }
                ImageData::Rgba8(rgba)
            }
            ImageData::Rgb16(d) => {
                let mut rgba = Vec::with_capacity(total * 4);
                for chunk in d.as_chunks::<6>().0 {
                    rgba.push((u16::from_be_bytes([chunk[0], chunk[1]]) >> 8) as u8);
                    rgba.push((u16::from_be_bytes([chunk[2], chunk[3]]) >> 8) as u8);
                    rgba.push((u16::from_be_bytes([chunk[4], chunk[5]]) >> 8) as u8);
                    rgba.push(255);
                }
                ImageData::Rgba8(rgba)
            }
            // The already-RGBA8 case, kept as a real answer rather than a panic: the early return
            // above handles it, and this keeps the behaviour correct if that guard ever changes.
            ImageData::Rgba8(d) => ImageData::Rgba8(d.clone()),
        }
    }
}

/// EXIF data extracted from image files.
#[derive(Debug, Clone, Default)]
pub struct ExifData {
    /// Camera make.
    pub make: String,
    /// Camera model.
    pub model: String,
    /// ISO speed rating.
    pub iso: Option<u32>,
    /// Focal length in millimeters.
    pub focal_length: Option<f64>,
    /// Aperture (F-number).
    pub aperture: Option<f64>,
    /// Exposure time in seconds.
    pub exposure_time: Option<f64>,
    /// Original date/time.
    pub date_time: Option<String>,
    /// GPS latitude in decimal degrees.
    pub gps_latitude: Option<f64>,
    /// GPS longitude in decimal degrees.
    pub gps_longitude: Option<f64>,
    /// Image width from EXIF.
    pub exif_width: Option<u32>,
    /// Image height from EXIF.
    pub exif_height: Option<u32>,
    /// Orientation (1 = normal, 3 = 180 rotated, 6 = 90 CW, 8 = 90 CCW).
    pub orientation: Option<u8>,
}

/// Parsed color space information.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorSpace {
    /// sRGB (default).
    #[default]
    Srgb,
    /// Adobe RGB.
    AdobeRgb,
    /// Linear RGB.
    LinearRgb,
    /// ProPhoto RGB.
    ProPhotoRgb,
    /// Display P3.
    DisplayP3,
    /// Grayscale.
    Grayscale,
    /// CMYK.
    Cmyk,
    /// Unknown color space.
    Unknown,
}

/// Decoded image with metadata.
#[derive(Debug, Clone)]
pub struct DecodedImage {
    /// The image format as detected.
    pub format: ImageFormat,
    /// Pixel data.
    pub data: ImageData,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// EXIF metadata (if available).
    pub exif: ExifData,
    /// Color space information.
    pub color_space: ColorSpace,
}

impl DecodedImage {
    /// Create a new decoded image.
    pub fn new(format: ImageFormat, data: ImageData, width: u32, height: u32) -> Self {
        Self {
            format,
            data,
            width,
            height,
            exif: ExifData::default(),
            color_space: ColorSpace::Srgb,
        }
    }

    /// Returns the total number of pixels.
    pub fn pixel_count(&self) -> u64 {
        self.width as u64 * self.height as u64
    }

    /// Returns a reference to the RGBA8 pixel data, converting if needed.
    pub fn as_rgba8(&self) -> ImageData {
        self.data.to_rgba8(self.width, self.height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_format_mime_types() {
        assert_eq!(ImageFormat::Png.mime_type(), "image/png");
        assert_eq!(ImageFormat::Jpeg.mime_type(), "image/jpeg");
        assert_eq!(ImageFormat::Gif.mime_type(), "image/gif");
        assert_eq!(ImageFormat::Svg.mime_type(), "image/svg+xml");
        assert_eq!(ImageFormat::Svgz.mime_type(), "image/svg+xml-compressed");
    }

    #[test]
    fn image_format_extensions() {
        assert_eq!(ImageFormat::Png.extension(), "png");
        assert_eq!(ImageFormat::WebP.extension(), "webp");
        assert_eq!(ImageFormat::Avif.extension(), "avif");
        assert_eq!(ImageFormat::Ico.extension(), "ico");
        assert_eq!(ImageFormat::Farbfeld.extension(), "ff");
    }

    #[test]
    fn image_format_supports_checks() {
        assert!(ImageFormat::Png.supports_animation());
        assert!(!ImageFormat::Jpeg.supports_animation());
        assert!(ImageFormat::Jpeg.supports_lossy());
        assert!(!ImageFormat::Png.supports_lossy());
        assert!(ImageFormat::Png.supports_alpha());
        assert!(!ImageFormat::Jpeg.supports_alpha());
        assert!(ImageFormat::Svg.is_vector());
        assert!(ImageFormat::Svgz.is_vector());
        assert!(!ImageFormat::Png.is_vector());
    }

    #[test]
    fn image_data_rgb8_to_rgba8() {
        let rgb = ImageData::Rgb8(vec![255, 0, 0, 0, 255, 0]);
        let rgba = rgb.to_rgba8(2, 1);
        if let ImageData::Rgba8(d) = rgba {
            assert_eq!(d.len(), 8);
            assert_eq!(&d[0..4], &[255, 0, 0, 255]);
            assert_eq!(&d[4..8], &[0, 255, 0, 255]);
        } else {
            panic!("Expected Rgba8");
        }
    }

    #[test]
    fn image_data_grayscale8_to_rgba8() {
        let g = ImageData::Grayscale8(vec![128, 64]);
        let rgba = g.to_rgba8(2, 1);
        if let ImageData::Rgba8(d) = rgba {
            assert_eq!(&d[0..4], &[128, 128, 128, 255]);
            assert_eq!(&d[4..8], &[64, 64, 64, 255]);
        } else {
            panic!("Expected Rgba8");
        }
    }

    #[test]
    fn decoded_image_pixel_count() {
        let img = DecodedImage::new(ImageFormat::Rgba8, ImageData::Rgba8(vec![0; 400]), 20, 20);
        assert_eq!(img.pixel_count(), 400);
    }

    #[test]
    fn image_data_bytes_per_pixel() {
        assert_eq!(ImageData::Rgba8(vec![]).bytes_per_pixel(), 4);
        assert_eq!(ImageData::Rgb8(vec![]).bytes_per_pixel(), 3);
        assert_eq!(ImageData::Grayscale8(vec![]).bytes_per_pixel(), 1);
        assert_eq!(ImageData::Grayscale16(vec![]).bytes_per_pixel(), 2);
    }
}
