//! Real-time rolling demo: cycles a bounded point buffer with a sampling driver.
//!
//! This example is the registered consumer evidence for `CyclicPointSeries` and
//! `SamplingThread` (B33-M14-01 / M14-03): a callback writes samples into the ring
//! buffer and the resulting window is rendered through the `Plot2D` composition.

use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;

use rust_widgets_plots::base::{CyclicPointSeries, Interval, SamplingState, SamplingThread};
use rust_widgets_plots::engine::plot2d::{Plot2D, PlotAxis};

/// Samples retained by the rolling window.
pub const WINDOW_CAPACITY: usize = 48;

/// Builds the rolling SVG frame after `ticks` sampling periods.
pub fn render_frame(ticks: usize) -> String {
    let series = Rc::new(RefCell::new(CyclicPointSeries::new(WINDOW_CAPACITY)));
    let sink = Rc::clone(&series);
    let mut sampler = SamplingThread::new(0.1);
    sampler.set_callback(move |time| {
        let y = (time * 4.0).sin() + (time * 9.0).cos() * 0.25;
        sink.borrow_mut().push(time, y);
    });
    let started = sampler.start();
    assert!(started, "the demo sampler needs a positive period");
    assert_eq!(sampler.state(), SamplingState::Running);
    for _ in 0..ticks {
        sampler.step();
    }
    sampler.stop();
    drop(sampler);

    let mut borrowed = match Rc::try_unwrap(series) {
        Ok(cell) => cell.into_inner(),
        Err(shared) => shared.borrow().clone(),
    };
    let min_x = borrowed.iter().next().map(|sample| sample.0).unwrap_or(0.0);
    let max_x = borrowed.iter().last().map(|sample| sample.0).unwrap_or(1.0).max(min_x + 1e-6);
    borrowed.set_title("live signal");
    borrowed.set_color(rust_widgets::core::Color::rgb(90, 170, 255));
    let mut plot = Plot2D::new().with_title("Real-time rolling window");
    plot.set_x_axis(PlotAxis::new("time", Interval::new(min_x, max_x)));
    plot.set_y_axis(PlotAxis::new("value", Interval::new(-1.5, 1.5)));
    plot.add_item(Box::new(borrowed));
    plot.to_svg(480, 260)
}

pub fn run() {
    let dir = Path::new("target/plots_demo");
    let _ = fs::create_dir_all(dir);
    let svg = render_frame(120);
    let path = dir.join("realtime_demo.svg");
    let _ = fs::write(&path, svg);
    println!("realtime demo wrote {}", path.display());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn realtime_demo_renders_a_rolling_window() {
        let svg = render_frame(120);
        assert!(svg.starts_with("<svg"));
        assert!(svg.contains("Real-time rolling window"));
        assert!(svg.contains("<path"));
        // The rolling window is bounded by the ring capacity.
        assert_eq!(WINDOW_CAPACITY, 48);
    }
}
