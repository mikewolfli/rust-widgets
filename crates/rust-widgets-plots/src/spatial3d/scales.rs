// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! 3D grid mappings, automatic data fitting and linear/logarithmic axis scales.
//!
//! The scales build on [`crate::base::interval::Interval`],
//! [`crate::base::geometry::Point3`] and the shared
//! [`crate::base::scale::ScaleMapping`] / [`crate::base::scale::ScaleTransform`]
//! arithmetic. A logarithmic scale is never silently clamped for zero or
//! negative input: construction reports [`Scale3DError::NonPositiveLogDomain`]
//! and mapping such a value returns `None`.

use crate::base::{Interval, Point3, ScaleMapping, ScaleTransform};
use core::fmt;

/// Why a 3D scale or grid mapping could not be created.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scale3DError {
    /// A bound or value was NaN or infinite.
    NonFinite,
    /// The lower bound is not strictly less than the upper bound.
    EmptyInterval,
    /// A logarithmic axis received a zero or negative bound.
    NonPositiveLogDomain {
        /// The offending bound.
        value: f64,
    },
    /// A logarithmic z auto-scale received a zero or negative sample minimum.
    LogZDomain {
        /// The minimum z value in the data.
        min: f64,
    },
    /// A target corner contained a non-finite coordinate.
    NonFiniteTarget,
    /// The padding fraction was negative or non-finite.
    InvalidPadding,
    /// No finite data point was supplied.
    NoFiniteData,
}

impl fmt::Display for Scale3DError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFinite => write!(f, "a scale bound or value is not finite"),
            Self::EmptyInterval => {
                write!(f, "the scale lower bound must be less than the upper bound")
            }
            Self::NonPositiveLogDomain { value } => {
                write!(f, "logarithmic scale requires positive bounds, got {value}")
            }
            Self::LogZDomain { min } => {
                write!(f, "logarithmic z scale requires positive data, got minimum {min}")
            }
            Self::NonFiniteTarget => write!(f, "a grid target corner is not finite"),
            Self::InvalidPadding => write!(f, "padding must be finite and non-negative"),
            Self::NoFiniteData => write!(f, "no finite data points were supplied"),
        }
    }
}

impl core::error::Error for Scale3DError {}

fn validate_linear(min: f64, max: f64) -> Result<(f64, f64), Scale3DError> {
    if !min.is_finite() || !max.is_finite() {
        return Err(Scale3DError::NonFinite);
    }
    if min >= max {
        return Err(Scale3DError::EmptyInterval);
    }
    Ok((min, max))
}

fn validate_log(min: f64, max: f64) -> Result<(f64, f64), Scale3DError> {
    if !min.is_finite() || !max.is_finite() {
        return Err(Scale3DError::NonFinite);
    }
    if min <= 0.0 {
        return Err(Scale3DError::NonPositiveLogDomain { value: min });
    }
    if max <= 0.0 {
        return Err(Scale3DError::NonPositiveLogDomain { value: max });
    }
    if min >= max {
        return Err(Scale3DError::EmptyInterval);
    }
    Ok((min, max))
}

/// A linear scale mapping a finite data interval onto `0.0..=1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinearScale3D {
    min: f64,
    max: f64,
}

impl LinearScale3D {
    /// Creates a linear scale for `min < max`; both bounds must be finite.
    pub fn new(min: f64, max: f64) -> Result<Self, Scale3DError> {
        let (min, max) = validate_linear(min, max)?;
        Ok(Self { min, max })
    }

    /// Creates a linear scale from a closed interval.
    pub fn from_interval(interval: Interval) -> Result<Self, Scale3DError> {
        Self::new(interval.min, interval.max)
    }

    /// Lower bound of the data interval.
    pub fn min(&self) -> f64 {
        self.min
    }

    /// Upper bound of the data interval.
    pub fn max(&self) -> f64 {
        self.max
    }

    /// The data interval.
    pub fn interval(&self) -> Interval {
        Interval::new(self.min, self.max)
    }

