// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Mesh text I/O and a plain RGBA bitmap writer.
//!
//! [`MeshIO`] encodes a [`Mesh3D`] as a line-oriented UTF-8 document and decodes
//! it back through [`Mesh3D::new`] validation. [`BitmapWriter`] is a 2D pixel
//! buffer with RGBA and uncompressed 32-bit BMP output; it is an export
//! surface, **not** a CPU 3D rasterizer (see the `spatial3d` module docs).

use super::geom::{Mesh3D, Mesh3DError, Vec3, Vertex3D};
use core::fmt;
use core::fmt::Write as _;
use rust_widgets::core::{Color, Rect};
use std::path::Path;

const MESH_IO_HEADER: &str = "RW_MESH3D 1";

/// Why mesh text decoding or file access failed.
#[derive(Debug, Clone, PartialEq)]
pub enum MeshIOError {
    /// The header line was missing or not `RW_MESH3D 1`.
    InvalidHeader(String),
    /// A required section was absent.
    MissingSection(&'static str),
    /// A line could not be parsed as the expected record.
    MalformedLine {
        /// 1-based line number in the input.
        line: usize,
        /// Why the line was rejected.
        reason: String,
    },
    /// Fewer vertex records were present than the declared count.
    VertexCountMismatch {
        /// Declared vertex count.
        expected: usize,
        /// Number of vertex records read.
        found: usize,
    },
    /// The number of index values did not match the declared count.
    IndexCountMismatch {
        /// Declared index count.
        expected: usize,
        /// Number of index values read.
        found: usize,
    },
    /// A vertex had a NaN or infinite coordinate.
    NonFiniteVertex {
        /// Index of the offending vertex.
        index: usize,
    },
    /// The decoded index list failed [`Mesh3D::new`] validation.
    Mesh(Mesh3DError),
    /// Filesystem read/write failed.
    Io(String),
}

impl fmt::Display for MeshIOError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidHeader(header) => write!(f, "invalid mesh header `{header}`"),
            Self::MissingSection(section) => write!(f, "missing `{section}` section"),
            Self::MalformedLine { line, reason } => write!(f, "line {line}: {reason}"),
            Self::VertexCountMismatch { expected, found } => {
                write!(f, "expected {expected} vertices, found {found}")
            }
            Self::IndexCountMismatch { expected, found } => {
                write!(f, "expected {expected} indices, found {found}")
            }
            Self::NonFiniteVertex { index } => {
                write!(f, "vertex {index} has a non-finite coordinate")
            }
            Self::Mesh(error) => write!(f, "decoded mesh is invalid: {error}"),
            Self::Io(message) => write!(f, "mesh I/O error: {message}"),
        }
    }
}

impl core::error::Error for MeshIOError {}

fn parse_f32(token: &str, line: usize, field: &str) -> Result<f32, MeshIOError> {
    token.parse::<f32>().map_err(|_| MeshIOError::MalformedLine {
        line,
        reason: format!("invalid {field} value `{token}`"),
    })
}

fn parse_u8(token: &str, line: usize, field: &str) -> Result<u8, MeshIOError> {
    token.parse::<u8>().map_err(|_| MeshIOError::MalformedLine {
        line,
        reason: format!("invalid {field} value `{token}`"),
    })
}

fn parse_usize(token: &str, line: usize, field: &str) -> Result<usize, MeshIOError> {
    token.parse::<usize>().map_err(|_| MeshIOError::MalformedLine {
        line,
        reason: format!("invalid {field} value `{token}`"),
    })
}

fn parse_u32(token: &str, line: usize, field: &str) -> Result<u32, MeshIOError> {
    token.parse::<u32>().map_err(|_| MeshIOError::MalformedLine {
        line,
        reason: format!("invalid {field} value `{token}`"),
    })
}

/// Text encoder/decoder for [`Mesh3D`].
///
/// Format (version 1):
///
/// ```text
/// RW_MESH3D 1
/// VERTICES <n>
/// <x> <y> <z> <r> <g> <b> <a>
/// ...
/// INDICES <m>
/// <i0> <i1> <i2>
/// ...
/// ```
///
/// `m` is the number of index entries (a multiple of three) and indices may be
/// wrapped across lines. Blank lines are ignored.
pub struct MeshIO;

