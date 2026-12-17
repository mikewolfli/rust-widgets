// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Legend data model, dynamic grid layout and in-plot legend item.
//!
//! [`LegendModel`] stores the entries and computes a multi-column grid layout
//! inside an arbitrary rectangle. [`PlotLegendItem`] implements [`PlotItem`] so
//! a legend can be registered and painted like any other plot item.
//!
//! # Layer distinction (principle #49)
//!
//! * **Engine layer** (this module): the headless [`LegendModel`] and the in-plot
//!   [`PlotLegendItem`], which owns entry layout, visibility toggling and dragging
//!   for a composed plot and reports toggles through `entry_toggled`.
//! * **Companion/control layer** (`rust_widgets::widget::companions::Legend`): the
//!   standalone mountable legend widget with its own geometry, property contract and
//!   `series_toggled` signal, used beside chart controls such as `LineChart`.
//!
//! The two share no state; the lower layer does not depend on the control layer.

use core::cell::{Cell, RefCell};
use rust_widgets::compat::Rc;
use rust_widgets::core::{Color, Point, Rect};
use rust_widgets::event::Event;
use rust_widgets::signal::Signal1;

use crate::engine::item::PlotItem;
use crate::engine::mapper::PointMapper;
use crate::engine::types::ChartContext;

/// One legend entry: a label, a marker colour and a visibility flag.
#[derive(Debug, Clone, PartialEq)]
pub struct LegendEntry {
    /// Entry label shown to the user.
    pub label: String,
    /// Colour of the marker swatch.
    pub color: Color,
    /// Whether the corresponding item is visible.
    pub visible: bool,
}

impl LegendEntry {
    /// Creates a visible legend entry.
    pub fn new(label: impl Into<String>, color: Color) -> Self {
        Self { label: label.into(), color, visible: true }
    }

    /// Sets the entry's visibility flag.
    pub fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }
}

/// Cached grid cells for one revision and one bounds rectangle.
#[derive(Debug, Clone)]
struct LegendLayoutCache {
    revision: u64,
    bounds: Rect,
    cells: Rc<[(Rect, usize)]>,
}

/// Legend entry collection and dynamic multi-column grid layout.
#[derive(Debug, Clone)]
pub struct LegendModel {
    entries: Vec<LegendEntry>,
    font_size: f32,
    row_height: u32,
    marker_size: u32,
    padding: u32,
    max_columns: usize,
    text_color: Color,
    /// Bumped by every mutator, including `entries_mut`, so the layout cache invalidates.
    layout_revision: u64,
    layout_cache: RefCell<Option<LegendLayoutCache>>,
}

impl Default for LegendModel {
    fn default() -> Self {
        Self::new()
    }
}

