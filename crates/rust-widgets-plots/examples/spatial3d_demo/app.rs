//! 3D feature demo: builds a sampled surface mesh and renders the projected frame.

#[path = "../common/event_log.rs"]
mod event_log;

use std::fs;
use std::path::Path;
use std::sync::Arc;

use rust_widgets::core::{Point, Rect};
use rust_widgets::event::{Event, EventHandler};
use rust_widgets::widget::svg::render_to_svg;
use rust_widgets_plots::spatial3d::{Chart3D, Data3DCodec, Navigation3D, Surface3D, Theme3D};

/// Encodes the scientific 3D theme, decodes it back, and uses the decoded background.
///
/// This is the production path for the binary `Data3DCodec` export format: the demo writes the
/// encoded theme and renders with the decoded theme, so a codec regression shows up here.
fn decoded_theme() -> Theme3D {
    let theme = Theme3D::scientific();
    let encoded = Data3DCodec::encode_theme(&theme).expect("the preset theme encodes");
    Data3DCodec::decode_theme(&encoded).expect("the encoded theme decodes")
}

fn build_chart(rect: Rect) -> Chart3D {
    let mut chart = Chart3D::new(rect);
    chart.set_title("Sampled surface");
    chart.model_mut().set_background(decoded_theme().background);
    let x: Vec<f64> = vec![-1.0, -0.5, 0.0, 0.5, 1.0];
    let y: Vec<f64> = vec![-1.0, -0.5, 0.0, 0.5, 1.0];
    let z_rows: Vec<Vec<f64>> =
        y.iter().map(|yy| x.iter().map(|xx| (xx * xx + yy * yy).sin()).collect()).collect();
    if let Ok(surface) = Surface3D::new(x, y, z_rows) {
        if let Ok(mesh) = surface.to_mesh() {
            chart.model_mut().add_mesh("surface", mesh);
        }
    }
    chart
}

/// Runs the interactive Chart3D path with the real navigation controller and event log.
///
/// Returns the chart SVG, the event-log panel SVG, and the recorded event lines.
pub fn render_interactive_scene() -> (String, String, Vec<String>) {
    let rect = Rect::new(0, 0, 480, 360);
    let mut chart = build_chart(rect);
    let events = event_log::event_sink();

    let sink = Arc::clone(&events);
    chart.frame_changed.connect(move |frame| {
        event_log::record_event(&sink, format!("frame_changed: {}", *frame));
    });
    let sink = Arc::clone(&events);
    chart.point_picked.connect(move |hit| {
        let detail = match *hit {
            Some(index) => format!("item {index}"),
            None => "none".to_string(),
        };
        event_log::record_event(&sink, format!("point_picked: {detail}"));
    });

    chart.set_camera_controller(
        Navigation3D::new().with_distance(6.0).with_rotation_speed(0.1).with_zoom_speed(0.1),
    );

    let center = Point::new(rect.x + rect.width as i32 / 2, rect.y + rect.height as i32 / 2);
    chart.handle_event(&Event::MousePress { pos: center, button: 1, modifiers: 0 });
    chart.handle_event(&Event::MouseMove { pos: Point::new(center.x + 32, center.y - 12) });
    chart.handle_event(&Event::MouseRelease {
        pos: Point::new(center.x + 32, center.y - 12),
        button: 1,
        modifiers: 0,
    });
    chart.handle_event(&Event::Wheel { delta: Point::new(0, 1), modifiers: 0 });
    chart.handle_event(&Event::MouseMove { pos: center });

    let chart_svg = render_to_svg(&mut chart);
    let lines = event_log::snapshot(&events);
    let mut panel = event_log::EventLogPanel::new(rect, "Chart3D events", &lines);
    let events_svg = render_to_svg(&mut panel);
    (chart_svg, events_svg, lines)
}

pub fn run() {
    let dir = Path::new("target/plots_demo");
    let _ = fs::create_dir_all(dir);

    let mut chart = build_chart(Rect::new(0, 0, 480, 360));
    let svg = render_to_svg(&mut chart);
    let path = dir.join("chart3d.svg");
    let _ = fs::write(&path, svg);
    println!("spatial3d demo wrote {}", path.display());

    let theme_path = dir.join("theme3d.bin");
    if let Ok(encoded) = Data3DCodec::encode_theme(&Theme3D::scientific()) {
        let _ = fs::write(&theme_path, encoded);
        println!("spatial3d demo wrote {}", theme_path.display());
    }

    let (chart_svg, events_svg, lines) = render_interactive_scene();
    let chart_path = dir.join("chart3d_interactive.svg");
    let _ = fs::write(&chart_path, chart_svg);
    let events_path = dir.join("chart3d_events.svg");
    let _ = fs::write(&events_path, events_svg);
    println!(
        "spatial3d demo wrote {} and {} ({} interactive events logged)",
        chart_path.display(),
        events_path.display(),
        lines.len()
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spatial3d_demo_round_trips_the_theme_through_the_binary_codec() {
        let theme = Theme3D::scientific();
        let decoded = decoded_theme();
        assert_eq!(decoded, theme, "theme fields survive the binary codec");
        let chart = build_chart(Rect::new(0, 0, 320, 240));
        assert_eq!(
            chart.model().background(),
            decoded.background,
            "the decoded theme drives the rendered chart"
        );
    }

    #[test]
    fn spatial3d_demo_drives_navigation_and_picking_into_the_event_log() {
        let (chart_svg, events_svg, lines) = render_interactive_scene();
        assert!(chart_svg.starts_with("<svg"), "the interactive chart exports SVG");
        assert!(chart_svg.contains("</svg>"), "the interactive chart closes its SVG document");
        assert!(events_svg.starts_with("<svg"), "the event log exports SVG");
        assert!(
            lines.iter().any(|line| line.contains("frame_changed")),
            "drawing a frame must publish `frame_changed`, got {lines:?}"
        );
        assert!(
            lines.iter().any(|line| line.contains("point_picked")),
            "pointer motion must publish `point_picked`, got {lines:?}"
        );
    }
}
