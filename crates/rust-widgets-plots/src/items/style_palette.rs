// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Palette-driven batch styling for plot items.
//!
//! A [`StylePalette`] maps semantic [`StyleRole`]s to colours. Restyling a role
//! applies that colour to every item that accepts the role; an item that does not
//! support the role is skipped and counted, and a role that is not registered in
//! the palette is reported honestly instead of silently picking a default.

use rust_widgets::core::Color;

use super::*;

/// Semantic style role used to look up a palette colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StyleRole {
    /// Canvas background.
    Background,
    /// Plot area background.
    PlotBackground,
    /// Grid lines.
    Grid,
    /// Axis lines.
    Axis,
    /// Text labels.
    Text,
    /// Legend panel background.
    LegendBackground,
    /// Legend text.
    LegendText,
    /// Curve / line strokes.
    Curve,
    /// Bar fills.
    Bar,
    /// Marker symbols.
    Marker,
    /// Zone highlight fills.
    Zone,
    /// Shape and area fills.
    Fill,
    /// Outline strokes.
    Stroke,
    /// Highlight colour.
    Highlight,
}

/// An item that can accept a palette colour for a given role.
pub trait StyleableItem {
    /// Applies `color` for `role`, returning `true` when the item supports that role.
    fn apply_style(&mut self, role: StyleRole, color: Color) -> bool;
}

/// Outcome of applying one role to a batch of items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaletteApplyReport {
    /// The applied role.
    pub role: StyleRole,
    /// The resolved palette colour, or `None` when the role is not registered.
    pub palette_color: Option<Color>,
    /// Number of items that accepted the role.
    pub applied: usize,
    /// Number of items that did not support the role.
    pub skipped: usize,
}

/// A role-to-colour palette.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StylePalette {
    entries: Vec<(StyleRole, Color)>,
}

impl StylePalette {
    /// Creates an empty palette.
    pub fn new() -> Self {
        Self::default()
    }

    /// Builder helper registering a role colour.
    pub fn with(mut self, role: StyleRole, color: Color) -> Self {
        self.set(role, color);
        self
    }

    /// Registers or replaces a role colour.
    pub fn set(&mut self, role: StyleRole, color: Color) {
        if let Some(entry) = self.entries.iter_mut().find(|(key, _)| *key == role) {
            entry.1 = color;
        } else {
            self.entries.push((role, color));
        }
    }

    /// Removes a role registration, returning its previous colour.
    pub fn unset(&mut self, role: StyleRole) -> Option<Color> {
        let index = self.entries.iter().position(|(key, _)| *key == role)?;
        Some(self.entries.remove(index).1)
    }

    /// The colour registered for `role`, or `None` when unregistered.
    pub fn color(&self, role: StyleRole) -> Option<Color> {
        self.entries.iter().find(|(key, _)| *key == role).map(|(_, color)| *color)
    }

    /// Every registered role/colour pair in registration order.
    pub fn entries(&self) -> &[(StyleRole, Color)] {
        &self.entries
    }

    /// Number of registered roles.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no role is registered.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Applies the palette colour of `role` to every item in `items`.
    ///
    /// When `role` is not registered no item is modified and the report carries
    /// `palette_color = None` with every item counted as skipped.
    pub fn restyle(
        &self,
        role: StyleRole,
        items: &mut [&mut dyn StyleableItem],
    ) -> PaletteApplyReport {
        let Some(color) = self.color(role) else {
            return PaletteApplyReport {
                role,
                palette_color: None,
                applied: 0,
                skipped: items.len(),
            };
        };
        let mut applied = 0;
        let mut skipped = 0;
        for item in items {
            if item.apply_style(role, color) {
                applied += 1;
            } else {
                skipped += 1;
            }
        }
        PaletteApplyReport { role, palette_color: Some(color), applied, skipped }
    }
}

impl StyleableItem for CurveItem {
    fn apply_style(&mut self, role: StyleRole, color: Color) -> bool {
        match role {
            StyleRole::Curve | StyleRole::Stroke | StyleRole::Highlight => {
                self.set_color(color);
                true
            }
            StyleRole::Fill => {
                self.set_baseline_color(Some(color));
                true
            }
            _ => false,
        }
    }
}

