// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Polar layout: square canvas, radial/angular scales and polar-to-pixel mapping.
//!
//! Mapping delegates the normalised Cartesian `[-1, 1]` square to [`PointMapper`], so the
//! crate keeps one linear mapping implementation. A polar point is converted with
//! [`PolarPoint`] and scaled into that unit square before mapping.

use rust_widgets::core::Rect;

use crate::base::{Interval, PolarPoint};
use crate::engine::mapper::PointMapper;

/// Polar geometry computed from a chart rectangle, margin and scales.
#[derive(Debug, Clone)]
pub struct PolarLayout {
    canvas: Rect,
    mapper: PointMapper,
    radial: Interval,
    angular: Interval,
}

impl PolarLayout {
    /// Builds a polar layout inside `rect`.
    ///
    /// The plot area is the largest square centred in `rect` after subtracting `margin` on
    /// every side. `radial` maps its minimum to the centre and its maximum to the outer
    /// radius. `angular` is an angle interval in radians used for angular ticks.
    pub fn new(rect: Rect, margin: f32, radial: Interval, angular: Interval) -> Self {
        let margin = if margin.is_finite() && margin > 0.0 { margin } else { 0.0 };
        let min_dim = rect.width.min(rect.height) as f32;
        let inner = (min_dim - margin * 2.0).max(0.0).floor();
        let side = if inner >= u32::MAX as f32 { u32::MAX } else { inner as u32 };
        let offset_x = ((rect.width as f32 - side as f32) * 0.5).floor() as i32;
        let offset_y = ((rect.height as f32 - side as f32) * 0.5).floor() as i32;
        let canvas =
            Rect::new(rect.x.saturating_add(offset_x), rect.y.saturating_add(offset_y), side, side);
        let mapper = PointMapper::new(canvas, Interval::new(-1.0, 1.0), Interval::new(-1.0, 1.0));
        Self { canvas, mapper, radial: radial.normalized(), angular: angular.normalized() }
    }

    /// The square pixel canvas the polar plot occupies.
    pub fn canvas(&self) -> Rect {
        self.canvas
    }

    /// The normalised Cartesian mapper backing this layout.
    pub fn mapper(&self) -> &PointMapper {
        &self.mapper
    }

    /// The radial data scale.
    pub fn radial_scale(&self) -> Interval {
        self.radial
    }

    /// The angular data scale in radians.
    pub fn angular_scale(&self) -> Interval {
        self.angular
    }

    /// Pixel centre of the polar plot.
    pub fn center(&self) -> (f32, f32) {
        (
            self.canvas.x as f32 + self.canvas.width as f32 * 0.5,
            self.canvas.y as f32 + self.canvas.height as f32 * 0.5,
        )
    }

    /// Pixel radius of the outer edge.
    pub fn radius_px(&self) -> f32 {
        self.canvas.width.min(self.canvas.height) as f32 * 0.5
    }

    /// Maps a normalised radius fraction and an angle to a pixel.
    pub fn map_fraction(&self, fraction: f64, angle: f64) -> Option<(f32, f32)> {
        if self.canvas.width == 0 || self.canvas.height == 0 {
            return None;
        }
        if !fraction.is_finite() || !angle.is_finite() {
            return None;
        }
        let x = fraction * angle.cos();
        let y = fraction * angle.sin();
        self.mapper.map(x, y)
    }

    /// Converts a radial value to its normalised `0..=1` fraction of the radial scale.
    pub fn radial_fraction(&self, radius: f64) -> Option<f64> {
        if !radius.is_finite() || !self.radial.is_valid() || self.radial.width() <= 0.0 {
            return None;
        }
        let fraction = (radius - self.radial.min) / self.radial.width();
        if fraction.is_finite() {
            Some(fraction)
        } else {
            None
        }
    }

    /// Converts a polar point to its normalised Cartesian `[-1, 1]` coordinates.
    pub fn normalized_cartesian(&self, point: PolarPoint) -> Option<(f64, f64)> {
        let fraction = self.radial_fraction(point.radius)?;
        if !point.angle.is_finite() {
            return None;
        }
        Some((fraction * point.angle.cos(), fraction * point.angle.sin()))
    }

    /// Maps a polar point to a pixel coordinate.
    pub fn map_polar(&self, point: PolarPoint) -> Option<(f32, f32)> {
        let fraction = self.radial_fraction(point.radius)?;
        self.map_fraction(fraction, point.angle)
    }

    /// Maps a raw radius/angle pair to a pixel coordinate.
    pub fn map_polar_radius_angle(&self, radius: f64, angle: f64) -> Option<(f32, f32)> {
        let fraction = self.radial_fraction(radius)?;
        self.map_fraction(fraction, angle)
    }