impl LegendModel {
    /// Creates an empty legend model with default metrics.
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            font_size: 11.0,
            row_height: 20,
            marker_size: 10,
            padding: 4,
            max_columns: 0,
            text_color: Color::BLACK,
            layout_revision: 0,
            layout_cache: RefCell::new(None),
        }
    }

    fn touch_layout(&mut self) {
        self.layout_revision = self.layout_revision.wrapping_add(1);
    }

    /// Creates a legend model from an entry list.
    pub fn with_entries(entries: Vec<LegendEntry>) -> Self {
        let mut model = Self::new();
        model.entries = entries;
        model
    }

    /// Replaces all entries with a copy of `entries`.
    pub fn set_entries(&mut self, entries: &[LegendEntry]) {
        self.entries = entries.to_vec();
        self.touch_layout();
    }

    /// Adds an entry and returns its index.
    pub fn add_entry(&mut self, label: impl Into<String>, color: Color) -> usize {
        let index = self.entries.len();
        self.entries.push(LegendEntry::new(label, color));
        self.touch_layout();
        index
    }

    /// Adds a pre-built entry and returns its index.
    pub fn push_entry(&mut self, entry: LegendEntry) -> usize {
        let index = self.entries.len();
        self.entries.push(entry);
        self.touch_layout();
        index
    }

    /// Removes the entry at `index`, returning it when present.
    pub fn remove_entry(&mut self, index: usize) -> Option<LegendEntry> {
        if index < self.entries.len() {
            let removed = self.entries.remove(index);
            self.touch_layout();
            Some(removed)
        } else {
            None
        }
    }

    /// All entries in order.
    pub fn entries(&self) -> &[LegendEntry] {
        &self.entries
    }

    /// Mutable access to all entries in order.
    pub fn entries_mut(&mut self) -> &mut [LegendEntry] {
        // The caller can edit labels or visibility through the slice, so the layout cache
        // must treat the borrow as a mutation before handing it out.
        self.touch_layout();
        &mut self.entries
    }

    /// Number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the legend has no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Removes all entries.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.touch_layout();
    }

    /// Sets the label font size.
    pub fn set_font_size(&mut self, font_size: f32) {
        self.font_size = if font_size.is_finite() && font_size > 0.0 { font_size } else { 11.0 };
        self.touch_layout();
    }

    /// The label font size.
    pub fn font_size(&self) -> f32 {
        self.font_size
    }

    /// Sets the height of one legend row in pixels.
    pub fn set_row_height(&mut self, row_height: u32) {
        self.row_height = row_height.max(1);
        self.touch_layout();
    }

    /// The height of one legend row in pixels.
    pub fn row_height(&self) -> u32 {
        self.row_height.max(1)
    }

    /// Sets the marker swatch size in pixels.
    pub fn set_marker_size(&mut self, marker_size: u32) {
        self.marker_size = marker_size;
        self.touch_layout();
    }

    /// The marker swatch size in pixels.
    pub fn marker_size(&self) -> u32 {
        self.marker_size
    }

    /// Sets the horizontal padding between marker and label.
    pub fn set_padding(&mut self, padding: u32) {
        self.padding = padding;
        self.touch_layout();
    }

    /// The horizontal padding between marker and label.
    pub fn padding(&self) -> u32 {
        self.padding
    }

    /// Limits the number of columns (`0` means automatic column count).
    pub fn set_max_columns(&mut self, max_columns: usize) {
        self.max_columns = max_columns;
        self.touch_layout();
    }

    /// The configured column limit (`0` means automatic).
    pub fn max_columns(&self) -> usize {
        self.max_columns
    }

    /// Sets the label text colour.
    pub fn set_text_color(&mut self, color: Color) {
        self.text_color = color;
        self.touch_layout();
    }

    /// The label text colour.
    pub fn text_color(&self) -> Color {
        self.text_color
    }

    /// Approximate width of one legend cell, driven by the widest label.
    pub fn entry_width(&self) -> u32 {
        let char_width = (self.font_size.max(1.0) * 0.6).ceil() as u32;
        let chrome = self.marker_size.saturating_add(self.padding.saturating_mul(2));
        let widest = self
            .entries
            .iter()
            .map(|entry| entry.label.chars().count() as u32 * char_width)
            .max()
            .unwrap_or(0);
        chrome.saturating_add(widest).max(chrome.max(1))
    }

    /// Number of grid columns that fit inside `bounds`.
    ///
    /// Returns `0` when there are no entries or the bounds have zero width.
    pub fn column_count(&self, bounds: Rect) -> usize {
        if self.entries.is_empty() || bounds.width == 0 {
            return 0;
        }
        let cell_width = self.entry_width().max(1);
        let mut columns = (bounds.width / cell_width).max(1) as usize;
        if self.max_columns > 0 {
            columns = columns.min(self.max_columns);
        }
        columns.min(self.entries.len().max(1))
    }

    /// Lays the entries out in a wrapped grid inside `bounds`.
    ///
    /// Each returned pair is `(cell, entry_index)`. Entries are placed row by
    /// row, wrapping to a new row after the computed column count; entries that
    /// do not fit vertically are omitted. Empty entries or degenerate bounds
    /// produce an empty layout.
    pub fn layout(&self, bounds: Rect) -> Vec<(Rect, usize)> {
        self.layout_cells(bounds).to_vec()
    }

    /// The shared grid cells for `bounds`, rebuilt only when a model mutator ran or the bounds
    /// rectangle changed. The paint pass reads these without allocating per frame.
    fn layout_cells(&self, bounds: Rect) -> Rc<[(Rect, usize)]> {
        if let Some(cache) = self.layout_cache.borrow().as_ref() {
            if cache.revision == self.layout_revision && cache.bounds == bounds {
                return Rc::clone(&cache.cells);
            }
        }
        let cells: Rc<[(Rect, usize)]> = Rc::from(self.compute_layout(bounds));
        *self.layout_cache.borrow_mut() = Some(LegendLayoutCache {
            revision: self.layout_revision,
            bounds,
            cells: Rc::clone(&cells),
        });
        cells
    }

    fn compute_layout(&self, bounds: Rect) -> Vec<(Rect, usize)> {
        if self.entries.is_empty()
            || bounds.width == 0
            || bounds.height == 0
            || self.row_height == 0
        {
            return Vec::new();
        }
        let columns = self.column_count(bounds);
        if columns == 0 {
            return Vec::new();
        }
        let cell_width = (bounds.width / columns as u32).max(1);
        let row_height = self.row_height.max(1);
        let max_rows = (bounds.height / row_height) as usize;
        if max_rows == 0 {
            return Vec::new();
        }
        let mut cells = Vec::with_capacity(self.entries.len());
        for index in 0..self.entries.len() {
            let row = index / columns;
            if row >= max_rows {
                break;
            }
            let column = index % columns;
            let x = bounds.x.saturating_add((column as u32).saturating_mul(cell_width) as i32);
            let x_end = if column + 1 == columns {
                bounds.x.saturating_add(bounds.width as i32)
            } else {
                bounds.x.saturating_add(((column as u32 + 1).saturating_mul(cell_width)) as i32)
            };
            let width = if x_end > x { (x_end - x) as u32 } else { cell_width };
            let consumed_y = (row as u32).saturating_mul(row_height);
            let y = bounds.y.saturating_add(consumed_y as i32);
            let height = row_height.min(bounds.height.saturating_sub(consumed_y));
            cells.push((Rect::new(x, y, width, height), index));
        }
        cells
    }
}