    fn mapping(&self) -> ScaleMapping {
        ScaleMapping::new(Interval::new(self.min, self.max), Interval::new(0.0, 1.0))
    }

    /// Maps `value` to normalised `0.0..=1.0` space.
    ///
    /// Returns `None` for a non-finite input. Values outside the interval still
    /// map linearly outside `0.0..=1.0` rather than being clamped.
    pub fn map(&self, value: f64) -> Option<f64> {
        if !value.is_finite() {
            return None;
        }
        self.mapping().map(value)
    }

    /// Maps `value` through the normalised position into `out_min..=out_max`.
    pub fn map_range(&self, value: f64, out_min: f64, out_max: f64) -> Option<f64> {
        if !out_min.is_finite() || !out_max.is_finite() {
            return None;
        }
        let t = self.map(value)?;
        Some(out_min + t * (out_max - out_min))
    }

    /// Maps a normalised position back to data space.
    pub fn inverse(&self, normalised: f64) -> Option<f64> {
        if !normalised.is_finite() {
            return None;
        }
        self.mapping().inv_map(normalised)
    }
}

/// A base-10 logarithmic scale mapping a positive interval onto `0.0..=1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LogScale3D {
    min: f64,
    max: f64,
}

impl LogScale3D {
    /// Creates a logarithmic scale for `0 < min < max`.
    ///
    /// Zero or negative bounds are rejected with
    /// [`Scale3DError::NonPositiveLogDomain`] instead of being clamped.
    pub fn new(min: f64, max: f64) -> Result<Self, Scale3DError> {
        let (min, max) = validate_log(min, max)?;
        Ok(Self { min, max })
    }

    /// Creates a logarithmic scale from a closed interval.
    pub fn from_interval(interval: Interval) -> Result<Self, Scale3DError> {
        Self::new(interval.min, interval.max)
    }

    /// Lower bound of the data interval, always positive.
    pub fn min(&self) -> f64 {
        self.min
    }

    /// Upper bound of the data interval, always positive.
    pub fn max(&self) -> f64 {
        self.max
    }

    /// The data interval.
    pub fn interval(&self) -> Interval {
        Interval::new(self.min, self.max)
    }

    /// The shared logarithmic transform used by this scale.
    pub fn transform(&self) -> ScaleTransform {
        ScaleTransform::Logarithmic { min_positive: self.min }
    }

    fn mapping(&self) -> ScaleMapping {
        ScaleMapping::with_transform(
            Interval::new(self.min, self.max),
            Interval::new(0.0, 1.0),
            self.transform(),
        )
    }

    /// Maps `value` to normalised `0.0..=1.0` log space.
    ///
    /// Zero, negative and non-finite inputs honestly answer `None`.
    pub fn map(&self, value: f64) -> Option<f64> {
        if !value.is_finite() {
            return None;
        }
        self.mapping().map(value)
    }

    /// Maps `value` through log space into `out_min..=out_max`.
    pub fn map_range(&self, value: f64, out_min: f64, out_max: f64) -> Option<f64> {
        if !out_min.is_finite() || !out_max.is_finite() {
            return None;
        }
        let t = self.map(value)?;
        Some(out_min + t * (out_max - out_min))
    }

    /// Maps a normalised log position back to data space.
    pub fn inverse(&self, normalised: f64) -> Option<f64> {
        if !normalised.is_finite() {
            return None;
        }
        self.mapping().inv_map(normalised)
    }
}

/// Either kind of 3D axis scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scale3DKind {
    /// Linear scale.
    Linear(LinearScale3D),
    /// Logarithmic scale.
    Log(LogScale3D),
}

impl Scale3DKind {
    /// Creates a linear scale kind.
    pub fn linear(min: f64, max: f64) -> Result<Self, Scale3DError> {
        Ok(Self::Linear(LinearScale3D::new(min, max)?))
    }

    /// Creates a logarithmic scale kind.
    pub fn log(min: f64, max: f64) -> Result<Self, Scale3DError> {
        Ok(Self::Log(LogScale3D::new(min, max)?))
    }