impl MeshIO {
    /// Encodes `mesh` as UTF-8 text.
    pub fn encode(mesh: &Mesh3D) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "{MESH_IO_HEADER}");
        let _ = writeln!(out, "VERTICES {}", mesh.vertex_count());
        for vertex in mesh.vertices() {
            let p = vertex.position;
            let c = vertex.color;
            let _ = writeln!(out, "{} {} {} {} {} {} {}", p.x, p.y, p.z, c.r, c.g, c.b, c.a);
        }
        let _ = writeln!(out, "INDICES {}", mesh.indices().len());
        for triangle in mesh.indices().as_chunks::<3>().0 {
            let _ = writeln!(out, "{} {} {}", triangle[0], triangle[1], triangle[2]);
        }
        out
    }

    /// Decodes text produced by [`Self::encode`] and validates it with
    /// [`Mesh3D::new`].
    pub fn decode(text: &str) -> Result<Mesh3D, MeshIOError> {
        let mut lines = text.lines().enumerate().filter(|(_, line)| !line.trim().is_empty());

        let (_, header_line) = lines.next().ok_or(MeshIOError::MissingSection("header"))?;
        let header = header_line.trim();
        if header != MESH_IO_HEADER {
            return Err(MeshIOError::InvalidHeader(header.to_string()));
        }

        let (vertices_idx, vertices_line) =
            lines.next().ok_or(MeshIOError::MissingSection("VERTICES"))?;
        let mut section_tokens = vertices_line.split_whitespace();
        let tag = section_tokens.next().unwrap_or("");
        if tag != "VERTICES" {
            return Err(MeshIOError::MalformedLine {
                line: vertices_idx + 1,
                reason: format!("expected VERTICES section, found `{tag}`"),
            });
        }
        let count_token = section_tokens.next().ok_or(MeshIOError::MalformedLine {
            line: vertices_idx + 1,
            reason: "missing vertex count".to_string(),
        })?;
        if section_tokens.next().is_some() {
            return Err(MeshIOError::MalformedLine {
                line: vertices_idx + 1,
                reason: "unexpected trailing tokens after vertex count".to_string(),
            });
        }
        let vertex_count = parse_usize(count_token, vertices_idx + 1, "vertex count")?;

        let mut vertices = Vec::with_capacity(vertex_count);
        for _ in 0..vertex_count {
            let (line_idx, line) = lines.next().ok_or(MeshIOError::VertexCountMismatch {
                expected: vertex_count,
                found: vertices.len(),
            })?;
            let line_number = line_idx + 1;
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() != 7 {
                return Err(MeshIOError::MalformedLine {
                    line: line_number,
                    reason: format!("vertex expects 7 values, found {}", fields.len()),
                });
            }
            let x = parse_f32(fields[0], line_number, "x")?;
            let y = parse_f32(fields[1], line_number, "y")?;
            let z = parse_f32(fields[2], line_number, "z")?;
            if !x.is_finite() || !y.is_finite() || !z.is_finite() {
                return Err(MeshIOError::NonFiniteVertex { index: vertices.len() });
            }
            let r = parse_u8(fields[3], line_number, "r")?;
            let g = parse_u8(fields[4], line_number, "g")?;
            let b = parse_u8(fields[5], line_number, "b")?;
            let a = parse_u8(fields[6], line_number, "a")?;
            vertices.push(Vertex3D::new(Vec3::new(x, y, z), Color::rgba(r, g, b, a)));
        }

        let (indices_idx, indices_line) =
            lines.next().ok_or(MeshIOError::MissingSection("INDICES"))?;
        let mut section_tokens = indices_line.split_whitespace();
        let tag = section_tokens.next().unwrap_or("");
        if tag != "INDICES" {
            return Err(MeshIOError::MalformedLine {
                line: indices_idx + 1,
                reason: format!("expected INDICES section, found `{tag}`"),
            });
        }
        let count_token = section_tokens.next().ok_or(MeshIOError::MalformedLine {
            line: indices_idx + 1,
            reason: "missing index count".to_string(),
        })?;
        if section_tokens.next().is_some() {
            return Err(MeshIOError::MalformedLine {
                line: indices_idx + 1,
                reason: "unexpected trailing tokens after index count".to_string(),
            });
        }
        let index_count = parse_usize(count_token, indices_idx + 1, "index count")?;

        let mut indices = Vec::with_capacity(index_count);
        for (line_idx, line) in lines {
            for token in line.split_whitespace() {
                if indices.len() >= index_count {
                    return Err(MeshIOError::IndexCountMismatch {
                        expected: index_count,
                        found: indices.len() + 1,
                    });
                }
                indices.push(parse_u32(token, line_idx + 1, "index")?);
            }
        }
        if indices.len() != index_count {
            return Err(MeshIOError::IndexCountMismatch {
                expected: index_count,
                found: indices.len(),
            });
        }

        Mesh3D::new(vertices, indices).map_err(MeshIOError::Mesh)
    }

    /// Writes the encoded mesh to `path`.
    pub fn write_file(mesh: &Mesh3D, path: impl AsRef<Path>) -> Result<(), MeshIOError> {
        std::fs::write(path, Self::encode(mesh)).map_err(|e| MeshIOError::Io(e.to_string()))
    }

    /// Reads and decodes a mesh from `path`.
    pub fn read_file(path: impl AsRef<Path>) -> Result<Mesh3D, MeshIOError> {
        let text = std::fs::read_to_string(path).map_err(|e| MeshIOError::Io(e.to_string()))?;
        Self::decode(&text)
    }
}

