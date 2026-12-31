// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Headless 2D plot aggregate.
//!
//! [`Plot2D`] combines the composable [`PlotItem`] framework with the migrated
//! chart engine's layout, axis and SVG rendering. It owns a list of plot items,
//! two axes with explicit data ranges, an optional grid and a legend, and can
//! render directly to SVG without a window or event loop. This is the
//! composition model used by the engine layer; widget/factory registration is a
//! separate step.

use core::cell::RefCell;

use rust_widgets::core::{Color, Point, Rect};

use crate::base::{Interval, ScaleTransform};
use crate::engine::charts::axis_chrome_color;
use crate::engine::item::PlotItem;
use crate::engine::legend::{draw_legend_entries, LegendModel, PlotLegendItem};
use crate::engine::mapper::PointMapper;
use crate::engine::plot_layout::{PlotLayout, PlotLayoutConfig};
use crate::engine::scale_draw::{AxisKind, AxisScaleDraw, TickAxis};
use crate::engine::svg::SvgChartContext;
use crate::engine::types::ChartContext;

/// An axis definition with a label, data range and tick count.
#[derive(Debug, Clone, PartialEq)]
pub struct PlotAxis {
    /// Axis caption.
    pub label: String,
    /// Data range covered by the axis.
    pub range: Interval,
    /// Number of tick intervals.
    pub tick_count: usize,
    /// How ticks are spaced and labelled.
    pub axis_kind: AxisKind,
}

impl PlotAxis {
    /// Creates an axis with a label and explicit range.
    pub fn new(label: impl Into<String>, range: Interval) -> Self {
        Self { label: label.into(), range, tick_count: 5, axis_kind: AxisKind::Linear }
    }

    /// Builder helper setting the tick interval count.
    pub fn with_tick_count(mut self, tick_count: usize) -> Self {
        self.tick_count = tick_count.max(1);
        self
    }

    /// Builder helper selecting the axis kind.
    pub fn with_axis_kind(mut self, axis_kind: AxisKind) -> Self {
        self.axis_kind = axis_kind;
        self
    }
}

fn axis_transform(kind: AxisKind) -> ScaleTransform {
    match kind {
        AxisKind::Log => ScaleTransform::Logarithmic { min_positive: 1e-12 },
        AxisKind::Linear | AxisKind::Date => ScaleTransform::Linear,
    }
}

/// Color assigned to automatically collected legend entries.
const LEGEND_PALETTE: [Color; 8] = [
    Color::rgb(31, 119, 180),
    Color::rgb(255, 127, 14),
    Color::rgb(44, 160, 44),
    Color::rgb(214, 39, 40),
    Color::rgb(148, 103, 189),
    Color::rgb(140, 86, 75),
    Color::rgb(227, 119, 194),
    Color::rgb(127, 127, 127),
];

fn palette_color(index: usize) -> Color {
    LEGEND_PALETTE[index % LEGEND_PALETTE.len()]
}

/// The axis inputs that decide a cached [`AxisScaleDraw`]'s tick list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PlotAxisKey {
    min_bits: u64,
    max_bits: u64,
    tick_count: usize,
    axis_kind: AxisKind,
}

impl PlotAxisKey {
    fn of(axis: &PlotAxis) -> Self {
        Self {
            min_bits: axis.range.min.to_bits(),
            max_bits: axis.range.max.to_bits(),
            tick_count: axis.tick_count.max(1),
            axis_kind: axis.axis_kind,
        }
    }
}

/// Cached scale renderers for both axes, rebuilt only when an axis changes.
struct PlotScaleCache {
    x_key: PlotAxisKey,
    y_key: PlotAxisKey,
    x_scale: AxisScaleDraw,
    y_scale: AxisScaleDraw,
}

impl PlotScaleCache {
    fn new(x_axis: &PlotAxis, y_axis: &PlotAxis) -> Self {
        Self {
            x_key: PlotAxisKey::of(x_axis),
            y_key: PlotAxisKey::of(y_axis),
            x_scale: AxisScaleDraw::new()
                .with_tick_count(x_axis.tick_count)
                .with_axis_kind(x_axis.axis_kind)
                .with_nice_ticks(true),
            y_scale: AxisScaleDraw::new()
                .with_tick_count(y_axis.tick_count)
                .with_axis_kind(y_axis.axis_kind)
                .with_nice_ticks(true),
        }
    }
}

