// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! 3D bars and waterfall plots.
//!
//! Every bar is an axis-aligned rectangular prism built from the parent-style
//! prism helper with per-face brightness shading, so adjacent faces stay
//! distinguishable. Shape validation happens before conversion to `f32`
//! geometry; invalid inputs are reported rather than turned into NaN vertices.

use super::geom::{merge_meshes, rect_prism_mesh, Mesh3D, Mesh3DError, Vec3};
use core::fmt;
use rust_widgets::core::Color;

/// Default bar colour used when none is configured.
const DEFAULT_BAR_COLOR: Color = Color::rgb(80, 140, 200);

/// Why a 3D bar could not be converted to a mesh.
#[derive(Debug, Clone, PartialEq)]
pub enum Bar3DError {
    /// A coordinate or dimension was NaN or infinite.
    NonFinite {
        /// The offending field name.
        field: &'static str,
    },
    /// A value cannot be represented as a finite `f32` mesh coordinate.
    OutOfRange {
        /// The offending field name.
        field: &'static str,
    },
    /// A width, depth or spacing value was zero or negative.
    InvalidDimension {
        /// The offending field name.
        field: &'static str,
        /// The supplied value.
        value: f64,
    },
    /// Concatenating the bars overflowed the index type.
    TooManyVertices,
    /// The merged mesh failed [`Mesh3D::new`] validation.
    Mesh(Mesh3DError),
}

impl fmt::Display for Bar3DError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFinite { field } => write!(f, "bar field `{field}` is not finite"),
            Self::OutOfRange { field } => {
                write!(f, "bar field `{field}` cannot be represented as f32")
            }
            Self::InvalidDimension { field, value } => {
                write!(f, "bar field `{field}` must be positive, got {value}")
            }
            Self::TooManyVertices => write!(f, "too many bar vertices to index with u32"),
            Self::Mesh(error) => write!(f, "bar mesh is invalid: {error}"),
        }
    }
}

impl core::error::Error for Bar3DError {}

fn check_finite(field: &'static str, value: f64) -> Result<(), Bar3DError> {
    if !value.is_finite() {
        return Err(Bar3DError::NonFinite { field });
    }
    if !(value as f32).is_finite() {
        return Err(Bar3DError::OutOfRange { field });
    }
    Ok(())
}

/// A vertical bar centred on `(x, y)` spanning `base..=z`.
#[derive(Debug, Clone, PartialEq)]
pub struct Bar3D {
    /// Centre x coordinate.
    pub x: f64,
    /// Centre y coordinate.
    pub y: f64,
    /// Top z value (may be below `base` for a downward bar).
    pub z: f64,
    /// Bottom z value; the bar spans between `base` and `z`.
    pub base: f64,
    /// Size along x.
    pub width: f64,
    /// Size along y.
    pub depth: f64,
    /// Bar colour before face shading.
    pub color: Color,
}

impl Bar3D {
    /// Creates a unit-footprint bar rising from `base = 0.0` to `z`.
    pub fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z, base: 0.0, width: 1.0, depth: 1.0, color: DEFAULT_BAR_COLOR }
    }

    /// Sets the bottom elevation.
    pub fn with_base(mut self, base: f64) -> Self {
        self.base = base;
        self
    }

    /// Sets the footprint width and depth.
    pub fn with_size(mut self, width: f64, depth: f64) -> Self {
        self.width = width;
        self.depth = depth;
        self
    }

    /// Sets the bar colour.
    pub fn with_color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    /// Signed height `z - base`.
    pub fn height(&self) -> f64 {
        self.z - self.base
    }

    fn validate(&self) -> Result<(), Bar3DError> {
        check_finite("x", self.x)?;
        check_finite("y", self.y)?;
        check_finite("z", self.z)?;
        check_finite("base", self.base)?;
        check_finite("width", self.width)?;
        check_finite("depth", self.depth)?;
        if self.width <= 0.0 {
            return Err(Bar3DError::InvalidDimension { field: "width", value: self.width });
        }
        if self.depth <= 0.0 {
            return Err(Bar3DError::InvalidDimension { field: "depth", value: self.depth });
        }
        Ok(())
    }

    /// Converts the bar to a 24-vertex, 12-triangle prism mesh.
    ///
    /// A zero-height bar is still a structurally valid (degenerate) mesh; only
    /// non-finite values and non-positive footprint dimensions are rejected.
    pub fn to_mesh(&self) -> Result<Mesh3D, Bar3DError> {
        self.validate()?;
        let half_width = self.width * 0.5;
        let half_depth = self.depth * 0.5;
        let z0 = self.base.min(self.z);
        let z1 = self.base.max(self.z);
        let min = Vec3::new((self.x - half_width) as f32, (self.y - half_depth) as f32, z0 as f32);
        let max = Vec3::new((self.x + half_width) as f32, (self.y + half_depth) as f32, z1 as f32);
        Ok(rect_prism_mesh(min, max, self.color))
    }
}

