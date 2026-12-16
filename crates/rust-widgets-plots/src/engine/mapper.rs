// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Data-to-pixel mapping with clipping, out-of-range filtering and polyline splitting.
//!
//! [`PointMapper`] keeps the two source intervals and optional [`ScaleTransform`]s in
//! [`ScaleMapping`]s normalised to the unit interval, then lays that unit interval onto
//! the canvas rectangle. The y axis is inverted so the largest data value sits at the
//! canvas top, matching screen coordinates.
//!
//! Clipping helpers deliberately work in pixel space after mapping, delegating the
//! geometry to [`crate::base::segment_clip`] and [`crate::base::polygon_clip`] so that
//! there is one clipping implementation in the crate.

use rust_widgets::core::{Point, Rect};

use crate::base::{polygon_clip, segment_clip, Interval, ScaleMapping, ScaleTransform};

/// Converts a pixel-space `(x, y)` pair into a core [`Point`], rounding to whole pixels.
///
/// This is the single conversion used by chart items that hand geometry to a
/// [`crate::engine::types::ChartContext`].
pub fn to_core_point(p: (f32, f32)) -> Point {
    Point::from_f32(p.0, p.1)
}

/// Maps data coordinates to canvas pixels and clips drawing geometry to the canvas.
#[derive(Debug, Clone)]
pub struct PointMapper {
    canvas: Rect,
    x_mapping: ScaleMapping,
    y_mapping: ScaleMapping,
}

impl PointMapper {
    /// Creates a linear mapper over `x_source` and `y_source`.
    pub fn new(canvas: Rect, x_source: Interval, y_source: Interval) -> Self {
        Self::with_transforms(
            canvas,
            x_source,
            y_source,
            ScaleTransform::Linear,
            ScaleTransform::Linear,
        )
    }

    /// Creates a mapper with independent transforms for the x and y source intervals.
    pub fn with_transforms(
        canvas: Rect,
        x_source: Interval,
        y_source: Interval,
        x_transform: ScaleTransform,
        y_transform: ScaleTransform,
    ) -> Self {
        let unit = Interval::new(0.0, 1.0);
        Self {
            canvas,
            x_mapping: ScaleMapping::with_transform(x_source.normalized(), unit, x_transform),
            y_mapping: ScaleMapping::with_transform(y_source.normalized(), unit, y_transform),
        }
    }

    /// The canvas rectangle this mapper maps into.
    pub fn canvas(&self) -> Rect {
        self.canvas
    }

    /// The source data interval mapped onto the canvas horizontally.
    pub fn x_source(&self) -> Interval {
        self.x_mapping.source
    }

    /// The source data interval mapped onto the canvas vertically.
    pub fn y_source(&self) -> Interval {
        self.y_mapping.source
    }

    /// The data intervals currently visible across the whole canvas.
    ///
    /// For the decreasing-interval case the returned interval is still the
    /// mapper's normalised source interval, so callers can compare it directly
    /// with the configured axis ranges.
    pub fn visible_range(&self) -> (Interval, Interval) {
        (self.x_source(), self.y_source())
    }

    /// The data-space span covered by one canvas pixel in each direction.
    ///
    /// Returns `None` for a degenerate canvas or a non-linear transform whose
    /// local slope cannot be represented as a constant offset.
    pub fn data_per_pixel(&self) -> Option<(f64, f64)> {
        if self.canvas.width == 0 || self.canvas.height == 0 {
            return None;
        }
        let left = self.inv_map(self.canvas.x as f32, self.canvas.y as f32)?;
        let right =
            self.inv_map(self.canvas.x as f32 + self.canvas.width as f32, self.canvas.y as f32)?;
        let top = self.inv_map(self.canvas.x as f32, self.canvas.y as f32)?;
        let bottom =
            self.inv_map(self.canvas.x as f32, self.canvas.y as f32 + self.canvas.height as f32)?;
        let dx = (right.0 - left.0) / self.canvas.width as f64;
        let dy = (bottom.1 - top.1) / self.canvas.height as f64;
        if dx.is_finite() && dy.is_finite() {
            Some((dx.abs(), dy.abs()))
        } else {
            None
        }
    }

