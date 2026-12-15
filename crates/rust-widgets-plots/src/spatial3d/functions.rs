// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Sampling descriptors for `z = f(x, y)` surfaces and parametric surfaces.
//!
//! Both samplers include the domain endpoints and reject non-finite samples
//! instead of emitting a mesh with NaN vertices. The sample grid follows the
//! same row-major convention as [`super::surface::Surface3D`]: the first
//! parameter (`x` or `u`, the column) varies fastest.

use super::geom::{Mesh3D, Mesh3DError, Vec3, Vertex3D};
use super::surface::{Surface3D, Surface3DError};
use super::theme::ColorMap3DAdapter;
use crate::base::{Interval, Point3};
use core::fmt;

/// Why a function or parametric surface could not be sampled.
#[derive(Debug, Clone, PartialEq)]
pub enum Function3DError {
    /// A domain interval was non-finite or degenerate.
    InvalidDomain {
        /// Axis name (`x`, `y`, `u` or `v`).
        axis: &'static str,
        /// Lower bound supplied.
        min: f64,
        /// Upper bound supplied.
        max: f64,
    },
    /// Fewer than two samples were requested on an axis.
    TooFewSamples {
        /// Axis name (`x`, `y`, `u` or `v`).
        axis: &'static str,
        /// Samples requested.
        samples: usize,
        /// Minimum required samples.
        minimum: usize,
    },
    /// The sampler returned a point with a NaN or infinite coordinate.
    NonFiniteSample {
        /// First parameter value at the failing sample.
        u: f64,
        /// Second parameter value at the failing sample.
        v: f64,
        /// The point produced by the sampler.
        point: Point3,
    },
    /// The sampled grid failed surface validation.
    Surface(Surface3DError),
    /// The generated mesh failed [`Mesh3D::new`] validation.
    Mesh(Mesh3DError),
}

impl fmt::Display for Function3DError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDomain { axis, min, max } => {
                write!(f, "domain {axis} [{min}, {max}] must be finite with min < max")
            }
            Self::TooFewSamples { axis, samples, minimum } => {
                write!(f, "{axis} needs at least {minimum} samples, got {samples}")
            }
            Self::NonFiniteSample { u, v, point } => {
                write!(f, "sampler returned a non-finite point at ({u}, {v}): {point:?}")
            }
            Self::Surface(error) => write!(f, "sampled surface is invalid: {error}"),
            Self::Mesh(error) => write!(f, "sampled mesh is invalid: {error}"),
        }
    }
}

impl core::error::Error for Function3DError {}

fn validate_domain(interval: Interval, axis: &'static str) -> Result<(), Function3DError> {
    if !interval.min.is_finite()
        || !interval.max.is_finite()
        || interval.width() <= 0.0
        || interval.min >= interval.max
    {
        return Err(Function3DError::InvalidDomain { axis, min: interval.min, max: interval.max });
    }
    Ok(())
}

fn validate_samples(samples: usize, axis: &'static str) -> Result<(), Function3DError> {
    if samples < 2 {
        return Err(Function3DError::TooFewSamples { axis, samples, minimum: 2 });
    }
    Ok(())
}

fn linspace(min: f64, max: f64, count: usize) -> Vec<f64> {
    let mut values = Vec::with_capacity(count);
    if count == 0 {
        return values;
    }
    if count == 1 {
        values.push(min);
        return values;
    }
    let span = max - min;
    for index in 0..count {
        if index + 1 == count {
            values.push(max);
        } else {
            values.push(min + span * (index as f64) / ((count - 1) as f64));
        }
    }
    values
}

/// Sampling configuration for a scalar height field `z = f(x, y)`.
#[derive(Debug, Clone, PartialEq)]
pub struct Function3D {
    x_range: Interval,
    y_range: Interval,
    x_samples: usize,
    y_samples: usize,
    color_map: ColorMap3DAdapter,
}

/// Sampled function grid: `(xs, ys, z_rows)`.
pub type SampledGrid = (Vec<f64>, Vec<f64>, Vec<Vec<f64>>);

