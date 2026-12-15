//! Meter feature demo: renders the meter family controls to SVG.

use std::fs;
use std::path::Path;

use rust_widgets::core::Rect;
use rust_widgets::widget::svg::render_to_svg;
use rust_widgets_plots::meter::{
    Counter, Dial, Gauge, Knob, RotaryWheel, ScaleSlider, Thermometer,
};

pub fn run() {
    let dir = Path::new("target/plots_demo");
    let _ = fs::create_dir_all(dir);

    let rect = Rect::new(0, 0, 240, 120);
    let mut slider = ScaleSlider::new(rect);
    slider.set_value(62.0);
    let _ = fs::write(dir.join("scale_slider.svg"), render_to_svg(&mut slider));

    let mut wheel = RotaryWheel::new(rect);
    wheel.set_value(45.0);
    let _ = fs::write(dir.join("rotary_wheel.svg"), render_to_svg(&mut wheel));

    let mut knob = Knob::new(rect);
    knob.set_value(70.0);
    let _ = fs::write(dir.join("knob.svg"), render_to_svg(&mut knob));

    let mut counter = Counter::new(rect);
    counter.set_value(12);
    let _ = fs::write(dir.join("counter.svg"), render_to_svg(&mut counter));

    let mut thermometer = Thermometer::new(rect);
    thermometer.set_value(68.0);
    let _ = fs::write(dir.join("thermometer.svg"), render_to_svg(&mut thermometer));

    let mut gauge = Gauge::new(rect);
    gauge.set_value(65.0);
    let _ = fs::write(dir.join("gauge.svg"), render_to_svg(&mut gauge));

    let mut dial = Dial::new(rect);
    dial.set_value(40);
    let _ = fs::write(dir.join("dial.svg"), render_to_svg(&mut dial));

    println!("meter demo wrote SVG files to {}", dir.display());
}