impl StyleableItem for BarsItem {
    fn apply_style(&mut self, role: StyleRole, color: Color) -> bool {
        match role {
            StyleRole::Bar | StyleRole::Fill | StyleRole::Curve => {
                self.set_color(color);
                true
            }
            _ => false,
        }
    }
}

impl StyleableItem for HistogramItem {
    fn apply_style(&mut self, role: StyleRole, color: Color) -> bool {
        match role {
            StyleRole::Bar | StyleRole::Fill => {
                self.set_color(color);
                true
            }
            _ => false,
        }
    }
}

impl StyleableItem for BoxPlotItem {
    fn apply_style(&mut self, role: StyleRole, color: Color) -> bool {
        match role {
            StyleRole::Bar | StyleRole::Stroke | StyleRole::Curve => {
                self.set_color(color);
                true
            }
            StyleRole::Fill => {
                self.set_fill_color(color);
                true
            }
            _ => false,
        }
    }
}

impl StyleableItem for IntervalCurveItem {
    fn apply_style(&mut self, role: StyleRole, color: Color) -> bool {
        match role {
            StyleRole::Curve | StyleRole::Stroke => {
                self.set_line_color(color);
                true
            }
            StyleRole::Fill => {
                self.set_fill_color(color);
                true
            }
            _ => false,
        }
    }
}

impl StyleableItem for MarkerItem {
    fn apply_style(&mut self, role: StyleRole, color: Color) -> bool {
        match role {
            StyleRole::Marker | StyleRole::Curve | StyleRole::Highlight => {
                self.set_color(color);
                true
            }
            StyleRole::Text => {
                self.set_text_color(color);
                true
            }
            _ => false,
        }
    }
}

impl StyleableItem for ArrowMarkerItem {
    fn apply_style(&mut self, role: StyleRole, color: Color) -> bool {
        match role {
            StyleRole::Marker | StyleRole::Stroke | StyleRole::Curve => {
                self.set_color(color);
                true
            }
            StyleRole::Text => {
                self.set_label_color(color);
                true
            }
            _ => false,
        }
    }
}

impl StyleableItem for ShapeItem {
    fn apply_style(&mut self, role: StyleRole, color: Color) -> bool {
        match role {
            StyleRole::Fill | StyleRole::Bar => {
                self.set_fill_color(Some(color));
                true
            }
            StyleRole::Stroke | StyleRole::Curve => {
                self.set_stroke_color(Some(color));
                true
            }
            _ => false,
        }
    }
}

impl StyleableItem for ZoneItem {
    fn apply_style(&mut self, role: StyleRole, color: Color) -> bool {
        match role {
            StyleRole::Zone | StyleRole::Fill => {
                self.set_color(color);
                true
            }
            StyleRole::Stroke => {
                self.set_border_color(Some(color));
                true
            }
            _ => false,
        }
    }
}

impl StyleableItem for VectorFieldItem {
    fn apply_style(&mut self, role: StyleRole, color: Color) -> bool {
        match role {
            StyleRole::Marker | StyleRole::Curve | StyleRole::Stroke => {
                self.set_color(color);
                true
            }
            _ => false,
        }
    }
}

impl StyleableItem for GridItem {
    fn apply_style(&mut self, role: StyleRole, color: Color) -> bool {
        match role {
            StyleRole::Grid => {
                self.set_color(color);
                true
            }
            _ => false,
        }
    }
}

impl StyleableItem for AxisScaleItem {
    fn apply_style(&mut self, role: StyleRole, color: Color) -> bool {
        match role {
            StyleRole::Axis => {
                self.set_color(color);
                true
            }
            StyleRole::Text => {
                self.set_label_color(color);
                true
            }
            _ => false,
        }
    }
}

