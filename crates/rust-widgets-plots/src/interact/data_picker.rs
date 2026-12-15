// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Nearest-point search over named series and a management group for multiple pickers.

use crate::engine::mapper::PointMapper;

/// A nearest-point search hit.
#[derive(Debug, Clone, PartialEq)]
pub struct DataPointHit {
    /// Name of the series the point belongs to.
    pub series: String,
    /// Index of the point within the series.
    pub index: usize,
    /// The matched data point.
    pub point: (f64, f64),
    /// Distance to the query point; data units for `nearest*` and pixels for
    /// [`DataPointPicker::nearest_pixel`].
    pub distance: f64,
}

/// Nearest-point finder for one named series.
#[derive(Debug, Clone, PartialEq)]
pub struct DataPointPicker {
    name: String,
    points: Vec<(f64, f64)>,
    visible: bool,
}

impl DataPointPicker {
    /// Creates a picker for a named series.
    pub fn new(name: impl Into<String>, points: Vec<(f64, f64)>) -> Self {
        Self { name: name.into(), points, visible: true }
    }

    /// The series name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Renames the series.
    pub fn set_name(&mut self, name: impl Into<String>) {
        self.name = name.into();
    }

    /// The series points.
    pub fn points(&self) -> &[(f64, f64)] {
        &self.points
    }

    /// Replaces the series points.
    pub fn set_points(&mut self, points: Vec<(f64, f64)>) {
        self.points = points;
    }

    /// Appends a point and returns its index.
    pub fn push(&mut self, x: f64, y: f64) -> usize {
        self.points.push((x, y));
        self.points.len() - 1
    }

    /// Number of stored points, including non-finite ones.
    pub fn len(&self) -> usize {
        self.points.len()
    }

    /// Whether the series has no points.
    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// Whether the series participates in group picking.
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// Sets whether the series participates in group picking.
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    /// Finds the nearest finite point in data space.
    pub fn nearest(&self, target: (f64, f64)) -> Option<DataPointHit> {
        if !target.0.is_finite() || !target.1.is_finite() {
            return None;
        }
        let mut best: Option<(usize, f64, (f64, f64))> = None;
        for (index, &(x, y)) in self.points.iter().enumerate() {
            if !x.is_finite() || !y.is_finite() {
                continue;
            }
            let distance = ((x - target.0).powi(2) + (y - target.1).powi(2)).sqrt();
            if !distance.is_finite() {
                continue;
            }
            if best.is_none_or(|(_, current, _)| distance < current) {
                best = Some((index, distance, (x, y)));
            }
        }
        let (index, distance, point) = best?;
        Some(DataPointHit { series: self.name.clone(), index, point, distance })
    }

    /// Finds the nearest point within `max_distance` data units.
    pub fn nearest_within(&self, target: (f64, f64), max_distance: f64) -> Option<DataPointHit> {
        if !max_distance.is_finite() || max_distance < 0.0 {
            return None;
        }
        let hit = self.nearest(target)?;
        if hit.distance <= max_distance {
            Some(hit)
        } else {
            None
        }
    }

    /// Finds the nearest point in pixel space using `mapper`.
    ///
    /// The returned hit's `distance` is in pixels. Points that cannot be mapped are skipped.
    pub fn nearest_pixel(
        &self,
        mapper: &PointMapper,
        pixel: (f32, f32),
        max_pixel_distance: f32,
    ) -> Option<DataPointHit> {
        if !pixel.0.is_finite()
            || !pixel.1.is_finite()
            || !max_pixel_distance.is_finite()
            || max_pixel_distance < 0.0
        {
            return None;
        }
        let mut best: Option<(usize, f64, (f64, f64))> = None;
        for (index, &(x, y)) in self.points.iter().enumerate() {
            if !x.is_finite() || !y.is_finite() {
                continue;
            }
            let Some((px, py)) = mapper.map(x, y) else {
                continue;
            };
            if !px.is_finite() || !py.is_finite() {
                continue;
            }
            let distance = ((px - pixel.0).powi(2) + (py - pixel.1).powi(2)).sqrt() as f64;
            if !distance.is_finite() {
                continue;
            }
            if best.is_none_or(|(_, current, _)| distance < current) {
                best = Some((index, distance, (x, y)));
            }
        }
        let (index, distance, point) = best?;
        if distance > max_pixel_distance as f64 + 1e-9 {
            return None;
        }
        Some(DataPointHit { series: self.name.clone(), index, point, distance })
    }
}

/// A group of named point pickers sharing one nearest-point search.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PickerGroup {
    pickers: Vec<DataPointPicker>,
}

