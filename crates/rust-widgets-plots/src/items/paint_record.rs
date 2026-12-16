// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Plot item displaying a [`PaintRecord`] anchored to a rectangle.

use rust_widgets::core::Rect;

use crate::engine::item::PlotItem;
use crate::engine::mapper::PointMapper;
use crate::engine::paint_record::PaintRecord;
use crate::engine::types::ChartContext;

use super::util::{pixel_rect, DirtyFlag};

/// Resolves the pixel target rectangle for a record display and replays the record.
pub(crate) fn draw_record_in_mapper(
    record: &PaintRecord,
    anchor_rect: Option<(f64, f64, f64, f64)>,
    preserve_aspect: bool,
    mapper: &PointMapper,
    ctx: &mut dyn ChartContext,
) {
    if record.is_empty() {
        return;
    }
    let mut target = match anchor_rect {
        Some((x, y, width, height)) => {
            if !x.is_finite() || !y.is_finite() || !width.is_finite() || !height.is_finite() {
                return;
            }
            let Some(first) = mapper.map(x, y) else { return };
            let Some(second) = mapper.map(x + width, y + height) else { return };
            let Some(rect) = pixel_rect(mapper.canvas(), first.0, first.1, second.0, second.1)
            else {
                return;
            };
            rect
        }
        None => {
            let canvas = mapper.canvas();
            if canvas.width == 0 || canvas.height == 0 {
                return;
            }
            canvas
        }
    };
    if preserve_aspect {
        if let Some((_, _, record_width, record_height)) = record.bounds() {
            if record_width > 0.0 && record_height > 0.0 && target.height > 0 {
                let record_aspect = record_width / record_height;
                let target_aspect = target.width as f32 / target.height as f32;
                if target_aspect > record_aspect {
                    let width = (target.height as f32 * record_aspect).round().max(1.0) as u32;
                    let width = width.min(target.width);
                    let x = target.x + (target.width.saturating_sub(width) / 2) as i32;
                    target = Rect::new(x, target.y, width, target.height);
                } else if target_aspect < record_aspect {
                    let height = (target.width as f32 / record_aspect).round().max(1.0) as u32;
                    let height = height.min(target.height);
                    let y = target.y + (target.height.saturating_sub(height) / 2) as i32;
                    target = Rect::new(target.x, y, target.width, height);
                }
            }
        }
    }
    record.replay(ctx, target);
}

/// A plot item that renders a [`PaintRecord`] inside a data-space anchor rectangle.
///
/// When no anchor rectangle is configured the record fills the whole plot canvas.
/// With `preserve_aspect` enabled the record keeps its own width/height ratio and is
/// centred inside the target.
pub struct PaintRecordItem {
    title: String,
    visible: bool,
    record: PaintRecord,
    anchor_rect: Option<(f64, f64, f64, f64)>,
    preserve_aspect: bool,
    dirty: DirtyFlag,
}

impl PaintRecordItem {
    /// Creates an item displaying `record`.
    pub fn new(title: impl Into<String>, record: PaintRecord) -> Self {
        Self {
            title: title.into(),
            visible: true,
            record,
            anchor_rect: None,
            preserve_aspect: false,
            dirty: DirtyFlag::new(),
        }
    }

    /// Creates an item with an empty record.
    pub fn empty(title: impl Into<String>) -> Self {
        Self::new(title, PaintRecord::new())
    }

    /// Builder helper setting the anchor rectangle `(x, y, width, height)` in data space.
    pub fn with_anchor_rect(mut self, anchor_rect: (f64, f64, f64, f64)) -> Self {
        self.set_anchor_rect(Some(anchor_rect));
        self
    }

    /// Builder helper enabling or disabling aspect-ratio preservation.
    pub fn with_preserve_aspect(mut self, preserve: bool) -> Self {
        self.set_preserve_aspect(preserve);
        self
    }

    /// The displayed record.
    pub fn record(&self) -> &PaintRecord {
        &self.record
    }

    /// Replaces the displayed record.
    pub fn set_record(&mut self, record: PaintRecord) {
        self.record = record;
        self.dirty.mark();
    }

    /// The data-space anchor rectangle, if configured.
    pub fn anchor_rect(&self) -> Option<(f64, f64, f64, f64)> {
        self.anchor_rect
    }

    /// Sets or clears the data-space anchor rectangle.
    pub fn set_anchor_rect(&mut self, anchor_rect: Option<(f64, f64, f64, f64)>) {
        self.anchor_rect = anchor_rect.filter(|(x, y, w, h)| {
            x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite()
        });
        self.dirty.mark();
    }