    /// The data interval covered by this scale.
    pub fn interval(&self) -> Interval {
        match self {
            Self::Linear(scale) => scale.interval(),
            Self::Log(scale) => scale.interval(),
        }
    }

    /// Maps a data value to normalised `0.0..=1.0` space.
    pub fn map(&self, value: f64) -> Option<f64> {
        match self {
            Self::Linear(scale) => scale.map(value),
            Self::Log(scale) => scale.map(value),
        }
    }

    /// Maps a normalised position back to data space.
    pub fn inverse(&self, normalised: f64) -> Option<f64> {
        match self {
            Self::Linear(scale) => scale.inverse(normalised),
            Self::Log(scale) => scale.inverse(normalised),
        }
    }

    /// Whether this is a logarithmic scale.
    pub fn is_log(&self) -> bool {
        matches!(self, Self::Log(_))
    }
}

impl From<LinearScale3D> for Scale3DKind {
    fn from(scale: LinearScale3D) -> Self {
        Self::Linear(scale)
    }
}

impl From<LogScale3D> for Scale3DKind {
    fn from(scale: LogScale3D) -> Self {
        Self::Log(scale)
    }
}

/// Maps data-space points into an axis-aligned 3D target box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridMapping3D {
    /// Scale along x.
    pub x: Scale3DKind,
    /// Scale along y.
    pub y: Scale3DKind,
    /// Scale along z.
    pub z: Scale3DKind,
    /// Corner mapped from the lower data bound of every axis.
    pub target_min: Point3,
    /// Corner mapped from the upper data bound of every axis.
    pub target_max: Point3,
}

impl GridMapping3D {
    /// Builds a grid mapping from explicit axis scales and target corners.
    pub fn new(
        x: Scale3DKind,
        y: Scale3DKind,
        z: Scale3DKind,
        target_min: Point3,
        target_max: Point3,
    ) -> Result<Self, Scale3DError> {
        if !target_min.is_finite() || !target_max.is_finite() {
            return Err(Scale3DError::NonFiniteTarget);
        }
        Ok(Self { x, y, z, target_min, target_max })
    }

    /// Builds an all-linear grid mapping from three data intervals.
    pub fn linear(
        x: Interval,
        y: Interval,
        z: Interval,
        target_min: Point3,
        target_max: Point3,
    ) -> Result<Self, Scale3DError> {
        Self::new(
            Scale3DKind::linear(x.min, x.max)?,
            Scale3DKind::linear(y.min, y.max)?,
            Scale3DKind::linear(z.min, z.max)?,
            target_min,
            target_max,
        )
    }

    /// Returns the scale for axis index `0` (x), `1` (y), `2` (z).
    pub fn axis_scale(&self, axis: usize) -> Option<Scale3DKind> {
        match axis {
            0 => Some(self.x),
            1 => Some(self.y),
            2 => Some(self.z),
            _ => None,
        }
    }

    /// Maps a data-space point into the target box, or `None` when any axis
    /// rejects its value (for example a non-positive value on a log axis).
    pub fn map(&self, point: Point3) -> Option<Point3> {
        if !point.is_finite() {
            return None;
        }
        Some(Point3::new(
            self.map_axis(0, point.x)?,
            self.map_axis(1, point.y)?,
            self.map_axis(2, point.z)?,
        ))
    }

    /// Maps one axis value into its target coordinate.
    pub fn map_axis(&self, axis: usize, value: f64) -> Option<f64> {
        let t = self.axis_scale(axis)?.map(value)?;
        let (lo, hi) = match axis {
            0 => (self.target_min.x, self.target_max.x),
            1 => (self.target_min.y, self.target_max.y),
            2 => (self.target_min.z, self.target_max.z),
            _ => return None,
        };
        Some(lo + t * (hi - lo))
    }