/// Why a [`BitmapWriter`] could not be created or persisted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BitmapError {
    /// Width or height was zero.
    ZeroDimension {
        /// Supplied width.
        width: u32,
        /// Supplied height.
        height: u32,
    },
    /// The pixel buffer would overflow `usize` or the BMP dimension fields.
    TooLarge {
        /// Supplied width.
        width: u32,
        /// Supplied height.
        height: u32,
    },
    /// Filesystem write failed.
    Io(String),
    /// The supplied RGBA buffer did not match the declared dimensions.
    InvalidPixelLength {
        /// Expected byte count (`width * height * 4`).
        expected: usize,
        /// Actual byte count supplied.
        found: usize,
    },
}

impl fmt::Display for BitmapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroDimension { width, height } => {
                write!(f, "bitmap dimensions must be non-zero, got {width}x{height}")
            }
            Self::TooLarge { width, height } => {
                write!(f, "bitmap dimensions {width}x{height} exceed representable sizes")
            }
            Self::Io(message) => write!(f, "bitmap write error: {message}"),
            Self::InvalidPixelLength { expected, found } => {
                write!(f, "bitmap RGBA buffer must contain {expected} bytes, found {found}")
            }
        }
    }
}

impl core::error::Error for BitmapError {}

/// A tightly packed RGBA8888 pixel buffer with BMP export.
#[derive(Debug, Clone, PartialEq)]
pub struct BitmapWriter {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl BitmapWriter {
    /// Creates a buffer filled with `background`.
    ///
    /// Zero dimensions and buffers whose byte length would overflow `usize`
    /// (or dimensions exceeding the signed BMP fields) are rejected.
    pub fn new(width: u32, height: u32, background: Color) -> Result<Self, BitmapError> {
        if width == 0 || height == 0 {
            return Err(BitmapError::ZeroDimension { width, height });
        }
        if width > i32::MAX as u32 || height > i32::MAX as u32 {
            return Err(BitmapError::TooLarge { width, height });
        }
        let pixel_count = (width as usize)
            .checked_mul(height as usize)
            .ok_or(BitmapError::TooLarge { width, height })?;
        let byte_len = pixel_count.checked_mul(4).ok_or(BitmapError::TooLarge { width, height })?;
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(byte_len).map_err(|_| BitmapError::TooLarge { width, height })?;
        let px = [background.r, background.g, background.b, background.a];
        for _ in 0..pixel_count {
            pixels.extend_from_slice(&px);
        }
        Ok(Self { width, height, pixels })
    }