/// Draws all legend entries of `model` inside `bounds`.
pub fn draw_legend_entries(ctx: &mut dyn ChartContext, model: &LegendModel, bounds: Rect) {
    let font_size = model.font_size();
    let marker_size = model.marker_size();
    let padding = model.padding();
    let cells = model.layout_cells(bounds);
    for &(cell, index) in cells.iter() {
        let Some(entry) = model.entries().get(index) else {
            continue;
        };
        let marker_y = cell.y + (cell.height as i32 - marker_size as i32) / 2;
        if marker_size > 0 {
            ctx.draw_rect(
                Rect::new(cell.x + padding as i32, marker_y, marker_size, marker_size),
                entry.color,
            );
        }
        let text_x = cell.x + padding as i32 + marker_size as i32 + padding as i32;
        let text_y = cell.y as f32 + (cell.height as f32 - font_size) * 0.5;
        let color = if entry.visible {
            model.text_color()
        } else {
            Color::rgba(model.text_color().r, model.text_color().g, model.text_color().b, 120)
        };
        ctx.draw_text(&entry.label, Point::from_f32(text_x as f32, text_y), font_size, color);
    }
}

/// Where an in-plot legend is anchored inside the canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LegendPosition {
    /// Top-left corner.
    TopLeft,
    /// Top-right corner (default).
    #[default]
    TopRight,
    /// Bottom-left corner.
    BottomLeft,
    /// Bottom-right corner.
    BottomRight,
}

/// A legend rendered as a regular [`PlotItem`] inside the canvas.
pub struct PlotLegendItem {
    model: LegendModel,
    visible: bool,
    position: LegendPosition,
    padding: u32,
    interactive: bool,
    draggable: bool,
    custom_origin: Option<(i32, i32)>,
    drag_state: Option<(Point, i32, i32, Rect)>,
    last_canvas: Cell<Rect>,
    last_bounds: Cell<Rect>,
    /// Emitted with the entry index after a click toggled its visibility.
    pub entry_toggled: Signal1<usize>,
}

impl PlotLegendItem {
    /// Creates a legend item wrapping `model` anchored at the top-right.
    pub fn new(model: LegendModel) -> Self {
        Self {
            model,
            visible: true,
            position: LegendPosition::TopRight,
            padding: 6,
            interactive: false,
            draggable: false,
            custom_origin: None,
            drag_state: None,
            last_canvas: Cell::new(Rect::new(0, 0, 0, 0)),
            last_bounds: Cell::new(Rect::new(0, 0, 0, 0)),
            entry_toggled: Signal1::new(),
        }
    }

    /// Enables or disables click-to-toggle on entries.
    pub fn set_interactive(&mut self, interactive: bool) {
        self.interactive = interactive;
    }

    /// Whether entries toggle on click.
    pub fn is_interactive(&self) -> bool {
        self.interactive
    }

    /// Enables or disables dragging the legend inside its canvas.
    pub fn set_draggable(&mut self, draggable: bool) {
        self.draggable = draggable;
        if !draggable {
            self.drag_state = None;
        }
    }

    /// Whether the legend can be dragged.
    pub fn is_draggable(&self) -> bool {
        self.draggable
    }

