//! Meter feature demo: renders the meter family controls to SVG.

use std::fs;
use std::path::Path;

use rust_widgets::core::Rect;
use rust_widgets::widget::svg::render_to_svg;
use rust_widgets_plots::meter::{
    CompassRose, Counter, Dial, DialNeedle, Gauge, Knob, NeedleStyle, RangeGauge, RotaryWheel,
    RoseStyle, ScaleSlider, Thermometer,
};

/// Builds every meter-family demo SVG, paired with its output file name.
pub fn render_controls() -> Vec<(&'static str, String)> {
    let mut rendered = Vec::new();
    let rect = Rect::new(0, 0, 240, 120);
    let square = Rect::new(0, 0, 180, 180);

    let mut slider = ScaleSlider::new(rect);
    slider.set_value(62.0);
    rendered.push(("scale_slider.svg", render_to_svg(&mut slider)));

    let mut wheel = RotaryWheel::new(rect);
    wheel.set_value(45.0);
    rendered.push(("rotary_wheel.svg", render_to_svg(&mut wheel)));

    let mut knob = Knob::new(rect);
    knob.set_value(70.0);
    rendered.push(("knob.svg", render_to_svg(&mut knob)));

    let mut counter = Counter::new(rect);
    counter.set_value(12);
    rendered.push(("counter.svg", render_to_svg(&mut counter)));

    let mut thermometer = Thermometer::new(rect);
    thermometer.set_value(68.0);
    rendered.push(("thermometer.svg", render_to_svg(&mut thermometer)));

    let mut gauge = Gauge::new(rect);
    gauge.set_value(65.0);
    rendered.push(("gauge.svg", render_to_svg(&mut gauge)));

    let mut dial = Dial::new(rect);
    dial.set_value(40);
    rendered.push(("dial.svg", render_to_svg(&mut dial)));

    let mut range_gauge = RangeGauge::new(square);
    range_gauge.set_value(65.0);
    range_gauge.set_label("Load".to_string());
    range_gauge.set_unit("%".to_string());
    let _ = range_gauge.set_range(20.0, 80.0);
    let _ = range_gauge.set_target(Some(72.0));
    rendered.push(("range_gauge.svg", render_to_svg(&mut range_gauge)));

    let mut compass = CompassRose::new(square);
    compass.set_rose_style(RoseStyle::Circle);
    compass.set_rays(16);
    compass.set_heading(45.0);
    rendered.push(("compass_rose.svg", render_to_svg(&mut compass)));

    let mut needle = DialNeedle::with_style(square, NeedleStyle::Metallic);
    needle.set_fraction(0.72);
    needle.set_length_ratio(0.8);
    needle.set_width(3);
    rendered.push(("dial_needle.svg", render_to_svg(&mut needle)));

    rendered
}

pub fn run() {
    let dir = Path::new("target/plots_demo");
    let _ = fs::create_dir_all(dir);
    let controls = render_controls();
    for (name, svg) in &controls {
        let _ = fs::write(dir.join(name), svg);
    }
    println!("meter demo wrote {} SVG files to {}", controls.len(), dir.display());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meter_demo_renders_the_new_meter_controls() {
        let controls = render_controls();
        let names: Vec<&str> = controls.iter().map(|(name, _)| *name).collect();
        assert!(names.contains(&"range_gauge.svg"));
        assert!(names.contains(&"compass_rose.svg"));
        assert!(names.contains(&"dial_needle.svg"));
        for (name, svg) in &controls {
            assert!(svg.starts_with("<svg"), "{name} must export an SVG document");
            assert!(svg.contains("</svg>"), "{name} must close its SVG document");
            assert!(svg.len() > 200, "{name} must paint its content, not a blank frame");
        }
    }
}