    /// Wraps an existing tightly packed RGBA8888 buffer.
    ///
    /// The dimensions are validated exactly like [`Self::new`] and the pixel
    /// buffer length must equal `width * height * 4`.
    pub fn from_rgba8(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self, BitmapError> {
        if width == 0 || height == 0 {
            return Err(BitmapError::ZeroDimension { width, height });
        }
        if width > i32::MAX as u32 || height > i32::MAX as u32 {
            return Err(BitmapError::TooLarge { width, height });
        }
        let pixel_count = (width as usize)
            .checked_mul(height as usize)
            .ok_or(BitmapError::TooLarge { width, height })?;
        let expected = pixel_count.checked_mul(4).ok_or(BitmapError::TooLarge { width, height })?;
        if pixels.len() != expected {
            return Err(BitmapError::InvalidPixelLength { expected, found: pixels.len() });
        }
        Ok(Self { width, height, pixels })
    }

    /// Width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// `(width, height)` in pixels.
    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Number of pixels.
    pub fn pixel_count(&self) -> usize {
        self.width as usize * self.height as usize
    }

    /// The raw RGBA8888 bytes, row-major from top to bottom.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Copies the RGBA8888 bytes.
    pub fn to_rgba_bytes(&self) -> Vec<u8> {
        self.pixels.clone()
    }

    /// Reads one pixel, or `None` outside the bitmap.
    pub fn pixel(&self, x: u32, y: u32) -> Option<Color> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let index = (y as usize * self.width as usize + x as usize) * 4;
        let bytes = &self.pixels[index..index + 4];
        Some(Color::rgba(bytes[0], bytes[1], bytes[2], bytes[3]))
    }

    /// Writes one pixel, returning `false` when the coordinate is out of bounds.
    pub fn set_pixel(&mut self, x: u32, y: u32, color: Color) -> bool {
        if x >= self.width || y >= self.height {
            return false;
        }
        let index = (y as usize * self.width as usize + x as usize) * 4;
        self.pixels[index..index + 4].copy_from_slice(&[color.r, color.g, color.b, color.a]);
        true
    }

    /// Fills the whole bitmap with one colour.
    pub fn clear(&mut self, color: Color) {
        let px = [color.r, color.g, color.b, color.a];
        for chunk in self.pixels.as_chunks_mut::<4>().0 {
            chunk.copy_from_slice(&px);
        }
    }

    /// Fills the intersection of `rect` with the bitmap, returning the number
    /// of pixels painted. Empty or fully clipped rectangles paint nothing.
    pub fn fill_rect(&mut self, rect: Rect, color: Color) -> usize {
        let x0 = rect.x.max(0) as i64;
        let y0 = rect.y.max(0) as i64;
        let x1 = (rect.x as i64 + rect.width as i64).clamp(0, self.width as i64);
        let y1 = (rect.y as i64 + rect.height as i64).clamp(0, self.height as i64);
        if x0 >= x1 || y0 >= y1 {
            return 0;
        }
        let mut painted = 0usize;
        for y in y0..y1 {
            for x in x0..x1 {
                if self.set_pixel(x as u32, y as u32, color) {
                    painted += 1;
                }
            }
        }
        painted
    }

    /// Encodes the bitmap as an uncompressed 32-bit top-down BMP file.
    ///
    /// Pixels are stored BGRA, matching the Windows BMP byte order for 32-bit
    /// `BI_RGB` images. The header's height field is negative to indicate the
    /// top-down row order.
    pub fn to_bmp_bytes(&self) -> Vec<u8> {
        let pixel_bytes = self.pixels.len() as u32;
        let file_size = 54 + pixel_bytes;
        let mut out = Vec::with_capacity(file_size as usize);
        // BITMAPFILEHEADER
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&file_size.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&54u32.to_le_bytes());
        // BITMAPINFOHEADER
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&(self.width as i32).to_le_bytes());
        out.extend_from_slice(&(-(self.height as i32)).to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&pixel_bytes.to_le_bytes());
        out.extend_from_slice(&2835i32.to_le_bytes());
        out.extend_from_slice(&2835i32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        // Pixel data: BGRA.
        for pixel in self.pixels.as_chunks::<4>().0 {
            out.push(pixel[2]);
            out.push(pixel[1]);
            out.push(pixel[0]);
            out.push(pixel[3]);
        }
        out
    }