impl PickerGroup {
    /// Creates an empty group.
    pub fn new() -> Self {
        Self { pickers: Vec::new() }
    }

    /// Adds a picker at the end of the search order and returns its index.
    pub fn add(&mut self, picker: DataPointPicker) -> usize {
        let index = self.pickers.len();
        self.pickers.push(picker);
        index
    }

    /// Adds a named series and returns its index.
    pub fn add_series(&mut self, name: impl Into<String>, points: Vec<(f64, f64)>) -> usize {
        self.add(DataPointPicker::new(name, points))
    }

    /// Removes the first picker with the given name.
    pub fn remove(&mut self, name: &str) -> Option<DataPointPicker> {
        let index = self.pickers.iter().position(|picker| picker.name() == name)?;
        Some(self.pickers.remove(index))
    }

    /// Looks up a picker by name.
    pub fn get(&self, name: &str) -> Option<&DataPointPicker> {
        self.pickers.iter().find(|picker| picker.name() == name)
    }

    /// Mutably looks up a picker by name.
    pub fn get_mut(&mut self, name: &str) -> Option<&mut DataPointPicker> {
        self.pickers.iter_mut().find(|picker| picker.name() == name)
    }

    /// All pickers in search order.
    pub fn pickers(&self) -> &[DataPointPicker] {
        &self.pickers
    }

    /// Number of pickers in the group.
    pub fn len(&self) -> usize {
        self.pickers.len()
    }

    /// Whether the group has no pickers.
    pub fn is_empty(&self) -> bool {
        self.pickers.is_empty()
    }

    /// Removes every picker.
    pub fn clear(&mut self) {
        self.pickers.clear();
    }

    /// Finds the nearest visible point across all pickers in data space.
    pub fn nearest(&self, target: (f64, f64)) -> Option<DataPointHit> {
        let mut best: Option<DataPointHit> = None;
        for picker in self.pickers.iter().filter(|picker| picker.is_visible()) {
            let Some(hit) = picker.nearest(target) else {
                continue;
            };
            if best.as_ref().is_none_or(|current| hit.distance < current.distance) {
                best = Some(hit);
            }
        }
        best
    }

    /// Finds the nearest visible point within `max_distance` data units.
    pub fn nearest_within(&self, target: (f64, f64), max_distance: f64) -> Option<DataPointHit> {
        if !max_distance.is_finite() || max_distance < 0.0 {
            return None;
        }
        let hit = self.nearest(target)?;
        if hit.distance <= max_distance {
            Some(hit)
        } else {
            None
        }
    }