    /// Maps a target-space point back into data space.
    ///
    /// A zero-width target axis has no inverse and answers `None`.
    pub fn inv_map(&self, point: Point3) -> Option<Point3> {
        if !point.is_finite() {
            return None;
        }
        Some(Point3::new(
            self.inv_map_axis(0, point.x)?,
            self.inv_map_axis(1, point.y)?,
            self.inv_map_axis(2, point.z)?,
        ))
    }

    /// Inverts one target coordinate back into data space.
    pub fn inv_map_axis(&self, axis: usize, coordinate: f64) -> Option<f64> {
        if !coordinate.is_finite() {
            return None;
        }
        let (lo, hi) = match axis {
            0 => (self.target_min.x, self.target_max.x),
            1 => (self.target_min.y, self.target_max.y),
            2 => (self.target_min.z, self.target_max.z),
            _ => return None,
        };
        let span = hi - lo;
        if span == 0.0 || !span.is_finite() {
            return None;
        }
        let normalised = (coordinate - lo) / span;
        self.axis_scale(axis)?.inverse(normalised)
    }
}

/// Axis-aligned data bounds of a set of 3D points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds3D {
    /// X bounds.
    pub x: Interval,
    /// Y bounds.
    pub y: Interval,
    /// Z bounds.
    pub z: Interval,
}

impl Bounds3D {
    /// Builds bounds from three intervals.
    pub fn new(x: Interval, y: Interval, z: Interval) -> Self {
        Self { x, y, z }
    }

    /// Lower corner of the bounds.
    pub fn min(&self) -> Point3 {
        Point3::new(self.x.min, self.y.min, self.z.min)
    }

    /// Upper corner of the bounds.
    pub fn max(&self) -> Point3 {
        Point3::new(self.x.max, self.y.max, self.z.max)
    }

    /// Whether all three intervals are valid.
    pub fn is_valid(&self) -> bool {
        self.x.is_valid() && self.y.is_valid() && self.z.is_valid()
    }

    /// Whether a point lies in every axis interval.
    pub fn contains(&self, point: Point3) -> bool {
        self.x.contains(point.x) && self.y.contains(point.y) && self.z.contains(point.z)
    }
}

/// Computes padded data bounds and linear/log grid mappings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutoScaler3D {
    /// Fraction of the data span added on each side.
    padding: f64,
}

impl Default for AutoScaler3D {
    fn default() -> Self {
        Self { padding: 0.05 }
    }
}

impl AutoScaler3D {
    /// Creates an auto-scaler with 5% padding.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates an auto-scaler with an explicit non-negative finite padding fraction.
    pub fn with_padding(padding: f64) -> Result<Self, Scale3DError> {
        if !padding.is_finite() || padding < 0.0 {
            return Err(Scale3DError::InvalidPadding);
        }
        Ok(Self { padding })
    }

    /// The configured padding fraction.
    pub fn padding(&self) -> f64 {
        self.padding
    }

    /// Computes padded bounds over the finite points; non-finite points are ignored.
    ///
    /// Returns `None` when no finite point exists. A single point (or a flat
    /// axis) is expanded to a non-degenerate interval when padding is positive.
    pub fn bounds(&self, points: &[Point3]) -> Option<Bounds3D> {
        let raw = raw_bounds(points)?;
        Some(Bounds3D::new(
            pad_interval(raw.x.min, raw.x.max, self.padding),
            pad_interval(raw.y.min, raw.y.max, self.padding),
            pad_interval(raw.z.min, raw.z.max, self.padding),
        ))
    }

    /// Auto-scales `points` with linear axes into the target box.
    ///
    /// Returns `None` for empty/non-finite input, a degenerate padded interval
    /// (for example padding `0` on a single point), or a non-finite target.
    pub fn auto_scale(
        &self,
        points: &[Point3],
        target_min: Point3,
        target_max: Point3,
    ) -> Option<GridMapping3D> {
        let bounds = self.bounds(points)?;
        GridMapping3D::linear(bounds.x, bounds.y, bounds.z, target_min, target_max).ok()
    }

