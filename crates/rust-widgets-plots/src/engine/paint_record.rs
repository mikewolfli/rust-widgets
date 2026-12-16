// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Paint command recording and replay.
//!
//! [`PaintRecord`] stores a resolution-independent list of simple drawing commands
//! (lines, rectangles, circles, polygons and text) together with their bounding
//! box. Replaying a record maps its recorded coordinate space onto a target
//! rectangle, so the same record can be displayed at any size.

use core::cell::RefCell;

use rust_widgets::core::{Color, Point, Rect};

use crate::engine::types::ChartContext;

thread_local! {
    /// Scratch vertex buffer reused across polygon replays.
    ///
    /// A record may contain many polygons and is replayed every frame, so mapping each ring
    /// into a fresh `Vec<Point>` used to allocate once per polygon per frame. One thread-local
    /// buffer keeps the steady state allocation-free.
    static POLYGON_SCRATCH: RefCell<Vec<Point>> = const { RefCell::new(Vec::new()) };
}

/// One drawable command stored in a [`PaintRecord`].
#[derive(Debug, Clone, PartialEq)]
pub enum PaintCommand {
    /// A stroked line segment.
    Line {
        /// Start point in record coordinates.
        from: (f32, f32),
        /// End point in record coordinates.
        to: (f32, f32),
        /// Stroke width.
        width: f32,
        /// Stroke colour.
        color: Color,
    },
    /// A filled rectangle.
    Rect {
        /// Rectangle in record coordinates.
        rect: Rect,
        /// Fill colour.
        color: Color,
    },
    /// A filled circle.
    Circle {
        /// Centre in record coordinates.
        center: (f32, f32),
        /// Radius in record coordinates.
        radius: f32,
        /// Fill colour.
        color: Color,
    },
    /// A filled polygon ring.
    Polygon {
        /// Vertex ring in record coordinates.
        points: Vec<(f32, f32)>,
        /// Fill colour.
        color: Color,
    },
    /// A text run drawn with its glyph box top-left at `pos`.
    Text {
        /// Text content.
        text: String,
        /// Top-left glyph box position in record coordinates.
        pos: (f32, f32),
        /// Font size in record units.
        font_size: f32,
        /// Text colour.
        color: Color,
    },
}

fn finite_point(point: (f32, f32)) -> bool {
    point.0.is_finite() && point.1.is_finite()
}

impl PaintCommand {
    /// Whether every coordinate and size in this command is finite.
    ///
    /// Non-finite commands are rejected by [`PaintRecord::push`] and skipped on replay.
    pub fn is_finite(&self) -> bool {
        match self {
            Self::Line { from, to, width, .. } => {
                finite_point(*from) && finite_point(*to) && width.is_finite() && *width > 0.0
            }
            Self::Rect { rect, .. } => {
                rect.width > 0 && rect.height > 0 && rect.x.checked_add(rect.width as i32).is_some()
            }
            Self::Circle { center, radius, .. } => {
                finite_point(*center) && radius.is_finite() && *radius > 0.0
            }
            Self::Polygon { points, .. } => {
                points.len() >= 3 && points.iter().all(|point| finite_point(*point))
            }
            Self::Text { pos, font_size, .. } => {
                finite_point(*pos) && font_size.is_finite() && *font_size > 0.0
            }
        }
    }

    /// Bounding box `(x, y, width, height)` of this command, or `None` when degenerate.
    fn bounds(&self) -> Option<(f32, f32, f32, f32)> {
        if !self.is_finite() {
            return None;
        }
        match self {
            Self::Line { from, to, .. } => {
                let min_x = from.0.min(to.0);
                let min_y = from.1.min(to.1);
                let max_x = from.0.max(to.0);
                let max_y = from.1.max(to.1);
                Some((min_x, min_y, max_x - min_x, max_y - min_y))
            }
            Self::Rect { rect, .. } => {
                Some((rect.x as f32, rect.y as f32, rect.width as f32, rect.height as f32))
            }
            Self::Circle { center, radius, .. } => {
                Some((center.0 - radius, center.1 - radius, radius * 2.0, radius * 2.0))
            }
            Self::Polygon { points, .. } => {
                let mut min_x = f32::INFINITY;
                let mut min_y = f32::INFINITY;
                let mut max_x = f32::NEG_INFINITY;
                let mut max_y = f32::NEG_INFINITY;
                for (x, y) in points {
                    min_x = min_x.min(*x);
                    min_y = min_y.min(*y);
                    max_x = max_x.max(*x);
                    max_y = max_y.max(*y);
                }
                Some((min_x, min_y, max_x - min_x, max_y - min_y))
            }
            Self::Text { text, pos, font_size, .. } => {
                let width = text.chars().count() as f32 * font_size * 0.6;
                let height = font_size * 1.2;
                Some((pos.0, pos.1, width.max(1.0), height))
            }
        }
    }
}

