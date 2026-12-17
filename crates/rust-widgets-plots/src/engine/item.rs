// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! The composable plot item protocol and its registry.
//!
//! A [`PlotItem`] is a drawable object that knows its identity (title), visibility,
//! optional data-space bounds, legend label and tooltip, and can draw itself through a
//! [`PointMapper`] into a [`ChartContext`]. [`PlotItemRegistry`] owns a list of items in
//! insertion order, which is also the z order (later items paint on top), and supports
//! lookup/removal by index or title and visibility filtering.

use crate::engine::mapper::PointMapper;
use crate::engine::types::ChartContext;

/// A drawable item in a plot composition.
pub trait PlotItem {
    /// The item's identifying title.
    fn title(&self) -> &str;

    /// Whether the item is currently painted. Hidden items stay registered.
    fn is_visible(&self) -> bool {
        true
    }

    /// Sets whether the item is painted.
    fn set_visible(&mut self, visible: bool);

    /// Optional data-space bounding rectangle `(x, y, width, height)`.
    fn bounding_rect(&self) -> Option<(f64, f64, f64, f64)> {
        None
    }

    /// Optional label shown in a legend for this item.
    fn legend_label(&self) -> Option<&str> {
        None
    }

    /// Swatch colour used for this item's legend entry.
    fn legend_color(&self) -> Option<rust_widgets::core::Color> {
        None
    }

    /// Optional tooltip text for a data-space position.
    fn tooltip(&self, _x: f64, _y: f64) -> Option<String> {
        None
    }

    /// Optional extractable data series for container-level data tables and pickers.
    ///
    /// Each entry is `(series name, points)`. Non-data items keep the empty default.
    fn series_data(&self) -> Vec<(String, Vec<(f64, f64)>)> {
        Vec::new()
    }

    /// Draws the item using `mapper` and the chart context.
    fn draw(
        &self,
        mapper: &crate::engine::mapper::PointMapper,
        ctx: &mut dyn crate::engine::types::ChartContext,
    );

    /// Whether the item requests a repaint of its dirty region.
    fn dirty_notify(&self) -> bool {
        false
    }
}

/// Ordered registry of plot items, painted bottom to top in insertion order.
#[derive(Default)]
pub struct PlotItemRegistry {
    items: Vec<Box<dyn PlotItem>>,
}

impl PlotItemRegistry {
    /// Creates an empty registry.
    pub fn new() -> Self {
        Self { items: Vec::new() }
    }

    /// Appends an item on top of the existing z order and returns its index.
    pub fn add_item(&mut self, item: Box<dyn PlotItem>) -> usize {
        let index = self.items.len();
        self.items.push(item);
        index
    }

    /// Removes the first item with the given title, returning it when present.
    pub fn remove_item(&mut self, title: &str) -> Option<Box<dyn PlotItem>> {
        let index = self.items.iter().position(|item| item.title() == title)?;
        Some(self.items.remove(index))
    }

    /// Removes the item at `index`, returning it when the index is valid.
    pub fn remove_at(&mut self, index: usize) -> Option<Box<dyn PlotItem>> {
        if index < self.items.len() {
            Some(self.items.remove(index))
        } else {
            None
        }
    }

    /// All registered items in z order.
    pub fn items(&self) -> &[Box<dyn PlotItem>] {
        &self.items
    }

    /// Mutable access to all registered items in z order.
    pub fn items_mut(&mut self) -> &mut [Box<dyn PlotItem>] {
        &mut self.items
    }

    /// Borrows only the visible items, preserving z order.
    pub fn visible_items(&self) -> Vec<&dyn PlotItem> {
        self.items.iter().filter(|item| item.is_visible()).map(|item| item.as_ref()).collect()
    }

    /// Draws every visible item bottom to top.
    pub fn draw_all(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        for item in &self.items {
            if item.is_visible() {
                item.draw(mapper, ctx);
            }
        }
    }

    /// Number of registered items, including hidden ones.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether no items are registered.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Removes all items.
    pub fn clear(&mut self) {
        self.items.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::Interval;
    use crate::engine::svg::MemoryChartContext;
    use crate::engine::types::ChartContext;
    use rust_widgets::core::{Color, Rect};

    struct DummyItem {
        title: String,
        visible: bool,
    }

    impl DummyItem {
        fn new(title: &str) -> Self {
            Self { title: title.to_string(), visible: true }
        }
    }

    impl PlotItem for DummyItem {
        fn title(&self) -> &str {
            &self.title
        }

        fn is_visible(&self) -> bool {
            self.visible
        }

        fn set_visible(&mut self, visible: bool) {
            self.visible = visible;
        }

        fn legend_label(&self) -> Option<&str> {
            Some(&self.title)
        }

        fn tooltip(&self, x: f64, y: f64) -> Option<String> {
            Some(format!("({x}, {y})"))
        }

        fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
            let (x, y) = (mapper.canvas().x as f32, mapper.canvas().y as f32);
            ctx.draw_line(
                rust_widgets::core::Point::from_f32(x, y),
                rust_widgets::core::Point::from_f32(x + 1.0, y + 1.0),
                1.0,
                Color::BLACK,
            );
        }
    }

    fn mapper() -> PointMapper {
        PointMapper::new(
            Rect::new(0, 0, 100, 100),
            Interval::new(0.0, 1.0),
            Interval::new(0.0, 1.0),
        )
    }

    #[test]
    fn add_remove_by_title_and_index() {
        let mut registry = PlotItemRegistry::new();
        assert!(registry.is_empty());
        assert_eq!(registry.add_item(Box::new(DummyItem::new("alpha"))), 0);
        assert_eq!(registry.add_item(Box::new(DummyItem::new("beta"))), 1);
        assert_eq!(registry.add_item(Box::new(DummyItem::new("gamma"))), 2);
        assert_eq!(registry.len(), 3);
        assert_eq!(registry.items()[1].title(), "beta");

        let removed = registry.remove_item("beta").expect("beta exists");
        assert_eq!(removed.title(), "beta");
        assert_eq!(registry.len(), 2);
        assert!(registry.remove_item("missing").is_none());

        let by_index = registry.remove_at(0).expect("index 0 exists");
        assert_eq!(by_index.title(), "alpha");
        assert!(registry.remove_at(99).is_none());
        assert_eq!(registry.len(), 1);
        assert_eq!(registry.items()[0].title(), "gamma");
    }

    #[test]
    fn visibility_filtering_and_draw_all() {
        let mut registry = PlotItemRegistry::new();
        registry.add_item(Box::new(DummyItem::new("first")));
        registry.add_item(Box::new(DummyItem::new("second")));
        let mut hidden = DummyItem::new("hidden");
        hidden.set_visible(false);
        registry.add_item(Box::new(hidden));

        assert_eq!(registry.len(), 3);
        let visible: Vec<&str> = registry.visible_items().iter().map(|item| item.title()).collect();
        assert_eq!(visible, vec!["first", "second"]);

        registry.items_mut()[0].set_visible(false);
        let visible: Vec<&str> = registry.visible_items().iter().map(|item| item.title()).collect();
        assert_eq!(visible, vec!["second"]);

        let mut ctx = MemoryChartContext::default();
        registry.draw_all(&mapper(), &mut ctx);
        assert_eq!(ctx.commands.len(), 1, "only the visible item draws");

        assert_eq!(registry.items()[0].legend_label(), Some("first"));
        assert_eq!(registry.items()[0].tooltip(1.0, 2.0).as_deref(), Some("(1, 2)"));
        assert!(!registry.items()[0].dirty_notify());
        assert!(registry.items()[0].bounding_rect().is_none());
    }
}