    /// Maps a data x coordinate to a pixel x coordinate, left to right.
    pub fn map_x(&self, x: f64) -> Option<f32> {
        let fraction = self.x_mapping.map(x)?;
        let px = self.canvas.x as f64 + fraction * self.canvas.width as f64;
        if px.is_finite() {
            Some(px as f32)
        } else {
            None
        }
    }

    /// Maps a data y coordinate to a pixel y coordinate, inverted so the maximum is at the
    /// canvas top and the minimum is at the canvas bottom.
    pub fn map_y(&self, y: f64) -> Option<f32> {
        let fraction = self.y_mapping.map(y)?;
        let py = self.canvas.y as f64 + (1.0 - fraction) * self.canvas.height as f64;
        if py.is_finite() {
            Some(py as f32)
        } else {
            None
        }
    }

    /// Maps a data point to a pixel point.
    pub fn map(&self, x: f64, y: f64) -> Option<(f32, f32)> {
        Some((self.map_x(x)?, self.map_y(y)?))
    }

    /// Maps a pixel point back into data space.
    ///
    /// Returns `None` when the canvas has zero width or height, when either coordinate is
    /// non-finite, or when a scale transform rejects the transformed value.
    pub fn inv_map(&self, px: f32, py: f32) -> Option<(f64, f64)> {
        if self.canvas.width == 0 || self.canvas.height == 0 {
            return None;
        }
        if !px.is_finite() || !py.is_finite() {
            return None;
        }
        let fraction_x = (px as f64 - self.canvas.x as f64) / self.canvas.width as f64;
        let fraction_y = 1.0 - (py as f64 - self.canvas.y as f64) / self.canvas.height as f64;
        let x = self.x_mapping.inv_map(fraction_x)?;
        let y = self.y_mapping.inv_map(fraction_y)?;
        if x.is_finite() && y.is_finite() {
            Some((x, y))
        } else {
            None
        }
    }

    /// Clips a data-space segment to the canvas, returning pixel-space endpoints.
    pub fn clip_segment(&self, a: (f64, f64), b: (f64, f64)) -> Option<((f32, f32), (f32, f32))> {
        let pa = self.map(a.0, a.1)?;
        let pb = self.map(b.0, b.1)?;
        let clipped = segment_clip(
            (pa.0 as f64, pa.1 as f64),
            (pb.0 as f64, pb.1 as f64),
            self.clip_bounds(),
        )?;
        Some((
            self.clamp_pair((clipped.0 .0 as f32, clipped.0 .1 as f32)),
            self.clamp_pair((clipped.1 .0 as f32, clipped.1 .1 as f32)),
        ))
    }

    /// Clips a data-space polygon to the canvas, returning a pixel-space vertex ring.
    pub fn clip_polygon(&self, points: &[(f64, f64)]) -> Vec<(f32, f32)> {
        let mapped: Vec<(f64, f64)> = points
            .iter()
            .filter_map(|&(x, y)| self.map(x, y))
            .filter(|(x, y)| x.is_finite() && y.is_finite())
            .map(|(x, y)| (x as f64, y as f64))
            .collect();
        polygon_clip(&mapped, self.clip_bounds())
            .into_iter()
            .map(|(x, y)| self.clamp_pair((x as f32, y as f32)))
            .collect()
    }

