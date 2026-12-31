// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! W9-19: repeated `CurveItem` draws reuse cached fitted geometry and allocate nothing.
//!
//! The measurement is an allocation count over a steady-state window after a warm-up,
//! mirroring `tests/chart_allocations.rs`. One test per binary keeps the counting window
//! exclusive: the allocator counts every thread while the flag is set, and the harness runs
//! tests in parallel.

#![cfg(all(device_profile, feature = "charts"))]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

struct CountingAllocator;

static COUNTING: AtomicBool = AtomicBool::new(false);
static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

// SAFETY: Every operation delegates to `System` with the original layout and pointer.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING.load(Ordering::Relaxed) {
            ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: `layout` is supplied by the allocator caller and passed through unchanged.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` and `layout` are supplied by the allocator caller and passed through.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if COUNTING.load(Ordering::Relaxed) {
            ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: The old pointer/layout and requested size are passed through unchanged.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

/// Counts the allocations made while `draw` runs `steps` times.
fn allocations_for(steps: usize, mut draw: impl FnMut(usize)) -> usize {
    ALLOCATIONS.store(0, Ordering::Relaxed);
    COUNTING.store(true, Ordering::Relaxed);
    for step in 0..steps {
        draw(step);
    }
    COUNTING.store(false, Ordering::Relaxed);
    ALLOCATIONS.load(Ordering::Relaxed)
}

/// A chart context that records nothing, so the harness measures the item's own allocations.
struct NoopContext;

impl rust_widgets_plots::engine::types::ChartContext for NoopContext {
    fn draw_line(
        &mut self,
        _from: rust_widgets::core::Point,
        _to: rust_widgets::core::Point,
        _width: f32,
        _color: rust_widgets::core::Color,
    ) {
    }
    fn draw_rect(&mut self, _rect: rust_widgets::core::Rect, _color: rust_widgets::core::Color) {}
    fn draw_text(
        &mut self,
        _text: &str,
        _pos: rust_widgets::core::Point,
        _font_size: f32,
        _color: rust_widgets::core::Color,
    ) {
    }
    fn text_line(
        &self,
        band: rust_widgets::core::Rect,
        _font_size: f32,
    ) -> rust_widgets::core::Rect {
        band
    }
    fn draw_circle(
        &mut self,
        _center: rust_widgets::core::Point,
        _radius: f32,
        _color: rust_widgets::core::Color,
    ) {
    }
    fn draw_polygon(
        &mut self,
        _points: &[rust_widgets::core::Point],
        _color: rust_widgets::core::Color,
    ) {
    }
    fn draw_path_segment(
        &mut self,
        _start: rust_widgets::core::Point,
        _end: rust_widgets::core::Point,
        _width: f32,
        _color: rust_widgets::core::Color,
    ) {
    }
    fn draw_arc(
        &mut self,
        _center: rust_widgets::core::Point,
        _radius: f32,
        _start_angle: f64,
        _end_angle: f64,
        _color: rust_widgets::core::Color,
    ) {
    }
    fn draw_path(
        &mut self,
        _points: &[rust_widgets::core::Point],
        _width: f32,
        _color: rust_widgets::core::Color,
    ) {
    }
    fn draw_ellipse(
        &mut self,
        _center: rust_widgets::core::Point,
        _radius_x: f32,
        _radius_y: f32,
        _color: rust_widgets::core::Color,
    ) {
    }
    fn set_fill_color(&mut self, _color: rust_widgets::core::Color) {}
    fn set_stroke_color(&mut self, _color: rust_widgets::core::Color) {}
}

#[test]
fn a_repainted_curve_item_allocates_nothing_once_its_cache_is_warm() {
    use rust_widgets::core::{Color, Rect};
    use rust_widgets_plots::base::Interval;
    use rust_widgets_plots::engine::item::PlotItem;
    use rust_widgets_plots::engine::mapper::PointMapper;
    use rust_widgets_plots::items::{CurveItem, CurveStyle};

    const POINTS: usize = 366;
    const WARM_UP: usize = 2;
    const STEPS: usize = 8;

    let points: Vec<(f64, f64)> = (0..POINTS)
        .map(|index| {
            let x = index as f64;
            let y = 10.0 + (x * 0.1).sin() * 4.0 + (x * 0.03).cos() * 2.0;
            (x, y)
        })
        .collect();
    let mapper = PointMapper::new(
        Rect::new(0, 0, 320, 200),
        Interval::new(0.0, POINTS as f64),
        Interval::new(0.0, 25.0),
    );
    let mut context = NoopContext;

    // Filled line path: fitted segments + baseline fill polygon + clipped line runs.
    let line = CurveItem::new("curve", points.clone())
        .with_style(CurveStyle::Lines)
        .with_color(Color::rgb(31, 119, 180))
        .with_baseline(0.0);
    for _ in 0..WARM_UP {
        line.draw(&mapper, &mut context);
    }
    let line_allocations = allocations_for(STEPS, |_| line.draw(&mapper, &mut context));
    assert_eq!(
        line_allocations, 0,
        "a cached filled curve must allocate nothing across {STEPS} repaints; saw \
         {line_allocations}"
    );

    // Closed-loop path: cached ring polygon plus line runs.
    let ring = CurveItem::new("ring", points)
        .with_style(CurveStyle::ClosedLoop)
        .with_color(Color::rgb(255, 127, 14));
    for _ in 0..WARM_UP {
        ring.draw(&mapper, &mut context);
    }
    let ring_allocations = allocations_for(STEPS, |_| ring.draw(&mapper, &mut context));
    assert_eq!(
        ring_allocations, 0,
        "a cached closed-loop curve must allocate nothing across {STEPS} repaints; saw \
         {ring_allocations}"
    );
}