/// A recorded list of [`PaintCommand`]s with a cached bounding box.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PaintRecord {
    commands: Vec<PaintCommand>,
    bounds: Option<(f32, f32, f32, f32)>,
}

impl PaintRecord {
    /// Creates an empty record.
    pub fn new() -> Self {
        Self::default()
    }

    /// Builds a record from commands, silently dropping non-finite ones.
    pub fn from_commands(commands: Vec<PaintCommand>) -> Self {
        let mut record = Self::new();
        for command in commands {
            record.push(command);
        }
        record
    }

    /// Appends a command, updating the bounding box.
    ///
    /// Returns `false` when the command is degenerate or non-finite (it is not stored).
    pub fn push(&mut self, command: PaintCommand) -> bool {
        let Some(bounds) = command.bounds() else {
            return false;
        };
        self.commands.push(command);
        self.bounds = Some(match self.bounds {
            Some(current) => merge_bounds(current, bounds),
            None => bounds,
        });
        true
    }

    /// The recorded commands in insertion order.
    pub fn commands(&self) -> &[PaintCommand] {
        &self.commands
    }

    /// Number of recorded commands.
    pub fn len(&self) -> usize {
        self.commands.len()
    }

    /// Whether no command is recorded.
    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }

    /// Removes all commands and clears the bounds.
    pub fn clear(&mut self) {
        self.commands.clear();
        self.bounds = None;
    }

    /// Bounding box `(x, y, width, height)` of all commands, or `None` when empty.
    pub fn bounds(&self) -> Option<(f32, f32, f32, f32)> {
        self.bounds
    }

    /// Replays all commands into `ctx`, mapping the record bounds onto `target`.
    ///
    /// The two axes scale independently from the record bounding box to `target`.
    /// Radii and font sizes scale by the smaller positive axis factor, so circles stay
    /// round and text keeps its aspect. Empty records, zero-sized targets and
    /// non-finite commands draw nothing.
    pub fn replay(&self, ctx: &mut dyn ChartContext, target: Rect) {
        if self.commands.is_empty() || target.width == 0 || target.height == 0 {
            return;
        }
        let Some(bounds) = self.bounds else {
            return;
        };
        let (source_x, source_y, source_w, source_h) = bounds;
        let scale_x = if source_w > 0.0 { target.width as f32 / source_w } else { 0.0 };
        let scale_y = if source_h > 0.0 { target.height as f32 / source_h } else { 0.0 };
        let uniform = if scale_x > 0.0 && scale_y > 0.0 {
            scale_x.min(scale_y)
        } else if scale_x > 0.0 {
            scale_x
        } else if scale_y > 0.0 {
            scale_y
        } else {
            1.0
        };
        let map_point = |point: (f32, f32)| -> (f32, f32) {
            (
                target.x as f32 + (point.0 - source_x) * scale_x,
                target.y as f32 + (point.1 - source_y) * scale_y,
            )
        };
        for command in &self.commands {
            if !command.is_finite() {
                continue;
            }
            match command {
                PaintCommand::Line { from, to, width, color } => {
                    let from = map_point(*from);
                    let to = map_point(*to);
                    ctx.draw_line(
                        Point::from_f32(from.0, from.1),
                        Point::from_f32(to.0, to.1),
                        (width * uniform).max(0.1),
                        *color,
                    );
                }
                PaintCommand::Rect { rect, color } => {
                    let x0 = target.x as f32 + (rect.x as f32 - source_x) * scale_x;
                    let y0 = target.y as f32 + (rect.y as f32 - source_y) * scale_y;
                    let x1 = x0 + rect.width as f32 * scale_x;
                    let y1 = y0 + rect.height as f32 * scale_y;
                    let left = x0.min(x1).round() as i32;
                    let top = y0.min(y1).round() as i32;
                    let right = x0.max(x1).round() as i32;
                    let bottom = y0.max(y1).round() as i32;
                    ctx.draw_rect(
                        Rect::new(
                            left,
                            top,
                            (right - left).max(1) as u32,
                            (bottom - top).max(1) as u32,
                        ),
                        *color,
                    );
                }
                PaintCommand::Circle { center, radius, color } => {
                    let center = map_point(*center);
                    let radius = (radius * uniform).max(0.1);
                    ctx.draw_circle(Point::from_f32(center.0, center.1), radius, *color);
                }
                PaintCommand::Polygon { points, color } => {
                    POLYGON_SCRATCH.with(|scratch| {
                        let mut mapped = scratch.borrow_mut();
                        mapped.clear();
                        mapped.extend(points.iter().map(|point| {
                            let point = map_point(*point);
                            Point::from_f32(point.0, point.1)
                        }));
                        ctx.draw_polygon(mapped.as_slice(), *color);
                    });
                }
                PaintCommand::Text { text, pos, font_size, color } => {
                    let pos = map_point(*pos);
                    ctx.draw_text(
                        text,
                        Point::from_f32(pos.0, pos.1),
                        (font_size * uniform).max(0.1),
                        *color,
                    );
                }
            }
        }
    }
}