    /// Auto-scales with linear x/y axes and a logarithmic z axis.
    ///
    /// Every z sample must be strictly positive; otherwise
    /// [`Scale3DError::LogZDomain`] is returned honestly. The z padding is
    /// multiplicative so a positive lower bound can never be pushed to zero.
    pub fn auto_scale_log_z(
        &self,
        points: &[Point3],
        target_min: Point3,
        target_max: Point3,
    ) -> Result<GridMapping3D, Scale3DError> {
        let raw = raw_bounds(points).ok_or(Scale3DError::NoFiniteData)?;
        if raw.z.min <= 0.0 {
            return Err(Scale3DError::LogZDomain { min: raw.z.min });
        }
        let x = pad_interval(raw.x.min, raw.x.max, self.padding);
        let y = pad_interval(raw.y.min, raw.y.max, self.padding);
        let (z_min, z_max) = pad_positive_interval(raw.z.min, raw.z.max, self.padding);
        GridMapping3D::new(
            Scale3DKind::linear(x.min, x.max)?,
            Scale3DKind::linear(y.min, y.max)?,
            Scale3DKind::log(z_min, z_max)?,
            target_min,
            target_max,
        )
    }
}

fn raw_bounds(points: &[Point3]) -> Option<Bounds3D> {
    let mut lows = [f64::INFINITY; 3];
    let mut highs = [f64::NEG_INFINITY; 3];
    let mut found = false;
    for point in points {
        if !point.is_finite() {
            continue;
        }
        found = true;
        lows[0] = lows[0].min(point.x);
        lows[1] = lows[1].min(point.y);
        lows[2] = lows[2].min(point.z);
        highs[0] = highs[0].max(point.x);
        highs[1] = highs[1].max(point.y);
        highs[2] = highs[2].max(point.z);
    }
    if !found {
        return None;
    }
    Some(Bounds3D::new(
        Interval::new(lows[0], highs[0]),
        Interval::new(lows[1], highs[1]),
        Interval::new(lows[2], highs[2]),
    ))
}

fn pad_interval(min: f64, max: f64, padding: f64) -> Interval {
    let span = max - min;
    if span > 0.0 {
        let margin = span * padding;
        Interval::new(min - margin, max + margin)
    } else if padding > 0.0 {
        let delta = (min.abs() * padding).max(0.5);
        Interval::new(min - delta, max + delta)
    } else {
        Interval::new(min, max)
    }
}

