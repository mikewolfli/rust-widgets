//! 3D feature demo: builds a sampled surface mesh and renders the projected frame.

use std::fs;
use std::path::Path;

use rust_widgets::core::Rect;
use rust_widgets::widget::svg::render_to_svg;
use rust_widgets_plots::spatial3d::Chart3D;
use rust_widgets_plots::spatial3d::Surface3D;

pub fn run() {
    let dir = Path::new("target/plots_demo");
    let _ = fs::create_dir_all(dir);
    let mut chart = Chart3D::new(Rect::new(0, 0, 480, 360));
    let x: Vec<f64> = vec![-1.0, -0.5, 0.0, 0.5, 1.0];
    let y: Vec<f64> = vec![-1.0, -0.5, 0.0, 0.5, 1.0];
    let z_rows: Vec<Vec<f64>> =
        y.iter().map(|yy| x.iter().map(|xx| (xx * xx + yy * yy).sin()).collect()).collect();
    if let Ok(surface) = Surface3D::new(x, y, z_rows) {
        if let Ok(mesh) = surface.to_mesh() {
            chart.model_mut().add_mesh("surface", mesh);
        }
    }
    let svg = render_to_svg(&mut chart);
    let path = dir.join("chart3d.svg");
    let _ = fs::write(&path, svg);
    println!("spatial3d demo wrote {}", path.display());
}