    /// Maps a data-space polyline and splits it into contiguous runs clipped to the canvas.
    ///
    /// A segment leaving the canvas ends the current run; a later segment that re-enters
    /// starts a new run. Every emitted vertex is clamped inside the canvas bounds, so an
    /// arbitrarily far out-of-range input still produces bounded pixel geometry.
    pub fn split_polyline(&self, points: &[(f64, f64)]) -> Vec<Vec<(f32, f32)>> {
        let bounds = self.clip_bounds();
        let mut runs: Vec<Vec<(f32, f32)>> = Vec::new();
        let mut current: Vec<(f32, f32)> = Vec::new();
        let mut previous: Option<(f32, f32)> = None;

        for &(x, y) in points {
            let Some(mapped) = self.map(x, y) else {
                if !current.is_empty() {
                    runs.push(std::mem::take(&mut current));
                }
                previous = None;
                continue;
            };
            if let Some(prev) = previous {
                if let Some((start, end)) = segment_clip(
                    (prev.0 as f64, prev.1 as f64),
                    (mapped.0 as f64, mapped.1 as f64),
                    bounds,
                ) {
                    let start = self.clamp_pair((start.0 as f32, start.1 as f32));
                    let end = self.clamp_pair((end.0 as f32, end.1 as f32));
                    let continues = current.last().is_some_and(|last| points_close(*last, start));
                    if !continues {
                        if !current.is_empty() {
                            runs.push(std::mem::take(&mut current));
                        }
                        current.push(start);
                    }
                    let needs_end = current.last().is_none_or(|last| !points_close(*last, end));
                    if needs_end {
                        current.push(end);
                    }
                } else if !current.is_empty() {
                    runs.push(std::mem::take(&mut current));
                }
            } else if self.point_inside(mapped) {
                current.push(self.clamp_pair(mapped));
            }
            previous = Some(mapped);
        }
        if !current.is_empty() {
            runs.push(current);
        }
        runs
    }

    fn clip_bounds(&self) -> (f64, f64, f64, f64) {
        (
            self.canvas.x as f64,
            self.canvas.y as f64,
            self.canvas.width as f64,
            self.canvas.height as f64,
        )
    }

    fn clamp_pair(&self, p: (f32, f32)) -> (f32, f32) {
        let min_x = self.canvas.x as f32;
        let max_x = (self.canvas.x as f64 + self.canvas.width as f64) as f32;
        let min_y = self.canvas.y as f32;
        let max_y = (self.canvas.y as f64 + self.canvas.height as f64) as f32;
        let (lo_x, hi_x) = if min_x <= max_x { (min_x, max_x) } else { (max_x, min_x) };
        let (lo_y, hi_y) = if min_y <= max_y { (min_y, max_y) } else { (max_y, min_y) };
        (p.0.clamp(lo_x, hi_x), p.1.clamp(lo_y, hi_y))
    }

    fn point_inside(&self, p: (f32, f32)) -> bool {
        let (x, y, w, h) = self.clip_bounds();
        let fx = p.0 as f64;
        let fy = p.1 as f64;
        fx >= x - 1e-3 && fx <= x + w + 1e-3 && fy >= y - 1e-3 && fy <= y + h + 1e-3
    }
}