fn merge_bounds(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
    let min_x = a.0.min(b.0);
    let min_y = a.1.min(b.1);
    let max_x = (a.0 + a.2).max(b.0 + b.2);
    let max_y = (a.1 + a.3).max(b.1 + b.3);
    (min_x, min_y, max_x - min_x, max_y - min_y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::svg::MemoryChartContext;

    fn record_sample() -> PaintRecord {
        let mut record = PaintRecord::new();
        assert!(record.push(PaintCommand::Line {
            from: (0.0, 0.0),
            to: (10.0, 10.0),
            width: 2.0,
            color: Color::BLACK,
        }));
        record
    }

    #[test]
    fn replay_maps_record_bounds_onto_the_target() {
        let record = record_sample();
        assert_eq!(record.bounds(), Some((0.0, 0.0, 10.0, 10.0)));
        let mut ctx = MemoryChartContext::default();
        record.replay(&mut ctx, Rect::new(0, 0, 100, 100));
        assert_eq!(ctx.commands.len(), 1);
        assert!(ctx.commands[0].starts_with("line:0,0->100,100:"), "{:?}", ctx.commands);

        let mut ctx = MemoryChartContext::default();
        record.replay(&mut ctx, Rect::new(10, 20, 50, 50));
        assert!(ctx.commands[0].starts_with("line:10,20->60,70:"), "{:?}", ctx.commands);
    }

    #[test]
    fn replay_draws_every_command_kind_with_scaled_geometry() {
        let mut record = PaintRecord::new();
        record.push(PaintCommand::Line {
            from: (0.0, 0.0),
            to: (10.0, 10.0),
            width: 2.0,
            color: Color::BLACK,
        });
        record.push(PaintCommand::Rect { rect: Rect::new(0, 0, 10, 10), color: Color::RED });
        record.push(PaintCommand::Circle { center: (5.0, 5.0), radius: 5.0, color: Color::BLUE });
        record.push(PaintCommand::Polygon {
            points: vec![(0.0, 0.0), (10.0, 0.0), (5.0, 10.0)],
            color: Color::GREEN,
        });
        record.push(PaintCommand::Text {
            text: "hi".to_string(),
            pos: (1.0, 1.0),
            font_size: 4.0,
            color: Color::BLACK,
        });
        assert_eq!(record.len(), 5);
        let mut ctx = MemoryChartContext::default();
        record.replay(&mut ctx, Rect::new(0, 0, 100, 100));
        assert_eq!(ctx.commands.len(), 5);
        assert!(ctx.commands.iter().any(|c| c.starts_with("rect:")), "{:?}", ctx.commands);
        assert!(ctx.commands.iter().any(|c| c.starts_with("circle:")), "{:?}", ctx.commands);
        assert!(ctx.commands.iter().any(|c| c.starts_with("polygon:")), "{:?}", ctx.commands);
        assert!(ctx.commands.iter().any(|c| c.starts_with("text:hi@")), "{:?}", ctx.commands);
    }

    #[test]
    fn degenerate_records_and_unknown_commands_are_ignored() {
        let empty = PaintRecord::new();
        assert!(empty.is_empty());
        assert_eq!(empty.bounds(), None);
        let mut ctx = MemoryChartContext::default();
        empty.replay(&mut ctx, Rect::new(0, 0, 100, 100));
        assert!(ctx.commands.is_empty());

        let mut record = PaintRecord::new();
        assert!(!record.push(PaintCommand::Line {
            from: (f32::NAN, 0.0),
            to: (1.0, 1.0),
            width: 1.0,
            color: Color::BLACK,
        }));
        assert!(!record.push(PaintCommand::Circle {
            center: (0.0, 0.0),
            radius: 0.0,
            color: Color::BLACK,
        }));
        assert!(!record.push(PaintCommand::Polygon {
            points: vec![(0.0, 0.0), (1.0, 1.0)],
            color: Color::BLACK,
        }));
        assert!(!record.push(PaintCommand::Text {
            text: "x".to_string(),
            pos: (0.0, 0.0),
            font_size: 0.0,
            color: Color::BLACK,
        }));
        assert!(record.is_empty());

        let sample = record_sample();
        sample.replay(&mut ctx, Rect::new(0, 0, 0, 0));
        assert!(ctx.commands.is_empty());
        sample.replay(&mut ctx, Rect::new(0, 0, 100, 100));
        assert_eq!(ctx.commands.len(), 1);
        record.clear();
        assert!(record.is_empty());
    }
}