/// A sequence of bars stepped along x, optionally accumulated like a waterfall.
#[derive(Debug, Clone, PartialEq)]
pub struct Waterfall3D {
    values: Vec<f64>,
    start_x: f64,
    step_x: f64,
    bar_width: f64,
    y: f64,
    depth: f64,
    base_z: f64,
    cumulative: bool,
    color: Color,
}

impl Waterfall3D {
    /// Creates a cumulative waterfall with unit spacing and a 0.8 x 0.5 footprint.
    pub fn new(values: Vec<f64>) -> Self {
        Self {
            values,
            start_x: 0.0,
            step_x: 1.0,
            bar_width: 0.8,
            y: 0.0,
            depth: 0.5,
            base_z: 0.0,
            cumulative: true,
            color: DEFAULT_BAR_COLOR,
        }
    }

    /// Configures placement and footprint along the cascade.
    pub fn with_layout(
        mut self,
        start_x: f64,
        step_x: f64,
        bar_width: f64,
        y: f64,
        depth: f64,
    ) -> Self {
        self.start_x = start_x;
        self.step_x = step_x;
        self.bar_width = bar_width;
        self.y = y;
        self.depth = depth;
        self
    }

    /// Sets the base elevation used by the first bar (and by non-cumulative bars).
    pub fn with_base(mut self, base_z: f64) -> Self {
        self.base_z = base_z;
        self
    }

    /// Chooses whether each bar starts where the previous one ended.
    pub fn with_cumulative(mut self, cumulative: bool) -> Self {
        self.cumulative = cumulative;
        self
    }

    /// Sets the colour applied to every bar.
    pub fn with_color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    /// Number of configured steps.
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Whether no values are configured.
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// The configured step values.
    pub fn values(&self) -> &[f64] {
        &self.values
    }

    fn validate_layout(&self) -> Result<(), Bar3DError> {
        check_finite("start_x", self.start_x)?;
        check_finite("step_x", self.step_x)?;
        check_finite("y", self.y)?;
        check_finite("base_z", self.base_z)?;
        check_finite("bar_width", self.bar_width)?;
        check_finite("depth", self.depth)?;
        if self.step_x <= 0.0 {
            return Err(Bar3DError::InvalidDimension { field: "step_x", value: self.step_x });
        }
        if self.bar_width <= 0.0 {
            return Err(Bar3DError::InvalidDimension { field: "bar_width", value: self.bar_width });
        }
        if self.depth <= 0.0 {
            return Err(Bar3DError::InvalidDimension { field: "depth", value: self.depth });
        }
        Ok(())
    }

    /// Expands the values into individual bars.
    ///
    /// With cumulative mode on, each step is a delta added to the running top;
    /// otherwise every bar rises from `base_z` by its own delta. An empty
    /// waterfall returns an empty vector.
    pub fn bars(&self) -> Result<Vec<Bar3D>, Bar3DError> {
        self.validate_layout()?;
        let mut bars = Vec::with_capacity(self.values.len());
        let mut running = self.base_z;
        for (index, &value) in self.values.iter().enumerate() {
            if !value.is_finite() {
                return Err(Bar3DError::NonFinite { field: "value" });
            }
            if !(value as f32).is_finite() {
                return Err(Bar3DError::OutOfRange { field: "value" });
            }
            let x = self.start_x + self.step_x * index as f64;
            check_finite("x", x)?;
            let (base, top) = if self.cumulative {
                let base = running;
                let top = running + value;
                running = top;
                (base, top)
            } else {
                (self.base_z, self.base_z + value)
            };
            check_finite("z", top)?;
            let bar = Bar3D {
                x,
                y: self.y,
                z: top,
                base,
                width: self.bar_width,
                depth: self.depth,
                color: self.color,
            };
            bar.validate()?;
            bars.push(bar);
        }
        Ok(bars)
    }

