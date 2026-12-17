// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Polar picking built on the shared interaction data-point picker.

use crate::base::PolarPoint;
use crate::interact::DataPointPicker;

use super::chart::PolarChart;

/// Result of a polar nearest-point pick.
#[derive(Debug, Clone, PartialEq)]
pub struct PolarPick {
    /// Index of the owning item in the chart's registration order.
    pub item_index: usize,
    /// Title of the item that owns the point.
    pub item: String,
    /// Index of the point within the item's pick list.
    pub index: usize,
    /// The picked polar sample.
    pub point: PolarPoint,
    /// Pixel position of the picked sample.
    pub pixel: (f32, f32),
    /// Pixel distance from the query position.
    pub distance: f32,
}

impl PolarChart {
    /// Finds the nearest visible item point to `pixel` within `max_pixel_distance`.
    ///
    /// The search converts each item's polar samples to normalised Cartesian coordinates
    /// and delegates nearest-point lookup and mapping to the shared
    /// [`DataPointPicker`] and [`crate::engine::mapper::PointMapper`]. Ties prefer the
    /// earlier item in registration order.
    pub fn pick_nearest(&self, pixel: (f32, f32), max_pixel_distance: f32) -> Option<PolarPick> {
        if !pixel.0.is_finite()
            || !pixel.1.is_finite()
            || !max_pixel_distance.is_finite()
            || max_pixel_distance < 0.0
        {
            return None;
        }
        let layout = self.layout();
        let mapper = layout.mapper();
        let mut best: Option<PolarPick> = None;
        for (item_index, item) in self.items().iter().enumerate() {
            if !item.is_visible() {
                continue;
            }
            let points = item.pick_points();
            if points.is_empty() {
                continue;
            }
            let mut coords = Vec::with_capacity(points.len());
            let mut originals = Vec::with_capacity(points.len());
            for (index, point) in points.into_iter().enumerate() {
                if let Some((nx, ny)) = layout.normalized_cartesian(point) {
                    coords.push((nx, ny));
                    originals.push((index, point));
                }
            }
            if coords.is_empty() {
                continue;
            }
            let picker = DataPointPicker::new(item.title(), coords);
            let Some(hit) = picker.nearest_pixel(mapper, pixel, max_pixel_distance) else {
                continue;
            };
            let Some(&(index, point)) = originals.get(hit.index) else {
                continue;
            };
            let Some(mapped) = layout.map_polar(point) else {
                continue;
            };
            let distance = hit.distance as f32;
            let candidate = PolarPick {
                item_index,
                item: item.title().to_string(),
                index,
                point,
                pixel: mapped,
                distance,
            };
            if best.as_ref().is_none_or(|current| candidate.distance < current.distance) {
                best = Some(candidate);
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::Interval;
    use crate::polar::curve::{PolarCurve, PolarMarker};
    use rust_widgets::core::Rect;
    use std::f64::consts::{FRAC_PI_2, PI};

    fn chart() -> PolarChart {
        let mut chart = PolarChart::from_rect("pick", Rect::new(0, 0, 200, 200))
            .with_margin(0.0)
            .with_radial_scale(Interval::new(0.0, 10.0))
            .with_tick_counts(0, 0);
        chart.add_item(Box::new(PolarCurve::new(
            "curve",
            vec![PolarPoint::new(5.0, 0.0), PolarPoint::new(5.0, FRAC_PI_2)],
        )));
        chart.add_item(Box::new(PolarMarker::new("marker", PolarPoint::new(10.0, PI))));
        chart
    }

    #[test]
    fn pick_nearest_hits_curve_and_marker_points() {
        let chart = chart();
        // Radius 5 east maps to pixel (150, 100).
        let hit = chart.pick_nearest((152.0, 101.0), 5.0).expect("curve point hit");
        assert_eq!(hit.item, "curve");
        assert_eq!(hit.index, 0);
        assert!((hit.point.radius - 5.0).abs() < 1e-6);
        assert!(hit.point.angle.abs() < 1e-6);
        assert_eq!(hit.pixel, (150.0, 100.0));
        assert!(hit.distance < 3.0);

        // Radius 10 west maps to pixel (0, 100).
        let hit = chart.pick_nearest((1.0, 100.0), 5.0).expect("marker hit");
        assert_eq!(hit.item, "marker");
        assert_eq!(hit.index, 0);
        assert!((hit.point.radius - 10.0).abs() < 1e-6);
        assert!((hit.point.angle.abs() - PI).abs() < 1e-6);
        assert_eq!(hit.pixel, (0.0, 100.0));

        // A tight tolerance rejects a distant query.
        assert!(chart.pick_nearest((100.0, 100.0), 1.0).is_none());
    }

    #[test]
    fn pick_nearest_skips_hidden_items_and_rejects_degenerate_queries() {
        let mut chart = chart();
        chart.items_mut()[0].set_visible(false);
        assert!(chart.pick_nearest((150.0, 100.0), 5.0).is_none());
        assert!(chart.pick_nearest((f32::NAN, 100.0), 5.0).is_none());
        assert!(chart.pick_nearest((0.0, 100.0), -1.0).is_none());

        let empty = PolarChart::new("empty");
        assert!(empty.pick_nearest((0.0, 0.0), 100.0).is_none());
    }
}