    /// The entries in order.
    pub fn entries(&self) -> &[LegendEntry] {
        self.model.entries()
    }

    /// The index of the entry containing `point`, using the last painted bounds.
    ///
    /// Returns `None` before the first paint, for an empty legend, or when the
    /// point lies outside every laid-out entry cell.
    pub fn hit_entry(&self, point: Point) -> Option<usize> {
        let bounds = self.last_bounds.get();
        if bounds.width == 0 || bounds.height == 0 {
            return None;
        }
        let cells = self.model.layout_cells(bounds);
        cells.iter().find(|(cell, _)| cell.contains_point(point)).map(|(_, index)| *index)
    }

    /// Toggles one entry's visibility and emits its index when it changed.
    pub fn toggle_entry(&mut self, index: usize) -> bool {
        let Some(entry) = self.model.entries_mut().get_mut(index) else {
            return false;
        };
        entry.visible = !entry.visible;
        self.entry_toggled.emit(index);
        true
    }

    /// Feeds a pointer event to the interactive legend.
    ///
    /// Returns whether a toggle or a drag offset changed. A press on an entry
    /// followed by a release without movement toggles that entry; movement while
    /// `draggable` is set updates the legend's custom origin inside the canvas.
    pub fn handle_event(&mut self, event: &Event) -> bool {
        if !self.interactive && !self.draggable {
            return false;
        }
        match event {
            Event::MousePress { pos, button: 1, .. } => {
                let bounds = self.last_bounds.get();
                if bounds.width == 0 || bounds.height == 0 || !bounds.contains_point(*pos) {
                    return false;
                }
                if self.draggable {
                    let canvas = self.last_canvas.get();
                    let base = self.base_layout_bounds(canvas);
                    self.drag_state = Some((*pos, base.x, base.y, canvas));
                }
                false
            }
            Event::MouseMove { pos } => {
                let Some((origin, base_x, base_y, canvas)) = self.drag_state else {
                    return false;
                };
                if !self.draggable {
                    return false;
                }
                let dx = pos.x - origin.x;
                let dy = pos.y - origin.y;
                let bounds = self.base_layout_bounds(canvas);
                let max_x = canvas.x.saturating_add(canvas.width as i32 - bounds.width as i32);
                let max_y = canvas.y.saturating_add(canvas.height as i32 - bounds.height as i32);
                let x = (base_x + dx).clamp(canvas.x, max_x.max(canvas.x));
                let y = (base_y + dy).clamp(canvas.y, max_y.max(canvas.y));
                if self.custom_origin != Some((x, y)) {
                    self.custom_origin = Some((x, y));
                    return true;
                }
                false
            }
            Event::MouseRelease { pos, button: 1, .. } => {
                let Some((origin, _, _, _)) = self.drag_state.take() else {
                    return false;
                };
                let moved = (pos.x - origin.x).abs() > 3 || (pos.y - origin.y).abs() > 3;
                if moved || !self.interactive {
                    return moved;
                }
                match self.hit_entry(*pos) {
                    Some(index) => self.toggle_entry(index),
                    None => false,
                }
            }
            _ => false,
        }
    }

    /// The legend rectangle with no custom drag offset applied.
    fn base_layout_bounds(&self, canvas: Rect) -> Rect {
        let inset = self.padding.min(canvas.width / 2).min(canvas.height / 2);
        let inner = Rect::new(
            canvas.x.saturating_add(inset as i32),
            canvas.y.saturating_add(inset as i32),
            canvas.width.saturating_sub(inset.saturating_mul(2)),
            canvas.height.saturating_sub(inset.saturating_mul(2)),
        );
        if self.model.is_empty() || inner.width == 0 || inner.height == 0 {
            return Rect::new(inner.x, inner.y, 0, 0);
        }
        let cell_width = self.model.entry_width().max(1);
        let available_columns = (inner.width / cell_width).max(1) as usize;
        let preferred_columns = available_columns.min(2).min(self.model.len().max(1));
        let width = cell_width.saturating_mul(preferred_columns as u32).min(inner.width);
        let columns = (width / cell_width).max(1) as usize;
        let rows = self.model.len().div_ceil(columns) as u32;
        let height = rows.saturating_mul(self.model.row_height()).min(inner.height);
        let x = match self.position {
            LegendPosition::TopLeft | LegendPosition::BottomLeft => inner.x,
            LegendPosition::TopRight | LegendPosition::BottomRight => {
                inner.x + inner.width.saturating_sub(width) as i32
            }
        };
        let y = match self.position {
            LegendPosition::TopLeft | LegendPosition::TopRight => inner.y,
            LegendPosition::BottomLeft | LegendPosition::BottomRight => {
                inner.y + inner.height.saturating_sub(height) as i32
            }
        };
        Rect::new(x, y, width, height)
    }

