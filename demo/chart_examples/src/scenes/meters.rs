// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Dials and compass example: six meter controls composed on one surface.

use rust_widgets::core::{Color, Rect, Size};
use rust_widgets::event::{Event, EventHandler};
use rust_widgets::render::RenderContext;
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};
use rust_widgets_plots::meter::{CompassRose, Dial, Gauge, GaugeNeedleStyle, GaugeZone, RoseStyle};

/// Gap between meter cells in logical pixels.
const GAP: i32 = 16;

fn child_rects(geometry: Rect) -> [Rect; 6] {
    let width = geometry.width as i32;
    let height = geometry.height as i32;
    let cell_w = ((width - GAP * 2) / 3).max(1);
    let cell_h = ((height - GAP) / 2).max(1);
    let mut rects = [Rect::new(0, 0, 1, 1); 6];
    for (index, slot) in rects.iter_mut().enumerate() {
        let column = (index % 3) as i32;
        let row = (index / 3) as i32;
        let x = geometry.x + column * (cell_w + GAP);
        let y = geometry.y + row * (cell_h + GAP);
        *slot = Rect::new(x, y, cell_w as u32, cell_h as u32);
    }
    rects
}

fn pointer_position(event: &Event) -> Option<rust_widgets::core::Point> {
    match event {
        Event::MousePress { pos, .. }
        | Event::MouseRelease { pos, .. }
        | Event::MouseMove { pos, .. }
        | Event::MouseDoubleClick { pos, .. }
        | Event::PointerPress { pos, .. }
        | Event::PointerRelease { pos, .. }
        | Event::PointerMove { pos, .. } => Some(*pos),
        _ => None,
    }
}

/// Three compass roses, two dials and a gauge arranged in a 3x2 grid.
pub struct DialsCompass {
    base: BaseWidget,
    rose: CompassRose,
    fan: CompassRose,
    rose_fine: CompassRose,
    dial: Dial,
    dial_wrap: Dial,
    gauge: Gauge,
}

/// Scene builder for the composed meter board.
pub fn build_dials_compass(rect: Rect) -> Box<dyn Widget> {
    Box::new(DialsCompass::new(rect))
}

impl DialsCompass {
    /// Creates the composed meter board occupying `geometry`.
    pub fn new(geometry: Rect) -> Self {
        let rects = child_rects(geometry);
        let mut rose = CompassRose::new(rects[0]);
        rose.set_rays(8);
        rose.set_heading(0.0);

        let mut fan = CompassRose::new(rects[1]);
        fan.set_rose_style(RoseStyle::Fan);
        fan.set_rays(4);
        fan.set_heading(45.0);

        let mut rose_fine = CompassRose::new(rects[2]);
        rose_fine.set_rays(12);
        rose_fine.set_heading(300.0);
        rose_fine.set_size_ratio(0.8);

        let mut dial = Dial::new(rects[3]);
        dial.set_range(0, 100);
        dial.set_value(68);
        dial.set_notches_visible(true);

        let mut dial_wrap = Dial::new(rects[4]);
        dial_wrap.set_range(-180, 180);
        dial_wrap.set_value(-45);
        dial_wrap.set_notches_visible(true);
        dial_wrap.set_wrapping(true);

        let mut gauge = Gauge::new(rects[5]);
        gauge.set_value(72.0);
        gauge.set_needle_style(GaugeNeedleStyle::Triangle);
        gauge.set_tick_count(10);
        gauge.set_zones(vec![
            GaugeZone::new(0.0, 50.0, Color::rgb(80, 180, 120)),
            GaugeZone::new(50.0, 80.0, Color::rgb(240, 190, 70)),
            GaugeZone::new(80.0, 100.0, Color::rgb(220, 80, 70)),
        ]);

        Self {
            base: BaseWidget::new(WidgetKind::Panel, geometry, "DialsCompass"),
            rose,
            fan,
            rose_fine,
            dial,
            dial_wrap,
            gauge,
        }
    }

    fn update_geometry(&mut self, rects: &[Rect; 6]) {
        self.rose.set_geometry(rects[0]);
        self.fan.set_geometry(rects[1]);
        self.rose_fine.set_geometry(rects[2]);
        self.dial.set_geometry(rects[3]);
        self.dial_wrap.set_geometry(rects[4]);
        self.gauge.set_geometry(rects[5]);
    }
}

impl Widget for DialsCompass {
    fn base(&self) -> &BaseWidget {
        &self.base
    }

    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn size_hint(&self) -> Size {
        Size::new(640, 420)
    }

    fn accessible_name(&self) -> String {
        "Dials and Compass".to_string()
    }

    rust_widgets::impl_draw_bridge!();
}

impl EventHandler for DialsCompass {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        let rects = child_rects(self.base.geometry());
        self.update_geometry(&rects);
        if let Some(pos) = pointer_position(event) {
            if rects[0].contains_point(pos) {
                self.rose.handle_event(event);
            }
            if rects[1].contains_point(pos) {
                self.fan.handle_event(event);
            }
            if rects[2].contains_point(pos) {
                self.rose_fine.handle_event(event);
            }
            if rects[3].contains_point(pos) {
                self.dial.handle_event(event);
            }
            if rects[4].contains_point(pos) {
                self.dial_wrap.handle_event(event);
            }
            if rects[5].contains_point(pos) {
                self.gauge.handle_event(event);
            }
        } else if matches!(event, Event::MouseLeave { .. }) {
            self.rose.handle_event(event);
            self.fan.handle_event(event);
            self.rose_fine.handle_event(event);
            self.dial.handle_event(event);
            self.dial_wrap.handle_event(event);
            self.gauge.handle_event(event);
        }
    }
}

impl Draw for DialsCompass {
    fn draw(&mut self, context: &mut RenderContext) {
        let geometry = self.base.geometry();
        if geometry.width == 0 || geometry.height == 0 {
            return;
        }
        let rects = child_rects(geometry);
        self.update_geometry(&rects);
        self.rose.draw(context);
        self.fan.draw(context);
        self.rose_fine.draw(context);
        self.dial.draw(context);
        self.dial_wrap.draw(context);
        self.gauge.draw(context);
    }
}