impl Function3D {
    /// Creates a sampling descriptor.
    ///
    /// `x_samples` is the number of columns and `y_samples` the number of rows;
    /// each must be at least two and each domain must have positive width.
    pub fn new(
        x_range: Interval,
        y_range: Interval,
        x_samples: usize,
        y_samples: usize,
    ) -> Result<Self, Function3DError> {
        validate_domain(x_range, "x")?;
        validate_domain(y_range, "y")?;
        validate_samples(x_samples, "x")?;
        validate_samples(y_samples, "y")?;
        Ok(Self { x_range, y_range, x_samples, y_samples, color_map: ColorMap3DAdapter::default() })
    }

    /// Replaces the colour map assigned to the sampled surface.
    pub fn with_color_map(mut self, color_map: ColorMap3DAdapter) -> Self {
        self.color_map = color_map;
        self
    }

    /// The x domain.
    pub fn x_range(&self) -> Interval {
        self.x_range
    }

    /// The y domain.
    pub fn y_range(&self) -> Interval {
        self.y_range
    }

    /// Number of samples along x (columns).
    pub fn x_samples(&self) -> usize {
        self.x_samples
    }

    /// Number of samples along y (rows).
    pub fn y_samples(&self) -> usize {
        self.y_samples
    }

    /// Samples `f` into `(xs, ys, z_rows)` including both domain endpoints.
    pub fn sample_grid(&self, f: impl Fn(f64, f64) -> f64) -> Result<SampledGrid, Function3DError> {
        let xs = linspace(self.x_range.min, self.x_range.max, self.x_samples);
        let ys = linspace(self.y_range.min, self.y_range.max, self.y_samples);
        let mut rows = Vec::with_capacity(ys.len());
        for &y in &ys {
            let mut row = Vec::with_capacity(xs.len());
            for &x in &xs {
                let value = f(x, y);
                if !value.is_finite() {
                    return Err(Function3DError::NonFiniteSample {
                        u: x,
                        v: y,
                        point: Point3::new(x, y, value),
                    });
                }
                row.push(value);
            }
            rows.push(row);
        }
        Ok((xs, ys, rows))
    }

    /// Samples `f` into a validated [`Surface3D`].
    pub fn sample(&self, f: impl Fn(f64, f64) -> f64) -> Result<Surface3D, Function3DError> {
        let (xs, ys, rows) = self.sample_grid(f)?;
        Surface3D::new(xs, ys, rows)
            .map(|surface| surface.with_color_map(self.color_map.clone()))
            .map_err(Function3DError::Surface)
    }
}

/// Sampling configuration for a parametric surface `p(u, v) -> Point3`.
#[derive(Debug, Clone, PartialEq)]
pub struct ParametricSurface3D {
    u_range: Interval,
    v_range: Interval,
    u_samples: usize,
    v_samples: usize,
    color_map: ColorMap3DAdapter,
}

impl ParametricSurface3D {
    /// Creates a parametric sampling descriptor.
    ///
    /// `u_samples` is the number of columns and `v_samples` the number of rows;
    /// each must be at least two and each domain must have positive width.
    pub fn new(
        u_range: Interval,
        v_range: Interval,
        u_samples: usize,
        v_samples: usize,
    ) -> Result<Self, Function3DError> {
        validate_domain(u_range, "u")?;
        validate_domain(v_range, "v")?;
        validate_samples(u_samples, "u")?;
        validate_samples(v_samples, "v")?;
        Ok(Self { u_range, v_range, u_samples, v_samples, color_map: ColorMap3DAdapter::default() })
    }

    /// Replaces the colour map used for height-based vertex colours.
    pub fn with_color_map(mut self, color_map: ColorMap3DAdapter) -> Self {
        self.color_map = color_map;
        self
    }

    /// The u domain.
    pub fn u_range(&self) -> Interval {
        self.u_range
    }

    /// The v domain.
    pub fn v_range(&self) -> Interval {
        self.v_range
    }

    /// Number of samples along u (columns, varies fastest).
    pub fn u_samples(&self) -> usize {
        self.u_samples
    }