    /// Maps a pixel back to polar space.
    ///
    /// Returns `None` for a zero-sized canvas, a non-invertible mapper or an invalid scale.
    pub fn inv_map(&self, px: f32, py: f32) -> Option<PolarPoint> {
        if !self.radial.is_valid() || self.radial.width() <= 0.0 {
            return None;
        }
        let (nx, ny) = self.mapper.inv_map(px, py)?;
        let fraction = (nx * nx + ny * ny).sqrt();
        if !fraction.is_finite() {
            return None;
        }
        let radius = self.radial.min + fraction * self.radial.width();
        if !radius.is_finite() {
            return None;
        }
        Some(PolarPoint::new(radius, ny.atan2(nx)))
    }

    /// Radial tick values from just above the minimum up to the maximum.
    pub fn radial_tick_values(&self, count: usize) -> Vec<f64> {
        if count == 0 || !self.radial.is_valid() || self.radial.width() <= 0.0 {
            return Vec::new();
        }
        (1..=count)
            .map(|index| self.radial.min + self.radial.width() * index as f64 / count as f64)
            .collect()
    }

    /// Angular tick values across the angular scale, in radians.
    pub fn angular_tick_values(&self, count: usize) -> Vec<f64> {
        if count == 0 || !self.angular.is_valid() || self.angular.width() <= 0.0 {
            return Vec::new();
        }
        (0..count)
            .map(|index| self.angular.min + self.angular.width() * index as f64 / count as f64)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_PI_2, PI};

    fn approx(a: f32, b: f32) -> bool {
        (a - b).abs() <= 1e-3
    }

    #[test]
    fn layout_centers_a_square_canvas_and_maps_polar_points() {
        let layout = PolarLayout::new(
            Rect::new(0, 0, 200, 100),
            10.0,
            Interval::new(0.0, 10.0),
            Interval::new(-PI, PI),
        );
        assert_eq!(layout.canvas(), Rect::new(60, 10, 80, 80));
        assert_eq!(layout.center(), (100.0, 50.0));
        assert!(approx(layout.radius_px(), 40.0));

        let east = layout.map_polar(PolarPoint::new(10.0, 0.0)).expect("east");
        assert!(approx(east.0, 140.0) && approx(east.1, 50.0));
        let north = layout.map_polar(PolarPoint::new(10.0, FRAC_PI_2)).expect("north");
        assert!(approx(north.0, 100.0) && approx(north.1, 10.0));
        let center = layout.map_polar(PolarPoint::new(0.0, 1.0)).expect("center");
        assert!(approx(center.0, 100.0) && approx(center.1, 50.0));

        let back = layout.inv_map(140.0, 50.0).expect("inverse");
        assert!((back.radius - 10.0).abs() < 1e-3);
        assert!(back.angle.abs() < 1e-3);

        assert_eq!(layout.radial_tick_values(4), vec![2.5, 5.0, 7.5, 10.0]);
        let angular = layout.angular_tick_values(4);
        assert_eq!(angular.len(), 4);
        assert!((angular[0] + PI).abs() < 1e-9);
        assert!((angular[1] + PI * 0.5).abs() < 1e-9);
    }

    #[test]
    fn radial_minimum_maps_to_center_and_inverse_round_trips() {
        let layout = PolarLayout::new(
            Rect::new(0, 0, 100, 100),
            0.0,
            Interval::new(10.0, 20.0),
            Interval::new(-PI, PI),
        );
        let center = layout.map_polar(PolarPoint::new(10.0, 0.0)).expect("min");
        assert!(approx(center.0, 50.0) && approx(center.1, 50.0));
        let edge = layout.map_polar(PolarPoint::new(20.0, PI)).expect("max");
        assert!(approx(edge.0, 0.0) && approx(edge.1, 50.0));

        let query = layout.map_polar(PolarPoint::new(15.0, 0.5)).expect("point");
        let back = layout.inv_map(query.0, query.1).expect("inverse");
        assert!((back.radius - 15.0).abs() < 1e-3);
        assert!((back.angle - 0.5).abs() < 1e-3);
    }

    #[test]
    fn degenerate_geometry_returns_none() {
        let layout = PolarLayout::new(
            Rect::new(0, 0, 10, 10),
            10.0,
            Interval::new(0.0, 1.0),
            Interval::new(-PI, PI),
        );
        assert_eq!(layout.canvas().width, 0);
        assert!(layout.map_polar(PolarPoint::new(0.5, 0.0)).is_none());
        assert!(layout.inv_map(3.0, 3.0).is_none());
        assert!(layout.map_fraction(f64::NAN, 0.0).is_none());

        let invalid = PolarLayout::new(
            Rect::new(0, 0, 100, 100),
            0.0,
            Interval::empty(),
            Interval::new(-PI, PI),
        );
        assert!(invalid.map_polar(PolarPoint::new(1.0, 0.0)).is_none());
        assert!(invalid.radial_tick_values(4).is_empty());
    }
}
