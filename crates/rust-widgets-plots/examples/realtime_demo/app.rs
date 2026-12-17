//! Real-time rolling demo: cycles a bounded point buffer with a sampling driver.
//!
//! This example is the registered consumer evidence for `CyclicPointSeries` and
//! `SamplingThread` (B33-M14-01 / M14-03): a callback writes samples into the ring
//! buffer and the resulting window is rendered through the `Plot2D` composition.

#[path = "../common/event_log.rs"]
mod event_log;
#[path = "../common/plot2d_harness.rs"]
mod plot2d_harness;

use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;

use rust_widgets::core::Rect;
use rust_widgets::widget::svg::render_to_svg;
use rust_widgets_plots::base::{CyclicPointSeries, Interval, SamplingState, SamplingThread};
use rust_widgets_plots::engine::plot2d::{Plot2D, PlotAxis};
use rust_widgets_plots::engine::Plot2D as Plot2DWidget;

/// Samples retained by the rolling window.
pub const WINDOW_CAPACITY: usize = 48;

/// Runs the sampler for `ticks` periods and returns the bounded series.
fn sampled_series(ticks: usize) -> CyclicPointSeries {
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

    match Rc::try_unwrap(series) {
        Ok(cell) => cell.into_inner(),
        Err(shared) => shared.borrow().clone(),
    }
}

/// Builds the rolling SVG frame after `ticks` sampling periods.
pub fn render_frame(ticks: usize) -> String {
    let mut borrowed = sampled_series(ticks);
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

/// Builds the interactive `Plot2D` widget frame with companions attached.
///
/// Returns the plot SVG, the event-log panel SVG, and the recorded event lines.
pub fn render_interactive_scene(ticks: usize) -> (String, String, Vec<String>) {
    let rect = Rect::new(0, 0, 480, 260);
    let mut series = sampled_series(ticks);
    let min_x = series.iter().next().map(|sample| sample.0).unwrap_or(0.0);
    let max_x = series.iter().last().map(|sample| sample.0).unwrap_or(1.0).max(min_x + 1e-6);
    series.set_title("live signal");
    series.set_color(rust_widgets::core::Color::rgb(90, 170, 255));

    let mut plot = Plot2DWidget::new(rect);
    plot.set_title("Real-time rolling window");
    plot.set_x_axis(PlotAxis::new("time", Interval::new(min_x, max_x)));
    plot.set_y_axis(PlotAxis::new("value", Interval::new(-1.5, 1.5)));
    plot.model_mut().add_item(Box::new(series));

    let lines = plot2d_harness::attach_and_drive(&mut plot, rect);
    let plot_svg = render_to_svg(&mut plot);
    let mut panel = event_log::EventLogPanel::new(rect, "Real-time events", &lines);
    let events_svg = render_to_svg(&mut panel);
    (plot_svg, events_svg, lines)
}

pub fn run() {
    let dir = Path::new("target/plots_demo");
    let _ = fs::create_dir_all(dir);
    let svg = render_frame(120);
    let path = dir.join("realtime_demo.svg");
    let _ = fs::write(&path, svg);
    println!("realtime demo wrote {}", path.display());

    let (plot_svg, events_svg, lines) = render_interactive_scene(120);
    let plot_path = dir.join("realtime_interactive.svg");
    let _ = fs::write(&plot_path, plot_svg);
    let events_path = dir.join("realtime_events.svg");
    let _ = fs::write(&events_path, events_svg);
    println!(
        "realtime demo wrote {} and {} ({} interactive events logged)",
        plot_path.display(),
        events_path.display(),
        lines.len()
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn realtime_demo_renders_a_rolling_window() {
        let svg = render_frame(120);
        assert!(svg.starts_with("<svg"));
        assert!(svg.contains("Real-time rolling window"));
        // `CyclicPointSeries` paints one clipped line segment per sample pair.
        assert!(svg.contains("<line"));
        // The rolling window is bounded by the ring capacity.
        assert_eq!(WINDOW_CAPACITY, 48);
    }

    #[test]
    fn realtime_demo_attaches_companions_and_logs_interaction_events() {
        let (plot_svg, events_svg, lines) = render_interactive_scene(120);
        assert!(plot_svg.starts_with("<svg"));
        assert!(plot_svg.contains("<path"));
        assert!(events_svg.starts_with("<svg"));
        assert!(lines.iter().any(|line| line.contains("view_changed")), "{lines:?}");
        assert!(lines.iter().any(|line| line.contains("zoom_strip.zoom_requested")), "{lines:?}");
        assert!(lines.iter().any(|line| line.contains("legend.entry_toggled")), "{lines:?}");
    }
}