    /// Paints the legend inside `area`, updating the hit-test bounds.
    fn paint(&self, ctx: &mut dyn ChartContext, area: Rect) {
        self.last_bounds.set(area);
        if !self.visible || self.model.is_empty() || area.width == 0 || area.height == 0 {
            return;
        }
        ctx.draw_rect(area, Color::rgba(255, 255, 255, 235));
        draw_legend_entries(ctx, &self.model, area);
    }

    /// Paints the legend in an explicit area supplied by a host container.
    pub fn draw_in_area(&self, ctx: &mut dyn ChartContext, canvas: Rect, area: Rect) {
        self.last_canvas.set(canvas);
        self.paint(ctx, area);
    }

    /// Builder helper selecting the anchor position.
    pub fn with_position(mut self, position: LegendPosition) -> Self {
        self.position = position;
        self
    }

    /// Builder helper setting the inset from the canvas edge.
    pub fn with_padding(mut self, padding: u32) -> Self {
        self.padding = padding;
        self
    }

    /// The wrapped legend model.
    pub fn model(&self) -> &LegendModel {
        &self.model
    }

    /// Mutable access to the wrapped legend model.
    pub fn model_mut(&mut self) -> &mut LegendModel {
        &mut self.model
    }

    /// The anchor position.
    pub fn position(&self) -> LegendPosition {
        self.position
    }

    /// Replaces the anchor position.
    pub fn set_position(&mut self, position: LegendPosition) {
        self.position = position;
    }

    /// Computes the legend rectangle inside `canvas` for drawing.
    pub fn layout_bounds(&self, canvas: Rect) -> Rect {
        self.last_canvas.set(canvas);
        let base = self.base_layout_bounds(canvas);
        if let Some((x, y)) = self.custom_origin {
            let max_x = canvas.x.saturating_add(canvas.width as i32 - base.width as i32);
            let max_y = canvas.y.saturating_add(canvas.height as i32 - base.height as i32);
            Rect::new(
                x.clamp(canvas.x, max_x.max(canvas.x)),
                y.clamp(canvas.y, max_y.max(canvas.y)),
                base.width,
                base.height,
            )
        } else {
            base
        }
    }
}

impl PlotItem for PlotLegendItem {
    fn title(&self) -> &str {
        "legend"
    }

    fn is_visible(&self) -> bool {
        self.visible
    }

    fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        let canvas = mapper.canvas();
        let area = self.layout_bounds(canvas);
        self.last_canvas.set(canvas);
        self.paint(ctx, area);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::Interval;
    use crate::engine::svg::MemoryChartContext;

    #[test]
    fn legend_entries_add_remove_and_access() {
        let mut model = LegendModel::new();
        assert!(model.is_empty());
        assert_eq!(model.add_entry("alpha", Color::rgb(255, 0, 0)), 0);
        assert_eq!(model.push_entry(LegendEntry::new("beta", Color::BLUE).with_visible(false)), 1);
        assert_eq!(model.len(), 2);
        assert_eq!(model.entries()[1].label, "beta");
        assert!(!model.entries()[1].visible);

        let removed = model.remove_entry(0).expect("entry 0 exists");
        assert_eq!(removed.label, "alpha");
        assert!(model.remove_entry(9).is_none());
        assert_eq!(model.len(), 1);

        let mut entries = LegendModel::with_entries(vec![LegendEntry::new("a", Color::BLACK)]);
        entries.entries_mut()[0].visible = false;
        assert!(!entries.entries()[0].visible);
        entries.clear();
        assert!(entries.is_empty());
    }