    /// Number of samples along v (rows).
    pub fn v_samples(&self) -> usize {
        self.v_samples
    }

    /// Samples `f` into row-major points (`v_index * u_samples + u_index`).
    pub fn sample_points(
        &self,
        f: impl Fn(f64, f64) -> Point3,
    ) -> Result<Vec<Point3>, Function3DError> {
        let us = linspace(self.u_range.min, self.u_range.max, self.u_samples);
        let vs = linspace(self.v_range.min, self.v_range.max, self.v_samples);
        let mut points = Vec::with_capacity(us.len() * vs.len());
        for &v in &vs {
            for &u in &us {
                let point = f(u, v);
                if !point.is_finite() {
                    return Err(Function3DError::NonFiniteSample { u, v, point });
                }
                if !(point.x as f32).is_finite()
                    || !(point.y as f32).is_finite()
                    || !(point.z as f32).is_finite()
                {
                    return Err(Function3DError::NonFiniteSample { u, v, point });
                }
                points.push(point);
            }
        }
        Ok(points)
    }

    /// Samples `f` into an indexed triangle mesh.
    ///
    /// The mesh vertex order matches [`Self::sample_points`] exactly; each cell
    /// emits two counter-clockwise triangles viewed from +z. Vertex colours map
    /// each point's z height through the configured colour map.
    pub fn sample(&self, f: impl Fn(f64, f64) -> Point3) -> Result<Mesh3D, Function3DError> {
        let points = self.sample_points(f)?;
        let mut z_min = f64::INFINITY;
        let mut z_max = f64::NEG_INFINITY;
        for point in &points {
            z_min = z_min.min(point.z);
            z_max = z_max.max(point.z);
        }
        let span = z_max - z_min;
        let vertices: Vec<Vertex3D> = points
            .iter()
            .map(|point| {
                let t = if span > 0.0 { (point.z - z_min) / span } else { 0.5 };
                Vertex3D::new(
                    Vec3::new(point.x as f32, point.y as f32, point.z as f32),
                    self.color_map.sample(t),
                )
            })
            .collect();

        let columns = self.u_samples;
        let rows = self.v_samples;
        let mut indices = Vec::with_capacity((rows - 1) * (columns - 1) * 6);
        for row in 0..rows - 1 {
            for column in 0..columns - 1 {
                let top_left = (row * columns + column) as u32;
                let top_right = top_left + 1;
                let bottom_left = ((row + 1) * columns + column) as u32;
                let bottom_right = bottom_left + 1;
                indices.extend_from_slice(&[
                    top_left,
                    top_right,
                    bottom_right,
                    top_left,
                    bottom_right,
                    bottom_left,
                ]);
            }
        }
        Mesh3D::new(vertices, indices).map_err(Function3DError::Mesh)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn function_sampling_hits_density_and_domain_endpoints() {
        let domain_x = Interval::new(0.0, 2.0);
        let domain_y = Interval::new(-1.0, 1.0);
        let function = Function3D::new(domain_x, domain_y, 5, 3).unwrap();
        assert_eq!(function.x_samples(), 5);
        assert_eq!(function.y_samples(), 3);

        let (xs, ys, rows) = function.sample_grid(|x, y| x + 2.0 * y).unwrap();
        assert_eq!(xs.len(), 5);
        assert_eq!(ys.len(), 3);
        assert_eq!(xs[0], 0.0);
        assert_eq!(xs[xs.len() - 1], 2.0);
        assert_eq!(ys[0], -1.0);
        assert_eq!(ys[ys.len() - 1], 1.0);
        for pair in xs.windows(2) {
            assert!((pair[1] - pair[0] - 0.5).abs() < 1e-12);
        }
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].len(), 5);
        assert_eq!(rows[0][0], -2.0);
        assert_eq!(rows[2][4], 2.0 + 2.0);