fn pad_positive_interval(min: f64, max: f64, padding: f64) -> (f64, f64) {
    let factor = 1.0 + padding;
    let low = min / factor;
    let high = max * factor;
    if low < high {
        (low, high)
    } else {
        // Padding is zero and min == max: leave the degenerate interval so the
        // logarithmic constructor reports EmptyInterval instead of inventing data.
        (min, max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(a: f64, b: f64) {
        assert!((a - b).abs() < 1.0e-9, "expected {b}, got {a}");
    }

    #[test]
    fn linear_scale_maps_endpoints_and_inverts() {
        let scale = LinearScale3D::new(-2.0, 6.0).unwrap();
        assert_close(scale.map(-2.0).unwrap(), 0.0);
        assert_close(scale.map(2.0).unwrap(), 0.5);
        assert_close(scale.map(6.0).unwrap(), 1.0);
        assert_close(scale.map_range(2.0, 10.0, 20.0).unwrap(), 15.0);
        assert_close(scale.inverse(0.25).unwrap(), 0.0);
        assert!(scale.map(f64::NAN).is_none());
        assert!(scale.inverse(f64::INFINITY).is_none());
    }

    #[test]
    fn linear_scale_rejects_degenerate_and_non_finite_bounds() {
        assert_eq!(LinearScale3D::new(1.0, 1.0), Err(Scale3DError::EmptyInterval));
        assert_eq!(LinearScale3D::new(3.0, 2.0), Err(Scale3DError::EmptyInterval));
        assert_eq!(LinearScale3D::new(f64::NAN, 2.0), Err(Scale3DError::NonFinite));
        assert_eq!(
            LinearScale3D::from_interval(Interval::new(2.0, 2.0)),
            Err(Scale3DError::EmptyInterval)
        );
    }

    #[test]
    fn log_scale_maps_decades_and_inverts() {
        let scale = LogScale3D::new(1.0, 1000.0).unwrap();
        assert_close(scale.map(1.0).unwrap(), 0.0);
        assert_close(scale.map(10.0).unwrap(), 1.0 / 3.0);
        assert_close(scale.map(1000.0).unwrap(), 1.0);
        assert_close(scale.inverse(1.0 / 3.0).unwrap(), 10.0);
        assert_close(scale.map_range(10.0, 0.0, 30.0).unwrap(), 10.0);
    }

    #[test]
    fn log_scale_handles_zero_and_negative_inputs_honestly() {
        assert_eq!(
            LogScale3D::new(0.0, 10.0),
            Err(Scale3DError::NonPositiveLogDomain { value: 0.0 })
        );
        assert_eq!(
            LogScale3D::new(-2.0, 10.0),
            Err(Scale3DError::NonPositiveLogDomain { value: -2.0 })
        );
        assert_eq!(
            LogScale3D::new(1.0, 0.0),
            Err(Scale3DError::NonPositiveLogDomain { value: 0.0 })
        );
        let scale = LogScale3D::new(1.0, 100.0).unwrap();
        assert_eq!(scale.map(0.0), None);
        assert_eq!(scale.map(-5.0), None);
        assert_eq!(scale.map(f64::NAN), None);
        assert!(scale.map(0.5).is_some());
        let kind = Scale3DKind::log(1.0, 100.0).unwrap();
        assert!(kind.is_log());
        assert_eq!(kind.map(0.0), None);
        assert_eq!(kind.map(-1.0), None);
    }

    #[test]
    fn grid_mapping_maps_and_inverts_points() {
        let mapping = GridMapping3D::linear(
            Interval::new(0.0, 10.0),
            Interval::new(-1.0, 1.0),
            Interval::new(1.0, 100.0),
            Point3::new(-1.0, -1.0, 0.0),
            Point3::new(1.0, 1.0, 2.0),
        )
        .unwrap();
        let point = Point3::new(5.0, 0.0, 10.0);
        let mapped = mapping.map(point).unwrap();
        assert_close(mapped.x, 0.0);
        assert_close(mapped.y, 0.0);
        // z is linear here: (10 - 1) / (100 - 1) = 9/99, mapped into 0..=2.
        assert_close(mapped.z, 2.0 * (9.0 / 99.0));
        let round_trip = mapping.inv_map(mapped).unwrap();
        assert_close(round_trip.x, point.x);
        assert_close(round_trip.y, point.y);
        assert_close(round_trip.z, point.z);
    }

    #[test]
    fn grid_mapping_honours_log_axis_and_rejects_bad_values() {
        let mapping = GridMapping3D::new(
            Scale3DKind::linear(0.0, 1.0).unwrap(),
            Scale3DKind::linear(0.0, 1.0).unwrap(),
            Scale3DKind::log(1.0, 100.0).unwrap(),
            Point3::zero(),
            Point3::new(1.0, 1.0, 1.0),
        )
        .unwrap();
        assert_close(mapping.map(Point3::new(0.0, 0.0, 10.0)).unwrap().z, 0.5);
        assert!(mapping.map(Point3::new(0.0, 0.0, 0.0)).is_none());
        assert!(mapping.map(Point3::new(0.0, 0.0, -1.0)).is_none());
        assert!(mapping.axis_scale(3).is_none());
        assert!(mapping.map_axis(7, 1.0).is_none());
        assert_eq!(mapping.inv_map_axis(0, 0.5), Some(0.5));

        let flat = GridMapping3D::linear(
            Interval::new(0.0, 1.0),
            Interval::new(0.0, 1.0),
            Interval::new(0.0, 1.0),
            Point3::zero(),
            Point3::new(1.0, 1.0, 1.0),
        )
        .unwrap();
        let mut degenerate = flat;
        degenerate.target_max = degenerate.target_min;
        assert_eq!(degenerate.inv_map(Point3::zero()), None);
    }

    #[test]
    fn auto_scaler_handles_empty_single_and_multi_point_inputs() {
        let scaler = AutoScaler3D::new();
        assert!(scaler.bounds(&[]).is_none());
        assert!(scaler.bounds(&[Point3::new(f64::NAN, 0.0, 0.0)]).is_none());
        assert!(scaler.auto_scale(&[], Point3::zero(), Point3::new(1.0, 1.0, 1.0)).is_none());

        let single = scaler.bounds(&[Point3::new(2.0, 3.0, 4.0)]).unwrap();
        assert!(single.contains(Point3::new(2.0, 3.0, 4.0)));
        assert!(single.x.width() > 0.0);
        assert!(single.y.width() > 0.0);
        assert!(single.z.width() > 0.0);

        let points = [
            Point3::new(-1.0, 0.0, 2.0),
            Point3::new(3.0, 4.0, 6.0),
            Point3::new(1.0, 2.0, 4.0),
            Point3::new(f64::NAN, 99.0, 99.0),
        ];
        let bounds = scaler.bounds(&points).unwrap();
        assert!(bounds.contains(Point3::new(-1.0, 0.0, 2.0)));
        assert!(bounds.contains(Point3::new(3.0, 4.0, 6.0)));
        assert!(bounds.x.min < -1.0 && bounds.x.max > 3.0);
        assert!(bounds.y.min < 0.0 && bounds.y.max > 4.0);
        assert!(bounds.z.min < 2.0 && bounds.z.max > 6.0);

        let target_min = Point3::new(-1.0, -1.0, -1.0);
        let target_max = Point3::new(1.0, 1.0, 1.0);
        let mapping = scaler.auto_scale(&points, target_min, target_max).unwrap();
        let mapped = mapping.map(Point3::new(1.0, 2.0, 4.0)).unwrap();
        assert!(mapped.x > -1.0 && mapped.x < 1.0);
        assert!(mapped.y > -1.0 && mapped.y < 1.0);
        assert!(mapped.z > -1.0 && mapped.z < 1.0);
    }

    #[test]
    fn auto_scaler_validates_padding_and_log_z_domain() {
        assert_eq!(AutoScaler3D::with_padding(-0.1), Err(Scale3DError::InvalidPadding));
        assert_eq!(AutoScaler3D::with_padding(f64::NAN), Err(Scale3DError::InvalidPadding));
        let scaler = AutoScaler3D::with_padding(0.1).unwrap();
        assert_close(scaler.padding(), 0.1);

        let zero_padding = AutoScaler3D::with_padding(0.0).unwrap();
        let single = [Point3::new(1.0, 1.0, 1.0)];
        assert!(zero_padding
            .auto_scale(&single, Point3::zero(), Point3::new(1.0, 1.0, 1.0))
            .is_none());

        let target_min = Point3::zero();
        let target_max = Point3::new(1.0, 1.0, 1.0);
        let non_positive = [Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 1.0, 2.0)];
        assert_eq!(
            scaler.auto_scale_log_z(&non_positive, target_min, target_max),
            Err(Scale3DError::LogZDomain { min: 0.0 })
        );
        assert_eq!(
            scaler.auto_scale_log_z(&[], target_min, target_max),
            Err(Scale3DError::NoFiniteData)
        );

        let positive = [Point3::new(0.0, 0.0, 1.0), Point3::new(2.0, 2.0, 100.0)];
        let mapping = scaler.auto_scale_log_z(&positive, target_min, target_max).unwrap();
        assert!(mapping.z.is_log());
        let low = mapping.map(Point3::new(0.0, 0.0, 1.0)).unwrap();
        let high = mapping.map(Point3::new(2.0, 2.0, 100.0)).unwrap();
        assert!(low.z > 0.0 && low.z < 0.5);
        assert!(high.z > 0.5 && high.z < 1.0);
    }
}
