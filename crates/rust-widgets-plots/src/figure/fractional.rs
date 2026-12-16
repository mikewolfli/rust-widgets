// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Normalized fractional layout coexisting with [`super::FigureGrid`].

use rust_widgets::core::Rect;

use super::grid::FigureError;

/// A validated rectangle in normalized `0..=1` coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FractionRect {
    /// Left fraction.
    pub x: f64,
    /// Top fraction.
    pub y: f64,
    /// Width fraction.
    pub width: f64,
    /// Height fraction.
    pub height: f64,
}

impl FractionRect {
    /// Validates a normalized rectangle.
    ///
    /// Rejects non-finite values, non-positive sizes and extents leaving `0..=1`.
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Result<Self, FigureError> {
        let valid = x.is_finite()
            && y.is_finite()
            && width.is_finite()
            && height.is_finite()
            && x >= 0.0
            && y >= 0.0
            && width > 0.0
            && height > 0.0
            && x + width <= 1.0 + 1e-9
            && y + height <= 1.0 + 1e-9;
        if !valid {
            return Err(FigureError::InvalidFraction { x, y, width, height });
        }
        Ok(Self { x, y, width, height })
    }

    /// Converts this fraction to a pixel rectangle inside `area`.
    ///
    /// The right/bottom edges of a full-size fraction land exactly on the area
    /// edge, avoiding a rounding gap.
    pub fn allocate(&self, area: Rect) -> Rect {
        let left = area.x as f64 + area.width as f64 * self.x.clamp(0.0, 1.0);
        let top = area.y as f64 + area.height as f64 * self.y.clamp(0.0, 1.0);
        let right_edge = self.x + self.width;
        let bottom_edge = self.y + self.height;
        let right = if (right_edge - 1.0).abs() <= 1e-9 {
            area.x as f64 + area.width as f64
        } else {
            area.x as f64 + area.width as f64 * right_edge.min(1.0)
        };
        let bottom = if (bottom_edge - 1.0).abs() <= 1e-9 {
            area.y as f64 + area.height as f64
        } else {
            area.y as f64 + area.height as f64 * bottom_edge.min(1.0)
        };
        let x = left.round() as i32;
        let y = top.round() as i32;
        let width = (right.round() as i32 - x).max(0) as u32;
        let height = (bottom.round() as i32 - y).max(0) as u32;
        Rect::new(x, y, width, height)
    }
}

/// A set of id-keyed fractional rectangles sharing one figure area.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FractionalLayout {
    entries: Vec<(usize, FractionRect)>,
}

impl FractionalLayout {
    /// Creates an empty fractional layout.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts or replaces the rectangle for `id`.
    pub fn insert(&mut self, id: usize, rect: FractionRect) {
        if let Some(entry) = self.entries.iter_mut().find(|(key, _)| *key == id) {
            entry.1 = rect;
        } else {
            self.entries.push((id, rect));
        }
    }

    /// Removes the entry for `id`, returning its rectangle.
    pub fn remove(&mut self, id: usize) -> Option<FractionRect> {
        let index = self.entries.iter().position(|(key, _)| *key == id)?;
        Some(self.entries.remove(index).1)
    }

    /// Looks up the rectangle of `id`.
    pub fn get(&self, id: usize) -> Option<FractionRect> {
        self.entries.iter().find(|(key, _)| *key == id).map(|(_, rect)| *rect)
    }

    /// Number of placed rectangles.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no rectangle is placed.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Allocated `(id, rect)` pairs in insertion order.
    pub fn allocate(&self, area: Rect) -> Vec<(usize, Rect)> {
        self.entries.iter().map(|(id, frac)| (*id, frac.allocate(area))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::figure::plot_figure::PlotFigure;
    use crate::figure::FigureGrid;

    #[test]
    fn fraction_rect_allocates_inside_the_area() {
        let area = Rect::new(10, 20, 200, 100);
        let half = FractionRect::new(0.0, 0.0, 0.5, 0.5).expect("valid");
        assert_eq!(half.allocate(area), Rect::new(10, 20, 100, 50));
        let second = FractionRect::new(0.5, 0.5, 0.5, 0.5).expect("valid");
        assert_eq!(second.allocate(area), Rect::new(110, 70, 100, 50));
        let full = FractionRect::new(0.0, 0.0, 1.0, 1.0).expect("valid");
        assert_eq!(full.allocate(area), area);
        let right = full.allocate(area);
        assert_eq!(right.x + right.width as i32, area.x + area.width as i32);
        assert_eq!(right.y + right.height as i32, area.y + area.height as i32);
    }

    #[test]
    fn zero_and_out_of_range_fractions_are_rejected() {
        assert!(matches!(
            FractionRect::new(0.0, 0.0, 0.0, 0.5),
            Err(FigureError::InvalidFraction { .. })
        ));
        assert!(matches!(
            FractionRect::new(0.0, 0.0, 0.5, -0.1),
            Err(FigureError::InvalidFraction { .. })
        ));
        assert!(matches!(
            FractionRect::new(0.8, 0.0, 0.5, 0.5),
            Err(FigureError::InvalidFraction { .. })
        ));
        assert!(matches!(
            FractionRect::new(-0.1, 0.0, 0.5, 0.5),
            Err(FigureError::InvalidFraction { .. })
        ));
        assert!(matches!(
            FractionRect::new(f64::NAN, 0.0, 0.5, 0.5),
            Err(FigureError::InvalidFraction { .. })
        ));
        assert!(FractionRect::new(0.0, 0.0, 0.25, 0.25).is_ok());
    }

    #[test]
    fn fractional_layout_tracks_ids_and_coexists_with_grid_figures() {
        let mut layout = FractionalLayout::new();
        assert!(layout.is_empty());
        let rect = FractionRect::new(0.25, 0.25, 0.5, 0.5).expect("valid");
        layout.insert(1, rect);
        layout.insert(1, rect);
        assert_eq!(layout.len(), 1);
        assert_eq!(layout.get(1), Some(rect));
        let area = Rect::new(0, 0, 400, 300);
        assert_eq!(layout.allocate(area), vec![(1, Rect::new(100, 75, 200, 150))]);
        assert_eq!(layout.remove(1), Some(rect));
        assert!(layout.remove(1).is_none());

        // Grid mode and fractional mode coexist on one PlotFigure.
        let grid = FigureGrid::with_ratios(1, 2, vec![1.0], vec![1.0, 3.0]).expect("grid");
        let mut figure = PlotFigure::new(Rect::new(0, 0, 400, 300), grid);
        assert_eq!(figure.cell_rects()[0][0].width, 100);
        let mut fractional = FractionalLayout::new();
        fractional.insert(0, FractionRect::new(0.0, 0.0, 0.4, 1.0).expect("valid"));
        figure.set_fractional_layout(Some(fractional));
        figure.set_layout_mode(crate::figure::FigureLayoutMode::Fractional);
        assert_eq!(figure.placed_rects()[0], (0, Rect::new(0, 0, 160, 300)));
        figure.set_layout_mode(crate::figure::FigureLayoutMode::Grid);
        assert_eq!(figure.placed_rects()[0], (0, Rect::new(0, 0, 100, 300)));
        assert_eq!(figure.placed_rects()[1], (1, Rect::new(100, 0, 300, 300)));
    }
}