    /// Finds the nearest visible point in pixel space using `mapper`.
    pub fn nearest_pixel(
        &self,
        mapper: &PointMapper,
        pixel: (f32, f32),
        max_pixel_distance: f32,
    ) -> Option<DataPointHit> {
        let mut best: Option<DataPointHit> = None;
        for picker in self.pickers.iter().filter(|picker| picker.is_visible()) {
            let Some(hit) = picker.nearest_pixel(mapper, pixel, max_pixel_distance) else {
                continue;
            };
            if best.as_ref().is_none_or(|current| hit.distance < current.distance) {
                best = Some(hit);
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::Interval;
    use rust_widgets::core::Rect;

    #[test]
    fn nearest_point_handles_empty_and_nonfinite_series() {
        let empty = DataPointPicker::new("empty", Vec::new());
        assert!(empty.is_empty());
        assert_eq!(empty.nearest((0.0, 0.0)), None);
        assert_eq!(empty.nearest_within((0.0, 0.0), 10.0), None);
        assert_eq!(empty.nearest((f64::NAN, 0.0)), None);

        let bad = DataPointPicker::new("bad", vec![(f64::NAN, 1.0), (2.0, f64::INFINITY)]);
        assert_eq!(bad.nearest((0.0, 0.0)), None);

        let series = DataPointPicker::new("s", vec![(0.0, 0.0), (3.0, 4.0), (-1.0, 0.0)]);
        let hit = series.nearest((0.1, 0.1)).expect("nearest");
        assert_eq!(hit.series, "s");
        assert_eq!(hit.index, 0);
        assert_eq!(hit.point, (0.0, 0.0));
        assert!(hit.distance < 0.2);

        let hit = series.nearest((3.0, 4.0)).expect("exact hit");
        assert_eq!(hit.index, 1);
        assert_eq!(hit.distance, 0.0);
        assert_eq!(series.nearest_within((3.0, 4.0), 0.0).map(|h| h.index), Some(1));
        assert!(series.nearest_within((3.0, 4.0), -1.0).is_none());

        // Ties prefer the earlier point.
        let tie = DataPointPicker::new("tie", vec![(-1.0, 0.0), (1.0, 0.0)]);
        assert_eq!(tie.nearest((0.0, 0.0)).map(|h| h.index), Some(0));
    }

    #[test]
    fn nearest_pixel_uses_mapper_and_tolerance() {
        let mapper = PointMapper::new(
            Rect::new(0, 0, 100, 100),
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 10.0),
        );
        let picker = DataPointPicker::new("px", vec![(0.0, 0.0), (10.0, 10.0), (5.0, 5.0)]);
        let hit = picker.nearest_pixel(&mapper, (98.0, 2.0), 10.0).expect("nearest");
        assert_eq!(hit.index, 1);
        assert_eq!(hit.point, (10.0, 10.0));
        assert!(hit.distance < 3.0);

        assert!(picker.nearest_pixel(&mapper, (98.0, 2.0), 1.0).is_none());
        assert!(picker.nearest_pixel(&mapper, (f32::NAN, 2.0), 10.0).is_none());
        assert!(picker.nearest_pixel(&mapper, (50.0, 50.0), -1.0).is_none());

        // A point unmappable by the mapper is skipped rather than fabricated.
        let log_mapper = PointMapper::with_transforms(
            Rect::new(0, 0, 100, 100),
            Interval::new(1.0, 100.0),
            Interval::new(0.0, 10.0),
            crate::base::ScaleTransform::Logarithmic { min_positive: 1e-9 },
            crate::base::ScaleTransform::Linear,
        );
        let log_picker = DataPointPicker::new("log", vec![(-5.0, 5.0), (10.0, 5.0)]);
        let hit = log_picker.nearest_pixel(&log_mapper, (30.0, 50.0), 100.0).expect("hit");
        assert_eq!(hit.index, 1);
    }

    #[test]
    fn picker_group_manages_series_and_searches_visible_pickers() {
        let mut group = PickerGroup::new();
        assert!(group.is_empty());
        assert_eq!(group.nearest((0.0, 0.0)), None);

        let a = group.add_series("a", vec![(0.0, 0.0)]);
        let b = group.add_series("b", vec![(1.0, 1.0), (5.0, 5.0)]);
        assert_eq!((a, b), (0, 1));
        assert_eq!(group.len(), 2);
        assert_eq!(group.get("b").map(|p| p.len()), Some(2));

        let hit = group.nearest((1.1, 1.1)).expect("nearest");
        assert_eq!(hit.series, "b");
        assert_eq!(hit.index, 0);

        group.get_mut("a").expect("a exists").set_points(vec![(1.05, 1.05)]);
        let hit = group.nearest((1.1, 1.1)).expect("nearest");
        assert_eq!(hit.series, "a");

        group.get_mut("a").expect("a exists").set_visible(false);
        let hit = group.nearest((1.1, 1.1)).expect("nearest");
        assert_eq!(hit.series, "b");

        group.get_mut("a").expect("a exists").set_visible(true);
        let removed = group.remove("b").expect("b removed");
        assert_eq!(removed.name(), "b");
        assert!(group.remove("b").is_none());
        assert_eq!(group.len(), 1);

        // Tolerance is enforced across the group.
        assert!(group.nearest_within((50.0, 50.0), 1.0).is_none());
        assert!(group.nearest_within((1.1, 1.1), 1.0).is_some());

        group.clear();
        assert!(group.is_empty());
        assert_eq!(group.nearest((0.0, 0.0)), None);
    }

    #[test]
    fn group_nearest_pixel_picks_closest_visible_series() {
        let mapper = PointMapper::new(
            Rect::new(0, 0, 100, 100),
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 10.0),
        );
        let mut group = PickerGroup::new();
        group.add_series("left", vec![(0.0, 10.0)]);
        group.add_series("right", vec![(10.0, 0.0)]);
        let hit = group.nearest_pixel(&mapper, (2.0, 2.0), 10.0).expect("hit");
        assert_eq!(hit.series, "left");
        assert_eq!(hit.point, (0.0, 10.0));
        // Hide the left series; the right series is too far for a tight tolerance.
        group.get_mut("left").expect("left").set_visible(false);
        assert!(group.nearest_pixel(&mapper, (2.0, 2.0), 10.0).is_none());
        assert_eq!(
            group.nearest_pixel(&mapper, (98.0, 98.0), 10.0).map(|h| h.series),
            Some("right".to_string())
        );
    }
}