    #[test]
    fn dynamic_grid_wraps_into_multiple_columns() {
        let mut model = LegendModel::with_entries(vec![
            LegendEntry::new("one", Color::rgb(255, 0, 0)),
            LegendEntry::new("two", Color::rgb(0, 255, 0)),
            LegendEntry::new("three", Color::rgb(0, 0, 255)),
            LegendEntry::new("four", Color::rgb(255, 255, 0)),
            LegendEntry::new("five", Color::rgb(255, 0, 255)),
        ]);
        model.set_max_columns(2);
        let bounds = Rect::new(10, 20, 200, 120);
        let layout = model.layout(bounds);
        assert_eq!(layout.len(), 5);
        // Entries 0 and 1 share the first row, 2 and 3 the second, 4 the third.
        assert_eq!(layout[0].0.y, layout[1].0.y);
        assert!(layout[1].0.x > layout[0].0.x);
        assert_eq!(layout[2].0.y, layout[3].0.y);
        assert!(layout[2].0.y > layout[0].0.y);
        assert!(layout[4].0.y > layout[2].0.y);
        for (rect, index) in &layout {
            assert_eq!(layout[*index].1, *index);
            assert!(rect.x >= bounds.x);
            assert!(rect.y >= bounds.y);
            assert!(rect.x + rect.width as i32 <= bounds.x + bounds.width as i32);
            assert!(rect.y + rect.height as i32 <= bounds.y + bounds.height as i32);
        }
    }

    #[test]
    fn grid_layout_limits_rows_to_bounds_height_and_handles_degenerate_input() {
        let model = LegendModel::with_entries(vec![
            LegendEntry::new("a", Color::BLACK),
            LegendEntry::new("b", Color::BLACK),
            LegendEntry::new("c", Color::BLACK),
            LegendEntry::new("d", Color::BLACK),
        ]);
        let mut limited = model.clone();
        limited.set_max_columns(1);
        let layout = limited.layout(Rect::new(0, 0, 100, 40));
        // row_height is 20, so only two rows fit.
        assert_eq!(layout.len(), 2);

        assert!(model.layout(Rect::new(0, 0, 0, 0)).is_empty());
        assert!(LegendModel::new().layout(Rect::new(0, 0, 100, 100)).is_empty());
    }

    #[test]
    fn layout_cache_reuses_cells_and_invalidates_on_bounds_or_model_changes() {
        let mut model = LegendModel::with_entries(vec![
            LegendEntry::new("alpha", Color::rgb(255, 0, 0)),
            LegendEntry::new("beta", Color::rgb(0, 255, 0)),
            LegendEntry::new("gamma", Color::rgb(0, 0, 255)),
        ]);
        let bounds = Rect::new(10, 20, 200, 120);
        let first = model.layout_cells(bounds);
        let second = model.layout_cells(bounds);
        assert!(Rc::ptr_eq(&first, &second), "identical bounds and revision reuse the cells");
        assert_eq!(model.layout(bounds), first.to_vec());

        let moved = model.layout_cells(Rect::new(30, 20, 200, 120));
        assert!(!Rc::ptr_eq(&first, &moved), "different bounds rebuild the cells");

        model.set_row_height(24);
        let resized = model.layout_cells(bounds);
        assert!(!Rc::ptr_eq(&second, &resized), "a metric change rebuilds the cells");

        model.entries_mut()[0].visible = false;
        let edited = model.layout_cells(bounds);
        assert!(!Rc::ptr_eq(&resized, &edited), "a mutable entry borrow invalidates the cells");

        model.add_entry("delta", Color::BLACK);
        let added = model.layout_cells(bounds);
        assert_eq!(added.len(), 4);
        assert!(!Rc::ptr_eq(&edited, &added));
    }

    #[test]
    fn plot_legend_item_draws_entries_and_respects_visibility() {
        let mut model = LegendModel::new();
        model.add_entry("alpha", Color::rgb(255, 0, 0));
        model.add_entry("beta", Color::rgb(0, 0, 255));
        let mut item = PlotLegendItem::new(model).with_position(LegendPosition::BottomLeft);
        assert_eq!(item.title(), "legend");
        assert_eq!(item.position(), LegendPosition::BottomLeft);

        let mapper = PointMapper::new(
            Rect::new(0, 0, 240, 160),
            Interval::new(0.0, 1.0),
            Interval::new(0.0, 1.0),
        );
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper, &mut ctx);
        // background rect + one marker rect per entry + one text per entry
        assert_eq!(ctx.commands.iter().filter(|c| c.starts_with("rect:")).count(), 3);
        assert_eq!(ctx.commands.iter().filter(|c| c.starts_with("text:")).count(), 2);
        assert!(ctx.commands.iter().any(|c| c.contains("alpha")));

        let bounds = item.layout_bounds(mapper.canvas());
        assert!(bounds.y + bounds.height as i32 <= 160);
        assert!(bounds.x >= 0);

        item.set_visible(false);
        let mut hidden = MemoryChartContext::default();
        item.draw(&mapper, &mut hidden);
        assert!(hidden.commands.is_empty());
    }
}