        let surface = function.sample(|x, y| x * y).unwrap();
        assert_eq!(surface.dimensions(), (3, 5));
        assert_eq!(surface.x_coords(), &xs);
        assert_eq!(surface.y_coords(), &ys);
        let mesh = surface.to_mesh().unwrap();
        assert_eq!(mesh.vertex_count(), 15);
        assert_eq!(mesh.triangle_count(), 2 * 4 * 2);
    }

    #[test]
    fn function_rejects_bad_domains_density_and_non_finite_samples() {
        let good = Interval::new(0.0, 1.0);
        assert!(matches!(
            Function3D::new(Interval::new(1.0, 1.0), good, 3, 3),
            Err(Function3DError::InvalidDomain { axis: "x", .. })
        ));
        assert!(matches!(
            Function3D::new(good, Interval::new(f64::NAN, 1.0), 3, 3),
            Err(Function3DError::InvalidDomain { axis: "y", .. })
        ));
        assert!(matches!(
            Function3D::new(good, good, 1, 3),
            Err(Function3DError::TooFewSamples { axis: "x", samples: 1, minimum: 2 })
        ));
        assert!(matches!(
            Function3D::new(good, good, 3, 0),
            Err(Function3DError::TooFewSamples { axis: "y", samples: 0, minimum: 2 })
        ));

        let function = Function3D::new(good, good, 3, 3).unwrap();
        let result = function.sample(|x, y| if x == 0.5 && y == 0.5 { f64::NAN } else { x + y });
        assert!(matches!(result, Err(Function3DError::NonFiniteSample { .. })));
    }

    #[test]
    fn parametric_surface_samples_row_major_grid_and_mesh() {
        let surface =
            ParametricSurface3D::new(Interval::new(0.0, 1.0), Interval::new(0.0, 2.0), 3, 4)
                .unwrap();
        assert_eq!(surface.u_samples(), 3);
        assert_eq!(surface.v_samples(), 4);
        assert_eq!(surface.u_range(), Interval::new(0.0, 1.0));
        assert_eq!(surface.v_range(), Interval::new(0.0, 2.0));

        let f = |u: f64, v: f64| Point3::new(u, v, u + v);
        let points = surface.sample_points(f).unwrap();
        assert_eq!(points.len(), 12);
        assert_eq!(points[0], Point3::new(0.0, 0.0, 0.0));
        assert_eq!(points[11], Point3::new(1.0, 2.0, 3.0));
        // Row 1, column 2: v = 2/3, u = 1.
        let probe = points[3 + 2];
        assert!((probe.x - 1.0).abs() < 1e-12);
        assert!((probe.y - 2.0 / 3.0).abs() < 1e-12);
        assert!((probe.z - (1.0 + 2.0 / 3.0)).abs() < 1e-12);

        let mesh = surface.sample(f).unwrap();
        assert_eq!(mesh.vertex_count(), 12);
        assert_eq!(mesh.triangle_count(), 2 * (3 - 1) * (4 - 1));
        assert_eq!(mesh.indices()[0..6], [0, 1, 4, 0, 4, 3]);
        let last = mesh.vertices()[11];
        assert!((last.position.x - 1.0).abs() < 1e-6);
        assert!((last.position.y - 2.0).abs() < 1e-6);
        assert!((last.position.z - 3.0).abs() < 1e-6);
    }

    #[test]
    fn parametric_surface_rejects_invalid_domain_and_non_finite_points() {
        let good = Interval::new(0.0, 1.0);
        assert!(matches!(
            ParametricSurface3D::new(Interval::new(2.0, 2.0), good, 3, 3),
            Err(Function3DError::InvalidDomain { axis: "u", .. })
        ));
        assert!(matches!(
            ParametricSurface3D::new(good, good, 3, 1),
            Err(Function3DError::TooFewSamples { axis: "v", samples: 1, minimum: 2 })
        ));
        let surface = ParametricSurface3D::new(good, good, 2, 2).unwrap();
        let bad =
            surface.sample(|u, v| Point3::new(u, v, if u == 1.0 { f64::INFINITY } else { 0.0 }));
        assert!(matches!(bad, Err(Function3DError::NonFiniteSample { .. })));
        let bad = surface.sample_points(|_, _| Point3::new(f64::NAN, 0.0, 0.0));
        assert!(matches!(bad, Err(Function3DError::NonFiniteSample { .. })));
    }
}