fn points_close(a: (f32, f32), b: (f32, f32)) -> bool {
    (a.0 - b.0).abs() <= 1e-3 && (a.1 - b.1).abs() <= 1e-3
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-6
    }

    #[test]
    fn maps_corners_and_inverts_round_trip() {
        let mapper = PointMapper::new(
            Rect::new(10, 20, 100, 50),
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 100.0),
        );
        assert_eq!(mapper.map_x(0.0), Some(10.0));
        assert_eq!(mapper.map_x(10.0), Some(110.0));
        // y is inverted: data max sits at the canvas top, min at the bottom.
        assert_eq!(mapper.map_y(100.0), Some(20.0));
        assert_eq!(mapper.map_y(0.0), Some(70.0));

        let (px, py) = mapper.map(2.5, 25.0).expect("in-range point maps");
        let (x, y) = mapper.inv_map(px, py).expect("pixel maps back");
        assert!(approx(x, 2.5), "x round trip: {x}");
        assert!(approx(y, 25.0), "y round trip: {y}");
    }

    #[test]
    fn transforms_apply_to_mapping_and_inverse() {
        let mapper = PointMapper::with_transforms(
            Rect::new(0, 0, 300, 300),
            Interval::new(1.0, 1000.0),
            Interval::new(0.0, 1.0),
            ScaleTransform::Logarithmic { min_positive: 1e-9 },
            ScaleTransform::Power { factor: 2.0 },
        );
        let mid_x = mapper.map_x(10.0).expect("log midpoint");
        assert!((mid_x - 100.0).abs() < 0.01, "decade spacing: {mid_x}");
        let (px, py) = mapper.map(10.0, 0.5).expect("point maps");
        let (x, y) = mapper.inv_map(px, py).expect("inverse map");
        assert!(approx(x, 10.0), "log inverse: {x}");
        assert!(approx(y, 0.5), "power inverse: {y}");
        // A non-positive value is outside the log domain.
        assert!(mapper.map_x(0.0).is_none());
        assert!(mapper.map_x(-5.0).is_none());
    }

    #[test]
    fn clip_segment_and_polygon_stay_inside_canvas() {
        let mapper = PointMapper::new(
            Rect::new(0, 0, 100, 100),
            Interval::new(0.0, 100.0),
            Interval::new(0.0, 100.0),
        );
        let clipped = mapper.clip_segment((-100.0, 50.0), (200.0, 50.0)).expect("crossing");
        assert!(clipped.0 .0 >= 0.0 && clipped.1 .0 <= 100.0);
        assert!(mapper.clip_segment((-50.0, -50.0), (-10.0, -10.0)).is_none());

        let polygon =
            mapper.clip_polygon(&[(-50.0, -50.0), (150.0, -50.0), (150.0, 150.0), (-50.0, 150.0)]);
        assert!(polygon.len() >= 4);
        for (x, y) in polygon {
            assert!((0.0..=100.0).contains(&x), "x out of canvas: {x}");
            assert!((0.0..=100.0).contains(&y), "y out of canvas: {y}");
        }
    }

    #[test]
    fn huge_out_of_range_polyline_is_split_and_bounded() {
        let mapper = PointMapper::new(
            Rect::new(0, 0, 100, 100),
            Interval::new(0.0, 100.0),
            Interval::new(0.0, 100.0),
        );
        let mut points = Vec::new();
        for i in 0..200 {
            let y = 10.0 + (i % 8) as f64 * 10.0;
            points.push((-1.0e8, y));
            points.push((1.0e8, y));
            points.push((1.0e8, 1.0e8));
            points.push((-1.0e8, 1.0e8));
        }
        let runs = mapper.split_polyline(&points);
        assert!(runs.len() > 1, "the zig-zag leaves and re-enters the canvas");
        let vertex_count: usize = runs.iter().map(Vec::len).sum();
        assert!(vertex_count <= points.len().saturating_mul(2), "output is bounded");
        for run in &runs {
            for &(x, y) in run {
                assert!((0.0..=100.0).contains(&x), "x out of canvas: {x}");
                assert!((0.0..=100.0).contains(&y), "y out of canvas: {y}");
            }
        }
    }

    #[test]
    fn inside_polyline_stays_one_run_and_unmappable_points_break_runs() {
        let mapper = PointMapper::new(
            Rect::new(0, 0, 100, 100),
            Interval::new(0.0, 100.0),
            Interval::new(0.0, 100.0),
        );
        let runs = mapper.split_polyline(&[(0.0, 0.0), (50.0, 50.0), (100.0, 100.0)]);
        assert_eq!(runs.len(), 1);
        assert!(runs[0].len() >= 2);

        let log_mapper = PointMapper::with_transforms(
            Rect::new(0, 0, 100, 100),
            Interval::new(1.0, 100.0),
            Interval::new(0.0, 100.0),
            ScaleTransform::Logarithmic { min_positive: 1e-9 },
            ScaleTransform::Linear,
        );
        let runs = log_mapper.split_polyline(&[(10.0, 10.0), (-1.0, 50.0), (100.0, 90.0)]);
        assert_eq!(runs.len(), 2, "an unmappable vertex separates runs");
    }

    #[test]
    fn degenerate_canvas_and_sources_do_not_panic() {
        let mapper = PointMapper::new(
            Rect::new(0, 0, 0, 0),
            Interval::new(0.0, 0.0),
            Interval::new(0.0, 1.0),
        );
        assert!(mapper.map_x(0.0).is_none());
        assert!(mapper.inv_map(1.0, 2.0).is_none());
        assert!(mapper.clip_segment((0.0, 0.0), (1.0, 1.0)).is_none());
        assert!(mapper.clip_polygon(&[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0)]).is_empty());
        assert!(mapper.split_polyline(&[]).is_empty());
    }
}