/// Measured advance width of one chart label, keyed by its text and font size.
#[derive(Debug, Clone, PartialEq)]
struct TextWidthCache {
    text: String,
    font_size_bits: u32,
    width: f32,
}

/// Measures `text` at `font_size`, reusing the cached width while both stay unchanged.
fn measure_text_cached(
    ctx: &dyn ChartContext,
    cache: &RefCell<Option<TextWidthCache>>,
    text: &str,
    font_size: f32,
) -> f32 {
    let bits = font_size.to_bits();
    if let Some(cached) = cache.borrow().as_ref() {
        if cached.font_size_bits == bits && cached.text == text {
            return cached.width;
        }
    }
    let width = ctx.measure_text(text, font_size);
    *cache.borrow_mut() =
        Some(TextWidthCache { text: text.to_string(), font_size_bits: bits, width });
    width
}

/// Headless aggregate of plot items, axes, grid and legend.
pub struct Plot2D {
    title: String,
    x_axis: PlotAxis,
    y_axis: PlotAxis,
    items: Vec<Box<dyn PlotItem>>,
    grid: bool,
    legend: LegendModel,
    legend_visible: bool,
    layout_config: PlotLayoutConfig,
    show_axes: bool,
    show_title: bool,
    legend_item: Option<PlotLegendItem>,
    scale_cache: RefCell<Option<PlotScaleCache>>,
    title_measure_cache: RefCell<Option<TextWidthCache>>,
    x_label_measure_cache: RefCell<Option<TextWidthCache>>,
}

impl Default for Plot2D {
    fn default() -> Self {
        Self::new()
    }
}

impl Plot2D {
    /// Creates an empty plot with default `[0, 1]` x/y ranges and axes enabled.
    pub fn new() -> Self {
        Self {
            title: String::new(),
            x_axis: PlotAxis::new("x", Interval::new(0.0, 1.0)),
            y_axis: PlotAxis::new("y", Interval::new(0.0, 1.0)),
            items: Vec::new(),
            grid: false,
            legend: LegendModel::new(),
            legend_visible: true,
            layout_config: PlotLayoutConfig::default(),
            show_axes: true,
            show_title: true,
            legend_item: None,
            scale_cache: RefCell::new(None),
            title_measure_cache: RefCell::new(None),
            x_label_measure_cache: RefCell::new(None),
        }
    }