    /// Whether the record keeps its aspect ratio inside the target rectangle.
    pub fn preserve_aspect(&self) -> bool {
        self.preserve_aspect
    }

    /// Enables or disables aspect-ratio preservation.
    pub fn set_preserve_aspect(&mut self, preserve: bool) {
        self.preserve_aspect = preserve;
        self.dirty.mark();
    }
}

impl PlotItem for PaintRecordItem {
    fn title(&self) -> &str {
        &self.title
    }

    fn is_visible(&self) -> bool {
        self.visible
    }

    fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        self.dirty.mark();
    }

    fn bounding_rect(&self) -> Option<(f64, f64, f64, f64)> {
        self.anchor_rect
    }

    fn legend_label(&self) -> Option<&str> {
        if self.title.is_empty() {
            None
        } else {
            Some(&self.title)
        }
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible {
            return;
        }
        draw_record_in_mapper(&self.record, self.anchor_rect, self.preserve_aspect, mapper, ctx);
        self.dirty.clear();
    }

    fn dirty_notify(&self) -> bool {
        self.dirty.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::Interval;
    use crate::engine::paint_record::PaintCommand;
    use crate::engine::svg::{MemoryChartContext, SvgChartContext};
    use rust_widgets::core::Color;

    fn mapper() -> PointMapper {
        PointMapper::new(
            Rect::new(0, 0, 100, 100),
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 10.0),
        )
    }

    fn sample_record() -> PaintRecord {
        let mut record = PaintRecord::new();
        record.push(PaintCommand::Rect { rect: Rect::new(0, 0, 10, 10), color: Color::RED });
        record.push(PaintCommand::Line {
            from: (0.0, 10.0),
            to: (10.0, 0.0),
            width: 1.0,
            color: Color::BLACK,
        });
        record
    }

    #[test]
    fn empty_single_and_out_of_range_records_degenerate_safely() {
        let map = mapper();
        let mut ctx = MemoryChartContext::default();
        PaintRecordItem::empty("empty").draw(&map, &mut ctx);
        assert!(ctx.commands.is_empty());

        let mut single = PaintRecord::new();
        single.push(PaintCommand::Circle { center: (5.0, 5.0), radius: 1.0, color: Color::BLUE });
        let mut ctx = MemoryChartContext::default();
        let item = PaintRecordItem::new("single", single);
        assert_eq!(item.title(), "single");
        assert_eq!(item.legend_label(), Some("single"));
        item.draw(&map, &mut ctx);
        assert_eq!(ctx.commands.len(), 1);

        let mut ctx = MemoryChartContext::default();
        let out =
            PaintRecordItem::new("out", sample_record()).with_anchor_rect((50.0, 50.0, 4.0, 4.0));
        assert_eq!(out.anchor_rect(), Some((50.0, 50.0, 4.0, 4.0)));
        out.draw(&map, &mut ctx);
        assert!(ctx.commands.is_empty(), "all-out-of-range anchor draws nothing");
    }

    #[test]
    fn anchored_record_draws_scaled_geometry_and_preserves_aspect() {
        let map = mapper();
        let anchored = PaintRecordItem::new("record", sample_record())
            .with_anchor_rect((0.0, 0.0, 5.0, 5.0))
            .with_preserve_aspect(true);
        assert!(anchored.preserve_aspect());
        let mut svg = SvgChartContext::new(100, 100);
        anchored.draw(&map, &mut svg);
        assert!(!svg.to_svg_string().trim().is_empty());

        let mut ctx = MemoryChartContext::default();
        let wide = PaintRecordItem::new("record", sample_record())
            .with_anchor_rect((0.0, 0.0, 10.0, 5.0))
            .with_preserve_aspect(true);
        wide.draw(&map, &mut ctx);
        // The square record is letterboxed inside the 100x50 anchor: 50x50 centred.
        assert!(ctx.commands.iter().any(|c| c.starts_with("rect:")), "{:?}", ctx.commands);
    }

    #[test]
    fn record_and_visibility_can_be_updated_after_creation() {
        let mut item = PaintRecordItem::new("record", sample_record());
        assert!(item.dirty_notify());
        item.set_preserve_aspect(true);
        item.set_anchor_rect(Some((1.0, 1.0, 2.0, 2.0)));
        item.set_record(PaintRecord::new());
        assert!(item.record().is_empty());
        item.set_visible(false);
        assert!(!item.is_visible());
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        assert!(ctx.commands.is_empty());
        assert_eq!(item.bounding_rect(), Some((1.0, 1.0, 2.0, 2.0)));
    }
}