impl StyleableItem for TextLabelItem {
    fn apply_style(&mut self, role: StyleRole, color: Color) -> bool {
        match role {
            StyleRole::Text => {
                self.set_text_color(color);
                true
            }
            StyleRole::Background | StyleRole::PlotBackground => {
                self.set_background(Some(color));
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::Interval;

    #[test]
    fn palette_applies_colors_by_role_and_reports_skips() {
        let palette = StylePalette::new()
            .with(StyleRole::Curve, Color::rgb(10, 20, 30))
            .with(StyleRole::Grid, Color::rgb(200, 200, 200));
        assert_eq!(palette.len(), 2);
        assert_eq!(palette.color(StyleRole::Curve), Some(Color::rgb(10, 20, 30)));
        assert_eq!(palette.color(StyleRole::Bar), None);

        let mut curve = CurveItem::new("curve", vec![(0.0, 0.0), (1.0, 1.0)]);
        let mut grid = GridItem::new("grid");
        let mut histogram = HistogramItem::from_values("h", &[1.0, 2.0], 2);
        let mut items: Vec<&mut dyn StyleableItem> = vec![&mut curve, &mut grid, &mut histogram];
        let report = palette.restyle(StyleRole::Curve, &mut items);
        assert_eq!(
            report,
            PaletteApplyReport {
                role: StyleRole::Curve,
                palette_color: Some(Color::rgb(10, 20, 30)),
                applied: 1,
                skipped: 2,
            }
        );
        assert_eq!(curve.color(), Color::rgb(10, 20, 30));
        assert!(!histogram.samples().is_empty());

        let mut shape = ShapeItem::circle("circle", (1.0, 1.0), 1.0);
        let mut zone = ZoneItem::vertical("zone", Interval::new(0.0, 1.0));
        let mut items: Vec<&mut dyn StyleableItem> = vec![&mut shape, &mut zone];
        let report = palette.restyle(StyleRole::Grid, &mut items);
        assert_eq!(report.applied, 0, "neither a shape nor a zone accepts the grid role");
        assert_eq!(report.skipped, 2);
    }

    #[test]
    fn unregistered_role_is_reported_honestly_and_leaves_items_untouched() {
        let palette = StylePalette::new();
        assert!(palette.is_empty());
        let mut curve = CurveItem::new("curve", vec![(0.0, 0.0), (1.0, 1.0)]);
        let original = curve.color();
        let mut items: Vec<&mut dyn StyleableItem> = vec![&mut curve];
        let report = palette.restyle(StyleRole::Curve, &mut items);
        assert_eq!(report.palette_color, None);
        assert_eq!(report.applied, 0);
        assert_eq!(report.skipped, 1);
        assert_eq!(curve.color(), original);

        let mut palette = palette;
        palette.set(StyleRole::Curve, Color::RED);
        assert_eq!(palette.unset(StyleRole::Curve), Some(Color::RED));
        assert_eq!(palette.color(StyleRole::Curve), None);
        assert_eq!(palette.entries().len(), 0);
    }

    #[test]
    fn every_styleable_item_family_accepts_its_roles() {
        let roles = [
            StyleRole::Curve,
            StyleRole::Bar,
            StyleRole::Marker,
            StyleRole::Grid,
            StyleRole::Axis,
            StyleRole::Text,
            StyleRole::Fill,
            StyleRole::Stroke,
            StyleRole::Zone,
            StyleRole::Highlight,
        ];
        for role in roles {
            let palette = StylePalette::new().with(role, Color::rgb(1, 2, 3));
            let mut curve = CurveItem::new("c", vec![(0.0, 0.0), (1.0, 1.0)]);
            let mut bars = BarsItem::from_points("b", vec![(0.0, 1.0)]);
            let mut marker = MarkerItem::new("m", 0.0, 0.0);
            let mut grid = GridItem::new("g");
            let mut axis = AxisScaleItem::auto("a", AxisOrientation::Horizontal);
            let mut label = TextLabelItem::new("t", "text");
            let mut shape = ShapeItem::rect("s", 0.0, 0.0, 1.0, 1.0);
            let mut zone = ZoneItem::vertical("z", Interval::new(0.0, 1.0));
            let mut refs: Vec<&mut dyn StyleableItem> = vec![
                &mut curve,
                &mut bars,
                &mut marker,
                &mut grid,
                &mut axis,
                &mut label,
                &mut shape,
                &mut zone,
            ];
            let report = palette.restyle(role, &mut refs);
            assert_eq!(report.applied + report.skipped, 8);
            assert!(report.applied > 0, "role {role:?} must reach at least one item");
        }
    }
}