    /// Builder helper setting the plot title.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    /// Sets the plot title.
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = title.into();
    }

    /// The plot title.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The x axis definition.
    pub fn x_axis(&self) -> &PlotAxis {
        &self.x_axis
    }

    /// Mutable access to the x axis definition.
    pub fn x_axis_mut(&mut self) -> &mut PlotAxis {
        *self.scale_cache.borrow_mut() = None;
        &mut self.x_axis
    }

    /// Replaces the x axis definition.
    pub fn set_x_axis(&mut self, axis: PlotAxis) {
        self.x_axis = axis;
        *self.scale_cache.borrow_mut() = None;
    }

    /// The y axis definition.
    pub fn y_axis(&self) -> &PlotAxis {
        &self.y_axis
    }

    /// Mutable access to the y axis definition.
    pub fn y_axis_mut(&mut self) -> &mut PlotAxis {
        *self.scale_cache.borrow_mut() = None;
        &mut self.y_axis
    }

    /// Replaces the y axis definition.
    pub fn set_y_axis(&mut self, axis: PlotAxis) {
        self.y_axis = axis;
        *self.scale_cache.borrow_mut() = None;
    }

    /// Adds an item on top of the z order and returns its index.
    ///
    /// When the item exposes a non-empty legend label, a matching legend entry
    /// is inserted automatically with a palette colour.
    pub fn add_item(&mut self, item: Box<dyn PlotItem>) -> usize {
        let index = self.items.len();
        let legend_label = item.legend_label().map(str::to_string);
        let legend_color = item.legend_color();
        self.items.push(item);
        if let Some(label) = legend_label {
            if !label.is_empty() && !self.legend.entries().iter().any(|entry| entry.label == label)
            {
                self.legend.add_entry(label, legend_color.unwrap_or_else(|| palette_color(index)));
                self.sync_legend_item_entries();
            }
        }
        index
    }

    /// Removes the first item with the given title and its legend entry.
    pub fn remove_item(&mut self, title: &str) -> Option<Box<dyn PlotItem>> {
        let index = self.items.iter().position(|item| item.title() == title)?;
        let removed = self.items.remove(index);
        if let Some(entry_index) =
            self.legend.entries().iter().position(|entry| entry.label == title)
        {
            self.legend.remove_entry(entry_index);
            self.sync_legend_item_entries();
        }
        Some(removed)
    }

    /// All items in z order.
    pub fn items(&self) -> &[Box<dyn PlotItem>] {
        &self.items
    }

    /// Mutable access to all items in z order.
    pub fn items_mut(&mut self) -> &mut [Box<dyn PlotItem>] {
        &mut self.items
    }

    /// Number of registered items.
    pub fn item_count(&self) -> usize {
        self.items.len()
    }

    /// Whether no items are registered.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Enables or disables the background grid.
    pub fn set_grid_enabled(&mut self, enabled: bool) {
        self.grid = enabled;
    }

    /// Whether the background grid is drawn.
    pub fn grid_enabled(&self) -> bool {
        self.grid
    }

    /// The plot legend model.
    pub fn legend(&self) -> &LegendModel {
        &self.legend
    }

    /// Mutable access to the plot legend model.
    pub fn legend_mut(&mut self) -> &mut LegendModel {
        &mut self.legend
    }

    /// Replaces the plot legend model.
    pub fn set_legend(&mut self, legend: LegendModel) {
        self.legend = legend;
        self.sync_legend_item_entries();
    }

    /// Attaches an interactive legend item that replaces the plain legend painting.
    pub fn attach_legend_item(&mut self, mut item: PlotLegendItem) {
        item.model_mut().set_entries(self.legend.entries());
        self.legend_item = Some(item);
    }

    /// Detaches the interactive legend item, restoring the plain legend painting.
    pub fn detach_legend_item(&mut self) -> Option<PlotLegendItem> {
        self.legend_item.take()
    }

    /// The attached interactive legend item, when one is mounted.
    pub fn legend_item(&self) -> Option<&PlotLegendItem> {
        self.legend_item.as_ref()
    }

    /// The attached interactive legend item mutably, when one is mounted.
    pub fn legend_item_mut(&mut self) -> Option<&mut PlotLegendItem> {
        self.legend_item.as_mut()
    }

    /// Whether an interactive legend item is attached.
    pub fn is_legend_item_attached(&self) -> bool {
        self.legend_item.is_some()
    }

    /// Copies the current legend entries into the attached legend item.
    pub fn sync_legend_item_entries(&mut self) {
        if let Some(item) = self.legend_item.as_mut() {
            item.model_mut().set_entries(self.legend.entries());
        }
    }

    /// Applies a visibility toggle made on the attached legend item back to the
    /// model legend entries and the matching items.
    pub fn sync_from_legend_item(&mut self) -> bool {
        let Some(item) = self.legend_item.as_ref() else {
            return false;
        };
        let entries = item.entries().to_vec();
        let mut changed = false;
        for (target, source) in self.legend.entries_mut().iter_mut().zip(entries.iter()) {
            if target.visible != source.visible {
                target.visible = source.visible;
                changed = true;
            }
        }
        for entry in entries.iter() {
            for item in self.items.iter_mut() {
                let label = item.legend_label().unwrap_or_else(|| item.title());
                if label == entry.label && item.is_visible() != entry.visible {
                    item.set_visible(entry.visible);
                    changed = true;
                }
            }
        }
        changed
    }

    /// The legend rectangle for `bounds` using the current layout configuration.
    pub fn legend_bounds(&self, bounds: Rect) -> Rect {
        let layout = self.layout_in(bounds);
        if layout.legend.width == 0 || layout.legend.height == 0 {
            return Rect::new(0, 0, 0, 0);
        }
        let inset = 6u32;
        Rect::new(
            layout.legend.x.saturating_add(inset as i32),
            layout.legend.y.saturating_add(inset as i32),
            layout.legend.width.saturating_sub(inset.saturating_mul(2)),
            layout.legend.height.saturating_sub(inset.saturating_mul(2)),
        )
    }

    /// Whether the reserved legend region is drawn.
    pub fn set_legend_visible(&mut self, visible: bool) {
        self.legend_visible = visible;
    }

    /// Whether the legend region is visible.
    pub fn legend_visible(&self) -> bool {
        self.legend_visible
    }

    /// The layout configuration used by [`Self::layout`].
    pub fn layout_config(&self) -> &PlotLayoutConfig {
        &self.layout_config
    }

    /// Mutable access to the layout configuration.
    pub fn layout_config_mut(&mut self) -> &mut PlotLayoutConfig {
        &mut self.layout_config
    }

    /// Enables or disables axis drawing.
    pub fn set_show_axes(&mut self, show: bool) {
        self.show_axes = show;
    }

    /// Whether axes are drawn.
    pub fn show_axes(&self) -> bool {
        self.show_axes
    }

    /// Enables or disables title drawing.
    pub fn set_show_title(&mut self, show: bool) {
        self.show_title = show;
    }

    /// Whether the title is drawn.
    pub fn show_title(&self) -> bool {
        self.show_title
    }

    /// Computes the five-region layout for a `width x height` canvas.
    pub fn layout(&self, width: u32, height: u32) -> PlotLayout {
        self.layout_in(Rect::new(0, 0, width, height))
    }

    /// Computes the five-region layout for an arbitrary bounds rectangle.
    pub fn layout_in(&self, bounds: Rect) -> PlotLayout {
        let mut config = self.layout_config;
        config.has_title = self.show_title && !self.title.is_empty();
        config.has_legend = self.legend_visible && !self.legend.is_empty();
        config.has_axes = self.show_axes;
        PlotLayout::compute(bounds, config)
    }

    /// Builds the point mapper for a `width x height` canvas at origin `(0, 0)`.
    ///
    /// The mapper matches the one used by [`Self::draw`] and [`Self::to_svg`].
    pub fn mapper(&self, width: u32, height: u32) -> PointMapper {
        let layout = self.layout(width, height);
        PointMapper::with_transforms(
            layout.canvas,
            self.x_axis.range,
            self.y_axis.range,
            axis_transform(self.x_axis.axis_kind),
            axis_transform(self.y_axis.axis_kind),
        )
    }

    /// Converts data coordinates into screen pixels on a `width x height` canvas.
    pub fn data_to_screen(&self, width: u32, height: u32, x: f64, y: f64) -> Option<(f32, f32)> {
        self.mapper(width, height).map(x, y)
    }

    /// Converts screen pixels on a `width x height` canvas back into data coordinates.
    pub fn screen_to_data(&self, width: u32, height: u32, px: f32, py: f32) -> Option<(f64, f64)> {
        self.mapper(width, height).inv_map(px, py)
    }

    /// The data intervals covered by the canvas on a `width x height` target.
    pub fn visible_data_range(&self, width: u32, height: u32) -> (Interval, Interval) {
        self.mapper(width, height).visible_range()
    }

    /// The average data-space span of one pixel on a `width x height` target.
    pub fn one_pixel_offset(&self, width: u32, height: u32) -> Option<(f64, f64)> {
        self.mapper(width, height).data_per_pixel()
    }

    /// The union of all item bounding rectangles `(x, y, width, height)`.
    ///
    /// Only visible items are considered when `only_visible` is true. Items that
    /// report no bounding box are ignored; an empty union returns `None`.
    pub fn total_data_range(&self, only_visible: bool) -> Option<(f64, f64, f64, f64)> {
        let mut union: Option<(f64, f64, f64, f64)> = None;
        for item in &self.items {
            if only_visible && !item.is_visible() {
                continue;
            }
            let Some((x, y, width, height)) = item.bounding_rect() else { continue };
            if !x.is_finite()
                || !y.is_finite()
                || !width.is_finite()
                || !height.is_finite()
                || width < 0.0
                || height < 0.0
            {
                continue;
            }
            let (right, bottom) = (x + width, y + height);
            union = Some(match union {
                None => (x, y, width, height),
                Some((ux, uy, uw, uh)) => {
                    let min_x = ux.min(x);
                    let min_y = uy.min(y);
                    let max_x = (ux + uw).max(right);
                    let max_y = (uy + uh).max(bottom);
                    (min_x, min_y, max_x - min_x, max_y - min_y)
                }
            });
        }
        union
    }

    /// Renders the plot into an SVG document string.
    pub fn to_svg(&self, width: u32, height: u32) -> String {
        let mut context = SvgChartContext::new(width, height);
        self.draw(&mut context, Rect::new(0, 0, width, height));
        context.to_svg_string()
    }

    /// Draws background, title, grid, axes, items and legend into `ctx`.
    pub fn draw(&self, ctx: &mut dyn ChartContext, bounds: Rect) {
        let layout = self.layout_in(bounds);
        // Chrome follows the shared appearance palette rather than a light-chart
        // assumption: the background is the surface, text is the ink, and grid and
        // axes are steps along the same surface-to-ink blend the cartesian engine uses.
        let (surface, ink) = rust_widgets::style::palette_shared()
            .map(|colors| (colors.background, colors.foreground))
            .unwrap_or((Color::WHITE, Color::BLACK));
        let grid_color = axis_chrome_color(0.18);
        let axis_color = axis_chrome_color(0.62);
        let label_color = axis_chrome_color(0.85);

        if bounds.width > 0 && bounds.height > 0 {
            ctx.draw_rect(bounds, surface);
        }

        // Title centered in the title band (through the shared top-left line box primitive).
        if layout.title.height > 0 && !self.title.is_empty() {
            let font_size = 15.0_f32;
            let width = measure_text_cached(ctx, &self.title_measure_cache, &self.title, font_size);
            let x = layout.title.x as f32 + (layout.title.width as f32 - width).max(0.0) * 0.5;
            let line = ctx.text_line(layout.title, font_size);
            ctx.draw_text_bold(&self.title, Point::from_f32(x, line.y as f32), font_size, ink);
        }

        let mapper = PointMapper::with_transforms(
            layout.canvas,
            self.x_axis.range,
            self.y_axis.range,
            axis_transform(self.x_axis.axis_kind),
            axis_transform(self.y_axis.axis_kind),
        );
        let canvas = layout.canvas;

        // Build (or reuse) both scale renderers once per draw. Each scale caches its
        // tick values and formatted labels internally, so the grid pass and the axis
        // pass below share one tick computation instead of repeating it per frame.
        {
            let x_key = PlotAxisKey::of(&self.x_axis);
            let y_key = PlotAxisKey::of(&self.y_axis);
            let needs_rebuild = {
                let cache = self.scale_cache.borrow();
                cache.as_ref().is_none_or(|cached| cached.x_key != x_key || cached.y_key != y_key)
            };
            if needs_rebuild {
                *self.scale_cache.borrow_mut() =
                    Some(PlotScaleCache::new(&self.x_axis, &self.y_axis));
            }
        }
        let scale_cache = self.scale_cache.borrow();
        let Some(scale_cache) = scale_cache.as_ref() else {
            return;
        };

        if self.grid && canvas.width > 0 && canvas.height > 0 {
            let left = canvas.x as f32;
            let right = left + canvas.width as f32;
            let top = canvas.y as f32;
            let bottom = top + canvas.height as f32;
            scale_cache.x_scale.for_each_tick(self.x_axis.range, |value, _| {
                if let Some(px) = mapper.map_x(value) {
                    ctx.draw_line(
                        Point::from_f32(px, top),
                        Point::from_f32(px, bottom),
                        1.0,
                        grid_color,
                    );
                }
            });
            scale_cache.y_scale.for_each_tick(self.y_axis.range, |value, _| {
                if let Some(py) = mapper.map_y(value) {
                    ctx.draw_line(
                        Point::from_f32(left, py),
                        Point::from_f32(right, py),
                        1.0,
                        grid_color,
                    );
                }
            });
        }

        if self.show_axes && canvas.width > 0 && canvas.height > 0 {
            scale_cache.x_scale.draw_axis(
                ctx,
                self.x_axis.range,
                canvas,
                TickAxis::Horizontal,
                axis_color,
            );
            scale_cache.y_scale.draw_axis(
                ctx,
                self.y_axis.range,
                canvas,
                TickAxis::Vertical,
                axis_color,
            );

            if !self.x_axis.label.is_empty() && layout.axis.height > 0 {
                let font_size = 11.0_f32;
                let width = measure_text_cached(
                    ctx,
                    &self.x_label_measure_cache,
                    &self.x_axis.label,
                    font_size,
                );
                let x = layout.axis.x as f32 + (layout.axis.width as f32 - width).max(0.0) * 0.5;
                let y = layout.axis.y as f32 + layout.axis.height.saturating_sub(14) as f32;
                ctx.draw_text_bold(
                    &self.x_axis.label,
                    Point::from_f32(x, y),
                    font_size,
                    label_color,
                );
            }
            if !self.y_axis.label.is_empty() {
                // The y caption is drawn vertically along the left edge, centred on the axis.
                let font_size = 11.0_f32;
                let width = ctx.measure_text(&self.y_axis.label, font_size);
                let anchor_x = canvas.x as f32 - layout.axis_gaps.left as f32 + 12.0;
                let anchor_y = canvas.y as f32 + canvas.height as f32 * 0.5 + width * 0.5;
                ctx.draw_text_rotated(
                    &self.y_axis.label,
                    Point::from_f32(anchor_x, anchor_y - font_size * 0.8),
                    -90.0,
                    font_size,
                    label_color,
                );
            }
        }

        if canvas.width > 0 && canvas.height > 0 {
            for item in &self.items {
                if item.is_visible() {
                    item.draw(&mapper, ctx);
                }
            }
        }

        if layout.legend.width > 0 && layout.legend.height > 0 && !self.legend.is_empty() {
            let inset = 6u32;
            let legend_area = Rect::new(
                layout.legend.x.saturating_add(inset as i32),
                layout.legend.y.saturating_add(inset as i32),
                layout.legend.width.saturating_sub(inset.saturating_mul(2)),
                layout.legend.height.saturating_sub(inset.saturating_mul(2)),
            );
            if legend_area.width > 0 && legend_area.height > 0 {
                // Legends are unframed: swatch plus label on the plot background.
                if let Some(item) = self.legend_item.as_ref() {
                    item.draw_in_area(ctx, bounds, legend_area);
                } else {
                    draw_legend_entries(ctx, &self.legend, legend_area);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::Interval;
    use crate::engine::svg::MemoryChartContext;

    struct PolylineItem {
        title: String,
        visible: bool,
        points: Vec<(f64, f64)>,
        color: Color,
        width: f32,
        symbols: bool,
    }

    impl PolylineItem {
        fn new(title: &str, points: Vec<(f64, f64)>, color: Color) -> Self {
            Self {
                title: title.to_string(),
                visible: true,
                points,
                color,
                width: 1.5,
                symbols: false,
            }
        }

        fn with_symbols(mut self) -> Self {
            self.symbols = true;
            self
        }
    }

    impl PlotItem for PolylineItem {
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

        fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
            if !self.visible {
                return;
            }
            if self.symbols {
                for &(x, y) in &self.points {
                    if let Some((px, py)) = mapper.map(x, y) {
                        ctx.draw_circle(Point::from_f32(px, py), 3.0, self.color);
                    }
                }
                return;
            }
            for run in mapper.split_polyline(&self.points) {
                if run.len() < 2 {
                    continue;
                }
                let points: Vec<Point> =
                    run.into_iter().map(crate::engine::mapper::to_core_point).collect();
                ctx.draw_path(&points, self.width, self.color);
            }
        }
    }

    fn sample_plot() -> Plot2D {
        let mut plot = Plot2D::new().with_title("Aggregate Plot");
        plot.set_x_axis(PlotAxis::new("X", Interval::new(0.0, 10.0)).with_tick_count(5));
        plot.set_y_axis(PlotAxis::new("Y", Interval::new(0.0, 10.0)).with_tick_count(5));
        plot.set_grid_enabled(true);

        let series_a = PolylineItem::new(
            "Signal A",
            vec![(0.0, 1.0), (2.0, 4.0), (4.0, 2.5), (6.0, 7.0), (8.0, 5.0), (10.0, 3.0)],
            Color::rgb(31, 119, 180),
        );
        let series_b = PolylineItem::new(
            "Signal B",
            vec![(0.0, 6.0), (2.0, 3.0), (4.0, 6.5), (6.0, 2.0), (8.0, 8.0), (10.0, 6.5)],
            Color::rgb(255, 127, 14),
        );
        let series_c = PolylineItem::new(
            "Signal C",
            vec![(1.0, 2.0), (3.0, 5.0), (5.0, 4.0), (7.0, 6.0), (9.0, 7.5)],
            Color::rgb(44, 160, 44),
        )
        .with_symbols();

        plot.add_item(Box::new(series_a));
        plot.add_item(Box::new(series_b));
        plot.add_item(Box::new(series_c));
        plot
    }

    /// A context that records each `measure_text` request while delegating its commands.
    struct CountingTextContext {
        inner: MemoryChartContext,
        measurements: RefCell<Vec<(String, f32)>>,
    }

    impl CountingTextContext {
        fn new() -> Self {
            Self { inner: MemoryChartContext::default(), measurements: RefCell::new(Vec::new()) }
        }

        fn measure_count(&self, text: &str, font_size: f32) -> usize {
            self.measurements
                .borrow()
                .iter()
                .filter(|(measured, size)| measured == text && *size == font_size)
                .count()
        }
    }

    impl ChartContext for CountingTextContext {
        fn draw_line(&mut self, from: Point, to: Point, width: f32, color: Color) {
            self.inner.draw_line(from, to, width, color);
        }
        fn draw_rect(&mut self, rect: Rect, color: Color) {
            self.inner.draw_rect(rect, color);
        }
        fn draw_text(&mut self, text: &str, pos: Point, font_size: f32, color: Color) {
            self.inner.draw_text(text, pos, font_size, color);
        }
        fn measure_text(&self, text: &str, font_size: f32) -> f32 {
            self.measurements.borrow_mut().push((text.to_string(), font_size));
            self.inner.measure_text(text, font_size)
        }
        fn text_line(&self, band: Rect, font_size: f32) -> Rect {
            self.inner.text_line(band, font_size)
        }
        fn draw_circle(&mut self, center: Point, radius: f32, color: Color) {
            self.inner.draw_circle(center, radius, color);
        }
        fn draw_polygon(&mut self, points: &[Point], color: Color) {
            self.inner.draw_polygon(points, color);
        }
        fn draw_path_segment(&mut self, start: Point, end: Point, width: f32, color: Color) {
            self.inner.draw_path_segment(start, end, width, color);
        }
        fn draw_arc(
            &mut self,
            center: Point,
            radius: f32,
            start_angle: f64,
            end_angle: f64,
            color: Color,
        ) {
            self.inner.draw_arc(center, radius, start_angle, end_angle, color);
        }
        fn draw_path(&mut self, points: &[Point], width: f32, color: Color) {
            self.inner.draw_path(points, width, color);
        }
        fn draw_ellipse(&mut self, center: Point, radius_x: f32, radius_y: f32, color: Color) {
            self.inner.draw_ellipse(center, radius_x, radius_y, color);
        }
        fn set_fill_color(&mut self, color: Color) {
            self.inner.set_fill_color(color);
        }
        fn set_stroke_color(&mut self, color: Color) {
            self.inner.set_stroke_color(color);
        }
    }

    #[test]
    fn title_and_x_label_widths_are_cached_until_their_text_changes() {
        let mut plot = sample_plot();
        let bounds = Rect::new(0, 0, 640, 400);
        let mut ctx = CountingTextContext::new();
        plot.draw(&mut ctx, bounds);
        // The gallery title face is 15 px bold.
        assert_eq!(ctx.measure_count("Aggregate Plot", 15.0), 1);
        assert_eq!(ctx.measure_count("X", 11.0), 1);

        plot.draw(&mut ctx, bounds);
        assert_eq!(
            ctx.measure_count("Aggregate Plot", 15.0),
            1,
            "unchanged title is not remeasured"
        );
        assert_eq!(ctx.measure_count("X", 11.0), 1, "unchanged x label is not remeasured");

        plot.set_title("Renamed Plot");
        plot.draw(&mut ctx, bounds);
        assert_eq!(ctx.measure_count("Renamed Plot", 15.0), 1);
        assert_eq!(ctx.measure_count("Aggregate Plot", 15.0), 1);

        plot.x_axis_mut().label = "Time".to_string();
        plot.draw(&mut ctx, bounds);
        assert_eq!(ctx.measure_count("Time", 11.0), 1);
        assert_eq!(ctx.measure_count("X", 11.0), 1);
    }

    #[test]
    fn aggregate_plot_composes_items_axes_grid_and_legend() {
        let mut plot = sample_plot();
        assert_eq!(plot.item_count(), 3);
        assert_eq!(plot.x_axis().label, "X");
        assert_eq!(plot.y_axis().label, "Y");
        assert!(plot.grid_enabled());
        assert_eq!(plot.legend().len(), 3);

        let layout = plot.layout(640, 400);
        assert!(layout.canvas.width > 300);
        assert!(layout.canvas.height > 200);
        assert!(layout.title.height > 0);
        assert!(layout.legend.width > 0);
        assert!(layout.axis.height > 0);

        let mut ctx = MemoryChartContext::default();
        plot.draw(&mut ctx, Rect::new(0, 0, 640, 400));
        assert!(ctx.commands.iter().any(|c| c.starts_with("text:Signal A")));
        assert!(ctx.commands.iter().filter(|c| c.starts_with("line:")).count() > 10);

        let removed = plot.remove_item("Signal B");
        assert!(removed.is_some());
        assert_eq!(plot.item_count(), 2);
        assert_eq!(plot.legend().len(), 2);
        assert!(plot.remove_item("missing").is_none());
    }

    #[test]
    fn aggregate_plot_handles_degenerate_bounds_without_panicking() {
        let plot = sample_plot();
        let mut ctx = MemoryChartContext::default();
        plot.draw(&mut ctx, Rect::new(0, 0, 0, 0));
        let _ = plot.to_svg(0, 0);

        let mut empty = Plot2D::new();
        empty.set_grid_enabled(true);
        let mut ctx = MemoryChartContext::default();
        empty.draw(&mut ctx, Rect::new(0, 0, 120, 80));
        assert!(!empty.to_svg(120, 80).is_empty());
    }

    #[test]
    fn coordinate_helpers_round_trip_and_report_ranges() {
        struct BoundsItem {
            title: String,
            visible: bool,
            bounds: Option<(f64, f64, f64, f64)>,
        }
        impl PlotItem for BoundsItem {
            fn title(&self) -> &str {
                &self.title
            }
            fn is_visible(&self) -> bool {
                self.visible
            }
            fn set_visible(&mut self, visible: bool) {
                self.visible = visible;
            }
            fn bounding_rect(&self) -> Option<(f64, f64, f64, f64)> {
                self.bounds
            }
            fn draw(&self, _: &PointMapper, _: &mut dyn ChartContext) {}
        }

        let mut plot = Plot2D::new().with_title("transform");
        plot.set_x_axis(PlotAxis::new("x", Interval::new(-10.0, 10.0)));
        plot.set_y_axis(PlotAxis::new("y", Interval::new(0.0, 100.0)));
        plot.add_item(Box::new(BoundsItem {
            title: "a".into(),
            visible: true,
            bounds: Some((0.0, 10.0, 5.0, 20.0)),
        }));
        plot.add_item(Box::new(BoundsItem {
            title: "b".into(),
            visible: true,
            bounds: Some((-2.0, 5.0, 4.0, 30.0)),
        }));
        plot.add_item(Box::new(BoundsItem {
            title: "hidden".into(),
            visible: false,
            bounds: Some((100.0, 100.0, 1.0, 1.0)),
        }));
        plot.add_item(Box::new(BoundsItem { title: "none".into(), visible: true, bounds: None }));

        let (px, py) = plot.data_to_screen(400, 300, 0.0, 50.0).expect("mapped");
        let (x, y) = plot.screen_to_data(400, 300, px, py).expect("inverse");
        assert!((x - 0.0).abs() < 1e-3);
        assert!((y - 50.0).abs() < 1e-3);
        assert!(plot.data_to_screen(400, 300, f64::NAN, 0.0).is_none());
        assert!(plot.screen_to_data(0, 0, 0.0, 0.0).is_none());

        let (x_range, y_range) = plot.visible_data_range(400, 300);
        assert_eq!(x_range, Interval::new(-10.0, 10.0));
        assert_eq!(y_range, Interval::new(0.0, 100.0));

        let (dx, dy) = plot.one_pixel_offset(400, 300).expect("pixel offset");
        assert!(dx > 0.0 && dy > 0.0);
        assert!(plot.one_pixel_offset(0, 300).is_none());

        let bounds = plot.total_data_range(true).expect("union");
        assert_eq!(bounds, (-2.0, 5.0, 7.0, 30.0));
        let all = plot.total_data_range(false).expect("union incl hidden");
        assert_eq!(all, (-2.0, 5.0, 103.0, 96.0));
    }

    #[test]
    #[cfg(device_profile)]
    fn aggregate_plot_svg_matches_snapshot() {
        let plot = sample_plot();
        let svg = plot.to_svg(640, 400);
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/snapshots/plots/plot2d_aggregate.svg");
        if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
            std::fs::write(&path, &svg).expect("write plot2d snapshot");
        }
        let snapshot = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("cannot read snapshot {}: {error}", path.display()));
        assert_eq!(svg, snapshot, "plot2d SVG drifted from {}", path.display());
    }
}
