// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Dials and compass example: six meter controls composed on one surface.

use rust_widgets::core::{Color, Rect, Size};
use rust_widgets::style::WidgetStyle;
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
        let light = rust_widgets::style::palette_shared()
            .map(|colors| colors.background.relative_luminance() > 0.5)
            .unwrap_or(true);
        let (gray_face, gray_ink, gray_border) = if light {
            (Color::rgb(196, 196, 196), Color::rgb(45, 45, 45), Color::rgb(115, 115, 115))
        } else {
            (Color::rgb(66, 66, 66), Color::rgb(232, 232, 232), Color::rgb(150, 150, 150))
        };
        let (blue_face, blue_ink, blue_border) = if light {
            (Color::rgb(20, 40, 150), Color::rgb(248, 248, 248), Color::rgb(120, 130, 160))
        } else {
            (Color::rgb(12, 26, 92), Color::rgb(238, 240, 255), Color::rgb(140, 155, 195))
        };
        let (dial_face, dial_ink, dial_border) = if light {
            (Color::rgb(18, 52, 190), Color::rgb(248, 248, 248), Color::rgb(110, 115, 130))
        } else {
            (Color::rgb(12, 34, 122), Color::rgb(238, 240, 250), Color::rgb(150, 155, 175))
        };
        let gauge_style = WidgetStyle::default()
            .with_background(Color::rgb(12, 12, 12))
            .with_text_color(Color::rgb(250, 215, 30))
            .with_border(Color::rgb(90, 90, 90), 1, 0);
        let gray_style = WidgetStyle::default()
            .with_background(gray_face)
            .with_text_color(gray_ink)
            .with_border(gray_border, 1, 0);
        let blue_style = WidgetStyle::default()
            .with_background(blue_face)
            .with_text_color(blue_ink)
            .with_border(blue_border, 1, 0);
        let dial_style = WidgetStyle::default()
            .with_background(dial_face)
            .with_text_color(dial_ink)
            .with_border(dial_border, 1, 0);

        let mut rose = CompassRose::new(rects[0]);
        rose.set_rays(8);
        rose.set_heading(0.0);
        rose.set_size_ratio(0.72);
        rose.set_style(gray_style.clone());

        let mut fan = CompassRose::new(rects[1]);
        fan.set_rose_style(RoseStyle::Fan);
        fan.set_rays(4);
        fan.set_heading(45.0);
        fan.set_size_ratio(0.68);
        fan.set_style(gray_style.clone());

        let mut rose_fine = CompassRose::new(rects[2]);
        rose_fine.set_rays(12);
        rose_fine.set_heading(300.0);
        rose_fine.set_size_ratio(0.76);
        rose_fine.set_style(blue_style);

        let mut dial = Dial::new(rects[3]);
        dial.set_range(0, 300);
        dial.set_value(30);
        dial.set_notches_visible(true);
        dial.set_style(dial_style);

        let mut dial_wrap = Dial::new(rects[4]);
        dial_wrap.set_range(-180, 180);
        dial_wrap.set_value(-45);
        dial_wrap.set_notches_visible(true);
        dial_wrap.set_wrapping(true);
        dial_wrap.set_style(gray_style);

        let mut gauge = Gauge::new(rects[5]);
        gauge.set_value(72.0);
        gauge.set_needle_style(GaugeNeedleStyle::Triangle);
        gauge.set_tick_count(10);
        gauge.set_style(gauge_style);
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
