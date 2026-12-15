// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! 3D and polar point primitives with angle normalisation helpers.

use std::f64::consts::TAU;

/// A point in 3D Cartesian space.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point3 {
    /// X coordinate.
    pub x: f64,
    /// Y coordinate.
    pub y: f64,
    /// Z coordinate.
    pub z: f64,
}

impl Point3 {
    /// Creates a 3D point.
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    /// Zero point.
    pub const fn zero() -> Self {
        Self { x: 0.0, y: 0.0, z: 0.0 }
    }

    /// Vector addition.
    #[allow(clippy::should_implement_trait)]
    pub fn add(self, other: Self) -> Self {
        Self::new(self.x + other.x, self.y + other.y, self.z + other.z)
    }

    /// Vector subtraction.
    #[allow(clippy::should_implement_trait)]
    pub fn sub(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y, self.z - other.z)
    }

    /// Scalar multiplication.
    pub fn scale(self, factor: f64) -> Self {
        Self::new(self.x * factor, self.y * factor, self.z * factor)
    }

    /// Dot product.
    pub fn dot(self, other: Self) -> f64 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    /// Cross product.
    pub fn cross(self, other: Self) -> Self {
        Self::new(
            self.y * other.z - self.z * other.y,
            self.z * other.x - self.x * other.z,
            self.x * other.y - self.y * other.x,
        )
    }

    /// Euclidean length.
    pub fn length(self) -> f64 {
        self.dot(self).sqrt()
    }

    /// Unit vector, or zero when the length is zero or non-finite.
    pub fn normalized(self) -> Self {
        let len = self.length();
        if len > 0.0 && len.is_finite() {
            self.scale(1.0 / len)
        } else {
            Self::zero()
        }
    }

    /// Whether all coordinates are finite.
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }
}

/// A point in polar coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PolarPoint {
    /// Distance from the origin.
    pub radius: f64,
    /// Angle in radians.
    pub angle: f64,
}

impl PolarPoint {
    /// Creates a polar point and normalises its angle to `(-PI, PI]`.
    pub fn new(radius: f64, angle: f64) -> Self {
        Self { radius, angle: normalize_angle(angle) }
    }

    /// Converts from Cartesian coordinates.
    pub fn from_cartesian(x: f64, y: f64) -> Self {
        Self { radius: (x * x + y * y).sqrt(), angle: normalize_angle(y.atan2(x)) }
    }

    /// Converts to Cartesian coordinates.
    pub fn to_cartesian(self) -> (f64, f64) {
        (self.radius * self.angle.cos(), self.radius * self.angle.sin())
    }

    /// Rotates the point by `delta` radians, keeping the angle normalised.
    pub fn rotated(self, delta: f64) -> Self {
        Self::new(self.radius, self.angle + delta)
    }
}

/// Normalises an angle in radians to `(-PI, PI]`.
pub fn normalize_angle(angle: f64) -> f64 {
    if !angle.is_finite() {
        return 0.0;
    }
    let mut wrapped = angle % TAU;
    if wrapped > std::f64::consts::PI {
        wrapped -= TAU;
    } else if wrapped <= -std::f64::consts::PI {
        wrapped += TAU;
    }
    wrapped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn point3_vector_arithmetic() {
        let a = Point3::new(1.0, 2.0, 3.0);
        let b = Point3::new(4.0, 0.0, -1.0);
        assert_eq!(a.add(b), Point3::new(5.0, 2.0, 2.0));
        assert_eq!(a.sub(b), Point3::new(-3.0, 2.0, 4.0));
        assert_eq!(a.dot(b), 1.0);
        assert_eq!(a.cross(b), Point3::new(-2.0, 13.0, -8.0));
        assert!((Point3::new(3.0, 4.0, 0.0).normalized().length() - 1.0).abs() < 1e-12);
        assert!(!Point3::new(f64::NAN, 0.0, 0.0).is_finite());
    }

    #[test]
    fn polar_cartesian_round_trip() {
        let p = PolarPoint::from_cartesian(1.0, 1.0);
        assert!((p.radius - 2.0_f64.sqrt()).abs() < 1e-12);
        let (x, y) = p.to_cartesian();
        assert!((x - 1.0).abs() < 1e-12);
        assert!((y - 1.0).abs() < 1e-12);
    }

    #[test]
    fn angle_normalisation_wraps_across_pi() {
        let a = normalize_angle(3.0 * std::f64::consts::PI);
        assert!((a - std::f64::consts::PI).abs() < 1e-12);
        let b = normalize_angle(-3.0 * std::f64::consts::PI);
        assert!((b - std::f64::consts::PI).abs() < 1e-12);
        assert_eq!(normalize_angle(f64::NAN), 0.0);
        let rotated = PolarPoint::new(2.0, 0.0).rotated(TAU);
        assert!((rotated.angle).abs() < 1e-12);
    }
}