    /// Writes the BMP encoding to `path`.
    pub fn save_bmp(&self, path: impl AsRef<Path>) -> Result<(), BitmapError> {
        std::fs::write(path, self.to_bmp_bytes()).map_err(|e| BitmapError::Io(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_mesh() -> Mesh3D {
        Mesh3D::new(
            vec![
                Vertex3D::new(Vec3::new(0.0, 0.0, 0.0), Color::rgba(255, 0, 0, 255)),
                Vertex3D::new(Vec3::new(1.5, -2.25, 3.75), Color::rgba(0, 255, 0, 128)),
                Vertex3D::new(Vec3::new(-0.5, 0.25, 1.0), Color::rgba(0, 0, 255, 64)),
                Vertex3D::new(Vec3::new(2.0, 2.0, -1.0), Color::rgba(10, 20, 30, 40)),
            ],
            vec![0, 1, 2, 1, 3, 2],
        )
        .unwrap()
    }

    #[test]
    fn mesh_text_round_trip_preserves_vertices_indices_and_colors() {
        let mesh = sample_mesh();
        let text = MeshIO::encode(&mesh);
        assert!(text.starts_with("RW_MESH3D 1\n"));
        assert!(text.contains("VERTICES 4\n"));
        assert!(text.contains("INDICES 6\n"));
        let decoded = MeshIO::decode(&text).unwrap();
        assert_eq!(decoded, mesh);

        let empty = Mesh3D::new(Vec::new(), Vec::new()).unwrap();
        let decoded_empty = MeshIO::decode(&MeshIO::encode(&empty)).unwrap();
        assert_eq!(decoded_empty.vertex_count(), 0);
        assert_eq!(decoded_empty.triangle_count(), 0);

        let text_with_blanks = format!("\n\n{}\n\n", text.trim());
        assert_eq!(MeshIO::decode(&text_with_blanks).unwrap(), mesh);
    }

    #[test]
    fn mesh_text_decode_reports_malformed_documents_honestly() {
        assert_eq!(MeshIO::decode(""), Err(MeshIOError::MissingSection("header")));
        assert_eq!(
            MeshIO::decode("NOT_A_MESH 1\nVERTICES 0\nINDICES 0\n"),
            Err(MeshIOError::InvalidHeader("NOT_A_MESH 1".to_string()))
        );
        assert!(matches!(
            MeshIO::decode("RW_MESH3D 1\nVERTICES 2\n0 0 0 1 2 3 4\n"),
            Err(MeshIOError::VertexCountMismatch { expected: 2, found: 1 })
        ));
        assert!(matches!(
            MeshIO::decode("RW_MESH3D 1\nVERTICES 1\n0 0 x 1 2 3 4\nINDICES 0\n"),
            Err(MeshIOError::MalformedLine { line: 3, .. })
        ));
        assert!(matches!(
            MeshIO::decode("RW_MESH3D 1\nVERTICES 1\nNaN 0 0 255 0 0 255\nINDICES 0\n"),
            Err(MeshIOError::NonFiniteVertex { index: 0 })
        ));
        assert!(matches!(
            MeshIO::decode("RW_MESH3D 1\nVERTICES 1\n0 0 0 255 0 0 255\nINDICES 3\n0 0\n"),
            Err(MeshIOError::IndexCountMismatch { expected: 3, found: 2 })
        ));
        assert!(matches!(
            MeshIO::decode("RW_MESH3D 1\nVERTICES 1\n0 0 0 255 0 0 255\nINDICES 3\n0 0 1\n"),
            Err(MeshIOError::Mesh(Mesh3DError::IndexOutOfRange { index: 1, vertex_count: 1 }))
        ));
        assert!(matches!(
            MeshIO::decode("RW_MESH3D 1\nINDICES 0\n"),
            Err(MeshIOError::MalformedLine { .. })
        ));
    }

    #[test]
    fn mesh_file_round_trip() {
        let mesh = sample_mesh();
        let path = std::env::temp_dir()
            .join(format!("rw_plots_mesh_io_roundtrip_{}.txt", std::process::id()));
        MeshIO::write_file(&mesh, &path).unwrap();
        let read = MeshIO::read_file(&path).unwrap();
        assert_eq!(read, mesh);
        let _ = std::fs::remove_file(&path);
        assert!(matches!(
            MeshIO::read_file("/definitely/not/a/real/path/rw_mesh.txt"),
            Err(MeshIOError::Io(_))
        ));
    }

    #[test]
    fn bitmap_dimensions_pixels_and_bounds() {
        let mut bitmap = BitmapWriter::new(2, 3, Color::rgb(1, 2, 3)).unwrap();
        assert_eq!(bitmap.dimensions(), (2, 3));
        assert_eq!(bitmap.width(), 2);
        assert_eq!(bitmap.height(), 3);
        assert_eq!(bitmap.pixel_count(), 6);
        assert_eq!(bitmap.pixels().len(), 24);
        assert_eq!(bitmap.to_rgba_bytes().len(), 24);
        assert_eq!(bitmap.pixel(0, 0), Some(Color::rgb(1, 2, 3)));
        assert_eq!(bitmap.pixel(2, 0), None);
        assert_eq!(bitmap.pixel(0, 3), None);

        assert!(bitmap.set_pixel(1, 2, Color::rgba(10, 20, 30, 40)));
        assert_eq!(bitmap.pixel(1, 2), Some(Color::rgba(10, 20, 30, 40)));
        assert!(!bitmap.set_pixel(2, 2, Color::RED));
        assert!(!bitmap.set_pixel(0, 3, Color::RED));

        bitmap.clear(Color::GREEN);
        assert_eq!(bitmap.pixel(0, 0), Some(Color::GREEN));
        assert_eq!(bitmap.pixel(1, 2), Some(Color::GREEN));

        // Fill a rectangle partly outside the bitmap: only the clipped 2x2 is painted.
        let painted = bitmap.fill_rect(Rect::new(-1, 1, 4, 4), Color::BLUE);
        assert_eq!(painted, 4);
        assert_eq!(bitmap.pixel(0, 1), Some(Color::BLUE));
        assert_eq!(bitmap.pixel(1, 2), Some(Color::BLUE));
        assert_eq!(bitmap.pixel(0, 0), Some(Color::GREEN));
        assert_eq!(bitmap.fill_rect(Rect::new(5, 5, 2, 2), Color::RED), 0);
        assert_eq!(bitmap.fill_rect(Rect::new(0, 0, 0, 2), Color::RED), 0);
    }

    #[test]
    fn bitmap_rejects_zero_and_oversized_dimensions() {
        assert_eq!(
            BitmapWriter::new(0, 10, Color::BLACK),
            Err(BitmapError::ZeroDimension { width: 0, height: 10 })
        );
        assert_eq!(
            BitmapWriter::new(10, 0, Color::BLACK),
            Err(BitmapError::ZeroDimension { width: 10, height: 0 })
        );
        assert!(matches!(
            BitmapWriter::new(u32::MAX, u32::MAX, Color::BLACK),
            Err(BitmapError::TooLarge { .. })
        ));
    }

    #[test]
    fn bitmap_bmp_bytes_have_valid_header_dimensions_and_bgra_pixels() {
        let mut bitmap = BitmapWriter::new(2, 1, Color::BLACK).unwrap();
        assert!(bitmap.set_pixel(0, 0, Color::rgba(10, 20, 30, 40)));
        assert!(bitmap.set_pixel(1, 0, Color::rgba(50, 60, 70, 80)));
        let bytes = bitmap.to_bmp_bytes();
        assert_eq!(bytes.len(), 54 + 2 * 4);
        assert_eq!(&bytes[0..2], b"BM");
        assert_eq!(u32::from_le_bytes(bytes[2..6].try_into().unwrap()) as usize, bytes.len());
        assert_eq!(u32::from_le_bytes(bytes[10..14].try_into().unwrap()), 54);
        assert_eq!(u32::from_le_bytes(bytes[14..18].try_into().unwrap()), 40);
        assert_eq!(i32::from_le_bytes(bytes[18..22].try_into().unwrap()), 2);
        assert_eq!(i32::from_le_bytes(bytes[22..26].try_into().unwrap()), -1);
        assert_eq!(u16::from_le_bytes(bytes[26..28].try_into().unwrap()), 1);
        assert_eq!(u16::from_le_bytes(bytes[28..30].try_into().unwrap()), 32);
        assert_eq!(u32::from_le_bytes(bytes[30..34].try_into().unwrap()), 0);
        assert_eq!(u32::from_le_bytes(bytes[34..38].try_into().unwrap()), 8);
        // First pixel is BGRA of (10, 20, 30, 40).
        assert_eq!(&bytes[54..58], &[30, 20, 10, 40]);
        assert_eq!(&bytes[58..62], &[70, 60, 50, 80]);

        let path = std::env::temp_dir()
            .join(format!("rw_plots_bitmap_roundtrip_{}.bmp", std::process::id()));
        bitmap.save_bmp(&path).unwrap();
        let written = std::fs::read(&path).unwrap();
        assert_eq!(written, bytes);
        let _ = std::fs::remove_file(&path);
    }
}