    /// Builds one merged mesh containing every bar.
    ///
    /// An empty waterfall produces a valid empty mesh (zero vertices and
    /// triangles) rather than panicking or fabricating geometry.
    pub fn to_mesh(&self) -> Result<Mesh3D, Bar3DError> {
        let bars = self.bars()?;
        if bars.is_empty() {
            return Mesh3D::new(Vec::new(), Vec::new()).map_err(Bar3DError::Mesh);
        }
        let mut meshes = Vec::with_capacity(bars.len());
        for bar in &bars {
            meshes.push(bar.to_mesh()?);
        }
        merge_meshes(&meshes).ok_or(Bar3DError::TooManyVertices)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_bounds(mesh: &Mesh3D, min: (f32, f32, f32), max: (f32, f32, f32)) {
        for vertex in mesh.vertices() {
            let p = vertex.position;
            assert!(p.x >= min.0 - 1e-5 && p.x <= max.0 + 1e-5, "x out of bounds: {p:?}");
            assert!(p.y >= min.1 - 1e-5 && p.y <= max.1 + 1e-5, "y out of bounds: {p:?}");
            assert!(p.z >= min.2 - 1e-5 && p.z <= max.2 + 1e-5, "z out of bounds: {p:?}");
        }
    }

    #[test]
    fn bar_mesh_has_prism_topology_and_expected_extent() {
        let bar = Bar3D::new(2.0, 3.0, 5.0)
            .with_base(1.0)
            .with_size(2.0, 4.0)
            .with_color(Color::rgb(10, 20, 30));
        assert_eq!(bar.height(), 4.0);
        let mesh = bar.to_mesh().unwrap();
        assert_eq!(mesh.vertex_count(), 24);
        assert_eq!(mesh.triangle_count(), 12);
        assert_bounds(&mesh, (1.0, 1.0, 1.0), (3.0, 5.0, 5.0));
        assert!(mesh.vertices().iter().any(|v| v.color == Color::rgb(10, 20, 30)));
    }

    #[test]
    fn downward_and_zero_height_bars_are_valid() {
        let downward = Bar3D::new(0.0, 0.0, -2.0).with_base(1.0);
        let mesh = downward.to_mesh().unwrap();
        assert_eq!(mesh.triangle_count(), 12);
        assert_bounds(&mesh, (-0.5, -0.5, -2.0), (0.5, 0.5, 1.0));

        let flat = Bar3D::new(0.0, 0.0, 0.0);
        let mesh = flat.to_mesh().unwrap();
        assert_eq!(mesh.vertex_count(), 24);
        assert_eq!(mesh.triangle_count(), 12);
        assert!(mesh.vertices().iter().all(|v| v.position.z == 0.0));
    }

    #[test]
    fn invalid_bars_are_rejected_honestly() {
        assert_eq!(
            Bar3D::new(f64::NAN, 0.0, 1.0).to_mesh(),
            Err(Bar3DError::NonFinite { field: "x" })
        );
        assert_eq!(
            Bar3D::new(0.0, 0.0, 1.0).with_size(0.0, 1.0).to_mesh(),
            Err(Bar3DError::InvalidDimension { field: "width", value: 0.0 })
        );
        assert_eq!(
            Bar3D::new(0.0, 0.0, 1.0).with_size(1.0, -1.0).to_mesh(),
            Err(Bar3DError::InvalidDimension { field: "depth", value: -1.0 })
        );
    }

    #[test]
    fn waterfall_cumulates_steps_and_merges_meshes() {
        let waterfall = Waterfall3D::new(vec![1.0, 2.0, -1.0])
            .with_layout(0.0, 2.0, 1.0, 4.0, 1.0)
            .with_base(0.5);
        let bars = waterfall.bars().unwrap();
        assert_eq!(bars.len(), 3);
        assert_eq!((bars[0].x, bars[1].x, bars[2].x), (0.0, 2.0, 4.0));
        assert_eq!(bars[0].base, 0.5);
        assert_eq!(bars[0].z, 1.5);
        assert_eq!(bars[1].base, 1.5);
        assert_eq!(bars[1].z, 3.5);
        assert_eq!(bars[2].base, 3.5);
        assert_eq!(bars[2].z, 2.5);
        assert!(bars.iter().all(|bar| bar.y == 4.0 && bar.width == 1.0 && bar.depth == 1.0));

        let mesh = waterfall.to_mesh().unwrap();
        assert_eq!(mesh.vertex_count(), 3 * 24);
        assert_eq!(mesh.triangle_count(), 3 * 12);
        assert_bounds(&mesh, (-0.5, 3.5, 0.5), (4.5, 4.5, 3.5));
    }

    #[test]
    fn waterfall_non_cumulative_and_empty_cases() {
        let waterfall =
            Waterfall3D::new(vec![1.0, 2.0, -1.0]).with_cumulative(false).with_base(1.0);
        let bars = waterfall.bars().unwrap();
        assert_eq!(bars.iter().map(|b| b.base).collect::<Vec<_>>(), vec![1.0, 1.0, 1.0]);
        assert_eq!(bars.iter().map(|b| b.z).collect::<Vec<_>>(), vec![2.0, 3.0, 0.0]);

        let empty = Waterfall3D::new(Vec::new());
        assert!(empty.is_empty());
        assert_eq!(empty.len(), 0);
        assert!(empty.bars().unwrap().is_empty());
        let mesh = empty.to_mesh().unwrap();
        assert_eq!(mesh.vertex_count(), 0);
        assert_eq!(mesh.triangle_count(), 0);

        let invalid = Waterfall3D::new(vec![1.0]).with_layout(0.0, 0.0, 1.0, 0.0, 1.0);
        assert_eq!(
            invalid.to_mesh(),
            Err(Bar3DError::InvalidDimension { field: "step_x", value: 0.0 })
        );
        let invalid_value = Waterfall3D::new(vec![1.0, f64::NAN]);
        assert_eq!(invalid_value.to_mesh(), Err(Bar3DError::NonFinite { field: "value" }));
    }
}
